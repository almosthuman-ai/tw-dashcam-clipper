use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use axum::{Json, extract::State};
use chrono::Local;
use serde::Deserialize;
use serde_json::json;

use crate::{
    App, Session,
    http::{ApiError, ApiResult},
    id,
    platform::run,
    publish, staging,
};

#[derive(Deserialize)]
struct Crop {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Crop {
    fn filter(&self, width: u32, height: u32, sharpen: bool) -> ApiResult<String> {
        if self.x < 0.0
            || self.y < 0.0
            || self.w <= 0.0
            || self.h <= 0.0
            || self.x + self.w > 1.000001
            || self.y + self.h > 1.000001
        {
            return Err(ApiError::bad("車牌範圍超出畫面"));
        }
        let w = (self.w * width as f64).round() as u32;
        let h = (self.h * height as f64).round() as u32;
        if w < 3 || h < 3 {
            return Err(ApiError::bad("請放大選取範圍"));
        }
        let x = ((self.x * width as f64).round() as u32).min(width - w);
        let y = ((self.y * height as f64).round() as u32).min(height - h);
        let mut vf = format!("crop={w}:{h}:{x}:{y}:exact=1,scale=iw*2:ih*2:flags=lanczos");
        if sharpen {
            vf.push_str(",unsharp=5:5:0.8:5:5:0.0");
        }
        Ok(vf)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    timeline_id: String,
    time_sec: f64,
    zoom_crop: Option<Crop>,
    #[serde(default)]
    sharpen: bool,
    output_dir: Option<PathBuf>,
}

fn register(app: &Session, path: &Path) -> String {
    let key = id();
    app.artifacts
        .lock()
        .unwrap()
        .insert(key.clone(), path.to_owned());
    format!("/api/artifact/{key}")
}

async fn image_size(path: &Path) -> Result<u64> {
    let size = tokio::fs::metadata(path).await?.len();
    ensure!(size > 0, "無法取得影格，請將時間稍微往前移");
    Ok(size)
}

pub async fn snapshot(State(app): State<App>, Json(input): Json<Snapshot>) -> ApiResult {
    let clip = app.clip(&input.timeline_id)?;
    if input.time_sec < 0.0 || input.time_sec > clip.duration_sec + 0.001 {
        return Err(ApiError::bad("截圖時間超出影片範圍"));
    }
    let filter = input
        .zoom_crop
        .map(|c| c.filter(clip.width, clip.height, input.sharpen))
        .transpose()?;
    let dir = app.output_dir(input.output_dir.as_deref()).await?;
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let full = staging(&dir, ".jpg")?;
    let mut cmd = app.tools.ffmpeg()?;
    let t = input
        .time_sec
        .min((clip.duration_sec - 1.0 / clip.fps.max(1.0)).max(0.0));
    cmd.args(["-ss", &format!("{t:.6}"), "-i"]).arg(&clip.path);
    let jpg = [
        "-map",
        "0:V:0",
        "-frames:v",
        "1",
        "-q:v",
        "1",
        "-update",
        "1",
    ];
    cmd.args(jpg).arg(&full);
    let crop = if let Some(vf) = filter {
        let tmp = staging(&dir, ".jpg")?;
        cmd.args(jpg).args(["-vf", &vf]).arg(&tmp);
        Some(tmp)
    } else {
        None
    };
    run(&mut cmd).await?;
    let size = image_size(&full).await?;
    if let Some(c) = &crop {
        image_size(c).await?;
    }
    let full = publish(full, &format!("檢舉截圖_{stamp}"), "jpg")?;
    let crop = crop
        .map(|c| publish(c, &format!("檢舉車牌放大_{stamp}"), "jpg"))
        .transpose()?;
    Ok(Json(json!({
        "ok":true,"fullPath":full,"fullPreviewUrl":register(&app, &full),
        "cropPath":crop,"cropPreviewUrl":crop.as_ref().map(|p| register(&app,p)),
        "width":clip.width,"height":clip.height,"sizeBytes":size
    })))
}
