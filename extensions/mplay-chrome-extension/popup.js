// MPlay Web Grabber — Popup UI Controller

const connStatusEl = document.getElementById("conn-status");
const interceptEl = document.getElementById("intercept-toggle");
const mainListEl = document.getElementById("main-list");
const adsSectionEl = document.getElementById("ads-section");
const adsSummaryEl = document.getElementById("ads-summary");
const adsListEl = document.getElementById("ads-list");
const emptyEl = document.getElementById("empty-state");
const drmBannerEl = document.getElementById("drm-banner");
const feedbackEl = document.getElementById("feedback");

let activeTab = null;

function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return "";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

function formatDuration(secs) {
  if (!secs || secs <= 0) return "";
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = secs % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
    : `${m}:${String(s).padStart(2, "0")}`;
}

function sendBridge(request) {
  return new Promise((resolve) => {
    chrome.runtime.sendMessage({ type: "MPLAY_BRIDGE_SEND", request }, (resp) => resolve(resp));
  });
}

async function checkMPlayConnection() {
  const resp = await sendBridge({ action: "ping" });
  if (resp && resp.ok) {
    const mode = resp.res?.via === "native" ? "Native Host" : "HTTP Lokal";
    connStatusEl.textContent = `Terhubung (${mode}, v${resp.res?.app_version || "MPlay"})`;
    connStatusEl.className = "conn-status ok";
  } else {
    connStatusEl.textContent = "MPlay belum merespons (buka MPlay / cek Setelan)";
    connStatusEl.className = "conn-status err";
  }
}

function createMediaCard(item) {
  const card = document.createElement("div");
  card.className = "media-card";

  const title = document.createElement("div");
  title.className = "media-title";
  title.textContent = item.title || "Media Web";
  card.appendChild(title);

  const meta = document.createElement("div");
  meta.className = "media-meta";
  if (item.isPrimary) {
    const b = document.createElement("span");
    b.className = "tag-primary";
    b.textContent = "Video Utama";
    meta.appendChild(b);
  }
  if (item.playing) {
    const p = document.createElement("span");
    p.className = "tag-primary";
    p.textContent = "Sedang Diputar";
    meta.appendChild(p);
  }
  const parts = [
    item.kind.toUpperCase(),
    item.resolutionLabel,
    formatDuration(item.durationSecs),
    formatBytes(item.sizeBytes),
  ].filter(Boolean);
  const metaTxt = document.createElement("span");
  metaTxt.textContent = parts.join(" | ");
  meta.appendChild(metaTxt);
  card.appendChild(meta);

  const actions = document.createElement("div");
  actions.className = "media-actions";

  let chosenUrl = item.url;
  let chosenQuality = item.kind === "hls" || item.kind === "dash" ? "1080p" : "direct";

  if (Array.isArray(item.variants) && item.variants.length > 0) {
    const sel = document.createElement("select");
    sel.className = "variant-select";
    const autoOpt = document.createElement("option");
    autoOpt.value = item.url;
    autoOpt.textContent = "Kualitas Terbaik (Otomatis)";
    sel.appendChild(autoOpt);
    for (const v of item.variants) {
      const opt = document.createElement("option");
      opt.value = v.url;
      opt.textContent = v.label;
      sel.appendChild(opt);
    }
    sel.addEventListener("change", () => {
      chosenUrl = sel.value;
      const selected = item.variants.find((v) => v.url === sel.value);
      chosenQuality = selected?.height ? `${selected.height}p` : "best";
    });
    actions.appendChild(sel);
  } else {
    const spacer = document.createElement("div");
    spacer.style.flex = "1";
    actions.appendChild(spacer);
  }

  const dlBtn = document.createElement("button");
  dlBtn.className = "btn-primary";
  dlBtn.type = "button";
  dlBtn.textContent = "Unduh via MPlay";
  dlBtn.disabled = item.drmProtected;
  dlBtn.addEventListener("click", async () => {
    feedbackEl.textContent = "Mengirim ke MPlay...";
    const r = await sendBridge({
      action: "enqueue_download",
      payload: {
        url: chosenUrl,
        title: item.title || activeTab?.title || "Media Web",
        referer: item.referer || activeTab?.url || null,
        user_agent: item.userAgent || null,
        origin: item.origin || null,
        quality: chosenQuality,
        auto_start: true,
        source_tag: "chrome_popup",
      },
    });
    feedbackEl.textContent = r?.ok ? "Dikirim ke antrean MPlay." : `Gagal: ${r?.error || "MPlay tidak merespons"}`;
  });

  const playBtn = document.createElement("button");
  playBtn.type = "button";
  playBtn.textContent = "Putar";
  playBtn.disabled = item.drmProtected;
  playBtn.addEventListener("click", async () => {
    feedbackEl.textContent = "Membuka di MPlay...";
    const r = await sendBridge({
      action: "play_stream",
      payload: {
        url: chosenUrl,
        title: item.title || activeTab?.title || "Stream Web",
        referer: item.referer || activeTab?.url || null,
        user_agent: item.userAgent || null,
        origin: item.origin || null,
        source_tag: "chrome_popup",
      },
    });
    feedbackEl.textContent = r?.ok ? "Diputar di MPlay." : `Gagal: ${r?.error || "MPlay tidak merespons"}`;
  });

  actions.appendChild(dlBtn);
  actions.appendChild(playBtn);
  card.appendChild(actions);
  return card;
}

async function refreshTabMedia() {
  if (!activeTab) return;
  chrome.runtime.sendMessage({ type: "MPLAY_GET_TAB_MEDIA", tabId: activeTab.id }, (data) => {
    const main = data?.main || [];
    const ads = data?.ads || [];
    mainListEl.innerHTML = "";
    adsListEl.innerHTML = "";

    drmBannerEl.classList.toggle("hidden", !data?.drmDetected);
    emptyEl.classList.toggle("hidden", main.length > 0 || ads.length > 0);

    for (const item of main) mainListEl.appendChild(createMediaCard(item));
    adsSectionEl.classList.toggle("hidden", ads.length === 0);
    adsSummaryEl.textContent = `Klip Pendek / Kemungkinan Iklan (${ads.length})`;
    for (const item of ads) adsListEl.appendChild(createMediaCard(item));
  });
}

document.getElementById("dl-page-btn").addEventListener("click", async () => {
  if (!activeTab?.url) return;
  feedbackEl.textContent = "Mengirim halaman ke MPlay...";
  const r = await sendBridge({
    action: "enqueue_download",
    payload: {
      url: activeTab.url,
      title: activeTab.title || "Video Web",
      referer: activeTab.url,
      quality: "1080p",
      auto_start: true,
      source_tag: "chrome_tab",
    },
  });
  feedbackEl.textContent = r?.ok ? "Dikirim ke antrean MPlay." : `Gagal: ${r?.error || "tidak terhubung"}`;
});

document.getElementById("play-page-btn").addEventListener("click", async () => {
  if (!activeTab?.url) return;
  const r = await sendBridge({
    action: "play_stream",
    payload: {
      url: activeTab.url,
      title: activeTab.title || "Video Web",
      referer: activeTab.url,
      source_tag: "chrome_tab",
    },
  });
  feedbackEl.textContent = r?.ok ? "Diputar di MPlay." : `Gagal: ${r?.error || "tidak terhubung"}`;
});

document.getElementById("open-options").addEventListener("click", () => {
  chrome.runtime.openOptionsPage();
});

document.getElementById("rescan-btn").addEventListener("click", () => {
  if (activeTab?.id >= 0) {
    chrome.tabs.sendMessage(activeTab.id, { type: "MPLAY_RESCAN" }).catch(() => {});
    setTimeout(refreshTabMedia, 250);
  }
});

interceptEl.addEventListener("change", () => {
  chrome.storage.local.set({ interceptDownloads: interceptEl.checked });
});

chrome.storage.local.get({ interceptDownloads: false }, (res) => {
  interceptEl.checked = Boolean(res.interceptDownloads);
});

chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
  activeTab = tabs[0] || null;
  if (activeTab?.id >= 0) {
    chrome.tabs.sendMessage(activeTab.id, { type: "MPLAY_RESCAN" }).catch(() => {});
  }
  checkMPlayConnection();
  setTimeout(refreshTabMedia, 180);
});
