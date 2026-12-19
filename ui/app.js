(() => {
  "use strict";

  const HEARTBEAT_MS = 3000;
  const EXPORT_POLL_MS = 350;
  const MIN_TRIM_GAP_SEC = 0.5;
  const MIN_CROP_NORM = 0.03;

  const state = {
    engineReady: false,
    ffmpegVersion: "",
    outputDir: "",
    clips: [],
    timeline: null,
    timelineRequestSeq: 0,
    startSec: 0,
    endSec: 0,
    currentSec: 0,
    previewingTrim: false,

    cropMode: false,
    cropRect: null, // { x, y, w, h } normalized 0..1

    targetMode: "50", // "20" | "30" | "50" | "100" | "200" | "custom"
    customMb: 40,
    muteAudio: true,
    sharpenPlate: false,
    maxResolution: "auto",

    exporting: false,
    exportJobId: null,
    exportPollTimer: null,
    lastExportResult: null,
    snapshots: [],
  };

  // DOM Elements
  const el = {
    engineStatus: document.getElementById("engine-status"),
    engineStatusText: document.getElementById("engine-status-text"),
    engineWarningBanner: document.getElementById("engine-warning-banner"),
    engineWarningDetail: document.getElementById("engine-warning-detail"),
    btnRetryHealth: document.getElementById("btn-retry-health"),

    btnOutputDir: document.getElementById("btn-output-dir"),
    outputDirLabel: document.getElementById("output-dir-label"),

    uploadBanner: document.getElementById("upload-banner"),
    uploadBannerLabel: document.getElementById("upload-banner-label"),
    uploadBannerPct: document.getElementById("upload-banner-pct"),
    uploadBannerBar: document.getElementById("upload-banner-bar"),

    emptyStage: document.getElementById("empty-stage"),
    dropzoneCard: document.getElementById("dropzone-card"),
    btnPickInitial: document.getElementById("btn-pick-initial"),
    fallbackFileInput: document.getElementById("fallback-file-input"),

    studioStage: document.getElementById("studio-stage"),
    stitchedBadge: document.getElementById("stitched-badge"),
    clipTotalInfo: document.getElementById("clip-total-info"),
    btnAddClips: document.getElementById("btn-add-clips"),
    btnClearClips: document.getElementById("btn-clear-clips"),
    clipList: document.getElementById("clip-list"),

    videoStage: document.getElementById("video-stage"),
    video: document.getElementById("preview-video"),
    videoLoading: document.getElementById("video-loading"),
    videoLoadingText: document.getElementById("video-loading-text"),
    btnVideoOverlayPlay: document.getElementById("btn-video-overlay-play"),

    cropLayer: document.getElementById("crop-layer"),
    cropBox: document.getElementById("crop-box"),
    cropHint: document.getElementById("crop-hint"),
    btnToggleCrop: document.getElementById("btn-toggle-crop"),
    btnClearCrop: document.getElementById("btn-clear-crop"),
    cropStatusHint: document.getElementById("crop-status-hint"),
    btnSnapshot: document.getElementById("btn-snapshot"),
    btnSnapshotLabel: document.getElementById("btn-snapshot-label"),

    timeCurrent: document.getElementById("time-current"),
    timeStart: document.getElementById("time-start"),
    timeEnd: document.getElementById("time-end"),
    trimDurationPill: document.getElementById("trim-duration-pill"),
    videoMetaBadge: document.getElementById("video-meta-badge"),

    scrubber: document.getElementById("scrubber"),
    scrubberTrack: document.querySelector(".scrubber-track"),
    scrubberClipMarkers: document.getElementById("scrubber-clip-markers"),
    scrubberDimLeft: document.getElementById("scrubber-dim-left"),
    scrubberRange: document.getElementById("scrubber-range"),
    scrubberDimRight: document.getElementById("scrubber-dim-right"),
    scrubberPlayhead: document.getElementById("scrubber-playhead"),
    handleStart: document.getElementById("handle-start"),
    handleEnd: document.getElementById("handle-end"),

    btnPlayPause: document.getElementById("btn-play-pause"),
    iconPlay: document.getElementById("icon-play"),
    iconPause: document.getElementById("icon-pause"),
    btnPlayLabel: document.getElementById("btn-play-label"),
    btnPreviewTrim: document.getElementById("btn-preview-trim"),
    btnMarkIn: document.getElementById("btn-mark-in"),
    btnMarkOut: document.getElementById("btn-mark-out"),
    stepButtons: Array.from(document.querySelectorAll(".btn-step")),

    snapshotsPanel: document.getElementById("snapshots-panel"),
    snapshotsCount: document.getElementById("snapshots-count"),
    snapshotsList: document.getElementById("snapshots-list"),

    presetGrid: document.getElementById("preset-grid"),
    presetChips: Array.from(document.querySelectorAll(".preset-chip")),
    customMbRow: document.getElementById("custom-mb-row"),
    inputCustomMb: document.getElementById("input-custom-mb"),

    toggleMute: document.getElementById("toggle-mute"),
    toggleSharpen: document.getElementById("toggle-sharpen"),
    resButtons: Array.from(document.querySelectorAll(".seg-btn")),

    estimateBox: document.getElementById("estimate-box"),
    estimateIcon: document.getElementById("estimate-icon"),
    estimateModeText: document.getElementById("estimate-mode-text"),
    estimateDetailText: document.getElementById("estimate-detail-text"),
    estimateTipText: document.getElementById("estimate-tip-text"),

    btnExport: document.getElementById("btn-export"),
    exportProgressCard: document.getElementById("export-progress-card"),
    exportPhaseLabel: document.getElementById("export-phase-label"),
    exportPctLabel: document.getElementById("export-pct-label"),
    exportProgressBar: document.getElementById("export-progress-bar"),

    exportErrorCard: document.getElementById("export-error-card"),
    exportErrorMessage: document.getElementById("export-error-message"),

    exportResultCard: document.getElementById("export-result-card"),
    resultSizeHighlight: document.getElementById("result-size-highlight"),
    resultMode: document.getElementById("result-mode"),
    resultResolution: document.getElementById("result-resolution"),
    resultElapsed: document.getElementById("result-elapsed"),
    resultFilename: document.getElementById("result-filename"),
    btnOpenResultFolder: document.getElementById("btn-open-result-folder"),

    dragOverlay: document.getElementById("drag-overlay"),
    lightbox: document.getElementById("lightbox"),
    lightboxBackdrop: document.getElementById("lightbox-backdrop"),
    lightboxTitle: document.getElementById("lightbox-title"),
    lightboxImg: document.getElementById("lightbox-img"),
    btnCloseLightbox: document.getElementById("btn-close-lightbox"),

    toastContainer: document.getElementById("toast-container"),
  };

  // ---------- Helpers ----------

  function clamp(val, min, max) {
    return Math.min(Math.max(val, min), max);
  }

  function formatTimecode(sec) {
    if (!Number.isFinite(sec) || sec < 0) sec = 0;
    const totalCs = Math.round(sec * 100);
    const cs = totalCs % 100;
    const totalSec = Math.floor(totalCs / 100);
    const s = totalSec % 60;
    const m = Math.floor(totalSec / 60);
    return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}.${String(cs).padStart(2, "0")}`;
  }

  function formatShortDuration(sec) {
    if (!Number.isFinite(sec) || sec < 0) sec = 0;
    const rounded = Math.round(sec);
    const m = Math.floor(rounded / 60);
    const s = rounded % 60;
    return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }

  function formatMb(bytes) {
    if (!Number.isFinite(bytes) || bytes <= 0) return "0 KB";
    if (bytes < 1024 * 1024) {
      return `${Math.max(1, Math.round(bytes / 1024))} KB`;
    }
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function formatFolderDisplay(pathStr) {
    if (!pathStr) return "預設輸出資料夾";
    const normalized = pathStr.replace(/[\\/]+$/, "");
    const parts = normalized.split(/[\\/]/).filter(Boolean);
    if (parts.length <= 2) return normalized;
    return `…\\${parts.slice(-2).join("\\")}`;
  }

  function extractBasename(pathStr) {
    if (!pathStr) return "";
    const parts = pathStr.split(/[\\/]/);
    return parts[parts.length - 1] || pathStr;
  }

  function stripExtension(filename) {
    return (filename || "").replace(/\.[^.]+$/, "");
  }

  function getActiveTargetMb() {
    if (state.targetMode === "custom") {
      const parsed = Number(state.customMb);
      if (!Number.isFinite(parsed)) return 0;
      return parsed;
    }
    return Number(state.targetMode);
  }

  function friendlyErrorMessage(rawError, fallback) {
    if (!rawError) return fallback;
    const text = String(rawError).trim();
    if (!text) return fallback;
    // Keep clear Chinese backend messages directly; soften raw technical errors
    if (/[\u4e00-\u9fff]/.test(text) && !/HTTP\s*\d{3}|ffmpeg|ffprobe|exit code/i.test(text)) {
      return text;
    }
    if (/ffmpeg|ffprobe/i.test(text)) {
      return "剪輯元件處理這段影片時遇到狀況，請確認檔案完整或重新選擇檔案再試一次。";
    }
    if (/network|failed to fetch/i.test(text)) {
      return "暫時連不上剪輯程式，請確認「行車記錄器檢舉快剪」視窗沒有被關閉。";
    }
    return fallback;
  }

  function showToast(message, type = "info") {
    const toast = document.createElement("div");
    toast.className = `toast ${type === "success" ? "toast-success" : type === "error" ? "toast-error" : ""}`;
    toast.textContent = message;
    el.toastContainer.appendChild(toast);
    window.setTimeout(() => {
      toast.style.opacity = "0";
      toast.style.transition = "opacity 0.2s ease";
      window.setTimeout(() => toast.remove(), 220);
    }, 3400);
  }

  async function apiJson(url, options = {}) {
    const res = await fetch(url, {
      headers: { "Content-Type": "application/json", ...(options.headers || {}) },
      ...options,
    });
    let data = null;
    try {
      data = await res.json();
    } catch {
      data = null;
    }
    if (!res.ok || (data && data.ok === false)) {
      const errMsg = (data && data.error) || "";
      throw new Error(errMsg || "操作未完成");
    }
    return data || { ok: true };
  }

  // ---------- Health & Heartbeat ----------

  async function checkHealth() {
    el.engineStatus.className = "status-pill status-checking";
    el.engineStatusText.textContent = "正在檢查剪輯元件…";

    try {
      const data = await apiJson("/api/health", { method: "GET", headers: {} });
      const ready = Boolean(data.ffmpegFound && data.ffprobeFound);
      state.engineReady = ready;
      state.ffmpegVersion = data.ffmpegVersion || "";

      if (data.defaultOutputDir && !state.outputDir) {
        setOutputDir(data.defaultOutputDir);
      }

      if (ready) {
        el.engineStatus.className = "status-pill status-ready";
        el.engineStatusText.textContent = "剪輯元件就緒";
        el.engineStatus.title = "內建剪輯元件已就緒";
        el.engineWarningBanner.classList.add("hidden");
      } else {
        el.engineStatus.className = "status-pill status-missing";
        el.engineStatusText.textContent = "缺少剪輯元件";
        el.engineWarningBanner.classList.remove("hidden");
        el.engineWarningDetail.textContent =
          "找不到隨附的影片處理元件，請將下載的壓縮檔「完整解壓縮到同一個資料夾」後，再重新開啟程式。";
      }
      updateExportButtonState();
    } catch {
      state.engineReady = false;
      el.engineStatus.className = "status-pill status-missing";
      el.engineStatusText.textContent = "無法連線剪輯程式";
      el.engineWarningBanner.classList.remove("hidden");
      el.engineWarningDetail.textContent = "暫時連不上背景剪輯程式，請點「重新檢查」，或關閉視窗後再重新開啟。";
      updateExportButtonState();
    }
  }

  function startHeartbeat() {
    const ping = () => {
      fetch("/api/heartbeat", { method: "POST" }).catch(() => {});
    };
    ping();
    window.setInterval(ping, HEARTBEAT_MS);
  }

  function setOutputDir(dirPath) {
    state.outputDir = dirPath || "";
    el.outputDirLabel.textContent = formatFolderDisplay(state.outputDir);
    el.btnOutputDir.title = state.outputDir ? `目前儲存位置：${state.outputDir}\n點擊可變更資料夾` : "選擇影片與照片的儲存資料夾";
  }

  async function pickOutputDir() {
    try {
      const data = await apiJson("/api/pick-output-dir", { method: "POST", body: "{}" });
      if (data.cancelled || !data.path) return;
      setOutputDir(data.path);
      showToast(`輸出資料夾已變更為：${formatFolderDisplay(data.path)}`, "success");
    } catch (err) {
      showToast(friendlyErrorMessage(err.message, "目前無法開啟資料夾視窗，請再試一次。"), "error");
    }
  }

  // ---------- Import Clips (Native Picker & Drag-and-Drop Upload) ----------

  async function pickFilesNative() {
    try {
      const data = await apiJson("/api/pick-files", { method: "POST", body: "{}" });
      if (data.cancelled) return;
      if (Array.isArray(data.clips) && data.clips.length > 0) {
        await appendClips(data.clips);
      }
    } catch (err) {
      // Fallback to file input only if native picker endpoint failed unexpectedly
      showToast(friendlyErrorMessage(err.message, "改用瀏覽器檔案視窗選取影片。"), "info");
      el.fallbackFileInput.value = "";
      el.fallbackFileInput.click();
    }
  }

  function uploadFiles(fileList) {
    const files = Array.from(fileList || []).filter((f) => f && f.size >= 0);
    if (files.length === 0) return;

    const formData = new FormData();
    for (const file of files) {
      formData.append("files", file, file.name);
    }

    el.uploadBanner.classList.remove("hidden");
    el.uploadBannerLabel.textContent =
      files.length === 1 ? `正在讀入「${files[0].name}」…` : `正在讀入 ${files.length} 段行車記錄器影片…`;
    el.uploadBannerPct.textContent = "0%";
    el.uploadBannerBar.style.width = "0%";

    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/upload", true);

    xhr.upload.addEventListener("progress", (ev) => {
      if (!ev.lengthComputable) return;
      const pct = Math.min(99, Math.round((ev.loaded / ev.total) * 100));
      el.uploadBannerPct.textContent = `${pct}%`;
      el.uploadBannerBar.style.width = `${pct}%`;
    });

    xhr.addEventListener("load", async () => {
      el.uploadBannerPct.textContent = "100%";
      el.uploadBannerBar.style.width = "100%";
      window.setTimeout(() => el.uploadBanner.classList.add("hidden"), 350);

      let data = null;
      try {
        data = JSON.parse(xhr.responseText);
      } catch {
        data = null;
      }

      if (xhr.status >= 200 && xhr.status < 300 && data && data.ok !== false && Array.isArray(data.clips)) {
        if (data.clips.length === 0) {
          showToast("沒有讀到可支援的影片檔，請確認檔案格式。", "error");
          return;
        }
        await appendClips(data.clips);
      } else {
        showToast(
          friendlyErrorMessage(data && data.error, "讀入影片時發生狀況，請確認檔案沒有損毀後再試一次。"),
          "error"
        );
      }
    });

    xhr.addEventListener("error", () => {
      el.uploadBanner.classList.add("hidden");
      showToast("讀入影片失敗，請確認剪輯程式仍在執行中。", "error");
    });

    xhr.send(formData);
  }

  async function appendClips(newClips) {
    const existingIds = new Set(state.clips.map((c) => c.id));
    const added = [];
    for (const clip of newClips) {
      if (clip && clip.id && !existingIds.has(clip.id)) {
        existingIds.add(clip.id);
        state.clips.push(clip);
        added.push(clip);
      }
    }
    if (added.length === 0) {
      showToast("這些影片已經在清單裡了。", "info");
      return;
    }

    clearExportFeedback();
    renderWorkspaceVisibility();
    renderClipStrip();
    await prepareTimeline({ preserveStart: state.clips.length > added.length });

    if (state.clips.length > 1) {
      showToast(`已載入並自動無縫接續 ${state.clips.length} 段影片`, "success");
    } else {
      showToast(`已載入「${added[0].filename}」`, "success");
    }
  }

  async function moveClip(index, delta) {
    const target = index + delta;
    if (target < 0 || target >= state.clips.length) return;
    const item = state.clips[index];
    state.clips.splice(index, 1);
    state.clips.splice(target, 0, item);
    clearExportFeedback();
    renderClipStrip();
    await prepareTimeline({ preserveStart: false });
  }

  async function removeClip(index) {
    if (index < 0 || index >= state.clips.length) return;
    state.clips.splice(index, 1);
    clearExportFeedback();

    if (state.clips.length === 0) {
      resetAllClips();
      return;
    }

    renderClipStrip();
    await prepareTimeline({ preserveStart: false });
  }

  function resetAllClips() {
    state.clips = [];
    state.timeline = null;
    state.startSec = 0;
    state.endSec = 0;
    state.currentSec = 0;
    state.previewingTrim = false;
    state.cropMode = false;
    state.cropRect = null;
    el.video.pause();
    el.video.removeAttribute("src");
    el.video.load();
    clearExportFeedback();
    syncCropUi();
    renderWorkspaceVisibility();
    renderClipStrip();
    updateTimelineUi();
    updateSmartEstimate();
    updateExportButtonState();
  }

  function renderWorkspaceVisibility() {
    const hasClips = state.clips.length > 0;
    el.emptyStage.classList.toggle("hidden", hasClips);
    el.studioStage.classList.toggle("hidden", !hasClips);
  }

  function renderClipStrip() {
    el.clipList.innerHTML = "";
    const count = state.clips.length;
    const totalSec = state.timeline
      ? state.timeline.totalDurationSec
      : state.clips.reduce((sum, c) => sum + (Number(c.durationSec) || 0), 0);

    el.clipTotalInfo.textContent = `共 ${count} 段・總長 ${formatShortDuration(totalSec)}`;
    const showStitched = count > 1 || Boolean(state.timeline && state.timeline.stitched);
    el.stitchedBadge.classList.toggle("hidden", !showStitched);
    if (showStitched) {
      el.stitchedBadge.textContent = `已自動無縫接續 ${count} 段影片`;
    }

    state.clips.forEach((clip, idx) => {
      const pill = document.createElement("div");
      pill.className = "clip-pill";
      pill.setAttribute("role", "listitem");

      const indexBadge = document.createElement("span");
      indexBadge.className = "clip-index";
      indexBadge.textContent = String(idx + 1);

      const info = document.createElement("div");
      info.className = "clip-info";

      const name = document.createElement("span");
      name.className = "clip-name";
      name.textContent = clip.filename || `影片 ${idx + 1}`;
      name.title = clip.filename || "";

      const sub = document.createElement("span");
      sub.className = "clip-sub mono";
      sub.textContent = `${formatShortDuration(clip.durationSec)} · ${formatMb(clip.sizeBytes)}`;

      info.appendChild(name);
      info.appendChild(sub);

      const controls = document.createElement("div");
      controls.className = "clip-controls";

      const btnLeft = document.createElement("button");
      btnLeft.type = "button";
      btnLeft.className = "clip-act-btn";
      btnLeft.disabled = idx === 0;
      btnLeft.title = "往前移一段";
      btnLeft.setAttribute("aria-label", `將 ${clip.filename} 往前移`);
      btnLeft.innerHTML = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"></polyline></svg>`;
      btnLeft.addEventListener("click", () => moveClip(idx, -1));

      const btnRight = document.createElement("button");
      btnRight.type = "button";
      btnRight.className = "clip-act-btn";
      btnRight.disabled = idx === count - 1;
      btnRight.title = "往後移一段";
      btnRight.setAttribute("aria-label", `將 ${clip.filename} 往後移`);
      btnRight.innerHTML = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"></polyline></svg>`;
      btnRight.addEventListener("click", () => moveClip(idx, 1));

      const btnRemove = document.createElement("button");
      btnRemove.type = "button";
      btnRemove.className = "clip-act-btn clip-remove";
      btnRemove.title = "移除這段影片";
      btnRemove.setAttribute("aria-label", `移除 ${clip.filename}`);
      btnRemove.innerHTML = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>`;
      btnRemove.addEventListener("click", () => removeClip(idx));

      controls.appendChild(btnLeft);
      controls.appendChild(btnRight);
      controls.appendChild(btnRemove);

      pill.appendChild(indexBadge);
      pill.appendChild(info);
      pill.appendChild(controls);
      el.clipList.appendChild(pill);
    });
  }

  // ---------- Prepare Timeline ----------

  async function prepareTimeline({ preserveStart = false } = {}) {
    if (state.clips.length === 0) return;

    const reqId = ++state.timelineRequestSeq;
    const prevDuration = state.timeline ? state.timeline.totalDurationSec : 0;
    const wasAtEnd = prevDuration > 0 && Math.abs(state.endSec - prevDuration) < 0.3;

    el.video.pause();
    el.videoLoading.classList.remove("hidden");
    el.videoLoadingText.textContent =
      state.clips.length > 1 ? `正在自動無縫接續 ${state.clips.length} 段影片…` : "正在準備影片預覽…";

    try {
      const data = await apiJson("/api/prepare-timeline", {
        method: "POST",
        body: JSON.stringify({ clipIds: state.clips.map((c) => c.id) }),
      });

      if (reqId !== state.timelineRequestSeq) return; // stale request

      state.timeline = data;
      const total = Math.max(0.1, Number(data.totalDurationSec) || 0.1);

      if (preserveStart && prevDuration > 0) {
        state.startSec = clamp(state.startSec, 0, Math.max(0, total - MIN_TRIM_GAP_SEC));
        state.endSec = wasAtEnd ? total : clamp(state.endSec, state.startSec + MIN_TRIM_GAP_SEC, total);
        state.currentSec = clamp(state.currentSec, 0, total);
      } else {
        state.startSec = 0;
        state.endSec = total;
        state.currentSec = 0;
      }

      state.previewingTrim = false;
      el.videoMetaBadge.textContent =
        data.width && data.height ? `${data.width}×${data.height}` : "—";

      renderClipStrip();
      renderClipBoundaryMarkers();

      // Load video stream
      el.video.src = data.streamUrl;
      el.video.load();
      el.btnVideoOverlayPlay.classList.remove("hidden");

      updateTimelineUi();
      updateSmartEstimate();
      updateExportButtonState();
    } catch (err) {
      if (reqId !== state.timelineRequestSeq) return;
      showToast(friendlyErrorMessage(err.message, "影片接續預覽時發生錯誤，請確認這幾段影片格式是否一致。"), "error");
    } finally {
      if (reqId === state.timelineRequestSeq) {
        el.videoLoading.classList.add("hidden");
      }
    }
  }

  function renderClipBoundaryMarkers() {
    el.scrubberClipMarkers.innerHTML = "";
    if (!state.timeline || state.clips.length <= 1) return;
    const total = Number(state.timeline.totalDurationSec) || 0;
    if (total <= 0) return;

    let acc = 0;
    for (let i = 0; i < state.clips.length - 1; i++) {
      acc += Number(state.clips[i].durationSec) || 0;
      const ratio = clamp(acc / total, 0, 1);
      if (ratio <= 0.005 || ratio >= 0.995) continue;
      const tick = document.createElement("span");
      tick.className = "clip-boundary-tick";
      tick.style.left = `${ratio * 100}%`;
      tick.title = `第 ${i + 1} 段與第 ${i + 2} 段交界`;
      el.scrubberClipMarkers.appendChild(tick);
    }
  }

  // ---------- Video Playback & Scrubber ----------

  function getTotalDuration() {
    if (state.timeline && Number.isFinite(state.timeline.totalDurationSec) && state.timeline.totalDurationSec > 0) {
      return state.timeline.totalDurationSec;
    }
    if (Number.isFinite(el.video.duration) && el.video.duration > 0) {
      return el.video.duration;
    }
    return 0;
  }

  function seekTo(sec) {
    const total = getTotalDuration();
    if (total <= 0) return;
    const clamped = clamp(sec, 0, total);
    state.currentSec = clamped;
    if (Number.isFinite(el.video.duration) && el.video.duration > 0) {
      el.video.currentTime = Math.min(clamped, el.video.duration);
    } else {
      el.video.currentTime = clamped;
    }
    updateTimelineUi();
  }

  function togglePlayPause() {
    if (!state.timeline) return;
    state.previewingTrim = false;
    if (el.video.paused) {
      const total = getTotalDuration();
      if (total > 0 && state.currentSec >= total - 0.05) {
        seekTo(state.startSec);
      }
      el.video.play().catch(() => {});
    } else {
      el.video.pause();
    }
  }

  function previewTrimSegment() {
    if (!state.timeline) return;
    state.previewingTrim = true;
    seekTo(state.startSec);
    el.video.play().catch(() => {});
  }

  function stepTime(deltaSec) {
    if (!state.timeline) return;
    state.previewingTrim = false;
    el.video.pause();
    seekTo(state.currentSec + deltaSec);
  }

  function markStartAtCurrent() {
    const total = getTotalDuration();
    if (total <= 0) return;
    const minGap = Math.min(MIN_TRIM_GAP_SEC, total);
    state.startSec = clamp(state.currentSec, 0, Math.max(0, total - minGap));
    if (state.endSec - state.startSec < minGap) {
      state.endSec = clamp(state.startSec + minGap, minGap, total);
    }
    updateTimelineUi();
    updateSmartEstimate();
    showToast(`已設為剪輯起點：${formatTimecode(state.startSec)}`, "info");
  }

  function markEndAtCurrent() {
    const total = getTotalDuration();
    if (total <= 0) return;
    const minGap = Math.min(MIN_TRIM_GAP_SEC, total);
    state.endSec = clamp(state.currentSec, minGap, total);
    if (state.endSec - state.startSec < minGap) {
      state.startSec = clamp(state.endSec - minGap, 0, Math.max(0, total - minGap));
    }
    updateTimelineUi();
    updateSmartEstimate();
    showToast(`已設為剪輯終點：${formatTimecode(state.endSec)}`, "info");
  }

  function syncPlayButtonUi() {
    const playing = !el.video.paused && !el.video.ended;
    el.iconPlay.classList.toggle("hidden", playing);
    el.iconPause.classList.toggle("hidden", !playing);
    el.btnPlayLabel.textContent = playing ? "暫停" : "播放";
    el.btnVideoOverlayPlay.classList.toggle("hidden", playing || !state.timeline || state.cropMode);
  }

  function updateTimelineUi() {
    const total = getTotalDuration();
    const startRatio = total > 0 ? clamp(state.startSec / total, 0, 1) : 0;
    const endRatio = total > 0 ? clamp(state.endSec / total, 0, 1) : 1;
    const curRatio = total > 0 ? clamp(state.currentSec / total, 0, 1) : 0;
    const trimDur = Math.max(0, state.endSec - state.startSec);

    el.timeCurrent.textContent = formatTimecode(state.currentSec);
    el.timeStart.textContent = formatTimecode(state.startSec);
    el.timeEnd.textContent = formatTimecode(state.endSec);
    el.trimDurationPill.textContent = `剪輯長度：${trimDur.toFixed(1)} 秒`;

    el.scrubberDimLeft.style.width = `${startRatio * 100}%`;
    el.scrubberDimRight.style.width = `${(1 - endRatio) * 100}%`;
    el.scrubberRange.style.left = `${startRatio * 100}%`;
    el.scrubberRange.style.width = `${Math.max(0, endRatio - startRatio) * 100}%`;
    el.scrubberPlayhead.style.left = `${curRatio * 100}%`;

    // Align handles cleanly to the track edges (18px horizontal padding on .scrubber)
    el.handleStart.style.left = `calc(18px + (100% - 36px) * ${startRatio})`;
    el.handleEnd.style.left = `calc(18px + (100% - 36px) * ${endRatio})`;

    el.handleStart.setAttribute("aria-valuemax", total.toFixed(2));
    el.handleStart.setAttribute("aria-valuenow", state.startSec.toFixed(2));
    el.handleEnd.setAttribute("aria-valuemax", total.toFixed(2));
    el.handleEnd.setAttribute("aria-valuenow", state.endSec.toFixed(2));
    el.scrubberPlayhead.setAttribute("aria-valuemax", total.toFixed(2));
    el.scrubberPlayhead.setAttribute("aria-valuenow", state.currentSec.toFixed(2));
  }

  function pointerEventToTime(ev) {
    const rect = el.scrubberTrack.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    const ratio = clamp((ev.clientX - rect.left) / rect.width, 0, 1);
    return ratio * getTotalDuration();
  }

  function bindScrubberDragging() {
    let dragTarget = null; // "start" | "end" | "playhead"

    const onMove = (ev) => {
      if (!dragTarget) return;
      const total = getTotalDuration();
      if (total <= 0) return;
      const t = pointerEventToTime(ev);
      const minGap = Math.min(MIN_TRIM_GAP_SEC, total);

      if (dragTarget === "start") {
        state.startSec = clamp(t, 0, Math.max(0, state.endSec - minGap));
        seekTo(state.startSec);
        updateSmartEstimate();
      } else if (dragTarget === "end") {
        state.endSec = clamp(t, Math.min(total, state.startSec + minGap), total);
        seekTo(state.endSec);
        updateSmartEstimate();
      } else if (dragTarget === "playhead") {
        seekTo(t);
      }
    };

    const onUp = () => {
      if (!dragTarget) return;
      el.handleStart.classList.remove("is-dragging");
      el.handleEnd.classList.remove("is-dragging");
      dragTarget = null;
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };

    const startDrag = (kind, handleEl, ev) => {
      if (!state.timeline) return;
      ev.preventDefault();
      state.previewingTrim = false;
      el.video.pause();
      dragTarget = kind;
      if (handleEl) handleEl.classList.add("is-dragging");
      onMove(ev);
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
    };

    el.handleStart.addEventListener("pointerdown", (ev) => startDrag("start", el.handleStart, ev));
    el.handleEnd.addEventListener("pointerdown", (ev) => startDrag("end", el.handleEnd, ev));
    el.scrubberPlayhead.addEventListener("pointerdown", (ev) => startDrag("playhead", null, ev));
    el.scrubberTrack.addEventListener("pointerdown", (ev) => startDrag("playhead", null, ev));

    // Accessible keyboard support on handles
    el.handleStart.addEventListener("keydown", (ev) => {
      if (ev.key !== "ArrowLeft" && ev.key !== "ArrowRight") return;
      ev.preventDefault();
      const step = ev.shiftKey ? 1 : 0.1;
      const dir = ev.key === "ArrowRight" ? 1 : -1;
      const total = getTotalDuration();
      const minGap = Math.min(MIN_TRIM_GAP_SEC, total);
      state.startSec = clamp(state.startSec + dir * step, 0, Math.max(0, state.endSec - minGap));
      seekTo(state.startSec);
      updateSmartEstimate();
    });

    el.handleEnd.addEventListener("keydown", (ev) => {
      if (ev.key !== "ArrowLeft" && ev.key !== "ArrowRight") return;
      ev.preventDefault();
      const step = ev.shiftKey ? 1 : 0.1;
      const dir = ev.key === "ArrowRight" ? 1 : -1;
      const total = getTotalDuration();
      const minGap = Math.min(MIN_TRIM_GAP_SEC, total);
      state.endSec = clamp(state.endSec + dir * step, Math.min(total, state.startSec + minGap), total);
      seekTo(state.endSec);
      updateSmartEstimate();
    });
  }

  // ---------- Interactive License Plate Zoom Box ----------

  function alignCropLayerToVideo() {
    const stageW = el.videoStage.clientWidth;
    const stageH = el.videoStage.clientHeight;
    if (stageW <= 0 || stageH <= 0) return;

    const vidW = el.video.videoWidth || (state.timeline && state.timeline.width) || 16;
    const vidH = el.video.videoHeight || (state.timeline && state.timeline.height) || 9;
    const stageRatio = stageW / stageH;
    const vidRatio = vidW / vidH;

    let renderW, renderH, offsetX, offsetY;
    if (vidRatio > stageRatio) {
      renderW = stageW;
      renderH = stageW / vidRatio;
      offsetX = 0;
      offsetY = (stageH - renderH) / 2;
    } else {
      renderH = stageH;
      renderW = stageH * vidRatio;
      offsetX = (stageW - renderW) / 2;
      offsetY = 0;
    }

    el.cropLayer.style.left = `${offsetX}px`;
    el.cropLayer.style.top = `${offsetY}px`;
    el.cropLayer.style.width = `${renderW}px`;
    el.cropLayer.style.height = `${renderH}px`;
  }

  function syncCropUi() {
    el.btnToggleCrop.classList.toggle("is-active", state.cropMode);
    el.btnToggleCrop.setAttribute("aria-pressed", String(state.cropMode));
    el.cropLayer.classList.toggle("hidden", !state.cropMode);

    const hasRect = Boolean(state.cropRect && state.cropRect.w >= MIN_CROP_NORM && state.cropRect.h >= MIN_CROP_NORM);
    el.cropBox.classList.toggle("hidden", !hasRect);
    el.cropHint.classList.toggle("hidden", hasRect);
    el.btnClearCrop.classList.toggle("hidden", !hasRect);

    if (hasRect) {
      el.cropBox.style.left = `${state.cropRect.x * 100}%`;
      el.cropBox.style.top = `${state.cropRect.y * 100}%`;
      el.cropBox.style.width = `${state.cropRect.w * 100}%`;
      el.cropBox.style.height = `${state.cropRect.h * 100}%`;
      el.cropStatusHint.textContent = "已框選車牌位置，點右側按鈕即可同時存完整原圖與 2 倍銳化特寫";
    } else if (state.cropMode) {
      el.cropStatusHint.textContent = "請直接在上方影片畫面上按住拖曳，框住違規車輛的車牌";
    } else {
      el.cropStatusHint.textContent = "暫停在車牌清楚的瞬間，可直接存原圖或框選放大";
    }

    syncPlayButtonUi();
  }

  function toggleCropMode() {
    if (!state.timeline) return;
    state.cropMode = !state.cropMode;
    if (state.cropMode) {
      el.video.pause();
      alignCropLayerToVideo();
    }
    syncCropUi();
  }

  function bindCropInteraction() {
    let mode = null; // "draw" | "move"
    let originX = 0;
    let originY = 0;
    let initialRect = null;

    const getNormPoint = (ev) => {
      const rect = el.cropLayer.getBoundingClientRect();
      return {
        x: clamp((ev.clientX - rect.left) / rect.width, 0, 1),
        y: clamp((ev.clientY - rect.top) / rect.height, 0, 1),
      };
    };

    const onMove = (ev) => {
      if (!mode) return;
      const pt = getNormPoint(ev);
      if (mode === "draw") {
        const x = Math.min(originX, pt.x);
        const y = Math.min(originY, pt.y);
        const w = Math.abs(pt.x - originX);
        const h = Math.abs(pt.y - originY);
        state.cropRect = { x, y, w, h };
      } else if (mode === "move" && initialRect) {
        const dx = pt.x - originX;
        const dy = pt.y - originY;
        const x = clamp(initialRect.x + dx, 0, 1 - initialRect.w);
        const y = clamp(initialRect.y + dy, 0, 1 - initialRect.h);
        state.cropRect = { x, y, w: initialRect.w, h: initialRect.h };
      }
      syncCropUi();
    };

    const onUp = () => {
      if (!mode) return;
      if (state.cropRect && (state.cropRect.w < MIN_CROP_NORM || state.cropRect.h < MIN_CROP_NORM)) {
        state.cropRect = null;
      }
      mode = null;
      initialRect = null;
      syncCropUi();
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };

    el.cropLayer.addEventListener("pointerdown", (ev) => {
      if (!state.cropMode) return;
      ev.preventDefault();
      el.video.pause();
      const pt = getNormPoint(ev);

      if (ev.target === el.cropBox && state.cropRect) {
        mode = "move";
        originX = pt.x;
        originY = pt.y;
        initialRect = { ...state.cropRect };
      } else {
        mode = "draw";
        originX = pt.x;
        originY = pt.y;
        state.cropRect = { x: pt.x, y: pt.y, w: 0, h: 0 };
      }

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
    });
  }

  async function captureSnapshot() {
    if (!state.timeline || !state.engineReady) return;
    el.video.pause();
    const prevLabel = el.btnSnapshotLabel.textContent;
    el.btnSnapshot.disabled = true;
    el.btnSnapshotLabel.textContent = "正在擷取清晰照…";

    const hasValidCrop = Boolean(
      state.cropMode &&
      state.cropRect &&
      state.cropRect.w >= MIN_CROP_NORM &&
      state.cropRect.h >= MIN_CROP_NORM
    );

    const payload = {
      timelineId: state.timeline.timelineId,
      timeSec: Number(state.currentSec.toFixed(3)),
      zoomCrop: hasValidCrop
        ? {
            x: Number(state.cropRect.x.toFixed(4)),
            y: Number(state.cropRect.y.toFixed(4)),
            w: Number(state.cropRect.w.toFixed(4)),
            h: Number(state.cropRect.h.toFixed(4)),
          }
        : null,
      sharpen: true,
      outputDir: state.outputDir || "",
    };

    try {
      const data = await apiJson("/api/snapshot", {
        method: "POST",
        body: JSON.stringify(payload),
      });

      state.snapshots.unshift({
        timeSec: payload.timeSec,
        fullPath: data.fullPath,
        fullPreviewUrl: data.fullPreviewUrl,
        cropPath: data.cropPath || null,
        cropPreviewUrl: data.cropPreviewUrl || null,
        width: data.width,
        height: data.height,
        sizeBytes: data.sizeBytes,
      });

      renderSnapshotsShelf();
      showToast(
        data.cropPath
          ? "已存好完整原圖與 2 倍銳化車牌放大照！"
          : "已存好完整時間點原圖（開啟「框選車牌放大截圖」可同步存放大特寫）。",
        "success"
      );
    } catch (err) {
      showToast(friendlyErrorMessage(err.message, "截圖失敗，請換個時間點再試一次。"), "error");
    } finally {
      el.btnSnapshot.disabled = false;
      el.btnSnapshotLabel.textContent = prevLabel;
    }
  }

  function renderSnapshotsShelf() {
    const count = state.snapshots.length;
    el.snapshotsPanel.classList.toggle("hidden", count === 0);
    el.snapshotsCount.textContent = `共 ${count} 組`;
    el.snapshotsList.innerHTML = "";

    state.snapshots.forEach((snap) => {
      const row = document.createElement("div");
      row.className = "snapshot-item";

      const thumbs = document.createElement("div");
      thumbs.className = "snapshot-thumbs";

      if (snap.fullPreviewUrl) {
        const fullBtn = document.createElement("button");
        fullBtn.type = "button";
        fullBtn.className = "snapshot-thumb-btn";
        fullBtn.title = "點擊放大檢視完整原圖";
        fullBtn.innerHTML = `
          <img src="${snap.fullPreviewUrl}" alt="完整時間點原圖">
          <span class="snapshot-thumb-caption">完整畫面原圖</span>
        `;
        fullBtn.addEventListener("click", () =>
          openLightbox(`完整畫面原圖（${formatTimecode(snap.timeSec)}）`, snap.fullPreviewUrl)
        );
        thumbs.appendChild(fullBtn);
      }

      if (snap.cropPreviewUrl) {
        const cropBtn = document.createElement("button");
        cropBtn.type = "button";
        cropBtn.className = "snapshot-thumb-btn";
        cropBtn.title = "點擊放大檢視車牌特寫";
        cropBtn.innerHTML = `
          <img src="${snap.cropPreviewUrl}" alt="車牌 2 倍銳化放大圖">
          <span class="snapshot-thumb-caption">2 倍銳化車牌特寫</span>
        `;
        cropBtn.addEventListener("click", () =>
          openLightbox(`車牌放大特寫（${formatTimecode(snap.timeSec)}）`, snap.cropPreviewUrl)
        );
        thumbs.appendChild(cropBtn);
      }

      const right = document.createElement("div");
      right.className = "snapshot-meta-actions";

      const info = document.createElement("div");
      info.className = "snapshot-info-col";
      const resStr = snap.width && snap.height ? `${snap.width}×${snap.height}` : "";
      const sizeStr = snap.sizeBytes ? formatMb(snap.sizeBytes) : "";
      info.innerHTML = `
        <strong class="mono">時間點 ${formatTimecode(snap.timeSec)}</strong>
        <span class="mono">${[resStr, sizeStr].filter(Boolean).join(" · ")}</span>
      `;

      const openBtn = document.createElement("button");
      openBtn.type = "button";
      openBtn.className = "btn btn-surface";
      openBtn.innerHTML = `
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M3 7a2 2 0 0 1 2-2h4.2a2 2 0 0 1 1.4.58l1.2 1.24a2 2 0 0 0 1.4.58H19a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z"></path>
        </svg>
        <span>開啟檔案位置</span>
      `;
      openBtn.addEventListener("click", () => openFolder(snap.cropPath || snap.fullPath));

      right.appendChild(info);
      right.appendChild(openBtn);

      row.appendChild(thumbs);
      row.appendChild(right);
      el.snapshotsList.appendChild(row);
    });
  }

  function openLightbox(title, imgUrl) {
    el.lightboxTitle.textContent = title;
    el.lightboxImg.src = imgUrl;
    el.lightbox.classList.remove("hidden");
  }

  function closeLightbox() {
    el.lightbox.classList.add("hidden");
    el.lightboxImg.src = "";
  }

  // ---------- Export Controls, Smart Estimate & Polling ----------

  function selectTargetMode(mode) {
    state.targetMode = mode;
    el.presetChips.forEach((chip) => {
      const active = chip.dataset.mb === mode;
      chip.classList.toggle("active", active);
      chip.setAttribute("aria-checked", String(active));
    });
    const isCustom = mode === "custom";
    el.customMbRow.classList.toggle("hidden", !isCustom);
    if (isCustom) {
      el.inputCustomMb.focus();
      el.inputCustomMb.select();
    }
    updateSmartEstimate();
    updateExportButtonState();
  }

  function selectMaxResolution(res) {
    state.maxResolution = res;
    el.resButtons.forEach((btn) => {
      const active = btn.dataset.res === res;
      btn.classList.toggle("active", active);
      btn.setAttribute("aria-checked", String(active));
    });
    updateSmartEstimate();
  }

  function updateSmartEstimate() {
    const targetMb = getActiveTargetMb();
    const totalDur = getTotalDuration();
    const trimDur = Math.max(0, state.endSec - state.startSec);

    if (!state.timeline || totalDur <= 0 || trimDur <= 0) {
      el.estimateBox.className = "estimate-box estimate-lossless";
      el.estimateModeText.textContent = "無損原畫質直出（零失真）";
      el.estimateDetailText.textContent = "載入影片後會自動判斷要直出還是壓縮";
      el.estimateTipText.classList.add("hidden");
      return;
    }

    if (!Number.isFinite(targetMb) || targetMb < 5 || targetMb > 500) {
      el.estimateBox.className = "estimate-box estimate-compress";
      el.estimateModeText.textContent = "請輸入 5 ～ 500 MB 之間的容量上限";
      el.estimateDetailText.textContent = "常見交通違規檢舉專區限制多落在 20 MB 到 200 MB。";
      el.estimateTipText.classList.add("hidden");
      return;
    }

    const sourceBytes = Number(state.timeline.sourceBytes) || 0;
    const rawTrimBytes = sourceBytes > 0 ? sourceBytes * (trimDur / totalDur) : 0;
    // Slight savings when stripping audio (~128kbps ≈ 16KB/s)
    const audioSavings = state.muteAudio && state.timeline.hasAudio ? trimDur * 16 * 1024 : 0;
    const estimatedBytes = Math.max(0, rawTrimBytes - audioSavings);
    const estimatedMb = estimatedBytes / (1024 * 1024);

    const needsDownscale =
      (state.maxResolution === "720p" && (state.timeline.height || 0) > 720) ||
      (state.maxResolution === "1080p" && (state.timeline.height || 0) > 1080);

    const fitsLossless =
      estimatedBytes > 0 &&
      estimatedMb <= targetMb * 0.95 &&
      !state.sharpenPlate &&
      !needsDownscale;

    if (fitsLossless) {
      el.estimateBox.className = "estimate-box estimate-lossless";
      el.estimateIcon.innerHTML = `<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"></polygon></svg>`;
      el.estimateModeText.textContent = "無損原畫質直出（零失真）";
      el.estimateDetailText.textContent = `預估約 ${estimatedMb.toFixed(1)} MB（上限 ${targetMb} MB），直接保留原本畫質，幾秒就剪好。`;
    } else {
      el.estimateBox.className = "estimate-box estimate-compress";
      el.estimateIcon.innerHTML = `<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><circle cx="12" cy="12" r="4"></circle><line x1="12" y1="3" x2="12" y2="5"></line><line x1="12" y1="19" x2="12" y2="21"></line><line x1="3" y1="12" x2="5" y2="12"></line><line x1="19" y1="12" x2="21" y2="12"></line></svg>`;
      el.estimateModeText.textContent = "兩階段精準壓縮（保證低於上限）";
      if (state.sharpenPlate && estimatedMb <= targetMb * 0.95 && !needsDownscale) {
        el.estimateDetailText.textContent = `已開啟車牌銳化，會重新壓縮處理並把檔案控制在 ${targetMb} MB 以內。`;
      } else {
        el.estimateDetailText.textContent = `這段原檔約 ${estimatedMb.toFixed(1)} MB，會自動壓縮到 ${targetMb} MB 以內，盡量保留車牌字跡。`;
      }
    }

    // Gentle real-world tip when squeezing a very long clip into a tight portal cap
    const mbPerMinute = trimDur > 0 ? (targetMb / trimDur) * 60 : 999;
    if (mbPerMinute < 20 && trimDur > 45) {
      el.estimateTipText.textContent = "小提醒：片段較長時壓縮比例會較高，若只保留違規前後 15～30 秒，車牌會更清楚。";
      el.estimateTipText.classList.remove("hidden");
    } else {
      el.estimateTipText.classList.add("hidden");
    }
  }

  function updateExportButtonState() {
    const targetMb = getActiveTargetMb();
    const validTarget = Number.isFinite(targetMb) && targetMb >= 5 && targetMb <= 500;
    const validTrim = Boolean(state.timeline && state.endSec - state.startSec >= 0.1);
    el.btnExport.disabled = !state.engineReady || !validTrim || !validTarget || state.exporting;
  }

  function clearExportFeedback() {
    if (state.exportPollTimer) {
      window.clearTimeout(state.exportPollTimer);
      state.exportPollTimer = null;
    }
    state.exporting = false;
    state.exportJobId = null;
    state.lastExportResult = null;
    el.exportProgressCard.classList.add("hidden");
    el.exportErrorCard.classList.add("hidden");
    el.exportResultCard.classList.add("hidden");
    updateExportButtonState();
  }

  function mapPhaseToChinese(phase, status) {
    if (phase && /[\u4e00-\u9fff]/.test(phase)) return phase;
    const key = String(phase || status || "").toLowerCase();
    if (key.includes("lossless") || key.includes("copy") || key.includes("direct")) return "無損快剪中…";
    if (key.includes("pass1") || key.includes("pass_1") || key.includes("analy")) return "第一階段分析畫面細節…";
    if (key.includes("pass2") || key.includes("pass_2") || key.includes("encod")) return "第二階段精準壓縮輸出…";
    if (key.includes("retry")) return "微調壓縮率以確保低於上限…";
    if (key.includes("final") || key.includes("remux") || key.includes("verify")) return "正在確認檔案容量與收尾…";
    if (key.includes("queue") || key.includes("prep")) return "準備開始處理…";
    return "正在處理檢舉影片…";
  }

  function mapModeToChinese(mode) {
    if (mode && /[\u4e00-\u9fff]/.test(mode)) return mode;
    const key = String(mode || "").toLowerCase();
    if (key.includes("lossless") || key.includes("copy") || key.includes("direct")) return "無損原畫質";
    return "兩階段精準壓縮";
  }

  async function startExport() {
    if (!state.timeline || state.exporting) return;

    const targetMb = getActiveTargetMb();
    if (!Number.isFinite(targetMb) || targetMb < 5 || targetMb > 500) {
      showToast("請設定 5 ～ 500 MB 之間的上傳容量上限。", "error");
      return;
    }

    el.video.pause();
    state.exporting = true;
    state.lastExportResult = null;
    el.exportErrorCard.classList.add("hidden");
    el.exportResultCard.classList.add("hidden");
    el.exportProgressCard.classList.remove("hidden");
    el.exportPhaseLabel.textContent = "準備開始匯出…";
    el.exportPctLabel.textContent = "0%";
    el.exportProgressBar.style.width = "4%";
    updateExportButtonState();

    const firstName = state.clips[0] ? `${stripExtension(state.clips[0].filename)}_檢舉` : "檢舉影片";

    const payload = {
      timelineId: state.timeline.timelineId,
      startSec: Number(state.startSec.toFixed(3)),
      endSec: Number(state.endSec.toFixed(3)),
      targetMb,
      muteAudio: state.muteAudio,
      sharpenPlate: state.sharpenPlate,
      maxResolution: state.maxResolution,
      outputDir: state.outputDir || "",
      filenameHint: firstName,
    };

    try {
      const data = await apiJson("/api/export", {
        method: "POST",
        body: JSON.stringify(payload),
      });
      state.exportJobId = data.jobId;
      pollExportJob(data.jobId);
    } catch (err) {
      state.exporting = false;
      el.exportProgressCard.classList.add("hidden");
      showExportError(friendlyErrorMessage(err.message, "無法開始匯出，請再試一次。"));
      updateExportButtonState();
    }
  }

  async function pollExportJob(jobId) {
    if (!state.exporting || state.exportJobId !== jobId) return;

    try {
      const data = await apiJson(`/api/export/${encodeURIComponent(jobId)}`, { method: "GET", headers: {} });
      if (state.exportJobId !== jobId) return;

      const status = String(data.status || "").toLowerCase();
      const pct = clamp(Math.round(Number(data.progressPct) || 0), 0, 100);

      el.exportPhaseLabel.textContent = mapPhaseToChinese(data.phase, status);
      el.exportPctLabel.textContent = `${pct}%`;
      el.exportProgressBar.style.width = `${Math.max(4, pct)}%`;

      if (status === "done" || status === "completed" || status === "succeeded") {
        state.exporting = false;
        state.lastExportResult = data;
        el.exportProgressCard.classList.add("hidden");
        showExportSuccess(data);
        updateExportButtonState();
        return;
      }

      if (status === "error" || status === "failed" || status === "cancelled") {
        state.exporting = false;
        el.exportProgressCard.classList.add("hidden");
        showExportError(friendlyErrorMessage(data.error, "影片輸出時發生錯誤，建議縮短片段或改選 720p 再試一次。"));
        updateExportButtonState();
        return;
      }

      state.exportPollTimer = window.setTimeout(() => pollExportJob(jobId), EXPORT_POLL_MS);
    } catch (err) {
      state.exporting = false;
      el.exportProgressCard.classList.add("hidden");
      showExportError(friendlyErrorMessage(err.message, "查詢匯出進度時中斷，請確認剪輯程式仍在執行。"));
      updateExportButtonState();
    }
  }

  function showExportError(message) {
    el.exportErrorMessage.textContent = message;
    el.exportErrorCard.classList.remove("hidden");
  }

  function showExportSuccess(data) {
    const sizeMb = Number.isFinite(Number(data.sizeMb))
      ? Number(data.sizeMb)
      : Number(data.sizeBytes || 0) / (1024 * 1024);
    const targetMb = Number(data.targetMb) || getActiveTargetMb();
    const elapsedSec = Number(data.elapsedSec);
    const filename = extractBasename(data.outputPath || "");

    el.resultSizeHighlight.textContent = `${sizeMb.toFixed(1)} MB / 上限 ${targetMb} MB`;
    el.resultMode.textContent = mapModeToChinese(data.mode);
    el.resultResolution.textContent = data.resolution || "維持原畫質";
    el.resultElapsed.textContent = Number.isFinite(elapsedSec) ? `${elapsedSec.toFixed(1)} 秒` : "已完成";
    el.resultFilename.textContent = filename || "已儲存至輸出資料夾";
    el.resultFilename.title = data.outputPath || filename;

    el.exportResultCard.classList.remove("hidden");
    showToast(`匯出完成！檔案大小 ${sizeMb.toFixed(1)} MB，符合上傳上限。`, "success");
  }

  async function openFolder(targetPath) {
    if (!targetPath) return;
    try {
      await apiJson("/api/open-folder", {
        method: "POST",
        body: JSON.stringify({ path: targetPath }),
      });
    } catch (err) {
      showToast(friendlyErrorMessage(err.message, "無法開啟檔案總管位置。"), "error");
    }
  }

  // ---------- Global Drag & Drop ----------

  function bindGlobalDragAndDrop() {
    let dragDepth = 0;

    const hasFiles = (ev) => {
      const types = ev.dataTransfer && ev.dataTransfer.types;
      return Boolean(types && Array.from(types).includes("Files"));
    };

    window.addEventListener("dragenter", (ev) => {
      if (!hasFiles(ev)) return;
      ev.preventDefault();
      dragDepth += 1;
      el.dragOverlay.classList.remove("hidden");
      el.dropzoneCard.classList.add("is-dragover");
    });

    window.addEventListener("dragover", (ev) => {
      if (!hasFiles(ev)) return;
      ev.preventDefault();
      if (ev.dataTransfer) ev.dataTransfer.dropEffect = "copy";
    });

    window.addEventListener("dragleave", (ev) => {
      if (!hasFiles(ev)) return;
      dragDepth = Math.max(0, dragDepth - 1);
      if (dragDepth === 0) {
        el.dragOverlay.classList.add("hidden");
        el.dropzoneCard.classList.remove("is-dragover");
      }
    });

    window.addEventListener("drop", (ev) => {
      if (!hasFiles(ev)) return;
      ev.preventDefault();
      dragDepth = 0;
      el.dragOverlay.classList.add("hidden");
      el.dropzoneCard.classList.remove("is-dragover");
      if (ev.dataTransfer && ev.dataTransfer.files && ev.dataTransfer.files.length > 0) {
        uploadFiles(ev.dataTransfer.files);
      }
    });
  }

  // ---------- Event Wiring ----------

  function bindEvents() {
    el.btnRetryHealth.addEventListener("click", checkHealth);
    el.btnOutputDir.addEventListener("click", pickOutputDir);

    el.btnPickInitial.addEventListener("click", pickFilesNative);
    el.btnAddClips.addEventListener("click", pickFilesNative);
    el.btnClearClips.addEventListener("click", resetAllClips);

    el.fallbackFileInput.addEventListener("change", () => {
      if (el.fallbackFileInput.files && el.fallbackFileInput.files.length > 0) {
        uploadFiles(el.fallbackFileInput.files);
      }
    });

    // Video events
    el.video.addEventListener("loadedmetadata", () => {
      alignCropLayerToVideo();
      updateTimelineUi();
      syncPlayButtonUi();
    });

    el.video.addEventListener("timeupdate", () => {
      const cur = el.video.currentTime;
      state.currentSec = cur;
      if (state.previewingTrim && cur >= state.endSec - 0.03) {
        el.video.pause();
        state.previewingTrim = false;
        seekTo(state.endSec);
        return;
      }
      updateTimelineUi();
    });

    el.video.addEventListener("play", syncPlayButtonUi);
    el.video.addEventListener("pause", syncPlayButtonUi);
    el.video.addEventListener("ended", () => {
      state.previewingTrim = false;
      syncPlayButtonUi();
    });

    el.video.addEventListener("click", () => {
      if (!state.cropMode) togglePlayPause();
    });

    el.btnVideoOverlayPlay.addEventListener("click", togglePlayPause);
    el.btnPlayPause.addEventListener("click", togglePlayPause);
    el.btnPreviewTrim.addEventListener("click", previewTrimSegment);
    el.btnMarkIn.addEventListener("click", markStartAtCurrent);
    el.btnMarkOut.addEventListener("click", markEndAtCurrent);

    el.stepButtons.forEach((btn) => {
      btn.addEventListener("click", () => {
        const delta = Number(btn.dataset.step);
        if (Number.isFinite(delta)) stepTime(delta);
      });
    });

    // Crop & snapshot controls
    el.btnToggleCrop.addEventListener("click", toggleCropMode);
    el.btnClearCrop.addEventListener("click", () => {
      state.cropRect = null;
      syncCropUi();
    });
    el.btnSnapshot.addEventListener("click", captureSnapshot);

    // Export presets & toggles
    el.presetChips.forEach((chip) => {
      chip.addEventListener("click", () => selectTargetMode(chip.dataset.mb));
    });

    el.inputCustomMb.addEventListener("input", () => {
      state.customMb = Number(el.inputCustomMb.value);
      updateSmartEstimate();
      updateExportButtonState();
    });

    el.toggleMute.addEventListener("change", () => {
      state.muteAudio = el.toggleMute.checked;
      updateSmartEstimate();
    });

    el.toggleSharpen.addEventListener("change", () => {
      state.sharpenPlate = el.toggleSharpen.checked;
      updateSmartEstimate();
    });

    el.resButtons.forEach((btn) => {
      btn.addEventListener("click", () => selectMaxResolution(btn.dataset.res));
    });

    el.btnExport.addEventListener("click", startExport);
    el.btnOpenResultFolder.addEventListener("click", () => {
      if (state.lastExportResult && state.lastExportResult.outputPath) {
        openFolder(state.lastExportResult.outputPath);
      }
    });

    // Lightbox modal
    el.btnCloseLightbox.addEventListener("click", closeLightbox);
    el.lightboxBackdrop.addEventListener("click", closeLightbox);

    // Resize observer for crop overlay alignment
    window.addEventListener("resize", alignCropLayerToVideo);
    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver(alignCropLayerToVideo);
      ro.observe(el.videoStage);
    }

    // Keyboard shortcuts (ignored while typing inside inputs)
    window.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape") {
        if (!el.lightbox.classList.contains("hidden")) {
          closeLightbox();
          return;
        }
        if (state.cropMode) {
          state.cropMode = false;
          syncCropUi();
          return;
        }
      }

      const tag = (ev.target && ev.target.tagName || "").toLowerCase();
      if (tag === "input" || tag === "textarea" || tag === "select") return;
      if (!state.timeline) return;

      if (ev.code === "Space") {
        ev.preventDefault();
        togglePlayPause();
      } else if (ev.key === "i" || ev.key === "I") {
        ev.preventDefault();
        markStartAtCurrent();
      } else if (ev.key === "o" || ev.key === "O") {
        ev.preventDefault();
        markEndAtCurrent();
      } else if (ev.key === "ArrowLeft") {
        if (ev.target === el.handleStart || ev.target === el.handleEnd) return;
        ev.preventDefault();
        stepTime(ev.shiftKey ? -1 : -0.1);
      } else if (ev.key === "ArrowRight") {
        if (ev.target === el.handleStart || ev.target === el.handleEnd) return;
        ev.preventDefault();
        stepTime(ev.shiftKey ? 1 : 0.1);
      }
    });
  }

  // ---------- Boot ----------

  function init() {
    bindScrubberDragging();
    bindCropInteraction();
    bindGlobalDragAndDrop();
    bindEvents();
    startHeartbeat();
    checkHealth();
    updateSmartEstimate();
    updateExportButtonState();
  }

  init();
})();
