use anyhow::{Context, Result, ensure};
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tokio::process::Command as AsyncCommand;

pub fn hidden(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.stdin(Stdio::null());
    cmd
}

pub fn launch(url: &str) -> Result<()> {
    let app = format!("--app={url}");
    for browser in [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        "msedge",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        "chrome.exe",
    ] {
        if hidden(browser)
            .args([&app, "--window-size=1320,880"])
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    hidden("cmd.exe").args(["/c", "start", "", url]).spawn()?;
    Ok(())
}

pub async fn open_folder(path: &Path) -> Result<()> {
    let path = std::path::absolute(path)?;
    let mut explorer = hidden("explorer.exe");
    if tokio::fs::metadata(&path).await?.is_dir() {
        explorer.arg(path);
    } else {
        explorer.arg("/select,").arg(path);
    }
    explorer.spawn()?;
    Ok(())
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH").unwrap_or_default();
    [dir.join("bin"), dir.to_owned()]
        .into_iter()
        .chain(env::split_paths(&path))
        .map(|base| base.join(&exe))
        .find(|p| p.is_file())
}

pub struct Tools {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub version: Option<String>,
}

impl Tools {
    pub async fn discover() -> Result<Self> {
        let exe = env::current_exe()?;
        let dir = exe.parent().context("Missing executable directory")?;
        let ffmpeg = find(dir, "ffmpeg");
        let ffprobe = find(dir, "ffprobe");
        let version = if let Some(path) = &ffmpeg {
            AsyncCommand::from(hidden(path))
                .arg("-version")
                .output()
                .await
                .ok()
                .filter(|out| out.status.success())
                .and_then(|out| {
                    String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .next()
                        .map(str::to_owned)
                })
        } else {
            None
        };
        Ok(Self {
            ffmpeg,
            ffprobe,
            version,
        })
    }

    pub fn ffmpeg(&self) -> Result<AsyncCommand> {
        let mut cmd =
            AsyncCommand::from(hidden(self.ffmpeg.as_ref().context("找不到 ffmpeg.exe")?));
        cmd.kill_on_drop(true)
            .args(["-nostdin", "-v", "error", "-y"]);
        Ok(cmd)
    }

    pub fn ffprobe(&self) -> Result<AsyncCommand> {
        let mut cmd =
            AsyncCommand::from(hidden(self.ffprobe.as_ref().context("找不到 ffprobe.exe")?));
        cmd.kill_on_drop(true).args(["-v", "error", "-of", "json"]);
        Ok(cmd)
    }
}

pub async fn run(cmd: &mut AsyncCommand) -> Result<Vec<u8>> {
    let out = cmd.output().await?;
    ensure!(
        out.status.success(),
        "{}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(out.stdout)
}
