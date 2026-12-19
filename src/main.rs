#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod export;
mod http;
mod media;
mod platform;
mod snapshot;
mod timeline;

use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use tempfile::{TempDir, TempPath};
use tokio::net::TcpListener;

#[derive(Default)]
struct Options {
    port: u16,
    no_browser: bool,
    ui_dir: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut args = env::args_os().skip(1);
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--port") => {
                    options.port = args
                        .next()
                        .context("Missing --port number")?
                        .to_string_lossy()
                        .parse()?
                }
                Some("--no-browser") => options.no_browser = true,
                Some("--ui-dir") => {
                    options.ui_dir = Some(args.next().context("Missing --ui-dir path")?.into())
                }
                _ => bail!("Unknown argument: {}", arg.to_string_lossy()),
            }
        }
        Ok(options)
    }
}

type App = Arc<Session>;

struct Session {
    temp: TempDir,
    ui_dir: Option<PathBuf>,
    output: PathBuf,
    tools: platform::Tools,
    clips: Mutex<HashMap<String, Arc<media::Clip>>>,
    artifacts: Mutex<HashMap<String, PathBuf>>,
    jobs: Mutex<HashMap<String, export::Job>>,
    heartbeat: Mutex<Option<Instant>>,
}

impl Session {
    async fn new(ui_dir: Option<PathBuf>) -> Result<App> {
        let videos = dirs::video_dir()
            .or_else(|| dirs::home_dir().map(|p| p.join("Videos")))
            .context("找不到影片資料夾")?;
        Ok(Arc::new(Self {
            temp: tempfile::Builder::new()
                .prefix("dashcam-clipper-")
                .tempdir()?,
            ui_dir,
            output: videos.join("行車記錄器檢舉快剪"),
            tools: platform::Tools::discover().await?,
            clips: Mutex::default(),
            artifacts: Mutex::default(),
            jobs: Mutex::default(),
            heartbeat: Mutex::default(),
        }))
    }

    async fn output_dir(&self, path: Option<&Path>) -> Result<PathBuf> {
        let dir = path
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(&self.output);
        let dir = std::path::absolute(dir)?;
        tokio::fs::create_dir_all(&dir).await?;
        Ok(dir)
    }

    fn clip(&self, id: &str) -> http::ApiResult<Arc<media::Clip>> {
        self.clips
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| http::ApiError::missing("影片不存在"))
    }

    fn idle(&self) -> bool {
        self.heartbeat
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() > Duration::from_secs(15))
            && !self.jobs.lock().unwrap().values().any(export::Job::running)
    }
}

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

// Render on the destination volume. Nothing is visible under its final name
// until validated; concurrent operations never overwrite previous evidence.
fn staging(dir: &Path, suffix: &str) -> Result<TempPath> {
    Ok(tempfile::Builder::new()
        .prefix(".dashcam-")
        .suffix(suffix)
        .tempfile_in(dir)?
        .into_temp_path())
}

fn publish(mut temp: TempPath, stem: &str, extension: &str) -> Result<PathBuf> {
    let dir = temp
        .parent()
        .context("Missing output directory")?
        .to_owned();
    for i in 0.. {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!("_{i}")
        };
        let dest = dir.join(format!("{stem}{suffix}.{extension}"));
        match temp.persist_noclobber(&dest) {
            Ok(()) => return Ok(dest),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => temp = err.path,
            Err(err) => return Err(err.error.into()),
        }
    }
    unreachable!()
}

async fn shutdown(app: App, no_browser: bool) {
    let idle = async {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if !no_browser && app.idle() {
                break;
            }
        }
    };
    tokio::select! {
        _ = idle => (),
        Ok(()) = tokio::signal::ctrl_c() => (),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let options = Options::parse()?;
    let app = Session::new(options.ui_dir).await?;
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, options.port)).await?;
    let url = format!("http://{}", listener.local_addr()?);
    println!("{url}");
    if !options.no_browser {
        platform::launch(&url)?;
    }
    axum::serve(listener, http::router(app.clone()))
        .with_graceful_shutdown(shutdown(app, options.no_browser))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
