use std::{
    path::Path,
    time::{Duration, Instant},
};

use super::{App, Session, http, platform::run};
use reqwest::{
    Client, Response, StatusCode,
    multipart::{Form, Part},
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, task::JoinHandle};

struct Server {
    app: App,
    base: String,
    client: Client,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    async fn new(dir: Option<&Path>) -> Self {
        let app = Session::new(dir.map(Path::to_owned)).await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = http::router(app.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap();
        Self {
            app,
            base,
            task,
            client,
        }
    }

    fn get(&self, route: &str) -> reqwest::RequestBuilder {
        self.client.get(format!("{}{route}", self.base))
    }
    fn post(&self, route: &str) -> reqwest::RequestBuilder {
        self.client.post(format!("{}{route}", self.base))
    }

    async fn json(&self, route: &str, body: Value) -> Value {
        ok(self.post(route).json(&body).send().await.unwrap()).await
    }

    async fn export(&self, body: Value) -> Value {
        let start = self.json("/api/export", body).await;
        let route = format!("/api/export/{}", start["jobId"].as_str().unwrap());
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let job = ok(self.get(&route).send().await.unwrap()).await;
            assert!((0.0..=100.0).contains(&job["progressPct"].as_f64().unwrap()));
            if job["status"] == "done" {
                let artifact = format!("/api/artifact/{}", start["jobId"].as_str().unwrap());
                let preview = self
                    .get(&artifact)
                    .header("Range", "bytes=4-7")
                    .send()
                    .await
                    .unwrap();
                assert_eq!(preview.status(), 206);
                assert_eq!(preview.headers()["content-type"], "video/mp4");
                assert_eq!(preview.bytes().await.unwrap().as_ref(), b"ftyp");
            }
            if job["status"] != "running" {
                return job;
            }
            assert!(Instant::now() < deadline, "job timed out: {job}");
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
    }

    async fn video(&self, path: &Path, plate: &str) {
        let font = if cfg!(windows) {
            r"C\:/Windows/Fonts/arialbd.ttf"
        } else {
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
        };
        let filter = format!(
            "testsrc2=size=1920x1080:rate=24,drawbox=x=720:y=702:w=480:h=135:color=white:t=fill,drawtext=fontfile='{font}':text='{plate}':fontcolor=black:fontsize=80:x=775:y=725"
        );
        run(self
            .app
            .tools
            .ffmpeg()
            .unwrap()
            .args([
                "-f",
                "lavfi",
                "-i",
                &filter,
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=660:sample_rate=48000",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-crf",
                "18",
                "-g",
                "24",
                "-c:a",
                "aac",
            ])
            .arg(path))
        .await
        .unwrap();
    }

    async fn streams(&self, path: &Value) -> Vec<Value> {
        let data = run(self.app.tools.ffprobe().unwrap().args([
            "-show_streams",
            "-i",
            path.as_str().unwrap(),
        ]))
        .await
        .unwrap();
        serde_json::from_slice::<Value>(&data).unwrap()["streams"]
            .as_array()
            .unwrap()
            .clone()
    }
}

async fn ok(response: Response) -> Value {
    let status = response.status();
    let text = response.text().await.unwrap();
    assert_eq!(status, 200, "{text}");
    let data: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(data["ok"], true, "{data}");
    data
}

#[tokio::test]
async fn health_ui_and_heartbeat() {
    let server = Server::new(None).await;
    let health = ok(server.get("/api/health").send().await.unwrap()).await;
    assert_eq!(health["ffmpegFound"], true);
    assert_eq!(health["ffprobeFound"], true);
    assert!(
        health["ffmpegVersion"]
            .as_str()
            .unwrap()
            .contains("ffmpeg version")
    );
    assert!(
        health["defaultOutputDir"]
            .as_str()
            .unwrap()
            .ends_with("行車記錄器檢舉快剪")
    );
    for (route, mime) in [
        ("/", "text/html"),
        ("/styles.css", "text/css"),
        ("/app.js", "application/javascript"),
    ] {
        let res = server.get(route).send().await.unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(
            res.headers()["content-type"],
            format!("{mime}; charset=utf-8")
        );
    }
    assert!(!server.app.idle());
    let rejected = server
        .post("/api/heartbeat")
        .header("Origin", "https://example.org")
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::FORBIDDEN);
    ok(server.post("/api/heartbeat").send().await.unwrap()).await;
    assert!(server.app.heartbeat.lock().unwrap().is_some());
    assert!(!server.app.idle());
    *server.app.heartbeat.lock().unwrap() = Some(Instant::now() - Duration::from_secs(16));
    assert!(server.app.idle());
}

#[tokio::test]
async fn expired_heartbeat_cleans_session_on_shutdown() {
    let app = Session::new(None).await.unwrap();
    let path = app.temp.path().to_owned();
    std::fs::write(path.join("cache"), "temporary").unwrap();
    *app.heartbeat.lock().unwrap() = Some(Instant::now() - Duration::from_secs(16));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = axum::serve(listener, http::router(app.clone()))
        .with_graceful_shutdown(super::shutdown(app, false));
    tokio::time::timeout(Duration::from_secs(5), service)
        .await
        .unwrap()
        .unwrap();
    assert!(!path.exists());
}

#[tokio::test]
async fn capped_export_with_audio_and_snapshot_without_crop() {
    let server = Server::new(None).await;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("ABC.mp4");
    server.video(&source, "ABC-1234").await;
    let data = server.json("/api/probe", json!({"paths":[source]})).await;
    let id = &data["clips"][0]["id"];
    let job = server
        .export(json!({"timelineId":id,"startSec":0.5,"endSec":2.5,
        "targetMb":1.0,"muteAudio":false,"sharpenPlate":true,"maxResolution":"720p",
        "outputDir": dir.path(),"filenameHint":null}))
        .await;
    assert_eq!(job["mode"], "two_pass", "{job}");
    assert_eq!(job["resolution"], "1280x720");
    let streams = server.streams(&job["outputPath"]).await;
    assert_eq!(streams[0]["height"], 720);
    assert_eq!(streams[1]["codec_name"], "aac");
    let shot = server
        .json(
            "/api/snapshot",
            json!({"timelineId":id,"timeSec":1.0,
        "zoomCrop":null,"sharpen":false,"outputDir":dir.path()}),
        )
        .await;
    assert!(shot["cropPath"].is_null());
    assert!(shot["cropPreviewUrl"].is_null());
    assert_eq!(shot["width"], 1920);
    assert_eq!(shot["height"], 1080);
}

#[tokio::test]
async fn dev_override_is_live() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::new(Some(dir.path())).await;
    for version in ["v1", "v2"] {
        std::fs::write(dir.path().join("app.js"), version).unwrap();
        assert_eq!(
            server
                .get("/app.js")
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            version
        );
    }
}

#[tokio::test]
async fn dashcam_end_to_end() {
    let server = Server::new(None).await;
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("行車 01's.mp4");
    let b = dir.path().join("行車 02.mp4");
    server.video(&a, "ABC-1234").await;
    server.video(&b, "XYZ-9876").await;
    let data = server.json("/api/probe", json!({"paths":[a,b]})).await;
    let clips = data["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 2);
    let clip = &clips[0];
    assert_eq!(clip["fps"], 24.0);
    assert_eq!(clip["width"], 1920);
    assert_eq!(clip["height"], 1080);
    assert_eq!(clip["hasAudio"], true);
    assert_eq!(clip["videoCodec"], "h264");
    assert_eq!(clip["needsPreviewRemux"], false);
    let url = clip["streamUrl"].as_str().unwrap();
    let bytes = std::fs::read(&a).unwrap();
    let range = server
        .get(url)
        .header("Range", "bytes=11-523")
        .send()
        .await
        .unwrap();
    assert_eq!(range.status(), 206);
    assert_eq!(range.headers()["accept-ranges"], "bytes");
    assert_eq!(range.headers()["content-type"], "video/mp4");
    assert_eq!(range.headers()["content-length"], "513");
    assert_eq!(
        range.headers()["content-range"],
        format!("bytes 11-523/{}", bytes.len())
    );
    assert_eq!(range.bytes().await.unwrap().as_ref(), &bytes[11..524]);
    let suffix = server
        .get(url)
        .header("Range", "bytes=-33")
        .send()
        .await
        .unwrap();
    assert_eq!(
        suffix.bytes().await.unwrap().as_ref(),
        &bytes[bytes.len() - 33..]
    );
    let invalid = server
        .get(url)
        .header("Range", "bytes=999999999-")
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), 416);

    let single = server
        .json("/api/prepare-timeline", json!({"clipIds":[clip["id"]]}))
        .await;
    assert_eq!(single["timelineId"], clip["id"]);
    assert_eq!(single["stitched"], false);
    let timeline = server
        .json(
            "/api/prepare-timeline",
            json!({"clipIds":[clip["id"],clips[1]["id"]]}),
        )
        .await;
    assert_eq!(timeline["stitched"], true);
    assert_eq!(timeline["hasAudio"], true);
    assert_ne!(timeline["timelineId"], clip["id"]);
    assert!(
        (timeline["totalDurationSec"].as_f64().unwrap() - 6.0).abs() < 0.1,
        "{timeline}"
    );
    assert_eq!(
        timeline["sourceBytes"],
        a.metadata().unwrap().len() + b.metadata().unwrap().len()
    );
    let stitched = server
        .app
        .clip(timeline["timelineId"].as_str().unwrap())
        .ok()
        .unwrap();
    assert!(
        stitched
            .size_bytes
            .abs_diff(timeline["sourceBytes"].as_u64().unwrap())
            < 64 * 1024,
        "expected concat stream copy"
    );

    let request = json!({"timelineId":timeline["timelineId"],"startSec":0.2,"endSec":5.8,
        "targetMb":1.0,"muteAudio":true,"sharpenPlate":false,"maxResolution":"auto",
        "outputDir":dir.path(),"filenameHint":"證據.mp4"});
    let job = server.export(request.clone()).await;
    assert_eq!(job["status"], "done", "{job}");
    assert_eq!(job["mode"], "two_pass");
    assert_eq!(job["progressPct"], 100.0);
    let size = std::fs::metadata(job["outputPath"].as_str().unwrap())
        .unwrap()
        .len();
    assert_eq!(job["sizeBytes"], size);
    assert!((1..=1024 * 1024).contains(&size));
    let streams = server.streams(&job["outputPath"]).await;
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0]["codec_type"], "video");
    assert_eq!(streams[0]["codec_name"], "h264");
    assert!(
        (streams[0]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap()
            - 5.6)
            .abs()
            < 0.1
    );
    assert!(
        !server
            .app
            .temp
            .path()
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| e.path().is_dir()),
        "pass logs not removed"
    );

    let mut fast = request;
    fast["targetMb"] = json!(100.0);
    fast["muteAudio"] = json!(false);
    let fast = server.export(fast).await;
    assert_eq!(fast["mode"], "lossless", "{fast}");
    assert_ne!(job["outputPath"], fast["outputPath"]);
    assert_eq!(server.streams(&fast["outputPath"]).await.len(), 2);

    let shot = server
        .json(
            "/api/snapshot",
            json!({"timelineId":timeline["timelineId"],"timeSec":3.7,
        "zoomCrop":{"x":0.375,"y":0.65,"w":0.25,"h":0.125},"sharpen":true,"outputDir":dir.path()}),
        )
        .await;
    for (path, preview, w, h) in [
        ("fullPath", "fullPreviewUrl", 1920, 1080),
        ("cropPath", "cropPreviewUrl", 960, 270),
    ] {
        let streams = server.streams(&shot[path]).await;
        assert_eq!(streams[0]["codec_name"], "mjpeg");
        assert_eq!(streams[0]["width"], w);
        assert_eq!(streams[0]["height"], h);
        let response = server
            .get(shot[preview].as_str().unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(response.headers()["content-type"], "image/jpeg");
        assert_eq!(
            response.bytes().await.unwrap().as_ref(),
            std::fs::read(shot[path].as_str().unwrap()).unwrap()
        );
    }
}

#[tokio::test]
async fn multipart_remux_and_mixed_timeline() {
    let server = Server::new(None).await;
    let dir = tempfile::tempdir().unwrap();
    let ts = dir.path().join("a.ts");
    let mp4 = dir.path().join("b.mp4");
    run(server
        .app
        .tools
        .ffmpeg()
        .unwrap()
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=24",
            "-t",
            "1",
            "-c:v",
            "libx264",
            "-an",
        ])
        .arg(&ts))
    .await
    .unwrap();
    server.video(&mp4, "TEST-77").await;
    assert!(mp4.metadata().unwrap().len() > 2 * 1024 * 1024);
    let form = Form::new()
        .part(
            "files",
            Part::bytes(std::fs::read(&ts).unwrap()).file_name("a.ts"),
        )
        .part(
            "files",
            Part::bytes(std::fs::read(&mp4).unwrap()).file_name("b.mp4"),
        );
    let data = ok(server
        .post("/api/upload")
        .multipart(form)
        .send()
        .await
        .unwrap())
    .await;
    let clips = data["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0]["needsPreviewRemux"], true);
    let url = clips[0]["streamUrl"].as_str().unwrap();
    for _ in 0..2 {
        let preview = server
            .get(url)
            .header("Range", "bytes=4-7")
            .send()
            .await
            .unwrap();
        assert_eq!(preview.status(), 206);
        assert_eq!(preview.bytes().await.unwrap().as_ref(), b"ftyp");
    }
    let timeline = server
        .json(
            "/api/prepare-timeline",
            json!({"clipIds":[clips[0]["id"],clips[1]["id"]]}),
        )
        .await;
    assert_eq!(timeline["width"], 640);
    assert_eq!(timeline["height"], 360);
    assert_eq!(timeline["hasAudio"], true);
    assert!(
        (timeline["totalDurationSec"].as_f64().unwrap() - 4.0).abs() < 0.1,
        "{timeline}"
    );
    let job = server.export(json!({"timelineId":timeline["timelineId"], "startSec":0, "endSec":3.9,
        "targetMb":0.001, "muteAudio":true, "maxResolution":"720p", "outputDir":dir.path(),"filenameHint":"tiny"})).await;
    assert_eq!(job["status"], "error", "{job}");
    assert_eq!(job["phase"], "retry", "{job}");
    assert!(!dir.path().join("tiny.mp4").exists());
}
