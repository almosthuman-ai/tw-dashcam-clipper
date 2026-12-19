use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;
use tokio::{fs, sync::OnceCell};

use crate::{Session, id, platform::run};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub path: PathBuf,
    pub filename: String,
    pub duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub size_bytes: u64,
    pub bitrate_kbps: u64,
    pub video_codec: String,
    pub has_audio: bool,
    pub needs_preview_remux: bool,
    pub stream_url: String,
    #[serde(skip)]
    signature: Vec<Value>,
    #[serde(skip)]
    preview: OnceCell<PathBuf>,
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|x| x.is_finite() && *x > 0.0)
}

fn rate(v: &Value) -> Option<f64> {
    let (a, b) = v.as_str()?.split_once('/')?;
    let fps = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
    (fps.is_finite() && fps > 0.0).then_some(fps)
}

impl Session {
    pub async fn probe(&self, path: &Path) -> Result<Clip> {
        let path = std::path::absolute(path)?;
        let meta = fs::metadata(&path).await?;
        ensure!(meta.is_file(), "不是影片檔案");
        let filename = path
            .file_name()
            .context("缺少檔名")?
            .to_string_lossy()
            .into_owned();
        // Only local video containers, not network URLs or playlist demuxers.
        let data = run(self.tools.ffprobe()?.args([
            "-protocol_whitelist", "file", "-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,mpegts,avi,matroska,webm,mpeg,asf,flv,h264,hevc",
            "-show_entries", "format=duration,bit_rate:stream=codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,duration,pix_fmt,time_base,sample_rate,channels,profile:stream_disposition=attached_pic",
            "-i",
        ]).arg(&path)).await.with_context(|| format!("無法分析 {filename}"))?;
        let doc: Value = serde_json::from_slice(&data)?;
        let streams = doc["streams"].as_array().context("無法讀取串流")?;
        let video = streams
            .iter()
            .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
            .context("找不到視訊串流")?;
        let audio = streams.iter().find(|s| s["codec_type"] == "audio");
        let duration_sec = number(&doc["format"]["duration"])
            .or_else(|| number(&video["duration"]))
            .context("無法取得影片長度")?;
        let width = video["width"].as_u64().unwrap_or(0) as u32;
        let height = video["height"].as_u64().unwrap_or(0) as u32;
        ensure!(width > 0 && height > 0, "無效的影片解析度");
        let fps = rate(&video["avg_frame_rate"])
            .or_else(|| rate(&video["r_frame_rate"]))
            .unwrap_or(0.0);
        let video_codec = video["codec_name"].as_str().unwrap_or("unknown").to_owned();
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let needs_preview_remux = !matches!(ext.as_str(), "mp4" | "m4v" | "mov")
            || !matches!(video_codec.as_str(), "h264" | "hevc")
            || audio.is_some_and(|a| a["codec_name"] != "aac" && a["codec_name"] != "mp3");
        let size_bytes = meta.len();
        let bitrate_kbps = (number(&doc["format"]["bit_rate"])
            .unwrap_or(size_bytes as f64 * 8.0 / duration_sec)
            / 1000.0)
            .round() as u64;
        let signature = streams
            .iter()
            .flat_map(|s| {
                [
                    "codec_type",
                    "codec_name",
                    "profile",
                    "width",
                    "height",
                    "pix_fmt",
                    "time_base",
                    "sample_rate",
                    "channels",
                ]
                .map(|k| s[k].clone())
            })
            .collect();
        let id = id();
        Ok(Clip {
            stream_url: format!("/api/media/{id}"),
            id,
            path,
            filename,
            duration_sec,
            width,
            height,
            fps,
            size_bytes,
            bitrate_kbps,
            video_codec,
            has_audio: audio.is_some(),
            needs_preview_remux,
            signature,
            preview: OnceCell::new(),
        })
    }

    pub fn register(&self, clip: Clip) -> Arc<Clip> {
        let clip = Arc::new(clip);
        self.clips
            .lock()
            .unwrap()
            .insert(clip.id.clone(), clip.clone());
        clip
    }
}

impl Clip {
    pub fn compatible(&self, other: &Clip) -> bool {
        self.signature == other.signature
    }

    pub async fn preview_path(&self, app: &Session) -> Result<&Path> {
        if !self.needs_preview_remux {
            return Ok(&self.path);
        }
        // Browsers may issue several overlapping initial range requests.
        let path = self
            .preview
            .get_or_try_init(|| async {
                let dst = app.temp.path().join(format!("preview-{}.mp4", self.id));
                for copy in [true, false] {
                    let mut cmd = app.tools.ffmpeg()?;
                    cmd.arg("-i")
                        .arg(&self.path)
                        .args(["-map", "0:V:0", "-map", "0:a:0?", "-c:v"]);
                    if copy {
                        cmd.arg("copy");
                    } else {
                        cmd.args([
                            "libx264",
                            "-preset",
                            "ultrafast",
                            "-crf",
                            "23",
                            "-pix_fmt",
                            "yuv420p",
                        ]);
                    }
                    let result = run(cmd
                        .args(["-c:a", "aac", "-movflags", "+faststart"])
                        .arg(&dst))
                    .await;
                    // MP4 muxing may succeed even for browser-incompatible video.
                    if copy
                        && (result.is_err()
                            || !matches!(self.video_codec.as_str(), "h264" | "hevc"))
                    {
                        continue;
                    }
                    result?;
                    break;
                }
                Ok::<_, anyhow::Error>(dst)
            })
            .await?;
        Ok(path)
    }
}
