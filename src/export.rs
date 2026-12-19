use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Instant,
};

use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path as Param, State},
};
use chrono::Local;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
};

use crate::{
    App, Session,
    http::{ApiError, ApiResult},
    id,
    media::Clip,
    platform::run,
    publish, staging,
};

const MIB: f64 = 1024.0 * 1024.0;
const NULL_DEVICE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

#[derive(Deserialize, Default, PartialEq)]
enum Resolution {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "1080p")]
    Hd1080,
    #[serde(rename = "720p")]
    Hd720,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    timeline_id: String,
    start_sec: f64,
    end_sec: f64,
    target_mb: f64,
    #[serde(default)]
    mute_audio: bool,
    #[serde(default)]
    sharpen_plate: bool,
    #[serde(default)]
    max_resolution: Resolution,
    output_dir: Option<PathBuf>,
    filename_hint: Option<String>,
}

struct Output {
    path: PathBuf,
    bytes: u64,
    mode: &'static str,
    resolution: String,
}

struct Progress {
    started: Instant,
    elapsed: Option<f64>,
    target_mb: f64,
    phase: &'static str,
    percent: f64,
    output: Option<Output>,
    error: Option<String>,
}

#[derive(Clone)]
pub struct Job(Arc<Mutex<Progress>>);

impl Job {
    pub fn running(&self) -> bool {
        self.0.lock().unwrap().elapsed.is_none()
    }

    fn update(&self, phase: &'static str, percent: f64) {
        let mut p = self.0.lock().unwrap();
        p.phase = phase;
        p.percent = percent;
    }

    fn finish(&self, result: Result<Output>) {
        let mut p = self.0.lock().unwrap();
        p.elapsed = Some(p.started.elapsed().as_secs_f64());
        match result {
            Ok(out) => {
                p.phase = "done";
                p.percent = 100.0;
                p.output = Some(out);
            }
            Err(e) => p.error = Some(format!("{e:#}")),
        }
    }

    fn json(&self) -> Value {
        let p = self.0.lock().unwrap();
        let out = p.output.as_ref();
        let status = if p.error.is_some() {
            "error"
        } else if out.is_some() {
            "done"
        } else {
            "running"
        };
        json!({"ok":true, "status":status, "phase":p.phase, "progressPct":p.percent,
            "outputPath":out.map(|o| &o.path), "sizeBytes":out.map(|o| o.bytes),
            "sizeMb":out.map(|o| o.bytes as f64/MIB), "targetMb":p.target_mb,
            "mode":out.map(|o| o.mode), "resolution":out.map(|o| &o.resolution),
            "elapsedSec":p.elapsed.unwrap_or_else(|| p.started.elapsed().as_secs_f64()), "error":p.error})
    }
}

pub async fn start(State(app): State<App>, Json(mut input): Json<Export>) -> ApiResult {
    let clip = app.clip(&input.timeline_id)?;
    if input.start_sec < 0.0 || input.end_sec > clip.duration_sec + 0.05 || input.target_mb <= 0.0 {
        return Err(ApiError::bad("影片時間或大小限制無效"));
    }
    input.end_sec = input.end_sec.min(clip.duration_sec);
    if input.duration() <= 0.0 {
        return Err(ApiError::bad("結束時間須大於開始時間"));
    }
    let id = id();
    let job = Job(Arc::new(Mutex::new(Progress {
        started: Instant::now(),
        elapsed: None,
        target_mb: input.target_mb,
        phase: if input.try_copy(&clip) {
            "lossless"
        } else {
            "pass1"
        },
        percent: 0.0,
        output: None,
        error: None,
    })));
    app.jobs.lock().unwrap().insert(id.clone(), job.clone());
    let artifact_id = id.clone();
    tokio::spawn(async move {
        let result = input.execute(&app, &clip, &job).await;
        if let Ok(output) = &result {
            app.artifacts
                .lock()
                .unwrap()
                .insert(artifact_id, output.path.clone());
        }
        job.finish(result);
    });
    Ok(Json(json!({"ok":true,"jobId":id})))
}

pub async fn status(State(app): State<App>, Param(id): Param<String>) -> ApiResult {
    let job = app
        .jobs
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| ApiError::missing("找不到輸出工作"))?;
    Ok(Json(job.json()))
}

impl Export {
    fn duration(&self) -> f64 {
        self.end_sec - self.start_sec
    }
    fn target_bytes(&self) -> f64 {
        self.target_mb * MIB
    }

    fn try_copy(&self, clip: &Clip) -> bool {
        !self.sharpen_plate
            && self.max_resolution == Resolution::Auto
            && clip.size_bytes as f64 * self.duration() / clip.duration_sec
                <= self.target_bytes() * 0.92
    }

    fn bitrate(&self) -> f64 {
        let bits = self.target_bytes() * 0.94 * 8.0;
        let audio = if self.mute_audio { 0.0 } else { 96.0 };
        (bits / self.duration() / 1000.0 - audio).max(180.0)
    }

    fn filters(&self, clip: &Clip, kbps: f64) -> String {
        let cap = match self.max_resolution {
            Resolution::Hd720 => 720,
            Resolution::Hd1080 => 1080,
            Resolution::Auto if kbps < 900.0 => 720,
            Resolution::Auto if kbps < 6500.0 => 1080,
            Resolution::Auto => clip.height,
        };
        let mut filters = vec![];
        if clip.height > cap {
            filters.push(format!("scale=-2:{cap}:flags=lanczos"));
        } else if !clip.width.is_multiple_of(2) || !clip.height.is_multiple_of(2) {
            filters.push("crop=trunc(iw/2)*2:trunc(ih/2)*2".to_owned());
        }
        if self.sharpen_plate {
            filters.push("unsharp=3:3:0.35:3:3:0.0".to_owned());
        }
        filters.join(",")
    }

    fn command(&self, app: &Session, clip: &Clip) -> Result<Command> {
        let mut cmd = app.tools.ffmpeg()?;
        cmd.args([
            "-ss",
            &format!("{:.6}", self.start_sec),
            "-to",
            &format!("{:.6}", self.end_sec),
            "-i",
        ])
        .arg(&clip.path)
        .args(["-map", "0:V:0"]);
        Ok(cmd)
    }

    async fn copy(&self, app: &Session, clip: &Clip, dst: &Path) -> Result<()> {
        let mut cmd = self.command(app, clip)?;
        cmd.args(["-c:v", "copy"]);
        if self.mute_audio {
            cmd.arg("-an");
        } else {
            cmd.args(["-map", "0:a:0?", "-c:a", "copy"]);
        }
        run(cmd.args(["-movflags", "+faststart"]).arg(dst)).await?;
        let size = std::fs::metadata(dst)?.len();
        ensure!(
            size > 0 && size as f64 <= self.target_bytes() * 0.99,
            "需要重新編碼"
        );
        Ok(())
    }

    async fn encode(&self, app: &Session, clip: &Clip, job: &Job, dst: &Path) -> Result<()> {
        for retry in [false, true] {
            let kbps = self.bitrate() * if retry { 0.85 } else { 1.0 };
            let vf = self.filters(clip, kbps);
            // Keep all x264 sidecars (.log, .mbtree, temporary files) scoped
            // to this attempt, including on failure or cancellation.
            let logs = tempfile::tempdir_in(app.temp.path())?;
            for pass in [1, 2] {
                let mut cmd = self.command(app, clip)?;
                cmd.args([
                    "-progress",
                    "pipe:1",
                    "-nostats",
                    "-stats_period",
                    "0.2",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "fast",
                    "-b:v",
                    &format!("{kbps:.3}k"),
                    "-pix_fmt",
                    "yuv420p",
                    "-aq-mode",
                    "3",
                    "-pass",
                    &pass.to_string(),
                    "-passlogfile",
                ])
                .arg(logs.path().join("x264"));
                if !vf.is_empty() {
                    cmd.args(["-vf", &vf]);
                }
                if pass == 1 || self.mute_audio {
                    cmd.arg("-an");
                } else {
                    cmd.args(["-map", "0:a:0?", "-c:a", "aac", "-b:a", "96k"]);
                }
                if pass == 1 {
                    cmd.args(["-f", "mp4", NULL_DEVICE]);
                } else {
                    cmd.args(["-movflags", "+faststart"]).arg(dst);
                }
                let phase = if retry {
                    "retry"
                } else if pass == 1 {
                    "pass1"
                } else {
                    "pass2"
                };
                let base = if pass == 1 { 0.0 } else { 50.0 };
                job.update(phase, base);
                progress(cmd, |us| {
                    let fraction = (us / 1_000_000.0 / self.duration()).clamp(0.0, 1.0);
                    job.update(phase, base + 48.0 * fraction);
                })
                .await
                .with_context(|| format!("FFmpeg pass {pass}"))?;
            }
            if std::fs::metadata(dst)?.len() as f64 <= self.target_bytes() {
                return Ok(());
            }
        }
        anyhow::bail!("重試後仍超過大小限制，請縮短片段或提高目標大小")
    }

    async fn execute(&self, app: &Session, clip: &Clip, job: &Job) -> Result<Output> {
        let dir = app.output_dir(self.output_dir.as_deref()).await?;
        let dst = staging(&dir, ".mp4")?;
        let mode = if self.try_copy(clip) && self.copy(app, clip, &dst).await.is_ok() {
            "lossless"
        } else {
            self.encode(app, clip, job, &dst).await?;
            "two_pass"
        };
        let out = app.probe(&dst).await?;
        ensure!(
            out.size_bytes as f64 <= self.target_bytes(),
            "影片超過目標大小"
        );
        ensure!(!self.mute_audio || !out.has_audio, "靜音輸出失敗");
        let path = publish(dst, &filename(self.filename_hint.as_deref()), "mp4")?;
        Ok(Output {
            path,
            bytes: out.size_bytes,
            mode,
            resolution: format!("{}x{}", out.width, out.height),
        })
    }
}

fn filename(hint: Option<&str>) -> String {
    let hint = hint.unwrap_or_default().trim();
    let stem = hint
        .strip_suffix(".mp4")
        .or_else(|| hint.strip_suffix(".MP4"))
        .unwrap_or(hint);
    let cleaned: String = stem
        .chars()
        .take(100)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.']);
    if cleaned.is_empty() {
        format!("檢舉影片_{}", Local::now().format("%Y%m%d_%H%M%S"))
    } else {
        cleaned.to_owned()
    }
}

async fn progress(mut cmd: Command, mut update: impl FnMut(f64)) -> Result<()> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut lines = BufReader::new(child.stdout.take().context("Missing progress pipe")?).lines();
    let read = async {
        while let Some(line) = lines.next_line().await? {
            if let Some(us) = line
                .strip_prefix("out_time_us=")
                .and_then(|s| s.parse().ok())
            {
                update(us);
            }
        }
        Ok::<_, std::io::Error>(())
    };
    // Drain stderr concurrently so a noisy decoder cannot deadlock the pipe.
    let (_, result) = tokio::try_join!(read, child.wait_with_output())?;
    ensure!(
        result.status.success(),
        "{}: {}",
        result.status,
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}
