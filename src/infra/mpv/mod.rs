//! Wrapper engine `libmpv2` dengan deteksi DLL delay-load aman dan fallback `hwdec` otomatis.

mod events;
pub mod pip_fbo;
mod render;
mod subtitles;

use std::{
    env,
    path::{Path, PathBuf},
    sync::RwLock,
};

use libmpv2::Mpv;

use crate::domain::{
    media_kind::is_network_url,
    playback::{
        HwDecMode, PlaybackCommand, PlaybackEngine, PlaybackError, PlaybackSnapshot, PlaybackState,
        TrackKind, clamp_speed,
    },
};

use self::{events::DropMonitor, render::MpvGlContext};

const MPV_DLL_NAME: &str = "libmpv-2.dll";
static MANAGED_MPV_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_managed_mpv_dir(dir: PathBuf) {
    if let Ok(mut g) = MANAGED_MPV_DIR.write() {
        *g = Some(dir);
    }
}

/// Mengecek keberadaan `libmpv-2.dll` di direktori aplikasi, `bin/mpv`, `vendor/mpv`, atau `PATH`.
#[must_use]
pub fn locate_libmpv_dll() -> Option<PathBuf> {
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside_exe = dir.join(MPV_DLL_NAME);
        if beside_exe.is_file() {
            return Some(beside_exe);
        }
    }
    if let Ok(g) = MANAGED_MPV_DIR.read()
        && let Some(dir) = g.as_ref()
    {
        let managed = dir.join(MPV_DLL_NAME);
        if managed.is_file() {
            return Some(managed);
        }
    }
    let vendor_dll = PathBuf::from("vendor").join("mpv").join(MPV_DLL_NAME);
    if vendor_dll.is_file() {
        return Some(vendor_dll);
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let p = dir.join(MPV_DLL_NAME);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[must_use]
pub fn is_libmpv_available() -> bool {
    locate_libmpv_dll().is_some()
}

pub struct MpvEngine {
    gl: Option<MpvGlContext>,
    snapshot: PlaybackSnapshot,
    drop_monitor: DropMonitor,
    last_margins: (f64, f64, f64, f64),
    disable_internal_subs: bool,
    pending_auto_subs: Vec<PathBuf>,
    available: bool,
}

impl MpvEngine {
    #[must_use]
    pub fn new(initial_volume: u8, initial_hwdec: HwDecMode) -> Self {
        Self::with_options(initial_volume, initial_hwdec, false)
    }

    #[must_use]
    pub fn new_preview(initial_volume: u8, initial_hwdec: HwDecMode) -> Self {
        Self::with_options(initial_volume, initial_hwdec, true)
    }

    fn with_options(
        initial_volume: u8,
        initial_hwdec: HwDecMode,
        disable_internal_subs: bool,
    ) -> Self {
        let available = is_libmpv_available();
        let snapshot = PlaybackSnapshot {
            volume: initial_volume.min(100),
            hwdec_mode: initial_hwdec,
            ..PlaybackSnapshot::default()
        };
        Self {
            gl: None,
            snapshot,
            drop_monitor: DropMonitor::new(),
            last_margins: (0.0, 0.0, 0.0, 0.0),
            disable_internal_subs,
            pending_auto_subs: Vec::new(),
            available,
        }
    }

    pub fn refresh_availability(&mut self) -> bool {
        self.available = is_libmpv_available();
        self.available
    }

    pub fn setup_gl(
        &mut self,
        api: &slint::GraphicsAPI<'_>,
        on_update: impl Fn() + Send + 'static,
    ) -> Result<(), PlaybackError> {
        self.available = is_libmpv_available();
        if !self.available {
            return Err(PlaybackError::EngineInit(
                "libmpv-2.dll belum ditemukan; buka Unduh Awal Engine di Pengaturan atau salin ke folder aplikasi"
                    .into(),
            ));
        }
        prepare_dll_for_delay_load();

        let ctx = MpvGlContext::init(
            api,
            self.snapshot.hwdec_mode.as_mpv_value(),
            self.disable_internal_subs,
            on_update,
        )?;
        if let Some(mpv) = ctx.mpv()
            && let Err(err) = mpv.set_property("volume", f64::from(self.snapshot.volume))
        {
            tracing::warn!(error = %err, "gagal menerapkan volume awal libmpv");
        }
        self.gl = Some(ctx);
        Ok(())
    }

    pub fn render_frame(&self, width: u32, height: u32) {
        if let Some(gl) = &self.gl {
            gl.render_frame(width, height);
        }
    }

    pub fn render_to_fbo(&self, fbo_id: i32, width: u32, height: u32) {
        if let Some(gl) = &self.gl {
            gl.render_to_fbo(fbo_id, width, height);
        }
    }

    pub fn report_swap(&self) {
        if let Some(gl) = &self.gl {
            gl.report_swap();
        }
    }

    pub fn set_viewport_margins(&mut self, margins: (f64, f64, f64, f64)) {
        let (l, t, r, b) = margins;
        let (pl, pt, pr, pb) = self.last_margins;
        if (l - pl).abs() < 0.001
            && (t - pt).abs() < 0.001
            && (r - pr).abs() < 0.001
            && (b - pb).abs() < 0.001
        {
            return;
        }
        if let Some(gl) = &self.gl {
            gl.set_margins(l, t, r, b);
            self.last_margins = margins;
        }
    }

    pub fn teardown_gl(&mut self) {
        if let Some(gl) = &mut self.gl {
            gl.teardown();
        }
        self.gl = None;
    }

    pub fn refresh(&mut self) {
        if let Some(mpv) = self.gl.as_ref().and_then(MpvGlContext::mpv) {
            events::refresh_snapshot(mpv, &mut self.snapshot, &mut self.drop_monitor);
            if !self.disable_internal_subs {
                subtitles::ensure_loaded_and_selected(
                    mpv,
                    &mut self.pending_auto_subs,
                    &self.snapshot,
                );
            }
        }
    }
}

impl PlaybackEngine for MpvEngine {
    fn send(&mut self, command: PlaybackCommand) -> Result<(), PlaybackError> {
        let Some(mpv) = self.gl.as_ref().and_then(MpvGlContext::mpv) else {
            return Err(PlaybackError::EngineInit(
                "engine libmpv belum siap atau DLL belum tersedia".into(),
            ));
        };
        if matches!(command, PlaybackCommand::AddSubtitle(_)) {
            self.pending_auto_subs.clear();
        }
        apply_command(
            mpv,
            command,
            &mut self.snapshot,
            &mut self.drop_monitor,
            self.disable_internal_subs,
            &mut self.pending_auto_subs,
        )
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        self.snapshot.clone()
    }

    fn is_available(&self) -> bool {
        self.available && self.gl.is_some()
    }
}

fn apply_command(
    mpv: &Mpv,
    cmd: PlaybackCommand,
    snap: &mut PlaybackSnapshot,
    drop_monitor: &mut DropMonitor,
    disable_internal_subs: bool,
    pending_auto_subs: &mut Vec<PathBuf>,
) -> Result<(), PlaybackError> {
    match cmd {
        PlaybackCommand::Load { path, start_secs } => load_file(
            mpv,
            path,
            start_secs,
            snap,
            drop_monitor,
            disable_internal_subs,
            pending_auto_subs,
        ),
        PlaybackCommand::OpenYoutubeStream {
            url,
            title,
            ytdl_format,
            ytdl_path,
        } => open_youtube_stream(
            mpv,
            &url,
            &title,
            &ytdl_format,
            ytdl_path.as_deref(),
            snap,
            drop_monitor,
        ),
        PlaybackCommand::TogglePause => {
            let paused: bool = mpv.get_property("pause").unwrap_or(true);
            set_prop(mpv, "pause", !paused)
        }
        PlaybackCommand::SetPaused(paused) => set_prop(mpv, "pause", paused),
        PlaybackCommand::Stop => {
            mpv.command("stop", &[])
                .map_err(|err| PlaybackError::CommandFailed(err.to_string()))?;
            snap.path = None;
            snap.state = PlaybackState::Idle;
            snap.position_secs = 0.0;
            snap.duration_secs = 0.0;
            pending_auto_subs.clear();
            drop_monitor.reset();
            Ok(())
        }
        PlaybackCommand::SeekAbsolute(secs) => {
            let s = format!("{:.3}", secs.max(0.0));
            mpv.command("seek", &[&s, "absolute"])
                .map_err(|err| PlaybackError::CommandFailed(err.to_string()))
        }
        PlaybackCommand::SeekRelative(delta) => {
            let d = format!("{delta:.3}");
            mpv.command("seek", &[&d, "relative"])
                .map_err(|err| PlaybackError::CommandFailed(err.to_string()))
        }
        PlaybackCommand::SetVolume(vol) => {
            let clamped = vol.min(100);
            snap.volume = clamped;
            set_prop(mpv, "volume", f64::from(clamped))
        }
        PlaybackCommand::SetMuted(muted) => {
            snap.muted = muted;
            set_prop(mpv, "mute", muted)
        }
        PlaybackCommand::SetSpeed(speed) => {
            let clamped = clamp_speed(speed);
            snap.speed = clamped;
            tracing::info!(speed = clamped, "kecepatan pemutaran diubah");
            set_prop(mpv, "speed", clamped)
        }
        PlaybackCommand::SetHwDec(mode) => set_hwdec_with_fallback(mpv, mode, snap),
        other => apply_media_option_command(mpv, other),
    }
}

fn load_file(
    mpv: &Mpv,
    path: PathBuf,
    start_secs: f64,
    snap: &mut PlaybackSnapshot,
    drop_monitor: &mut DropMonitor,
    disable_internal_subs: bool,
    pending_auto_subs: &mut Vec<PathBuf>,
) -> Result<(), PlaybackError> {
    let path_str = path.to_string_lossy().into_owned();
    let is_stream = is_network_url(&path_str);
    if !is_stream && !path.exists() {
        let err = PlaybackError::FileNotFound(path_str);
        snap.state = PlaybackState::Failed(err.clone());
        return Err(err);
    }
    let _ = mpv.set_property("ytdl-format", "");
    if !disable_internal_subs {
        let _ = mpv.set_property("sub-auto", "fuzzy");
        let _ = mpv.set_property("sub-visibility", "yes");
        let _ = mpv.set_property("sid", "auto");
        *pending_auto_subs = subtitles::find_matching_subtitles(&path);
    } else {
        pending_auto_subs.clear();
    }
    let load_res = if start_secs <= 0.0 {
        mpv.command("loadfile", &[&path_str, "replace"])
    } else {
        let start_opt = format!("start={:.2}", start_secs.max(0.0));
        mpv.command("loadfile", &[&path_str, "replace", "-1", &start_opt])
    };
    load_res.map_err(|err| PlaybackError::CommandFailed(err.to_string()))?;
    if let Err(err) = mpv.set_property("pause", false) {
        tracing::trace!(error = %err, "gagal memulai auto-play setelah loadfile");
    }
    snap.media_title = display_name(&path);
    snap.path = Some(path);
    snap.state = PlaybackState::Loading;
    drop_monitor.reset();
    Ok(())
}

fn open_youtube_stream(
    mpv: &Mpv,
    url: &str,
    title: &str,
    ytdl_format: &str,
    ytdl_path: Option<&Path>,
    snap: &mut PlaybackSnapshot,
    drop_monitor: &mut DropMonitor,
) -> Result<(), PlaybackError> {
    set_prop(mpv, "ytdl", "yes")?;
    set_prop(mpv, "ytdl-format", ytdl_format)?;
    if let Some(bin) = ytdl_path {
        let opt = format!("ytdl_hook-ytdl_path={}", bin.display());
        set_prop(mpv, "script-opts", opt.as_str())?;
    }
    if let Some((kind, rt_path)) = super::youtube::ytdlp::locate_js_runtime() {
        let raw_opt = format!("js-runtimes={kind}:{}", rt_path.display());
        let _ = mpv.set_property("ytdl-raw-options", raw_opt.as_str());
    }
    mpv.command("loadfile", &[url, "replace"])
        .map_err(|err| PlaybackError::CommandFailed(err.to_string()))?;
    if let Err(err) = mpv.set_property("pause", false) {
        tracing::trace!(error = %err, "gagal memulai auto-play stream YouTube");
    }
    let path = PathBuf::from(url);
    snap.media_title = if title.trim().is_empty() {
        display_name(&path)
    } else {
        title.trim().to_string()
    };
    snap.path = Some(path);
    snap.state = PlaybackState::Loading;
    drop_monitor.reset();
    Ok(())
}

fn apply_media_option_command(mpv: &Mpv, cmd: PlaybackCommand) -> Result<(), PlaybackError> {
    match cmd {
        PlaybackCommand::SelectTrack { kind, id } => {
            let prop = match kind {
                TrackKind::Video => "vid",
                TrackKind::Audio => "aid",
                TrackKind::Subtitle => "sid",
            };
            match id {
                Some(track_id) => set_prop(mpv, prop, track_id),
                None => set_prop(mpv, prop, "no"),
            }
        }
        PlaybackCommand::AddSubtitle(path) => {
            let _ = mpv.set_property("sub-visibility", "yes");
            let p = path.to_string_lossy();
            mpv.command("sub-add", &[&p, "select"])
                .map_err(|err| PlaybackError::CommandFailed(err.to_string()))
        }
        PlaybackCommand::SetVideoAdjustments(adj) => {
            let c = adj.clamped();
            set_prop(mpv, "brightness", i64::from(c.brightness))?;
            set_prop(mpv, "contrast", i64::from(c.contrast))?;
            set_prop(mpv, "saturation", i64::from(c.saturation))?;
            set_prop(mpv, "gamma", i64::from(c.gamma))
        }
        PlaybackCommand::SetSubtitleStyle(style) => {
            let s = style.clamped();
            set_prop(mpv, "sub-delay", s.delay_secs)?;
            set_prop(mpv, "sub-font-size", i64::from(s.font_size))?;
            set_prop(mpv, "sub-color", s.color_hex.as_str())?;
            set_prop(mpv, "sub-pos", i64::from(s.pos_percent))
        }
        PlaybackCommand::SetAudioDelay(secs) => set_prop(mpv, "audio-delay", secs),
        PlaybackCommand::SetRotation(deg) => set_prop(mpv, "video-rotate", i64::from(deg)),
        PlaybackCommand::SetAspectRatio(ratio) => {
            set_prop(mpv, "video-aspect-override", ratio.as_str())
        }
        PlaybackCommand::SetLoopFile(loop_on) => {
            set_prop(mpv, "loop-file", if loop_on { "inf" } else { "no" })
        }
        PlaybackCommand::SetAbLoop { a, b } => {
            match a {
                Some(sec) => set_prop(mpv, "ab-loop-a", format!("{:.3}", sec.max(0.0)).as_str())?,
                None => set_prop(mpv, "ab-loop-a", "no")?,
            }
            match b {
                Some(sec) => set_prop(mpv, "ab-loop-b", format!("{:.3}", sec.max(0.0)).as_str()),
                None => set_prop(mpv, "ab-loop-b", "no"),
            }
        }
        PlaybackCommand::SetAudioFilter(af) => set_prop(mpv, "af", af.as_str()),
        PlaybackCommand::Screenshot(path) => {
            let p = path.to_string_lossy();
            mpv.command("screenshot-to-file", &[&p, "video"])
                .map_err(|err| PlaybackError::CommandFailed(err.to_string()))
        }
        _ => Ok(()),
    }
}

fn set_hwdec_with_fallback(
    mpv: &Mpv,
    mode: HwDecMode,
    snap: &mut PlaybackSnapshot,
) -> Result<(), PlaybackError> {
    if set_prop(mpv, "hwdec", mode.as_mpv_value()).is_ok() {
        snap.hwdec_mode = mode;
        return Ok(());
    }
    tracing::warn!(
        ?mode,
        "gagal menerapkan hwdec; fallback otomatis ke software"
    );
    set_prop(mpv, "hwdec", HwDecMode::Off.as_mpv_value())?;
    snap.hwdec_mode = HwDecMode::Off;
    Ok(())
}

fn set_prop<T: libmpv2::SetData>(mpv: &Mpv, name: &str, value: T) -> Result<(), PlaybackError> {
    mpv.set_property(name, value)
        .map_err(|err| PlaybackError::CommandFailed(format!("{name}: {err}")))
}

fn prepare_dll_for_delay_load() {
    let Some(dll_path) = locate_libmpv_dll() else {
        return;
    };
    let Some(dll_dir) = dll_path.parent() else {
        return;
    };
    if let Ok(exe) = env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        if exe_dir == dll_dir || exe_dir.join(MPV_DLL_NAME).is_file() {
            return;
        }
        // Salin ke folder exe bila writable agar Windows delay-loader langsung menemukannya.
        if std::fs::copy(&dll_path, exe_dir.join(MPV_DLL_NAME)).is_ok() {
            return;
        }
    }
    // Fallback aman tanpa `unsafe`: arahkan CWD ke folder DLL tepat sebelum simbol delay-load dipanggil.
    let _ = env::set_current_dir(dll_dir);
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Media")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_network_stream_urls_case_insensitively() {
        assert!(is_network_url("https://example.com/live.m3u8"));
        assert!(is_network_url("HTTP://radio.local:8000/stream"));
        assert!(is_network_url("rtmp://host/app/key"));
        assert!(is_network_url("rtsp://cam.local/h264"));
        assert!(!is_network_url("C:\\Videos\\sample.mp4"));
        assert!(!is_network_url("file:///tmp/test.mkv"));
    }
}
