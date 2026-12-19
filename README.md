# 行車記錄器檢舉快剪

給台灣駕駛用的行車記錄器檢舉剪輯工具。把記憶卡裡的影片拉進來，接好分檔、截出清楚的車牌照片，再壓到各縣市交通違規檢舉專區的容量上限以內，影片全程只留在你自己的電腦裡。

## 這支工具幫你解決哪些麻煩

- **違規剛好跨兩個 1 分鐘分檔**：一次多選前後幾段影片（MP4、MOV、TS、AVI），自動依順序無縫接成同一條時間軸，不用另外找軟體合併。
- **檔案太大被檢舉網站退件**：內建台灣常見檢舉專區容量上限（`20 MB`、`30 MB`、`50 MB`、`100 MB`、`200 MB` 與自訂 MB）。片段本來就小於上限時會直接**無損原畫質直出**；超過上限時自動改用**兩階段精準壓縮**，把檔案壓在上限以內，同時盡量保住車牌字跡。
- **靜音保護車內隱私**：預設自動移除車內聊天與行車語音，不讓私人對話跟著送件，也能把容量都留給畫面清晰度。
- **車牌看不清楚、還要另外截圖**：暫停在車牌最清楚的瞬間，用滑鼠框出車牌，按一下就能同時存下「完整時間點原圖」與「2 倍銳化車牌特寫」，直接附在檢舉表單裡。

---

## 三步驟開始使用（Windows 免安裝）

1. **下載壓縮檔**：到本頁右側的 **Releases** 下載最新版本的 `.zip` 壓縮檔。
2. **完整解壓縮**：對下載好的 `.zip` 按右鍵選擇「全部解壓縮」，解到桌面或任何你習慣的資料夾（請把整個資料夾一起解出來，不要只拖單一個執行檔）。
3. **點兩下啟動**：打開資料夾，點兩下 **`行車記錄器檢舉快剪.exe`**，瀏覽器會自動開啟操作畫面；關閉視窗後程式就會自動結束，不會留在背景佔資源。

> **如果 Windows 跳出「Windows 已保護您的電腦」藍色提醒（SmartScreen）**  
> 這是因為這支免費開源小工具沒有購買商業數位簽章，第一次執行時 Windows 會先攔下來確認。只要點畫面上的 **「其他資訊」**，再點下方的 **「仍要執行」** 就能正常開啟，之後就不會再跳出來。

---

## 常用操作與快捷鍵

- **空白鍵（`Space`）**：播放 / 暫停
- **`←` / `→`**：微調退後或前進 `0.1 秒`（找車牌最清晰的那一格很好用）
- **`Shift + ←` / `Shift + →`**：退後或前進 `1 秒`
- **`I` / `O`**：把目前畫面設為剪輯起點 / 終點
- **直接拖曳檔案**：隨時可以把記憶卡裡的新片段拖進視窗裡接續

---

## 隱私與離線運作

程式完全不需要網路連線，所有接續、截圖與壓縮都在這台電腦上完成，不會建立雲端備份，也不會傳送任何影片、車牌照片或使用紀錄到外部伺服器。

---

## 從原始碼自行編譯（開發者用）

需要環境：Windows 10 / 11、Rust（stable toolchain），以及放在程式旁或系統 `PATH` 裡的 `ffmpeg.exe` 與 `ffprobe.exe`。

```powershell
git clone https://github.com/almosthuman-ai/tw-dashcam-clipper.git
cd tw-dashcam-clipper
cargo build --release
```

編譯完成後的執行檔位於 `target\release\`，將執行檔與 `ffmpeg.exe`、`ffprobe.exe` 放在同一資料夾（或旁邊的 `bin\` 資料夾）即可獨立執行。

---

## Brief English Overview

**TW Dashcam Clipper (`行車記錄器檢舉快剪`)** is a zero-install, 100% local Windows utility built for Taiwanese drivers preparing dashcam clips for local police traffic-violation reporting portals.

- **Seamless multi-file stitching** for split 1-minute dashcam recordings (`MP4`, `MOV`, `TS`, `AVI`).
- **Guaranteed size-cap exports** (`20 / 30 / 50 / 100 / 200 MB` or custom) using lossless stream copy when the clip already fits, and automatic two-pass bitrate-targeted compression when it exceeds the portal limit.
- **Privacy-first defaults**: strips in-car cabin audio by default so private conversations stay private and full bitrate budget goes to video clarity.
- **One-click license plate snapshots**: pause on the sharpest frame, drag a box over the plate, and save both the full timestamped frame and a 2× sharpened plate close-up.
- **Offline & portable**: runs locally via a single Rust binary + bundled FFmpeg, opens cleanly in your default browser, and exits automatically when you close the window.
