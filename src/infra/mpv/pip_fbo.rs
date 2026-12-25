//! Offscreen OpenGL FBO + tekstur 2D untuk menampilkan video mini mengambang (PiP)
//! di atas halaman Slint menggunakan `BorrowedOpenGLTextureBuilder` (disetujui pengguna).

#[allow(unsafe_code)]
mod gl_ops {
    use std::num::NonZeroU32;

    use glow::HasContext;
    use slint::{BorrowedOpenGLTextureBuilder, BorrowedOpenGLTextureOrigin, GraphicsAPI, Image};

    pub struct SavedGlState {
        prev_fbo: i32,
        viewport: [i32; 4],
        active_texture: i32,
        texture_2d: i32,
    }

    pub struct PipFboPair {
        buffers: [PipFbo; 2],
        next_write: usize,
    }

    impl PipFboPair {
        pub fn init(api: &GraphicsAPI<'_>, width: u32, height: u32) -> Option<Self> {
            let first = PipFbo::init(api, width, height)?;
            let Some(second) = PipFbo::init(api, width, height) else {
                let mut f = first;
                f.teardown();
                return None;
            };
            Some(Self {
                buffers: [first, second],
                next_write: 0,
            })
        }

        #[must_use]
        pub fn write_target(&self) -> &PipFbo {
            &self.buffers[self.next_write]
        }

        #[must_use]
        pub fn present_written(&mut self) -> Image {
            let img = self.buffers[self.next_write].image();
            self.next_write ^= 1;
            img
        }

        pub fn teardown(&mut self) {
            for buf in &mut self.buffers {
                buf.teardown();
            }
        }
    }

    pub struct PipFbo {
        gl: glow::Context,
        fbo: Option<glow::NativeFramebuffer>,
        texture: Option<glow::NativeTexture>,
        width: u32,
        height: u32,
        image: Image,
    }

    impl PipFbo {
        /// Mengalokasikan FBO + tekstur RGBA8 offscreen pada konteks OpenGL aktif milik Slint.
        pub fn init(api: &GraphicsAPI<'_>, width: u32, height: u32) -> Option<Self> {
            let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
                return None;
            };
            if width == 0 || height == 0 {
                return None;
            }

            // SAFETY: `get_proc_address` valid selama callback `RenderingSetup` Slint dan konteks OpenGL sedang aktif.
            let gl = unsafe { glow::Context::from_loader_function_cstr(|s| get_proc_address(s)) };

            // SAFETY: Pemanggilan GL berikut berjalan pada thread & konteks OpenGL aktif milik jendela Slint;
            // binding lama disimpan lalu dipulihkan agar state FemtoVG tidak berubah.
            unsafe {
                let prev_fbo = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
                let prev_tex = gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);

                let fbo = gl.create_framebuffer().ok()?;
                let Some(texture) = create_rgba_texture(&gl, width, height) else {
                    gl.delete_framebuffer(fbo);
                    return None;
                };

                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(texture),
                    0,
                );

                let complete =
                    gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;

                gl.bind_framebuffer(
                    glow::FRAMEBUFFER,
                    u32::try_from(prev_fbo)
                        .ok()
                        .and_then(NonZeroU32::new)
                        .map(glow::NativeFramebuffer),
                );
                gl.bind_texture(
                    glow::TEXTURE_2D,
                    u32::try_from(prev_tex)
                        .ok()
                        .and_then(NonZeroU32::new)
                        .map(glow::NativeTexture),
                );

                if !complete {
                    gl.delete_framebuffer(fbo);
                    gl.delete_texture(texture);
                    return None;
                }

                // `texture` dibuat pada konteks OpenGL Slint yang sama dan dilepas saat `RenderingTeardown`.
                let image = BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                    texture.0,
                    [width, height].into(),
                )
                .origin(BorrowedOpenGLTextureOrigin::BottomLeft)
                .build();

                Some(Self {
                    gl,
                    fbo: Some(fbo),
                    texture: Some(texture),
                    width,
                    height,
                    image,
                })
            }
        }

        #[must_use]
        pub fn fbo_id(&self) -> i32 {
            self.fbo
                .and_then(|f| i32::try_from(f.0.get()).ok())
                .unwrap_or(0)
        }

        #[must_use]
        pub const fn width(&self) -> u32 {
            self.width
        }

        #[must_use]
        pub const fn height(&self) -> u32 {
            self.height
        }

        #[must_use]
        pub fn image(&self) -> Image {
            self.image.clone()
        }

        #[must_use]
        pub fn save_gl_state(&self) -> SavedGlState {
            let mut viewport = [0i32; 4];
            // SAFETY: Konteks OpenGL Slint sedang aktif pada callback `BeforeRendering`.
            unsafe {
                self.gl
                    .get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
                let prev_fbo = self.gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
                let active_texture = self.gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
                let texture_2d = self.gl.get_parameter_i32(glow::TEXTURE_BINDING_2D);
                SavedGlState {
                    prev_fbo,
                    viewport,
                    active_texture,
                    texture_2d,
                }
            }
        }

        pub fn restore_gl_state(&self, saved: SavedGlState) {
            // SAFETY: Memastikan render FBO selesai ter-flush lalu memulihkan state GL FemtoVG.
            unsafe {
                self.gl.flush();
                self.gl.bind_framebuffer(
                    glow::FRAMEBUFFER,
                    u32::try_from(saved.prev_fbo)
                        .ok()
                        .and_then(NonZeroU32::new)
                        .map(glow::NativeFramebuffer),
                );
                self.gl.viewport(
                    saved.viewport[0],
                    saved.viewport[1],
                    saved.viewport[2],
                    saved.viewport[3],
                );
                self.gl
                    .active_texture(u32::try_from(saved.active_texture).unwrap_or(glow::TEXTURE0));
                self.gl.bind_texture(
                    glow::TEXTURE_2D,
                    u32::try_from(saved.texture_2d)
                        .ok()
                        .and_then(NonZeroU32::new)
                        .map(glow::NativeTexture),
                );
            }
        }

        pub fn teardown(&mut self) {
            // SAFETY: Dipanggil saat `RenderingTeardown` ketika konteks OpenGL masih aktif.
            unsafe {
                if let Some(fbo) = self.fbo.take() {
                    self.gl.delete_framebuffer(fbo);
                }
                if let Some(tex) = self.texture.take() {
                    self.gl.delete_texture(tex);
                }
            }
        }
    }

    // SAFETY: Dipanggil dari `PipFbo::init` dengan konteks OpenGL Slint aktif dan ukuran non-nol.
    unsafe fn create_rgba_texture(
        gl: &glow::Context,
        width: u32,
        height: u32,
    ) -> Option<glow::Texture> {
        unsafe {
            let texture = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            Some(texture)
        }
    }
}

pub use gl_ops::PipFboPair;
