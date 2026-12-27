// MPlay Web Grabber — Background Service Worker (Manifest V3)
// Menggabungkan Network Sniffer + DOM Multi-Frame + Klasifikasi Video Utama vs Layer Iklan
// + Download Interceptor + Bridge Native Messaging / HTTP Loopback lokal MPlay.

const NATIVE_HOST_NAME = "com.mplay.downloader";
const DEFAULT_SETTINGS = {
  bridgeMode: "auto", // "auto" | "native" | "http"
  httpPort: 47831,
  httpToken: "mplay-chrome-local-token",
  interceptDownloads: false,
  minInterceptMb: 5,
  interceptExtensions: ["mp4", "mkv", "webm", "avi", "mov", "zip", "rar", "7z", "iso", "pdf", "mp3", "flac", "m4a"],
  bypassDomains: [],
  hideShortAds: true,
};

const AD_URL_RE = /(?:doubleclick\.net|googlesyndication\.com|imasdk\.googleapis\.com|adservice\.google|\/vast[/?]|vpaid|\/preroll\/|\/midroll\/|pubads\.g\.|adsby)/i;
const FRAGMENT_EXT_RE = /\.(?:ts|m4s|cmfv|cmfa|vtt|srt|key)(?:$|[?#])/i;
const FRAGMENT_QUERY_RE = /(?:[?&](?:sq|rn|range|seg|frag|chunk)=|\/seg[-_]?\d+|\/chunk[-_]?\d+)/i;

const tabMedia = new Map(); // tabId -> { candidates: Map<key, Candidate>, domFrames: Map<frameId, Array>, pageTitle, pageUrl }
const requestHeadersCache = new Map(); // requestId -> { referer, origin, userAgent, ts }
const probedManifests = new Map(); // url -> { durationSecs, variants, ts }
const skippedChromeUrls = new Set();

function getSettings() {
  return new Promise((resolve) => {
    chrome.storage.local.get(DEFAULT_SETTINGS, (res) => resolve({ ...DEFAULT_SETTINGS, ...res }));
  });
}

function getTabEntry(tabId) {
  let entry = tabMedia.get(tabId);
  if (!entry) {
    entry = { candidates: new Map(), domFrames: new Map(), pageTitle: "", pageUrl: "" };
    tabMedia.set(tabId, entry);
  }
  return entry;
}

function canonicalKey(url, frameId) {
  return `${frameId || 0}::${url}`;
}

function looksLikeMediaResponse(url, headers) {
  const lower = url.toLowerCase();
  const clean = lower.split(/[?#]/)[0];
  if (FRAGMENT_EXT_RE.test(clean) || FRAGMENT_QUERY_RE.test(lower)) return null;

  let contentType = "";
  let contentLength = 0;
  for (const h of headers || []) {
    const name = (h.name || "").toLowerCase();
    if (name === "content-type") contentType = (h.value || "").toLowerCase();
    if (name === "content-length") contentLength = Number.parseInt(h.value || "0", 10) || 0;
  }

  const isHls = clean.endsWith(".m3u8") || contentType.includes("mpegurl");
  const isDash = clean.endsWith(".mpd") || contentType.includes("dash+xml");
  const isVideoExt = /\.(?:mp4|mkv|webm|flv|mov|m4v)$/.test(clean);
  const isAudioExt = /\.(?:mp3|m4a|aac|flac|ogg|opus|wav)$/.test(clean);
  const isVideoMime = contentType.startsWith("video/");
  const isAudioMime = contentType.startsWith("audio/");

  if (!isHls && !isDash && !isVideoExt && !isAudioExt && !isVideoMime && !isAudioMime) return null;
  if ((isVideoMime || isAudioMime) && !isHls && !isDash && contentLength > 0 && contentLength < 250 * 1024) {
    return null; // Abaikan fragmen kecil atau efek suara UI < 250 KB.
  }

  const kind = isHls ? "hls" : isDash ? "dash" : (isAudioExt || isAudioMime) ? "audio" : "video";
  return { kind, contentType, contentLength };
}

function guessTitleFromUrl(url, fallback) {
  if (fallback && fallback.trim()) return fallback.trim();
  try {
    const u = new URL(url);
    const seg = u.pathname.split("/").filter(Boolean).pop() || u.hostname;
    return decodeURIComponent(seg);
  } catch {
    return "Media Web";
  }
}

function parseIsoDuration(raw) {
  const m = /^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?$/i.exec(raw || "");
  if (!m) return 0;
  return (Number(m[1] || 0) * 3600) + (Number(m[2] || 0) * 60) + Math.round(Number(m[3] || 0));
}

function parseM3u8VariantsAndDuration(baseUrl, text) {
  const lines = text.split(/\r?\n/).map((l) => l.trim());
  const variants = [];
  let durationSum = 0;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.startsWith("#EXTINF:")) {
      const sec = Number.parseFloat(line.slice(8).split(",")[0]);
      if (Number.isFinite(sec) && sec > 0) durationSum += sec;
    } else if (line.startsWith("#EXT-X-STREAM-INF:")) {
      const attrs = line.slice(18);
      const resMatch = /RESOLUTION=(\d+x\d+)/i.exec(attrs);
      const bwMatch = /BANDWIDTH=(\d+)/i.exec(attrs);
      const nextUrl = lines.slice(i + 1).find((l) => l && !l.startsWith("#"));
      if (nextUrl) {
        let absUrl = nextUrl;
        try { absUrl = new URL(nextUrl, baseUrl).href; } catch {}
        const height = resMatch ? Number.parseInt(resMatch[1].split("x")[1], 10) : 0;
        const bw = bwMatch ? Math.round(Number.parseInt(bwMatch[1], 10) / 1000) : 0;
        const label = height > 0 ? `${height}p${bw > 0 ? ` (${bw} kbps)` : ""}` : (bw > 0 ? `${bw} kbps` : "Varian");
        variants.push({ label, height, bandwidthKbps: bw, url: absUrl });
      }
    }
  }
  variants.sort((a, b) => (b.height - a.height) || (b.bandwidthKbps - a.bandwidthKbps));
  return { durationSecs: Math.round(durationSum), variants };
}

async function probeManifestIfNeeded(tabId, candidate) {
  if (candidate.kind !== "hls" && candidate.kind !== "dash") return;
  const cached = probedManifests.get(candidate.url);
  if (cached && Date.now() - cached.ts < 60_000) {
    candidate.durationSecs = candidate.durationSecs || cached.durationSecs;
    if (cached.variants.length > 0) candidate.variants = cached.variants;
    return;
  }

  try {
    const resp = await fetch(candidate.url, { method: "GET" });
    if (!resp.ok) return;
    const text = (await resp.text()).slice(0, 512 * 1024);
    let parsed = { durationSecs: 0, variants: [] };
    if (candidate.kind === "hls") {
      parsed = parseM3u8VariantsAndDuration(candidate.url, text);
      if (parsed.durationSecs === 0 && parsed.variants.length > 0) {
        const subResp = await fetch(parsed.variants[0].url, { method: "GET" }).catch(() => null);
        if (subResp && subResp.ok) {
          const subText = (await subResp.text()).slice(0, 512 * 1024);
          parsed.durationSecs = parseM3u8VariantsAndDuration(parsed.variants[0].url, subText).durationSecs;
        }
      }
    } else if (candidate.kind === "dash") {
      const durMatch = /mediaPresentationDuration="([^"]+)"/i.exec(text);
      if (durMatch) parsed.durationSecs = parseIsoDuration(durMatch[1]);
    }
    probedManifests.set(candidate.url, { ...parsed, ts: Date.now() });
    candidate.durationSecs = parsed.durationSecs || candidate.durationSecs;
    if (parsed.variants.length > 0) candidate.variants = parsed.variants;
    updateTabBadge(tabId);
  } catch {
    // Abaikan error CORS/probe manifest secara senyap; fallback tetap memakai URL utama.
  }
}

function rankTabCandidates(tabId) {
  const entry = tabMedia.get(tabId);
  if (!entry) return { main: [], ads: [], drmDetected: false };

  const allDom = [];
  for (const [frameId, items] of entry.domFrames.entries()) {
    for (const item of items) allDom.push({ ...item, frameId });
  }
  const drmDetected = allDom.some((d) => d.drmProtected);

  // Gabungkan sinyal DOM non-blob atau blob dari frame yang sama.
  const list = Array.from(entry.candidates.values()).map((c) => {
    const domSameFrame = allDom.find((d) => d.frameId === c.frameId && (!d.isBlob ? d.src === c.url : true));
    const duration = Math.max(c.durationSecs || 0, domSameFrame?.duration || 0);
    const adUrl = AD_URL_RE.test(c.url);
    const adDom = Boolean(domSameFrame?.adHint);
    const visibleLarge = domSameFrame ? (domSameFrame.visible && domSameFrame.area >= 48_000) : true;
    const tinyOrHidden = domSameFrame ? (!domSameFrame.visible || domSameFrame.area < 5_000) : false;

    let score = 0;
    if (duration >= 60) score += 80;
    else if (duration >= 45) score += 30;
    else if (duration > 0 && duration < 45) score -= 55;

    if (c.kind === "hls" || c.kind === "dash") score += 30;
    if (visibleLarge && !adDom) score += 35;
    if (domSameFrame?.playing && !domSameFrame?.muted) score += 25;
    if (c.sizeBytes >= 10 * 1024 * 1024) score += 20;
    if (c.kind === "video" && c.sizeBytes > 0 && c.sizeBytes < 4 * 1024 * 1024) score -= 35;
    if (adDom || tinyOrHidden) score -= 45;
    if (adUrl) score -= 70;

    const isAdLikely = adUrl || adDom || (duration > 0 && duration < 45) || score < 0;
    return {
      ...c,
      durationSecs: duration,
      playing: Boolean(domSameFrame?.playing),
      resolutionLabel: domSameFrame?.videoHeight ? `${domSameFrame.videoHeight}p` : (c.variants?.[0]?.label || ""),
      drmProtected: Boolean(domSameFrame?.drmProtected),
      score,
      isAdLikely,
      isPrimary: false,
    };
  });

  // Tambahkan URL video/audio langsung dari DOM bila belum tercatat lewat webRequest.
  for (const d of allDom) {
    if (!d.src || d.isBlob || !/^https?:\/\//i.test(d.src)) continue;
    const exists = list.some((c) => c.url === d.src);
    if (!exists) {
      const adUrl = AD_URL_RE.test(d.src);
      const isAdLikely = adUrl || d.adHint || (d.duration > 0 && d.duration < 45);
      const score = (d.duration >= 60 ? 80 : 10) + (d.visible && d.area >= 48_000 ? 35 : -30) + (d.playing ? 25 : 0) - (isAdLikely ? 60 : 0);
      list.push({
        key: canonicalKey(d.src, d.frameId),
        url: d.src,
        kind: d.kind,
        frameId: d.frameId,
        title: d.title || entry.pageTitle || guessTitleFromUrl(d.src),
        sizeBytes: 0,
        durationSecs: d.duration,
        playing: d.playing,
        resolutionLabel: d.videoHeight ? `${d.videoHeight}p` : "",
        drmProtected: d.drmProtected,
        variants: [],
        referer: d.pageUrl || entry.pageUrl || "",
        userAgent: "",
        origin: "",
        score,
        isAdLikely,
        isPrimary: false,
        detectedAt: Date.now(),
      });
    }
  }

  list.sort((a, b) => (Number(a.isAdLikely) - Number(b.isAdLikely)) || (b.score - a.score) || (b.detectedAt - a.detectedAt));
  const main = list.filter((i) => !i.isAdLikely);
  const ads = list.filter((i) => i.isAdLikely);
  if (main.length > 0) main[0].isPrimary = true;

  return { main, ads, drmDetected };
}

function updateTabBadge(tabId) {
  if (tabId < 0) return;
  const { main, ads } = rankTabCandidates(tabId);
  const count = main.length > 0 ? main.length : ads.length;
  const text = count > 0 ? String(Math.min(count, 99)) : "";
  chrome.action.setBadgeText({ tabId, text }).catch(() => {});
  chrome.action.setBadgeBackgroundColor({ tabId, color: main.length > 0 ? "#1f6f64" : "#6b7280" }).catch(() => {});
}

chrome.webRequest.onSendHeaders.addListener(
  (details) => {
    if (details.tabId < 0) return;
    let referer = "";
    let origin = "";
    let userAgent = "";
    for (const h of details.requestHeaders || []) {
      const n = (h.name || "").toLowerCase();
      if (n === "referer") referer = h.value || "";
      if (n === "origin") origin = h.value || "";
      if (n === "user-agent") userAgent = h.value || "";
    }
    requestHeadersCache.set(details.requestId, { referer, origin, userAgent, ts: Date.now() });
    if (requestHeadersCache.size > 500) {
      const firstKey = requestHeadersCache.keys().next().value;
      requestHeadersCache.delete(firstKey);
    }
  },
  { urls: ["http://*/*", "https://*/*"] },
  ["requestHeaders", "extraHeaders"]
);

chrome.webRequest.onHeadersReceived.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const match = looksLikeMediaResponse(details.url, details.responseHeaders);
    if (!match) return;

    const reqHdrs = requestHeadersCache.get(details.requestId) || {};
    const entry = getTabEntry(details.tabId);
    const key = canonicalKey(details.url, details.frameId);
    const existing = entry.candidates.get(key);

    const candidate = {
      key,
      url: details.url,
      kind: match.kind,
      frameId: details.frameId || 0,
      title: existing?.title || entry.pageTitle || guessTitleFromUrl(details.url),
      sizeBytes: match.contentLength || existing?.sizeBytes || 0,
      durationSecs: existing?.durationSecs || 0,
      variants: existing?.variants || [],
      referer: reqHdrs.referer || entry.pageUrl || "",
      origin: reqHdrs.origin || "",
      userAgent: reqHdrs.userAgent || "",
      detectedAt: Date.now(),
    };
    entry.candidates.set(key, candidate);
    updateTabBadge(details.tabId);
    probeManifestIfNeeded(details.tabId, candidate);
  },
  { urls: ["http://*/*", "https://*/*"] },
  ["responseHeaders"]
);

chrome.tabs.onUpdated.addListener((tabId, changeInfo, tab) => {
  if (changeInfo.status === "loading" && changeInfo.url) {
    tabMedia.delete(tabId);
    updateTabBadge(tabId);
  }
  const entry = getTabEntry(tabId);
  if (tab?.title) entry.pageTitle = tab.title;
  if (tab?.url) entry.pageUrl = tab.url;
});

chrome.tabs.onRemoved.addListener((tabId) => {
  tabMedia.delete(tabId);
});

async function sendViaNativeHost(request) {
  return new Promise((resolve, reject) => {
    chrome.runtime.sendNativeMessage(NATIVE_HOST_NAME, request, (resp) => {
      if (chrome.runtime.lastError) {
        reject(new Error(chrome.runtime.lastError.message));
      } else {
        resolve(resp);
      }
    });
  });
}

async function sendViaHttpBridge(request, settings) {
  const url = `http://127.0.0.1:${settings.httpPort}/api/bridge`;
  const resp = await fetch(url, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "X-MPlay-Token": settings.httpToken,
    },
    body: JSON.stringify(request),
  });
  if (!resp.ok) {
    const errBody = await resp.text().catch(() => "");
    throw new Error(errBody || `HTTP ${resp.status}`);
  }
  return resp.json();
}

async function sendToMPlay(request) {
  const settings = await getSettings();
  let nativeErr = null;
  if (settings.bridgeMode !== "http") {
    try {
      const resp = await sendViaNativeHost(request);
      if (resp && resp.ok) {
        return { via: "native", ...resp };
      }
      nativeErr = new Error(resp?.error || "Native Host menolak permintaan");
    } catch (err) {
      nativeErr = err;
      if (settings.bridgeMode === "native") throw err;
    }
  }
  try {
    const httpResp = await sendViaHttpBridge(request, settings);
    return { via: "http", ...httpResp };
  } catch (httpErr) {
    if (nativeErr) {
      throw new Error(
        `MPlay belum berjalan & Native Host gagal (${nativeErr.message}). Buka MPlay -> Downloader -> Pasang Ekstensi Chrome.`
      );
    }
    throw httpErr;
  }
}

function shouldInterceptDownloadItem(item, settings) {
  const url = item.finalUrl || item.url || "";
  if (!/^https?:\/\//i.test(url) || skippedChromeUrls.has(url)) return false;
  try {
    const host = new URL(url).hostname.toLowerCase();
    if (host === "127.0.0.1" || host === "localhost") return false;
    if ((settings.bypassDomains || []).some((d) => host.endsWith(d.toLowerCase()))) return false;
  } catch {
    return false;
  }
  const cleanName = (item.filename || url.split(/[?#]/)[0]).toLowerCase();
  const ext = cleanName.includes(".") ? cleanName.split(".").pop() : "";
  const extOk = (settings.interceptExtensions || []).includes(ext);
  const sizeOk = item.fileSize > 0 && item.fileSize >= settings.minInterceptMb * 1024 * 1024;
  return extOk || sizeOk;
}

chrome.downloads.onCreated.addListener(async (item) => {
  const settings = await getSettings();
  if (!settings.interceptDownloads || !shouldInterceptDownloadItem(item, settings)) return;

  const targetUrl = item.finalUrl || item.url;
  try {
    await sendToMPlay({
      action: "enqueue_download",
      payload: {
        url: targetUrl,
        title: item.filename || guessTitleFromUrl(targetUrl),
        filename: item.filename || null,
        referer: item.referrer || null,
        auto_start: true,
        source_tag: "chrome_intercept",
      },
    });
    chrome.downloads.cancel(item.id).catch(() => {});
    chrome.downloads.erase({ id: item.id }).catch(() => {});
  } catch {
    // Jika MPlay belum dapat dihubungi, biarkan Chrome mengunduh normal agar unduhan tidak hilang.
  }
});

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "mplay-download-link",
    title: "Unduh tautan ini dengan MPlay",
    contexts: ["link"],
  });
  chrome.contextMenus.create({
    id: "mplay-download-media",
    title: "Unduh video/audio ini dengan MPlay",
    contexts: ["video", "audio"],
  });
  chrome.contextMenus.create({
    id: "mplay-play-media",
    title: "Putar di MPlay",
    contexts: ["link", "video", "audio", "page"],
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const targetUrl = info.srcUrl || info.linkUrl || info.pageUrl || tab?.url || "";
  if (!/^https?:\/\//i.test(targetUrl)) return;
  const action = info.menuItemId === "mplay-play-media" ? "play_stream" : "enqueue_download";
  await sendToMPlay({
    action,
    payload: {
      url: targetUrl,
      title: tab?.title || guessTitleFromUrl(targetUrl),
      referer: info.pageUrl || tab?.url || null,
      auto_start: true,
      source_tag: "chrome_context_menu",
    },
  }).catch(() => {});
});

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (!msg) return false;
  if (msg.type === "MPLAY_DOM_MEDIA" && sender.tab?.id >= 0) {
    const entry = getTabEntry(sender.tab.id);
    entry.domFrames.set(sender.frameId || 0, msg.items || []);
    if (msg.pageTitle && sender.frameId === 0) entry.pageTitle = msg.pageTitle;
    if (msg.pageUrl && sender.frameId === 0) entry.pageUrl = msg.pageUrl;
    updateTabBadge(sender.tab.id);
    return false;
  }
  if (msg.type === "MPLAY_GET_TAB_MEDIA") {
    const ranked = rankTabCandidates(msg.tabId);
    sendResponse(ranked);
    return true;
  }
  if (msg.type === "MPLAY_BRIDGE_SEND") {
    sendToMPlay(msg.request)
      .then((res) => sendResponse({ ok: true, res }))
      .catch((err) => sendResponse({ ok: false, error: err.message }));
    return true;
  }
  return false;
});
