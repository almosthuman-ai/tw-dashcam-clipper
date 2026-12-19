use anyhow::{Result, ensure};
use axum::{Json, extract::State};
use serde::Deserialize;
use serde_json::json;
use std::{path::Path, sync::Arc};

use crate::{
    App, Session,
    http::{ApiError, ApiResult},
    id,
    media::Clip,
    platform::run,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    clip_ids: Vec<String>,
}

pub async fn prepare(State(app): State<App>, Json(input): Json<Timeline>) -> ApiResult {
    let clips = input
        .clip_ids
        .iter()
        .map(|id| app.clip(id))
        .collect::<ApiResult<Vec<_>>>()?;
    let Some(first) = clips.first() else {
        return Err(ApiError::bad("請選擇影片"));
    };
    let source_bytes: u64 = clips.iter().map(|c| c.size_bytes).sum();
    let stitched = clips.len() > 1;
    let timeline = if stitched {
        let dst = app.temp.path().join(format!("timeline-{}.mp4", id()));
        let copied = if clips.iter().all(|c| c.compatible(first)) {
            concat_copy(&app, &clips, &dst).await.ok()
        } else {
            None
        };
        let clip = match copied {
            Some(clip) => clip,
            None => concat_encode(&app, &clips, &dst).await?,
        };
        app.register(clip)
    } else {
        first.clone()
    };
    Ok(Json(json!({
        "ok":true, "timelineId":timeline.id, "streamUrl":timeline.stream_url,
        "totalDurationSec":timeline.duration_sec, "width":timeline.width, "height":timeline.height,
        "sourceBytes":source_bytes, "hasAudio":timeline.has_audio, "stitched":stitched
    })))
}

async fn concat_copy(app: &Session, clips: &[Arc<Clip>], dst: &Path) -> Result<Clip> {
    let mut list = String::new();
    for clip in clips {
        let name = clip.path.to_string_lossy();
        ensure!(!name.contains(['\r', '\n']), "無效的檔名");
        // Explicit file: keeps absolute Windows drive letters out of URL resolution.
        let escaped = name.replace('\\', "/").replace('\'', "'\\''");
        list.push_str(&format!("file 'file:{escaped}'\n"));
    }
    let manifest = crate::staging(app.temp.path(), ".txt")?;
    tokio::fs::write(&manifest, list).await?;
    run(app
        .tools
        .ffmpeg()?
        .args(["-f", "concat", "-safe", "0", "-i"])
        .arg(&manifest)
        .args([
            "-map",
            "0:V:0",
            "-map",
            "0:a:0?",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
        ])
        .arg(dst))
    .await?;
    let output = app.probe(dst).await?;
    let expected: f64 = clips.iter().map(|c| c.duration_sec).sum();
    ensure!(
        (output.duration_sec - expected).abs() < 0.25 + expected * 0.001,
        "不相容的時間基準"
    );
    Ok(output)
}

async fn concat_encode(app: &Session, clips: &[Arc<Clip>], dst: &Path) -> Result<Clip> {
    let mut cmd = app.tools.ffmpeg()?;
    let audio = clips.iter().any(|clip| clip.has_audio);
    let (w, h) = (clips[0].width & !1, clips[0].height & !1);
    let fps = if clips[0].fps > 0.0 {
        clips[0].fps
    } else {
        30.0
    };
    let mut graph = String::new();
    let mut inputs = String::new();
    for (i, clip) in clips.iter().enumerate() {
        cmd.arg("-i").arg(&clip.path);
        graph.push_str(&format!("[{i}:V:0]setpts=PTS-STARTPTS,scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps:.6},format=yuv420p[v{i}];"));
        inputs.push_str(&format!("[v{i}]"));
        if audio {
            // Match empty/missing audio to the video so later segments stay in sync.
            if clip.has_audio {
                graph.push_str(&format!(
                    "[{i}:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,"
                ));
            } else {
                graph.push_str("anullsrc=r=48000:cl=stereo,");
            }
            graph.push_str(&format!(
                "atrim=duration={:.6},asetpts=PTS-STARTPTS[a{i}];",
                clip.duration_sec
            ));
            inputs.push_str(&format!("[a{i}]"));
        }
    }
    graph.push_str(&format!(
        "{inputs}concat=n={}:v=1:a={}[outv]",
        clips.len(),
        u8::from(audio)
    ));
    if audio {
        graph.push_str("[outa]");
    }
    cmd.args([
        "-filter_complex",
        &graph,
        "-map",
        "[outv]",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "18",
    ]);
    if audio {
        cmd.args(["-map", "[outa]", "-c:a", "aac"]);
    }
    run(cmd.args(["-movflags", "+faststart"]).arg(dst)).await?;
    app.probe(dst).await
}
