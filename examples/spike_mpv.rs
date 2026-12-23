//! Spike teknis terisolasi (Plan 03): validasi integrasi Slint 1.19.x (FemtoVG OpenGL) + libmpv2.
//! Jalankan dengan:
//!   $env:PATH = "$PWD\vendor\mpv;$env:PATH"
//!   cargo run --example spike_mpv -- "D:\path\ke\video.mp4"

use std::{cell::RefCell, env, path::Path, rc::Rc, time::Duration};

use libmpv2::{
    Mpv,
    render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType},
};
use slint::{ComponentHandle, GraphicsAPI, RenderingState, Timer, TimerMode};

slint::slint! {
    #[edition = "1.19"]
    import { Button } from "std-widgets.slint";

    export component SpikeWindow inherits Window {
        title: "MPlay Spike — Slint + libmpv2";
        min-width: 960px;
        min-height: 540px;
        preferred-width: 1280px;
        preferred-height: 720px;
        background: #0e0e0e;

        in property <string> media-title: "Belum ada berkas — berikan argumen path video";
        in property <string> status-text: "Siap";
        in property <string> time-text: "00:00:00 / 00:00:00";
        in property <string> hwdec-text: "hwdec: -";
        in property <bool> is-paused: true;

        callback toggle-play();
        callback seek-relative(int);
        callback toggle-fullscreen();

        FocusScope {
            key-pressed(event) => {
                if event.text == " " {
                    root.toggle-play();
                    return accept;
                }
                if event.text == "f" || event.text == "F" {
                    root.toggle-fullscreen();
                    return accept;
                }
                if event.text == Key.LeftArrow {
                    root.seek-relative(-10);
                    return accept;
                }
                if event.text == Key.RightArrow {
                    root.seek-relative(10);
                    return accept;
                }
                reject
            }

            VerticalLayout {
                // Bar atas semi-transparan mengambang di atas frame video OpenGL.
                Rectangle {
                    height: 44px;
                    background: #141414cc;

                    HorizontalLayout {
                        padding-left: 12px;
                        padding-right: 12px;
                        spacing: 12px;

                        Text {
                            text: root.media-title;
                            color: #e6e6e6;
                            font-size: 13px;
                            vertical-alignment: center;
                            horizontal-stretch: 1;
                            overflow: elide;
                        }
                        Text {
                            text: root.hwdec-text;
                            color: #a3a3a3;
                            font-size: 11px;
                            vertical-alignment: center;
                        }
                        Text {
                            text: root.status-text;
                            color: #55b4a3;
                            font-size: 11px;
                            vertical-alignment: center;
                        }
                    }
                }

                // Area tengah transparan: video digambar libmpv pada BeforeRendering.
                Rectangle { vertical-stretch: 1; background: transparent; }

                // Bar bawah semi-transparan mengambang di atas video.
                Rectangle {
                    height: 44px;
                    background: #141414cc;

                    HorizontalLayout {
                        padding: 8px;
                        spacing: 8px;

                        Button { text: "-10s"; clicked => { root.seek-relative(-10); } }
                        Button {
                            text: root.is-paused ? "Putar" : "Jeda";
                            clicked => { root.toggle-play(); }
                        }
                        Button { text: "+10s"; clicked => { root.seek-relative(10); } }
                        Text {
                            text: root.time-text;
                            color: #e6e6e6;
                            font-size: 12px;
                            vertical-alignment: center;
                        }
                        Rectangle { horizontal-stretch: 1; }
                        Button {
                            text: "Layar penuh";
                            clicked => { root.toggle-fullscreen(); }
                        }
                    }
                }
            }
        }
    }
}

/// Bridge terbatas khusus untuk meneruskan `get_proc_address` milik Slint ke `libmpv2`
/// secara sinkron selama `RenderingState::RenderingSetup`.
#[allow(unsafe_code)]
mod gl_bridge {
    use std::{
        cell::Cell,
        ffi::{CStr, CString, c_void},
    };

    type GpaFn<'a> = &'a dyn Fn(&CStr) -> *const c_void;

    thread_local! {
        static ACTIVE_GPA: Cell<Option<*const ()>> = const { Cell::new(None) };
    }

    pub fn with_gpa<R>(gpa: GpaFn<'_>, f: impl FnOnce() -> R) -> R {
        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                ACTIVE_GPA.with(|slot| slot.set(None));
            }
        }

        let fat: *const GpaFn<'_> = &gpa;
        ACTIVE_GPA.with(|slot| slot.set(Some(fat.cast())));
        let _guard = ResetGuard;
        f()
    }

    pub fn lookup(_ctx: &(), name: &str) -> *mut c_void {
        let Ok(cname) = CString::new(name) else {
            return std::ptr::null_mut();
        };
        ACTIVE_GPA.with(|slot| {
            let Some(ptr) = slot.get() else {
                return std::ptr::null_mut();
            };
            // SAFETY: `ptr` berasal dari `install()` di stack frame yang sama dan masih aktif
            // selama `ScopedGpa` belum di-drop.
            let gpa: &GpaFn<'_> = unsafe { &*ptr.cast::<GpaFn<'_>>() };
            (*gpa)(&cname).cast_mut()
        })
    }
}

struct MpvState {
    // Urutan field penting: `render_ctx` harus di-drop sebelum `mpv`.
    render_ctx: Option<RenderContext<'static>>,
    mpv: Option<Box<Mpv>>,
    last_error: Option<String>,
}

impl MpvState {
    fn new() -> Self {
        Self {
            render_ctx: None,
            mpv: None,
            last_error: None,
        }
    }

    fn setup(
        &mut self,
        api: &GraphicsAPI<'_>,
        window: &slint::Weak<SpikeWindow>,
        path: Option<&str>,
    ) {
        let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
            self.last_error =
                Some("Backend Slint bukan NativeOpenGL (pastikan renderer-femtovg).".into());
            return;
        };

        let hwdec_mode = env::var("SPIKE_HWDEC").unwrap_or_else(|_| "auto-safe".to_string());
        let mpv = match Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", hwdec_mode.as_str())?;
            init.set_property("keep-open", "yes")?;
            init.set_property("terminal", "no")?;
            Ok(())
        }) {
            Ok(instance) => Box::new(instance),
            Err(err) => {
                self.last_error = Some(format!("Gagal inisialisasi libmpv: {err}"));
                return;
            }
        };

        let mpv_ref: &'static Mpv = {
            let raw: *const Mpv = &*mpv;
            // SAFETY: `MpvState::teardown` dan `Drop` selalu men-drop `render_ctx` sebelum `mpv`.
            #[allow(unsafe_code)]
            unsafe {
                &*raw
            }
        };

        let mut render_ctx = match gl_bridge::with_gpa(*get_proc_address, || {
            mpv_ref.create_render_context(vec![
                RenderParam::ApiType(RenderParamApiType::OpenGl),
                RenderParam::InitParams(OpenGLInitParams {
                    get_proc_address: gl_bridge::lookup,
                    ctx: (),
                }),
            ])
        }) {
            Ok(ctx) => ctx,
            Err(err) => {
                self.last_error = Some(format!("Gagal membuat render context OpenGL: {err}"));
                self.mpv = Some(mpv);
                return;
            }
        };

        let weak_for_update = window.clone();
        render_ctx.set_update_callback(move || {
            let weak = weak_for_update.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak.upgrade() {
                    win.window().request_redraw();
                }
            });
        });

        if let Some(file_path) = path
            && let Err(err) = mpv.command("loadfile", &[file_path, "replace"])
        {
            self.last_error = Some(format!("Gagal memuat berkas: {err}"));
        }

        self.mpv = Some(mpv);
        self.render_ctx = Some(render_ctx);
    }

    fn render_frame(&self, width: u32, height: u32) {
        let Some(ctx) = &self.render_ctx else {
            return;
        };
        let _ = ctx.update();
        let _ = ctx.render::<()>(0, width as i32, height as i32, true);
    }

    fn report_swap(&self) {
        if let Some(ctx) = &self.render_ctx {
            ctx.report_swap();
        }
    }

    fn teardown(&mut self) {
        // Drop `render_ctx` terlebih dulu saat OpenGL context masih aktif.
        self.render_ctx.take();
        self.mpv.take();
    }
}

impl Drop for MpvState {
    fn drop(&mut self) {
        self.teardown();
    }
}

fn format_hms(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds.floor() as u64
    } else {
        0
    };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn wire_controls(ui: &SpikeWindow, state: &Rc<RefCell<MpvState>>) {
    let state_play = Rc::clone(state);
    ui.on_toggle_play(move || {
        if let Some(mpv) = state_play.borrow().mpv.as_ref() {
            let paused: bool = mpv.get_property("pause").unwrap_or(true);
            let _ = mpv.set_property("pause", !paused);
        }
    });

    let state_seek = Rc::clone(state);
    ui.on_seek_relative(move |delta| {
        if let Some(mpv) = state_seek.borrow().mpv.as_ref() {
            let _ = mpv.command("seek", &[&delta.to_string(), "relative"]);
        }
    });

    let weak_fs = ui.as_weak();
    ui.on_toggle_fullscreen(move || {
        if let Some(win) = weak_fs.upgrade() {
            let next = !win.window().is_fullscreen();
            win.window().set_fullscreen(next);
        }
    });
}

fn start_status_timer(
    ui: &SpikeWindow,
    state: &Rc<RefCell<MpvState>>,
    media_exists: bool,
) -> Timer {
    let timer = Timer::default();
    let state_timer = Rc::clone(state);
    let weak_timer = ui.as_weak();
    let mut tick: u32 = 0;
    timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
        let Some(win) = weak_timer.upgrade() else {
            return;
        };
        let st = state_timer.borrow();
        let Some(mpv) = st.mpv.as_ref() else {
            return;
        };
        let pos: f64 = mpv.get_property("time-pos").unwrap_or(0.0);
        let dur: f64 = mpv.get_property("duration").unwrap_or(0.0);
        let paused: bool = mpv.get_property("pause").unwrap_or(true);
        let hwdec: String = mpv
            .get_property("hwdec-current")
            .unwrap_or_else(|_| "none".to_string());
        let width: i64 = mpv.get_property("width").unwrap_or(0);
        let height: i64 = mpv.get_property("height").unwrap_or(0);
        let fps: f64 = mpv.get_property("container-fps").unwrap_or(0.0);
        let codec: String = mpv
            .get_property("video-codec")
            .unwrap_or_else(|_| "-".to_string());
        let dropped: i64 = mpv.get_property("frame-drop-count").unwrap_or(0);

        win.set_time_text(format!("{} / {}", format_hms(pos), format_hms(dur)).into());
        win.set_is_paused(paused);
        win.set_hwdec_text(format!("{width}x{height} {fps:.1}fps | hwdec: {hwdec}").into());
        if media_exists {
            win.set_status_text(if paused { "Dijeda" } else { "Memutar" }.into());
        }

        // Cetak telemetri berkala ke stderr tiap ~2 detik untuk verifikasi spike.
        tick = tick.wrapping_add(1);
        if tick == 4 || tick.is_multiple_of(8) {
            eprintln!(
                "SPIKE_STATS pos={pos:.1}s dur={dur:.1}s res={width}x{height} fps={fps:.2} hwdec={hwdec} dropped={dropped} paused={paused} codec=\"{codec}\""
            );
        }
    });
    timer
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let media_path = env::args().nth(1);
    let ui = SpikeWindow::new()?;

    if let Some(path) = &media_path {
        ui.set_media_title(path.as_str().into());
        if !Path::new(path).exists() {
            ui.set_status_text("Berkas tidak ditemukan".into());
        }
    }

    let state = Rc::new(RefCell::new(MpvState::new()));
    let state_render = Rc::clone(&state);
    let weak_render = ui.as_weak();
    let path_for_setup = media_path.clone();
    ui.window()
        .set_rendering_notifier(move |render_state, api| {
            let mut st = state_render.borrow_mut();
            match render_state {
                RenderingState::RenderingSetup => {
                    st.setup(api, &weak_render, path_for_setup.as_deref());
                    if let Some(err) = st.last_error.take()
                        && let Some(win) = weak_render.upgrade()
                    {
                        win.set_status_text(err.into());
                    }
                }
                RenderingState::BeforeRendering => {
                    if let Some(win) = weak_render.upgrade() {
                        let size = win.window().size();
                        st.render_frame(size.width, size.height);
                    }
                }
                RenderingState::AfterRendering => st.report_swap(),
                RenderingState::RenderingTeardown => st.teardown(),
                _ => {}
            }
        })?;

    wire_controls(&ui, &state);
    let media_exists = media_path.as_deref().is_some_and(|p| Path::new(p).exists());
    let _timer = start_status_timer(&ui, &state, media_exists);

    ui.run()?;
    Ok(())
}
