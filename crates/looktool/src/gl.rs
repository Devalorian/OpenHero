//! The tool's own 3D view: a small OpenGL renderer that draws a [`Scene`]
//! into an offscreen buffer and copies it into the egui region it is given.
//!
//! It is not the viewer and needs nothing from it: the window has one GL
//! context, which egui already owns, and a paint callback draws into it.
//! The mesh is drawn from the same resolved material the viewer builds its
//! standard material from: the colour map, the unpacked rotation map as a
//! normal map, the gloss map as roughness, and the material's alpha test,
//! two-sidedness and unlit flag. Two lights and a steady ambient shade it,
//! so a piece is drawn in the same colours in both windows.
//!
//! Everything the renderer creates lives behind one lock, because the
//! window builds a scene on one thread and the callback draws on the GL
//! thread. Nothing from the install is stored.

use std::sync::{Arc, Mutex, MutexGuard};

use eframe::egui::{self, PaintCallbackInfo};
use egui_glow::glow::HasContext as _;
use egui_glow::{CallbackFn, Painter, glow};

use crate::scene::Scene;

/// How far the camera has been turned and zoomed around the look's middle.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            yaw: 0.55,
            pitch: 0.10,
            distance: 2.6,
            target: [0.0, 0.9, 0.0],
        }
    }
}

impl Camera {
    /// A camera that looks at the whole scene from a little to one side.
    pub fn fit(&mut self, centre: [f32; 3], radius: f32) {
        self.target = centre;
        self.distance = radius * 3.2 + 0.25;
        self.yaw = 0.55;
        self.pitch = 0.10;
    }

    /// Where the camera stands.
    pub fn eye(&self) -> [f32; 3] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        [
            self.target[0] + self.distance * cos_pitch * sin_yaw,
            self.target[1] + self.distance * sin_pitch,
            self.target[2] + self.distance * cos_pitch * cos_yaw,
        ]
    }

    /// Turns the camera: a drag across the window turns it, a drag up or
    /// down tilts it as far as straight above and straight below.
    pub fn turn(&mut self, across: f32, down: f32) {
        self.yaw -= across * 0.01;
        self.pitch = (self.pitch + down * 0.01).clamp(-1.5, 1.5);
    }

    /// Moves the camera in or out by a factor below or above one.
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.1, 200.0);
    }

    /// How close and how far the view reaches: the whole look stays inside
    /// it whatever the camera's distance, and a look the camera is close to
    /// does not lose its far side to the near plane.
    fn view(&self) -> Mat4 {
        look_at(self.eye(), self.target, [0.0, 1.0, 0.0])
    }
}

/// The tool's preview, shared with the paint callback.
#[derive(Clone)]
pub struct Preview {
    inner: Arc<Mutex<Inner>>,
}

impl Default for Preview {
    fn default() -> Self {
        Self::new()
    }
}

impl Preview {
    pub fn new() -> Self {
        Preview {
            inner: Arc::new(Mutex::new(Inner::default())),
        }
    }

    /// Hands the renderer a look to draw, and points the camera at it.
    /// The scene is uploaded by the next frame that paints.
    pub fn set_scene(&self, scene: Scene) {
        let mut inner = lock(&self.inner);
        inner.camera.fit(scene.centre(), scene.radius());
        inner.fit = Some((scene.centre(), scene.radius()));
        inner.notes = scene.notes.clone();
        inner.pending = Some(scene);
    }

    /// Puts the camera back where it started.
    pub fn reset_view(&self) {
        let mut inner = lock(&self.inner);
        if let Some((centre, radius)) = inner.fit {
            inner.camera.fit(centre, radius);
        }
    }

    pub fn turn(&self, across: f32, down: f32) {
        lock(&self.inner).camera.turn(across, down);
    }

    pub fn zoom(&self, factor: f32) {
        lock(&self.inner).camera.zoom(factor);
    }

    /// Slots the last scene could not draw, and why.
    pub fn notes(&self) -> Vec<String> {
        lock(&self.inner).notes.clone()
    }

    /// What went wrong with the renderer, if anything has.
    pub fn error(&self) -> Option<String> {
        lock(&self.inner).error.clone()
    }

    /// The egui callback that draws the look into `rect`.
    pub fn callback(&self, rect: egui::Rect) -> egui::PaintCallback {
        let inner = self.inner.clone();
        egui::PaintCallback {
            rect,
            callback: Arc::new(CallbackFn::new(
                move |info: PaintCallbackInfo, painter: &Painter| {
                    lock(&inner).paint(painter, &info);
                },
            )),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Draws a view of `preview` at `size`, and answers how the mouse used it:
/// drag turns the camera, the wheel moves it in and out, and a double click
/// puts it back.
pub fn show(ui: &mut egui::Ui, preview: &Preview, size: egui::Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    if response.dragged() {
        let delta = response.drag_delta();
        preview.turn(delta.x, delta.y);
    }
    if response.double_clicked() {
        preview.reset_view();
    }
    if response.hovered() {
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if scroll != 0.0 {
            preview.zoom(1.0 - scroll * 0.002);
        }
    }
    ui.painter().add(preview.callback(rect));
    response
}

/// The renderer's own state: the camera, the scene waiting to be uploaded,
/// and every GL object it has made.
#[derive(Default)]
struct Inner {
    camera: Camera,
    /// The middle and size of the last look, so the view can be put back.
    fit: Option<([f32; 3], f32)>,
    pending: Option<Scene>,
    notes: Vec<String>,
    parts: Vec<Part>,
    programs: Option<Programs>,
    frame: Option<Frame>,
    error: Option<String>,
}

impl Inner {
    fn paint(&mut self, painter: &Painter, info: &PaintCallbackInfo) {
        let gl = painter.gl();
        let viewport = info.viewport_in_pixels();
        let (width, height) = (viewport.width_px, viewport.height_px);
        let region = (viewport.left_px, viewport.from_bottom_px, width, height);
        if width <= 0 || height <= 0 {
            return;
        }
        unsafe {
            if self.programs.is_none() {
                // What the window got made of, once: a wrong display path
                // shows up here before it shows in the picture.
                if std::env::var_os("OPENHERO_GL_TRACE").is_some() {
                    let version = gl.version();
                    let renderer = gl.get_parameter_string(glow::RENDERER);
                    eprintln!(
                        "preview: GL {} (embedded {}), {renderer}",
                        version.major * 10 + version.minor,
                        version.is_embedded
                    );
                }
                match Programs::new(gl) {
                    Ok(programs) => self.programs = Some(programs),
                    Err(e) => return self.fail(e),
                }
            }
            if let Some(scene) = self.pending.take()
                && let Err(e) = self.upload(gl, scene)
            {
                return self.fail(e);
            }
            if let Err(e) = self.frame(gl, width, height) {
                return self.fail(e);
            }
            let Some(frame) = self.frame.as_ref() else {
                return;
            };
            let Some(programs) = self.programs.as_ref() else {
                return;
            };
            self.draw(gl, programs, frame);
            self.blit(gl, programs, frame, region);
        }
    }

    /// Keeps what went wrong, and says it once on the terminal too, so a
    /// window that draws nothing can be looked into.
    fn fail(&mut self, error: String) {
        if self.error.as_deref() != Some(error.as_str()) {
            eprintln!("preview: {error}");
        }
        self.error = Some(error);
    }

    /// Replaces what is uploaded with `scene`'s pieces.
    unsafe fn upload(&mut self, gl: &glow::Context, scene: Scene) -> Result<(), String> {
        unsafe {
            for part in self.parts.drain(..) {
                part.delete(gl);
            }
            for piece in scene.pieces {
                self.parts.push(Part::new(gl, &piece)?);
            }
        }
        Ok(())
    }

    /// The offscreen buffer, made again when the window changes size.
    unsafe fn frame(&mut self, gl: &glow::Context, width: i32, height: i32) -> Result<(), String> {
        let current = self
            .frame
            .as_ref()
            .is_some_and(|frame| frame.width == width && frame.height == height);
        if current {
            return Ok(());
        }
        if std::env::var_os("OPENHERO_GL_TRACE").is_some() {
            eprintln!("preview: panel {width}x{height} px");
        }
        unsafe {
            if let Some(old) = self.frame.take() {
                old.delete(gl);
            }
            self.frame = Some(Frame::new(gl, width, height)?);
        }
        Ok(())
    }

    /// Draws every piece into the offscreen buffer.
    unsafe fn draw(&self, gl: &glow::Context, programs: &Programs, frame: &Frame) {
        let view = self.camera.view();
        let aspect = frame.width as f32 / frame.height.max(1) as f32;
        let projection = perspective(0.8, aspect, 0.02, 500.0);
        let mvp = multiply(&projection, &view);
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame.fbo));
            // egui clips its own drawing with the scissor test, and that
            // clip is in window pixels: it means nothing in this buffer.
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, frame.width, frame.height);
            gl.clear_color(0.13, 0.14, 0.16, 1.0);
            gl.clear_depth_f32(1.0);
            gl.depth_mask(true);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            if self.parts.is_empty() {
                return;
            }
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.front_face(glow::CCW);
            gl.use_program(Some(programs.mesh));
            gl.uniform_matrix_4_f32_slice(programs.u_mvp.as_ref(), false, &mvp);
            let has_texture = &programs.u_has_texture;
            let has_normal = &programs.u_has_normal;
            let has_roughness = &programs.u_has_roughness;
            let unlit = &programs.u_unlit;
            let cut = &programs.u_cut;
            let eye = self.camera.eye();
            gl.uniform_3_f32(programs.u_eye.as_ref(), eye[0], eye[1], eye[2]);
            gl.uniform_1_i32(programs.u_texture.as_ref(), 0);
            gl.uniform_1_i32(programs.u_normal.as_ref(), 1);
            gl.uniform_1_i32(programs.u_roughness.as_ref(), 2);
            gl.active_texture(glow::TEXTURE0);
            // Solid pieces first, then the see-through ones. A blended
            // piece does not write depth, so anything drawn after it would
            // cut through it; drawing them last keeps a robe's lining and
            // a hair's strands behind what stands in front of them.
            for blended in [false, true] {
                for part in self.parts.iter().filter(|part| part.blended == blended) {
                    if part.two_sided {
                        gl.disable(glow::CULL_FACE);
                    } else {
                        gl.enable(glow::CULL_FACE);
                        gl.cull_face(glow::BACK);
                    }
                    if blended {
                        gl.enable(glow::BLEND);
                        gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                        gl.depth_mask(false);
                    } else {
                        gl.disable(glow::BLEND);
                        gl.depth_mask(true);
                    }
                    // A face, its hair or a paint lies on another
                    // piece's surface. Pulled a little towards the camera,
                    // it wins that shared depth every frame instead of
                    // fighting it as the look turns.
                    if part.overlay {
                        gl.enable(glow::POLYGON_OFFSET_FILL);
                        gl.polygon_offset(-1.0, -2.0);
                    } else {
                        gl.disable(glow::POLYGON_OFFSET_FILL);
                    }
                    gl.uniform_1_i32(has_texture.as_ref(), i32::from(part.texture.is_some()));
                    gl.uniform_1_i32(has_normal.as_ref(), i32::from(part.normal.is_some()));
                    gl.uniform_1_i32(has_roughness.as_ref(), i32::from(part.roughness.is_some()));
                    gl.uniform_1_i32(unlit.as_ref(), i32::from(part.unlit));
                    gl.uniform_1_f32(cut.as_ref(), part.cut.unwrap_or(0.0));
                    gl.bind_texture(glow::TEXTURE_2D, part.texture);
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, part.normal);
                    gl.active_texture(glow::TEXTURE2);
                    gl.bind_texture(glow::TEXTURE_2D, part.roughness);
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_vertex_array(Some(part.vao));
                    gl.draw_elements(glow::TRIANGLES, part.count, glow::UNSIGNED_INT, 0);
                }
            }
            gl.disable(glow::BLEND);
            gl.disable(glow::POLYGON_OFFSET_FILL);
            gl.depth_mask(true);
        }
    }

    /// Copies the offscreen buffer into the egui region the callback was
    /// given, with no depth, blending or culling left to skew it.
    unsafe fn blit(
        &self,
        gl: &glow::Context,
        programs: &Programs,
        frame: &Frame,
        region: (i32, i32, i32, i32),
    ) {
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.enable(glow::SCISSOR_TEST);
            gl.viewport(region.0, region.1, region.2, region.3);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.use_program(Some(programs.blit));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(frame.colour));
            gl.uniform_1_i32(programs.u_image.as_ref(), 0);
            gl.bind_vertex_array(Some(programs.quad));
            gl.draw_arrays(glow::TRIANGLES, 0, 6);
        }
    }
}

/// One slot's uploaded mesh, and how to draw it.
struct Part {
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    count: i32,
    texture: Option<glow::Texture>,
    /// The rotation map unpacked, read as numbers rather than as colour.
    normal: Option<glow::Texture>,
    /// The gloss map as roughness, read as numbers too.
    roughness: Option<glow::Texture>,
    cut: Option<f32>,
    blended: bool,
    two_sided: bool,
    /// An `EmissiveOnly` material, drawn unlit.
    unlit: bool,
    /// Drawn a hair's breadth in front of whatever it lies on.
    overlay: bool,
}

impl Part {
    /// Uploads one piece: its interleaved vertices and its indices, and the
    /// colour map it samples.
    unsafe fn new(gl: &glow::Context, piece: &crate::scene::Piece) -> Result<Self, String> {
        let vertices = piece.positions.len() / 3;
        let mut data = Vec::with_capacity(vertices * 8);
        for vertex in 0..vertices {
            for at in 0..3 {
                data.push(piece.positions[vertex * 3 + at]);
            }
            for at in 0..3 {
                data.push(piece.normals.get(vertex * 3 + at).copied().unwrap_or(0.0));
            }
            data.push(piece.uvs.get(vertex * 2).copied().unwrap_or(0.0));
            data.push(piece.uvs.get(vertex * 2 + 1).copied().unwrap_or(0.0));
        }
        let (vao, vbo, ebo) = unsafe {
            let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let vbo = gl.create_buffer().map_err(|e| e.to_string())?;
            let ebo = gl.create_buffer().map_err(|e| e.to_string())?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, floats(&data), glow::STATIC_DRAW);
            let stride = 8 * std::mem::size_of::<f32>() as i32;
            for (at, size, offset) in [(0, 3, 0), (1, 3, 12), (2, 2, 24)] {
                gl.enable_vertex_attrib_array(at);
                gl.vertex_attrib_pointer_f32(at, size, glow::FLOAT, false, stride, offset);
            }
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                integers(&piece.indices),
                glow::STATIC_DRAW,
            );
            gl.bind_vertex_array(None);
            (vao, vbo, ebo)
        };
        let texture = match &piece.look.texture {
            Some(texture) => Some(unsafe { upload_texture(gl, texture, false)? }),
            None => None,
        };
        let normal = match &piece.look.normal {
            Some(texture) => Some(unsafe { upload_texture(gl, texture, true)? }),
            None => None,
        };
        let roughness = match &piece.look.roughness {
            Some(texture) => Some(unsafe { upload_texture(gl, texture, true)? }),
            None => None,
        };
        Ok(Part {
            vao,
            vbo,
            ebo,
            count: piece.indices.len() as i32,
            texture,
            normal,
            roughness,
            cut: piece.look.cut,
            blended: piece.look.blended,
            two_sided: piece.look.two_sided,
            unlit: piece.look.unlit,
            overlay: piece.overlay,
        })
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            gl.delete_buffer(self.ebo);
            for texture in [self.texture, self.normal, self.roughness]
                .into_iter()
                .flatten()
            {
                gl.delete_texture(texture);
            }
        }
    }
}

/// A map as a texture, repeated where a mesh's coordinates run past one. A
/// colour map is sRGB, so the lighting happens in linear light; a map the
/// shader reads as numbers (a normal, a roughness) is linear and must not be
/// decoded.
unsafe fn upload_texture(
    gl: &glow::Context,
    texture: &crate::scene::Texture,
    linear: bool,
) -> Result<glow::Texture, String> {
    unsafe {
        let handle = gl.create_texture().map_err(|e| e.to_string())?;
        gl.bind_texture(glow::TEXTURE_2D, Some(handle));
        let internal = if linear {
            glow::RGBA8 as i32
        } else {
            glow::SRGB8_ALPHA8 as i32
        };
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            internal,
            texture.width as i32,
            texture.height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&texture.rgba)),
        );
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
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
        Ok(handle)
    }
}

/// The offscreen buffer the look is drawn into: a colour texture and a
/// depth buffer of the region's own size.
struct Frame {
    fbo: glow::Framebuffer,
    colour: glow::Texture,
    depth: glow::Renderbuffer,
    width: i32,
    height: i32,
}

impl Frame {
    unsafe fn new(gl: &glow::Context, width: i32, height: i32) -> Result<Self, String> {
        unsafe {
            let fbo = gl.create_framebuffer().map_err(|e| e.to_string())?;
            let colour = gl.create_texture().map_err(|e| e.to_string())?;
            gl.bind_texture(glow::TEXTURE_2D, Some(colour));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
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
            let depth = gl.create_renderbuffer().map_err(|e| e.to_string())?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, width, height);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(colour),
                0,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(colour);
                gl.delete_renderbuffer(depth);
                return Err(format!(
                    "the preview's offscreen buffer is not complete ({status:#x})"
                ));
            }
            Ok(Frame {
                fbo,
                colour,
                depth,
                width,
                height,
            })
        }
    }

    unsafe fn delete(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.colour);
            gl.delete_renderbuffer(self.depth);
        }
    }
}

/// The two shader programs, and the quad the offscreen buffer is copied
/// with.
struct Programs {
    mesh: glow::Program,
    blit: glow::Program,
    quad: glow::VertexArray,
    /// The quad's own vertices, held so the buffer outlives the array that
    /// reads it.
    _quad_vbo: glow::Buffer,
    u_mvp: Option<glow::UniformLocation>,
    u_has_texture: Option<glow::UniformLocation>,
    u_has_normal: Option<glow::UniformLocation>,
    u_has_roughness: Option<glow::UniformLocation>,
    u_unlit: Option<glow::UniformLocation>,
    u_cut: Option<glow::UniformLocation>,
    u_texture: Option<glow::UniformLocation>,
    u_normal: Option<glow::UniformLocation>,
    u_roughness: Option<glow::UniformLocation>,
    u_eye: Option<glow::UniformLocation>,
    u_image: Option<glow::UniformLocation>,
}

impl Programs {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let mesh = program(gl, MESH_VERTEX, MESH_FRAGMENT)?;
            let blit = program(gl, BLIT_VERTEX, BLIT_FRAGMENT)?;
            let u_mvp = gl.get_uniform_location(mesh, "u_mvp");
            let u_has_texture = gl.get_uniform_location(mesh, "u_has_texture");
            let u_has_normal = gl.get_uniform_location(mesh, "u_has_normal");
            let u_has_roughness = gl.get_uniform_location(mesh, "u_has_roughness");
            let u_unlit = gl.get_uniform_location(mesh, "u_unlit");
            let u_cut = gl.get_uniform_location(mesh, "u_cut");
            let u_texture = gl.get_uniform_location(mesh, "u_texture");
            let u_normal = gl.get_uniform_location(mesh, "u_normal");
            let u_roughness = gl.get_uniform_location(mesh, "u_roughness");
            let u_eye = gl.get_uniform_location(mesh, "u_eye");
            let u_image = gl.get_uniform_location(blit, "u_image");
            let quad = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let quad_vbo = gl.create_buffer().map_err(|e| e.to_string())?;
            gl.bind_vertex_array(Some(quad));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, floats(&QUAD), glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            gl.bind_vertex_array(None);
            Ok(Programs {
                mesh,
                blit,
                quad,
                _quad_vbo: quad_vbo,
                u_mvp,
                u_has_texture,
                u_has_normal,
                u_has_roughness,
                u_unlit,
                u_cut,
                u_texture,
                u_normal,
                u_roughness,
                u_eye,
                u_image,
            })
        }
    }
}

/// The six corners of a quad that covers the whole viewport.
const QUAD: [f32; 12] = [
    -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
];

/// The version line a shader needs: the desktop GL here, or GLES where the
/// window runs on it.
fn header(gl: &glow::Context) -> &'static str {
    if gl.version().is_embedded {
        "#version 300 es\nprecision mediump float;\n"
    } else {
        "#version 330 core\n"
    }
}

const MESH_VERTEX: &str = r#"
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec3 a_normal;
layout(location = 2) in vec2 a_uv;
uniform mat4 u_mvp;
out vec3 v_normal;
out vec3 v_position;
out vec2 v_uv;
void main() {
    v_normal = a_normal;
    v_position = a_position;
    v_uv = a_uv;
    gl_Position = u_mvp * vec4(a_position, 1.0);
}
"#;

const MESH_FRAGMENT: &str = r#"
in vec3 v_normal;
in vec3 v_position;
in vec2 v_uv;
uniform sampler2D u_texture;
uniform sampler2D u_normal;
uniform sampler2D u_roughness;
uniform int u_has_texture;
uniform int u_has_normal;
uniform int u_has_roughness;
uniform int u_unlit;
uniform float u_cut;
uniform vec3 u_eye;
out vec4 out_colour;

// The meshes carry no tangent, so the normal map's frame is built from the
// screen derivatives of the position and the texture coordinate.
vec3 tangent_normal(vec3 n, vec2 uv, vec3 sample) {
    vec3 dp1 = dFdx(v_position);
    vec3 dp2 = dFdy(v_position);
    vec2 duv1 = dFdx(uv);
    vec2 duv2 = dFdy(uv);
    vec3 dp2perp = cross(dp2, n);
    vec3 dp1perp = cross(n, dp1);
    vec3 t = dp2perp * duv1.x + dp1perp * duv2.x;
    vec3 b = dp2perp * duv1.y + dp1perp * duv2.y;
    float scale = inversesqrt(max(dot(t, t), dot(b, b)) + 1e-12);
    return normalize(mat3(t * scale, b * scale, n) * sample);
}

// Two lights and a steady ambient, shaded the way the viewer's standard
// material shades: a Lambert term for the colour and one GGX lobe for the
// sheen the roughness map asks for.
vec3 lit(vec3 albedo, vec3 n, vec3 v, float roughness) {
    vec3 key = normalize(vec3(0.45, 0.80, 0.55));
    vec3 fill = normalize(vec3(-0.60, 0.25, -0.35));
    float a = max(roughness * roughness, 0.002);
    float f0 = 0.04;
    vec3 out_ = vec3(0.0);
    for (int i = 0; i < 2; ++i) {
        vec3 l = i == 0 ? key : fill;
        float intensity = i == 0 ? 1.15 : 0.3;
        vec3 h = normalize(l + v);
        float ndl = max(dot(n, l), 0.0);
        if (ndl <= 0.0) {
            continue;
        }
        float ndv = max(dot(n, v), 1e-4);
        float ndh = max(dot(n, h), 0.0);
        float d = a * a / (3.14159 * pow(ndh * ndh * (a * a - 1.0) + 1.0, 2.0));
        float k = a * 0.5;
        float g = (ndl / (ndl * (1.0 - k) + k)) * (ndv / (ndv * (1.0 - k) + k));
        float fresnel = f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
        vec3 spec = vec3(d * g * fresnel / (4.0 * ndl * ndv + 1e-4));
        out_ += intensity * ndl * (albedo / 3.14159 + spec);
    }
    return vec3(0.55) * albedo + out_;
}

void main() {
    vec4 texel = u_has_texture == 1
        ? texture(u_texture, v_uv)
        : vec4(0.62, 0.60, 0.57, 1.0);
    if (u_cut > 0.0 && texel.a < u_cut) {
        discard;
    }
    // A colour map's texture is sRGB, so the sampler has already turned
    // these bytes into linear light. Decoding them again here darkened
    // every colour by a whole extra gamma step and pulled the warm ones
    // towards red.
    vec3 albedo = max(texel.rgb, 0.0);
    vec3 normal = normalize(v_normal);
    if (!gl_FrontFacing) {
        normal = -normal;
    }
    if (u_has_normal == 1) {
        vec3 sample = texture(u_normal, v_uv).rgb * 2.0 - 1.0;
        normal = tangent_normal(normal, v_uv, sample);
    }
    // Bevy reads a standard material's roughness from the green channel of
    // its metallic-roughness map, which is how these maps are made.
    float roughness = u_has_roughness == 1 ? texture(u_roughness, v_uv).g : 0.8;
    vec3 eye = u_eye - v_position;
    vec3 view = dot(eye, eye) <= 1e-8 ? vec3(0.0, 0.0, 1.0) : normalize(eye);
    vec3 colour = u_unlit == 1 ? albedo : lit(albedo, normal, view, roughness);
    out_colour = vec4(pow(clamp(colour, 0.0, 1.0), vec3(1.0 / 2.2)), texel.a);
}
"#;

const BLIT_VERTEX: &str = r#"
layout(location = 0) in vec2 a_position;
out vec2 v_uv;
void main() {
    v_uv = a_position * 0.5 + 0.5;
    gl_Position = vec4(a_position, 0.0, 1.0);
}
"#;

const BLIT_FRAGMENT: &str = r#"
in vec2 v_uv;
uniform sampler2D u_image;
out vec4 out_colour;
void main() {
    // The quad's own coordinates already run the same way as the texture:
    // its top is the offscreen buffer's top row.
    out_colour = texture(u_image, v_uv);
}
"#;

/// One shader program from its two sources, with the compiler's own words
/// when it will not build.
unsafe fn program(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, String> {
    unsafe {
        let head = header(gl);
        let handle = gl.create_program().map_err(|e| e.to_string())?;
        let mut shaders = Vec::new();
        for (kind, body) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind).map_err(|e| e.to_string())?;
            gl.shader_source(shader, &format!("{head}{body}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                return Err(format!("the preview's shader will not compile: {log}"));
            }
            gl.attach_shader(handle, shader);
            shaders.push(shader);
        }
        gl.link_program(handle);
        for shader in shaders {
            gl.detach_shader(handle, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(handle) {
            let log = gl.get_program_info_log(handle);
            gl.delete_program(handle);
            return Err(format!("the preview's program will not link: {log}"));
        }
        Ok(handle)
    }
}

/// Four floats a matrix, column by column, as OpenGL takes them.
type Mat4 = [f32; 16];

/// A perspective view: `fov` in radians, the window's aspect, and the near
/// and far planes in metres.
fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect.max(0.0001);
    m[5] = f;
    m[10] = (far + near) / (near - far);
    m[11] = -1.0;
    m[14] = (2.0 * far * near) / (near - far);
    m
}

/// A view from `eye` towards `centre`, `up` pointing up.
fn look_at(eye: [f32; 3], centre: [f32; 3], up: [f32; 3]) -> Mat4 {
    let forward = normalize(sub(centre, eye));
    let right = normalize(cross(forward, up));
    let upright = cross(right, forward);
    [
        right[0],
        upright[0],
        -forward[0],
        0.0,
        right[1],
        upright[1],
        -forward[1],
        0.0,
        right[2],
        upright[2],
        -forward[2],
        0.0,
        -dot(right, eye),
        -dot(upright, eye),
        dot(forward, eye),
        1.0,
    ]
}

fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for column in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for at in 0..4 {
                sum += a[at * 4 + row] * b[column * 4 + at];
            }
            out[column * 4 + row] = sum;
        }
    }
    out
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length <= f32::EPSILON {
        return [0.0, 0.0, 1.0];
    }
    [v[0] / length, v[1] / length, v[2] / length]
}

/// The bytes of a list of floats, for OpenGL.
fn floats(values: &[f32]) -> &[u8] {
    // A float is four bytes and a byte slice may hold any of them.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

/// The bytes of a list of numbers, for OpenGL.
fn integers(values: &[u32]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(mvp: &Mat4, point: [f32; 3]) -> [f32; 3] {
        let v = [point[0], point[1], point[2], 1.0];
        let mut out = [0.0; 4];
        for row in 0..4 {
            for at in 0..4 {
                out[row] += mvp[at * 4 + row] * v[at];
            }
        }
        [out[0] / out[3], out[1] / out[3], out[2] / out[3]]
    }

    #[test]
    fn the_point_the_camera_looks_at_lands_in_the_middle_of_the_view() {
        let camera = Camera {
            yaw: 0.0,
            pitch: 0.0,
            distance: 3.0,
            target: [0.0, 1.0, 0.0],
        };
        let view = camera.view();
        let projection = perspective(0.8, 1.5, 0.02, 100.0);
        let mvp = multiply(&projection, &view);
        let middle = project(&mvp, [0.0, 1.0, 0.0]);
        assert!(middle[0].abs() < 1e-5, "{middle:?}");
        assert!(middle[1].abs() < 1e-5, "{middle:?}");
        assert!(middle[2] > -1.0 && middle[2] < 1.0, "{middle:?}");
    }

    #[test]
    fn a_look_beside_the_middle_projects_to_one_side() {
        let camera = Camera {
            yaw: 0.0,
            pitch: 0.0,
            distance: 3.0,
            target: [0.0, 1.0, 0.0],
        };
        let projection = perspective(0.8, 1.0, 0.02, 100.0);
        let mvp = multiply(&projection, &camera.view());
        let right = project(&mvp, [1.0, 1.0, 0.0]);
        assert!(right[0] > 0.1, "{right:?}");
        assert!(right[1].abs() < 1e-5, "{right:?}");
    }

    #[test]
    fn a_point_behind_the_camera_is_not_in_the_view() {
        let camera = Camera {
            yaw: 0.0,
            pitch: 0.0,
            distance: 3.0,
            target: [0.0, 1.0, 0.0],
        };
        let projection = perspective(0.8, 1.0, 0.02, 100.0);
        let mvp = multiply(&projection, &camera.view());
        let behind = project(&mvp, [0.0, 1.0, 4.0]);
        assert!(behind[2] > 1.0, "{behind:?}");
    }

    #[test]
    fn fitting_the_camera_puts_the_whole_look_in_front_of_it() {
        let mut camera = Camera::default();
        camera.fit([0.0, 0.9, 0.0], 0.5);
        let eye = camera.eye();
        let distance = dot(sub(eye, [0.0, 0.9, 0.0]), sub(eye, [0.0, 0.9, 0.0])).sqrt();
        assert!(distance > 0.5, "{distance}");
        assert!(distance < 5.0, "{distance}");
    }

    #[test]
    fn turning_and_zooming_stay_inside_their_limits() {
        let mut camera = Camera::default();
        camera.turn(0.0, 100_000.0);
        assert!(camera.pitch <= 1.5);
        camera.turn(0.0, -100_000.0);
        assert!(camera.pitch >= -1.5);
        camera.zoom(0.000001);
        assert!(camera.distance >= 0.1);
        camera.zoom(1_000_000.0);
        assert!(camera.distance <= 200.0);
    }

    #[test]
    fn a_quad_copies_the_whole_buffer() {
        assert_eq!(QUAD.len(), 12);
        assert!(QUAD.iter().any(|x| *x < 0.0) && QUAD.iter().any(|x| *x > 0.0));
    }
}
