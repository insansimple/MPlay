const extIdEl = document.getElementById("ext-id");
const modeEl = document.getElementById("bridge-mode");
const portEl = document.getElementById("http-port");
const tokenEl = document.getElementById("http-token");
const minMbEl = document.getElementById("min-mb");
const extsEl = document.getElementById("exts");
const bypassEl = document.getElementById("bypass");
const statusEl = document.getElementById("status");

extIdEl.textContent = chrome.runtime.id;

document.getElementById("copy-id").addEventListener("click", () => {
  navigator.clipboard.writeText(chrome.runtime.id);
  statusEl.textContent = "ID disalin.";
});

chrome.storage.local.get(
  {
    bridgeMode: "auto",
    httpPort: 47831,
    httpToken: "mplay-chrome-local-token",
    minInterceptMb: 5,
    interceptExtensions: ["mp4", "mkv", "webm", "avi", "mov", "zip", "rar", "7z", "iso", "pdf", "mp3", "flac", "m4a"],
    bypassDomains: [],
  },
  (res) => {
    modeEl.value = res.bridgeMode;
    portEl.value = String(res.httpPort);
    tokenEl.value = res.httpToken;
    minMbEl.value = String(res.minInterceptMb);
    extsEl.value = (res.interceptExtensions || []).join(", ");
    bypassEl.value = (res.bypassDomains || []).join("\n");
  }
);

document.getElementById("save-btn").addEventListener("click", () => {
  const interceptExtensions = extsEl.value
    .split(",")
    .map((s) => s.trim().toLowerCase().replace(/^\./, ""))
    .filter(Boolean);
  const bypassDomains = bypassEl.value
    .split(/\r?\n/)
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean);
  chrome.storage.local.set(
    {
      bridgeMode: modeEl.value,
      httpPort: Number.parseInt(portEl.value, 10) || 47831,
      httpToken: tokenEl.value.trim() || "mplay-chrome-local-token",
      minInterceptMb: Math.max(1, Number.parseInt(minMbEl.value, 10) || 5),
      interceptExtensions,
      bypassDomains,
    },
    () => {
      statusEl.textContent = "Pengaturan disimpan.";
    }
  );
});

document.getElementById("test-btn").addEventListener("click", () => {
  statusEl.textContent = "Menguji...";
  chrome.runtime.sendMessage(
    { type: "MPLAY_BRIDGE_SEND", request: { action: "ping" } },
    (resp) => {
      statusEl.textContent = resp?.ok
        ? `Terhubung (${resp.res?.via}, v${resp.res?.app_version})`
        : `Gagal: ${resp?.error || "MPlay tidak merespons"}`;
    }
  );
});
