use std::{
    path::{Path as FsPath, PathBuf},
    time::Instant,
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    fs,
    io::{AsyncWriteExt, BufWriter},
    task::spawn_blocking,
};
use tower_http::{limit::RequestBodyLimitLayer, services::ServeFile};

use crate::{App, export, platform, snapshot, timeline};

const MAX_UPLOAD: usize = 4 * 1024 * 1024 * 1024;
const EXTENSIONS: &[&str] = &["mp4", "mov", "ts", "avi", "mkv", "m4v", "mts", "webm"];

pub type ApiResult<T = Json<Value>> = Result<T, ApiError>;
pub struct ApiError(StatusCode, String);

impl ApiError {
    pub fn bad(msg: &str) -> Self {
        Self(StatusCode::BAD_REQUEST, msg.into())
    }
    pub fn missing(msg: &str) -> Self {
        Self(StatusCode::NOT_FOUND, msg.into())
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, format!("{:#}", e.into()))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"ok":false,"error":self.1}))).into_response()
    }
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/", get(ui))
        .route("/styles.css", get(ui))
        .route("/app.js", get(ui))
        .route("/api/health", get(health))
        .route("/api/heartbeat", post(heartbeat))
        .route("/api/pick-files", post(pick_files))
        .route("/api/pick-output-dir", post(pick_output_dir))
        .route(
            "/api/upload",
            post(upload)
                .layer::<_, std::convert::Infallible>(DefaultBodyLimit::disable())
                .layer(RequestBodyLimitLayer::new(MAX_UPLOAD + 1024 * 1024)),
        )
        .route("/api/probe", post(probe))
        .route("/api/media/{id}", get(media))
        .route("/api/prepare-timeline", post(timeline::prepare))
        .route("/api/snapshot", post(snapshot::snapshot))
        .route("/api/artifact/{id}", get(artifact))
        .route("/api/export", post(export::start))
        .route("/api/export/{jobId}", get(export::status))
        .route("/api/open-folder", post(open_folder))
        .layer(middleware::from_fn(local_only))
        .with_state(app)
}

// The UI can open native dialogs and read local files. Reject cross-site
// form posts as well as requests arriving via a rebound DNS hostname.
async fn local_only(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !matches!(host.split(':').next(), Some("127.0.0.1" | "localhost"))
        || headers
            .get(header::ORIGIN)
            .is_some_and(|v| v != format!("http://{host}").as_str())
        || headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    // Also let Windows PowerShell 5.1 decode localized paths correctly.
    if response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v == "application/json")
    {
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("application/json; charset=utf-8"),
        );
    }
    response.headers_mut().insert(
        header::X_FRAME_OPTIONS,
        header::HeaderValue::from_static("DENY"),
    );
    response
}

async fn ui(State(app): State<App>, uri: axum::http::Uri) -> ApiResult<Response> {
    let (name, mime, embedded) = match uri.path() {
        "/styles.css" => (
            "styles.css",
            "text/css; charset=utf-8",
            include_str!("../ui/styles.css"),
        ),
        "/app.js" => (
            "app.js",
            "application/javascript; charset=utf-8",
            include_str!("../ui/app.js"),
        ),
        _ => (
            "index.html",
            "text/html; charset=utf-8",
            include_str!("../ui/index.html"),
        ),
    };
    let headers = [
        (header::CONTENT_TYPE, mime),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    Ok(if let Some(dir) = &app.ui_dir {
        (headers, fs::read(dir.join(name)).await?).into_response()
    } else {
        (headers, embedded).into_response()
    })
}

async fn health(State(app): State<App>) -> Json<Value> {
    Json(json!({"ok":true, "ffmpegFound":app.tools.ffmpeg.is_some(),
        "ffprobeFound":app.tools.ffprobe.is_some(), "ffmpegVersion": app.tools.version,
        "defaultOutputDir": app.output}))
}

async fn heartbeat(State(app): State<App>) -> Json<Value> {
    *app.heartbeat.lock().unwrap() = Some(Instant::now());
    Json(json!({"ok":true}))
}

async fn register(app: &App, paths: Vec<PathBuf>) -> ApiResult<Vec<Value>> {
    let mut clips = Vec::new();
    for path in paths {
        clips.push(app.probe(&path).await?);
    }
    Ok(clips
        .into_iter()
        .map(|clip| json!(app.register(clip).as_ref()))
        .collect())
}

async fn pick_files(State(app): State<App>) -> ApiResult {
    let picked = spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("選擇行車記錄器影片")
            .add_filter("影片檔案", EXTENSIONS)
            .pick_files()
    })
    .await?;
    let mut paths = picked.unwrap_or_default();
    paths.sort_by(|a, b| {
        natord::compare_ignore_case(
            &a.file_name().unwrap_or_default().to_string_lossy(),
            &b.file_name().unwrap_or_default().to_string_lossy(),
        )
    });
    let clips = register(&app, paths).await?;
    Ok(Json(
        json!({"ok":true, "cancelled": clips.is_empty(), "clips":clips}),
    ))
}

async fn pick_output_dir() -> ApiResult {
    let path = spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("選擇輸出資料夾")
            .pick_folder()
    })
    .await?;
    Ok(Json(
        json!({"ok":true, "cancelled":path.is_none(), "path":path}),
    ))
}

#[derive(Deserialize)]
struct Probe {
    paths: Vec<PathBuf>,
}

async fn probe(State(app): State<App>, Json(input): Json<Probe>) -> ApiResult {
    let clips = register(&app, input.paths).await?;
    Ok(Json(json!({"ok":true, "clips":clips})))
}

async fn upload(State(app): State<App>, mut multipart: Multipart) -> ApiResult {
    let batch = tempfile::tempdir_in(app.temp.path())?;
    let mut paths = vec![];
    let mut total = 0;
    while let Some(mut field) = multipart.next_field().await? {
        if field.name() != Some("files") {
            continue;
        }
        let name = FsPath::new(field.file_name().unwrap_or("upload.mp4"))
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.contains([':', '\\', '/', '\r', '\n']))
            .ok_or_else(|| ApiError::bad("無效的檔名"))?;
        let dir = batch.path().join(paths.len().to_string());
        fs::create_dir(&dir).await?;
        let path = dir.join(name);
        let mut out = BufWriter::with_capacity(256 * 1024, fs::File::create_new(&path).await?);
        while let Some(bytes) = field.chunk().await? {
            total += bytes.len();
            if total > MAX_UPLOAD {
                return Err(ApiError(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "上傳影片不可超過 4 GB".into(),
                ));
            }
            out.write_all(&bytes).await?;
        }
        out.flush().await?;
        paths.push(path);
    }
    if paths.is_empty() {
        return Err(ApiError::bad("找不到 files 欄位"));
    }
    let clips = register(&app, paths).await?;
    let _ = batch.keep(); // Session's parent TempDir owns successful batches.
    Ok(Json(json!({"ok":true, "clips":clips})))
}

async fn media(
    State(app): State<App>,
    Path(id): Path<String>,
    req: Request,
) -> ApiResult<Response> {
    let clip = app.clip(&id)?;
    let path = clip.preview_path(&app).await?;
    let mut service = ServeFile::new_with_mime(path, &"video/mp4".parse()?);
    Ok(service.try_call(req).await?.into_response())
}

async fn artifact(
    State(app): State<App>,
    Path(id): Path<String>,
    req: Request,
) -> ApiResult<Response> {
    let path = app
        .artifacts
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| ApiError::missing("檔案不存在"))?;
    Ok(ServeFile::new(path).try_call(req).await?.into_response())
}

#[derive(Deserialize)]
struct Folder {
    path: PathBuf,
}

async fn open_folder(Json(input): Json<Folder>) -> ApiResult {
    platform::open_folder(&input.path).await?;
    Ok(Json(json!({"ok":true})))
}
