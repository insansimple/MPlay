// MPlay Web Grabber — Content Script Multi-Frame (all_frames: true)
// Mendeteksi elemen <video> dan <audio> aktif di halaman utama maupun <iframe> pemutar,
// termasuk membedakan layer iklan tersembunyi/kecil vs pemutar utama.

(() => {
  const AD_CLASS_RE = /(?:ima-ad|vast|vpaid|ad-container|ad-player|preroll|midroll|jw-flag-ads|vjs-ad-playing|ytp-ad)/i;
  let timer = null;

  function hasAdAncestor(el) {
    let cur = el;
    for (let depth = 0; depth < 5 && cur; depth++) {
      const tag = `${cur.id || ""} ${typeof cur.className === "string" ? cur.className : ""}`;
      if (AD_CLASS_RE.test(tag)) return true;
      cur = cur.parentElement;
    }
    return false;
  }

  function isElementVisible(rect, style) {
    if (!rect || rect.width < 24 || rect.height < 24) return false;
    if (style.display === "none" || style.visibility === "hidden") return false;
    if (Number.parseFloat(style.opacity || "1") <= 0.05) return false;
    return true;
  }

  function pickElementSrc(el) {
    if (el.currentSrc) return el.currentSrc;
    if (el.src) return el.src;
    const source = el.querySelector("source[src]");
    return source ? source.src : "";
  }

  function collectMediaSnapshot() {
    const items = [];
    const nodes = document.querySelectorAll("video, audio");
    const pageTitle = (document.title || "").trim();

    for (const el of nodes) {
      const src = pickElementSrc(el);
      const rect = el.getBoundingClientRect();
      const style = window.getComputedStyle(el);
      const isAudio = el.tagName === "AUDIO";
      const visible = isAudio ? true : isElementVisible(rect, style);
      const area = isAudio ? 10000 : Math.round(rect.width * rect.height);
      const duration = Number.isFinite(el.duration) && el.duration > 0 ? Math.round(el.duration) : 0;
      const playing = !el.paused && !el.ended && el.readyState >= 2;
      const drmProtected = Boolean(el.mediaKeys);
      const title =
        (el.getAttribute("title") || el.getAttribute("aria-label") || pageTitle || "").trim();

      if (!src && !playing && !drmProtected) continue;

      items.push({
        kind: isAudio ? "audio" : "video",
        src: src || "",
        isBlob: src.startsWith("blob:"),
        title,
        duration,
        playing,
        muted: Boolean(el.muted),
        visible,
        area,
        videoWidth: el.videoWidth || 0,
        videoHeight: el.videoHeight || 0,
        drmProtected,
        adHint: hasAdAncestor(el),
        pageUrl: location.href,
      });
    }

    chrome.runtime
      .sendMessage({
        type: "MPLAY_DOM_MEDIA",
        items,
        pageTitle,
        pageUrl: location.href,
      })
      .catch(() => {});
  }

  function scheduleCollect() {
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      collectMediaSnapshot();
    }, 250);
  }

  const events = ["play", "playing", "pause", "ended", "loadedmetadata", "durationchange"];
  for (const ev of events) {
    document.addEventListener(ev, scheduleCollect, true);
  }

  const observer = new MutationObserver((mutations) => {
    for (const m of mutations) {
      if (m.type === "childList" && m.addedNodes.length > 0) {
        scheduleCollect();
        return;
      }
      if (m.type === "attributes" && (m.attributeName === "src" || m.attributeName === "style")) {
        scheduleCollect();
        return;
      }
    }
  });

  observer.observe(document.documentElement || document, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["src", "style", "class"],
  });

  chrome.runtime.onMessage.addListener((msg) => {
    if (msg && msg.type === "MPLAY_RESCAN") {
      collectMediaSnapshot();
    }
  });

  collectMediaSnapshot();
})();
