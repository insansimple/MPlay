//! Integrasi OpenGL `mpv_render_context` ke renderer FemtoVG Slint.
//! Dua blok `unsafe` di file ini telah disetujui pengguna (mengikuti hasil spike Plan 03).

use libmpv2::{
    Mpv,
    render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType},
};
use slint::GraphicsAPI;

use crate::domain::playback::PlaybackError;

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
            // SAFETY: `ptr` berasal dari `with_gpa()` pada stack frame pemanggil yang masih hidup
            // dan otomatis di-reset ke `None` oleh `ResetGuard::drop` termasuk saat unwind.
            let gpa: &GpaFn<'_> = unsafe { &*ptr.cast::<GpaFn<'_>>() };
            (*gpa)(&cname).cast_mut()
        })
    }
}

pub struct MpvGlContext {
    // Urutan field wajib: `render_ctx` harus di-drop terlebih dulu sebelum `mpv`.
    render_ctx: Option<RenderContext<'static>>,
    mpv: Option<Box<Mpv>>,
}

impl MpvGlContext {
    pub fn init(
        api: &GraphicsAPI<'_>,
        hwdec_value: &str,
        disable_internal_subs: bool,
        on_update: impl Fn() + Send + 'static,
    ) -> Result<Self, PlaybackError> {
        let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
            return Err(PlaybackError::EngineInit(
                "backend grafis Slint bukan NativeOpenGL".into(),
            ));
        };

        let mpv = Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", hwdec_value)?;
            init.set_property("keep-open", "yes")?;
            init.set_property("terminal", "no")?;
            // Jaga subtitle (.srt/.vtt/.ass) tetap di dalam area viewport, tidak tumpah ke bawah toolbar/mini-player.
            init.set_property("sub-use-margins", "no")?;
            init.set_property("sub-pos", 96_i64)?;
            if disable_internal_subs {
                // Nonaktifkan renderer subtitle internal pada preview studio agar hanya overlay editor yang tampil.
                init.set_property("sid", "no")?;
            } else {
                init.set_property("sub-auto", "fuzzy")?;
                init.set_property("sub-file-paths", ".")?;
                init.set_property("sub-visibility", "yes")?;
                init.set_property("sid", "auto")?;
            }
            Ok(())
        })
        .map(Box::new)
        .map_err(|err| PlaybackError::EngineInit(err.to_string()))?;

        // SAFETY: `MpvGlContext::teardown` dan `Drop` selalu men-drop `render_ctx` sebelum `mpv`
        // dan `mpv` berada di alokasi heap `Box` sehingga alamatnya stabil selama hidup struct.
        #[allow(unsafe_code)]
        let mpv_ref: &'static Mpv = unsafe {
            let raw: *const Mpv = &*mpv;
            &*raw
        };

        let mut render_ctx = gl_bridge::with_gpa(*get_proc_address, || {
            mpv_ref.create_render_context(vec![
                RenderParam::ApiType(RenderParamApiType::OpenGl),
                RenderParam::InitParams(OpenGLInitParams {
                    get_proc_address: gl_bridge::lookup,
                    ctx: (),
                }),
            ])
        })
        .map_err(|err| PlaybackError::EngineInit(format!("gagal membuat konteks OpenGL: {err}")))?;

        render_ctx.set_update_callback(on_update);

        Ok(Self {
            render_ctx: Some(render_ctx),
            mpv: Some(mpv),
        })
    }

    pub fn mpv(&self) -> Option<&Mpv> {
        self.mpv.as_deref()
    }

    pub fn render_frame(&self, width: u32, height: u32) {
        self.render_to_fbo(0, width, height);
    }

    pub fn render_to_fbo(&self, fbo_id: i32, width: u32, height: u32) {
        let Some(ctx) = &self.render_ctx else {
            return;
        };
        if let Err(err) = ctx.update() {
            tracing::trace!(error = %err, "libmpv update frame gagal");
        }
        let w = i32::try_from(width).unwrap_or(i32::MAX);
        let h = i32::try_from(height).unwrap_or(i32::MAX);
        if let Err(err) = ctx.render::<()>(fbo_id, w, h, true) {
            tracing::trace!(error = %err, "libmpv render frame gagal");
        }
    }

    pub fn report_swap(&self) {
        if let Some(ctx) = &self.render_ctx {
            ctx.report_swap();
        }
    }

    pub fn set_margins(&self, left: f64, top: f64, right: f64, bottom: f64) {
        let Some(mpv) = self.mpv.as_deref() else {
            return;
        };
        for (prop, val) in [
            ("video-margin-ratio-left", left),
            ("video-margin-ratio-top", top),
            ("video-margin-ratio-right", right),
            ("video-margin-ratio-bottom", bottom),
        ] {
            if let Err(err) = mpv.set_property(prop, val) {
                tracing::trace!(prop, error = %err, "gagal menyetel margin viewport libmpv");
            }
        }
    }

    pub fn teardown(&mut self) {
        // Wajib drop `render_ctx` saat konteks OpenGL masih aktif sebelum melepas handle `mpv`.
        self.render_ctx.take();
        self.mpv.take();
    }
}

impl Drop for MpvGlContext {
    fn drop(&mut self) {
        self.teardown();
    }
}
