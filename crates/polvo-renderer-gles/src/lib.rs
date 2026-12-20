//! Backend OpenGL ES 2.0 — EGL + GLES2.
//!
//! Um único programa de shaders cobre todas as primitivas da cena
//! (ver `shaders.rs`); os quads são agrupados por modo/textura e
//! enviados num único VBO por quadro (ver `batch.rs`); os glifos vão
//! para um atlas de alfa (ver `atlas.rs`).
//!
//! Regras do backend:
//!
//! * Só OpenGL ES 2.0 / GLSL ES 1.00 — nada de GL3 (alvo: Ironlake,
//!   OpenGL 2.1). O teste de shaders garante isso por inspeção.
//! * `libEGL` é carregada por **dlopen** (`khronos-egl` com feature
//!   `dynamic`): sem EGL no sistema, a construção falha limpo com
//!   `Error::Renderer` e o shell usa o backend por software.
//! * Vsync: `eglSwapInterval(1)`; o compositor decide o resto.
//! * Sombra no GLES é uma aproximação por camadas (4 retângulos
//!   concêntricos com alfa decrescente), não blur real — o software
//!   faz box blur. Ver ADR 0007.
//! * **Limite honesto (Fase 3):** neste host não há GPU
//!   (`/dev/dri` inexistente), então `new()`/`new_from_wayland()`
//!   falham aqui na inicialização do EGL. O que está provado aqui é
//!   compilação, linkagem, os módulos puros (batch/atlas/shaders) e
//!   a falha limpa sem GPU. Desenhar numa superfície real só será
//!   provado na ISO do Polvo OS / hardware com GPU.

mod atlas;
mod batch;
mod shaders;

use std::collections::HashMap;
use std::ffi::c_void;

use atlas::AtlasPacker;
use batch::{gradient_vector, GroupKey, QuadBatch, QuadSpec};
use glow::HasContext;
use khronos_egl as egl;
use polvo_core::{Error, Result};
use polvo_renderer::{
    Color, DrawCommand, FontWeight, Image, Rect, Renderer, Scene, TextAlign, TextStyle,
};
use polvo_text::{GlyphKind, TextEngine};

/// `EGL_PLATFORM_WAYLAND_KHR` (0x31D8, EGL 1.5 / extensão
/// `EGL_KHR_platform_wayland`). O khronos-egl não exporta a
/// constante; definida aqui com o valor da especificação Khronos.
const EGL_PLATFORM_WAYLAND_KHR: egl::Enum = 0x31D8;

/// Tamanho do atlas de glifos (textura quadrada, px).
const ATLAS_SIZE: u32 = 512;

/// Quantas texturas de imagem o cache guarda; ao estourar, limpa
/// tudo (simples, sem vazamento).
const TEXTURE_CACHE_CAP: usize = 64;

/// Camadas da sombra aproximada no GLES.
const SHADOW_LAYERS: usize = 4;

type EglInstance = egl::DynamicInstance<egl::EGL1_5>;

/// `eglSwapBuffersWithDamageKHR(display, surface, rects, n_rects)`.
/// Retorna `EGLBoolean` (1 = ok). Carregada por `get_proc_address`
/// quando a extensão existe; nunca chamada sem checar.
type SwapBuffersWithDamageFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *const egl::Int, egl::Int) -> egl::Boolean;

fn egl_err(e: egl::Error) -> Error {
    Error::Renderer(format!("EGL: {e}"))
}

fn hash_bytes(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Backend GLES2. Construção falha limpo quando não há EGL/GPU.
pub struct GlesRenderer {
    width: u32,
    height: u32,
    scale: f32,
    visible: bool,
    egl: EglInstance,
    display: egl::Display,
    surface: egl::Surface,
    context: egl::Context,
    pbuffer: bool,
    gl: glow::Context,
    program: glow::Program,
    vbo: glow::Buffer,
    textures: HashMap<u64, glow::Texture>,
    atlas_texture: glow::Texture,
    atlas: AtlasPacker,
    atlas_map: HashMap<polvo_text::CacheKey, (u32, u32, u32, u32)>,
    text_engine: TextEngine,
    batch: QuadBatch,
    /// Dano do último `draw_damaged`, em px físicos (para o swap).
    pending_damage: Vec<[egl::Int; 4]>,
    /// Buffers de trabalho de `draw_damaged`, reutilizados.
    damage_clips: Vec<Rect>,
    damage_merged: Vec<Rect>,
    damage_swap: bool,
    swap_damage_fn: Option<SwapBuffersWithDamageFn>,
}

impl GlesRenderer {
    /// Superfície offscreen (pbuffer) — para testes em máquinas com
    /// Mesa/llvmpipe e para uso sem Wayland. Neste host (sem
    /// `/dev/dri`) falha com `Error::Renderer`.
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::Renderer("GlesRenderer: dimensão zero".to_string()));
        }
        let egl = unsafe { EglInstance::load_required() }
            .map_err(|e| Error::Renderer(format!("EGL: não carregou libEGL.so.1: {e}")))?;
        let display = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
            .ok_or_else(|| Error::Renderer("EGL: get_display falhou".to_string()))?;
        Self::init(egl, display, SurfaceKind::Pbuffer, width, height, 1.0)
    }

    /// Superfície Wayland real: `wl_display` e `wl_surface` são os
    /// ponteiros brutos do `wayland-client` (`*mut wl_display` /
    /// `*mut wl_surface`). Ponteiro nulo é erro, nunca UB.
    ///
    /// # Safety
    ///
    /// Os ponteiros precisam ser um `wl_display` e um `wl_surface`
    /// válidos, vivos durante a vida do renderizador.
    pub unsafe fn new_from_wayland(
        wl_display: *mut c_void,
        wl_surface: *mut c_void,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::Renderer("GlesRenderer: dimensão zero".to_string()));
        }
        if wl_display.is_null() || wl_surface.is_null() {
            return Err(Error::Renderer(
                "GlesRenderer: ponteiro Wayland nulo".to_string(),
            ));
        }
        let egl = EglInstance::load_required()
            .map_err(|e| Error::Renderer(format!("EGL: não carregou libEGL.so.1: {e}")))?;
        let display = egl
            .get_platform_display(EGL_PLATFORM_WAYLAND_KHR, wl_display, &[])
            .map_err(egl_err)?;
        Self::init(
            egl,
            display,
            SurfaceKind::Window(wl_surface),
            width,
            height,
            scale,
        )
    }

    fn init(
        egl: EglInstance,
        display: egl::Display,
        surface_kind: SurfaceKind,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Self> {
        let (major, minor) = egl.initialize(display).map_err(egl_err)?;
        log::info!("GLES: EGL {major}.{minor} inicializado");
        egl.bind_api(egl::OPENGL_ES_API).map_err(egl_err)?;

        // Config: RGBA8, ES2, com swap preservado quando possível
        // (permite atualização parcial real). Fallback sem o bit.
        let surface_bit = match surface_kind {
            SurfaceKind::Window(_) => egl::WINDOW_BIT,
            SurfaceKind::Pbuffer => egl::PBUFFER_BIT,
        };
        let mut preserved = false;
        let config = match Self::choose_config(&egl, display, surface_bit, true) {
            Some(c) => {
                preserved = true;
                Some(c)
            }
            None => Self::choose_config(&egl, display, surface_bit, false),
        }
        .ok_or_else(|| Error::Renderer("EGL: nenhuma config RGBA8/ES2 encontrada".to_string()))?;
        if preserved {
            log::info!("GLES: swap com comportamento preservado (dano parcial ativo)");
        }

        let context = egl
            .create_context(
                display,
                config,
                None,
                &[egl::CONTEXT_CLIENT_VERSION, 2, egl::NONE],
            )
            .map_err(egl_err)?;

        let (surface, pbuffer) = match surface_kind {
            SurfaceKind::Window(ptr) => {
                let s = unsafe {
                    egl.create_platform_window_surface(display, config, ptr, &[egl::ATTRIB_NONE])
                }
                .map_err(egl_err)?;
                (s, false)
            }
            SurfaceKind::Pbuffer => {
                let s = egl
                    .create_pbuffer_surface(
                        display,
                        config,
                        &[
                            egl::WIDTH,
                            width as egl::Int,
                            egl::HEIGHT,
                            height as egl::Int,
                            egl::NONE,
                        ],
                    )
                    .map_err(egl_err)?;
                (s, true)
            }
        };

        egl.make_current(display, Some(surface), Some(surface), Some(context))
            .map_err(egl_err)?;
        if let Err(e) = egl.swap_interval(display, 1) {
            log::warn!("GLES: eglSwapInterval(1) falhou: {e} (vsync pode não valer)");
        }

        // Extensão de dano parcial (best-effort).
        let (damage_swap, swap_damage_fn) = Self::damage_support(&egl, display);

        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        };
        let program = shaders::create_program(&gl)?;
        let vbo = unsafe {
            let vbo = gl
                .create_buffer()
                .map_err(|e| Error::Renderer(format!("GLES: create_buffer falhou: {e}")))?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            vbo
        };
        unsafe {
            gl.use_program(Some(program));
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
        }

        // Atlas de glifos (alfa, 512×512, zerado).
        let atlas_texture = unsafe {
            let tex = gl.create_texture().map_err(|e| {
                Error::Renderer(format!("GLES: create_texture (atlas) falhou: {e}"))
            })?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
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
            let empty = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE) as usize];
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::ALPHA as i32,
                ATLAS_SIZE as i32,
                ATLAS_SIZE as i32,
                0,
                glow::ALPHA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&empty)),
            );
            tex
        };

        let text_engine = TextEngine::new()?;
        let mut renderer = Self {
            width,
            height,
            scale: if scale > 0.0 { scale } else { 1.0 },
            visible: true,
            egl,
            display,
            surface,
            context,
            pbuffer,
            gl,
            program,
            vbo,
            textures: HashMap::new(),
            atlas_texture,
            atlas: AtlasPacker::new(ATLAS_SIZE),
            atlas_map: HashMap::new(),
            text_engine,
            batch: QuadBatch::new(),
            pending_damage: Vec::new(),
            damage_clips: Vec::new(),
            damage_merged: Vec::new(),
            damage_swap: damage_swap && preserved,
            swap_damage_fn,
        };
        renderer.clear_transparent();
        Ok(renderer)
    }

    fn choose_config(
        egl: &EglInstance,
        display: egl::Display,
        surface_bit: egl::Int,
        preserved: bool,
    ) -> Option<egl::Config> {
        let mut surface_type = surface_bit;
        if preserved {
            surface_type |= egl::SWAP_BEHAVIOR_PRESERVED_BIT;
        }
        let attribs = [
            egl::SURFACE_TYPE,
            surface_type,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES2_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::ALPHA_SIZE,
            8,
            egl::NONE,
        ];
        egl.choose_first_config(display, &attribs).ok().flatten()
    }

    fn damage_support(
        egl: &EglInstance,
        display: egl::Display,
    ) -> (bool, Option<SwapBuffersWithDamageFn>) {
        let extensions = egl
            .query_string(Some(display), egl::EXTENSIONS)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !extensions.contains("EGL_KHR_swap_buffers_with_damage") {
            return (false, None);
        }
        let f = egl.get_proc_address("eglSwapBuffersWithDamageKHR");
        match f {
            Some(f) => {
                // `get_proc_address` devolve `fn()`; transmuta para a
                // assinatura real da extensão (ponteiros EGL opacos).
                let typed: SwapBuffersWithDamageFn = unsafe { std::mem::transmute(f) };
                (true, Some(typed))
            }
            None => (false, None),
        }
    }

    fn clear_transparent(&mut self) {
        unsafe {
            self.gl
                .viewport(0, 0, self.width as i32, self.height as i32);
            self.gl.clear_color(0.0, 0.0, 0.0, 0.0);
            self.gl
                .clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }
    }

    fn phys(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    fn phys_rect(&self, r: Rect) -> Rect {
        Rect::new(
            self.phys(r.x),
            self.phys(r.y),
            (r.width as f32 * self.scale).round() as u32,
            (r.height as f32 * self.scale).round() as u32,
        )
    }

    /// Recorta um quad contra `clip`, ajustando as UVs. O `sdf_rect`
    /// (usado pelo SDF de cantos) permanece o original.
    fn clip_quad(
        rect: Rect,
        uv: (f32, f32, f32, f32),
        clip: &Rect,
    ) -> Option<(Rect, (f32, f32, f32, f32))> {
        let area = rect.intersect(clip)?;
        if rect.width == 0 || rect.height == 0 {
            return None;
        }
        let fx0 = (area.x - rect.x) as f32 / rect.width as f32;
        let fx1 = (area.x + area.width as i32 - rect.x) as f32 / rect.width as f32;
        let fy0 = (area.y - rect.y) as f32 / rect.height as f32;
        let fy1 = (area.y + area.height as i32 - rect.y) as f32 / rect.height as f32;
        let (u0, v0, u1, v1) = uv;
        let nu = (
            u0 + (u1 - u0) * fx0,
            v0 + (v1 - v0) * fy0,
            u0 + (u1 - u0) * fx1,
            v0 + (v1 - v0) * fy1,
        );
        Some((area, nu))
    }

    /// Sobe uma imagem para a GPU (ou reusa o cache) e devolve a textura.
    fn upload_image(&mut self, image: &Image) -> Result<glow::Texture> {
        if let Some(tex) = self.textures.get(&image.id()) {
            return Ok(*tex);
        }
        if self.textures.len() >= TEXTURE_CACHE_CAP {
            log::warn!("GLES: cache de texturas cheio ({TEXTURE_CACHE_CAP}); limpando");
            for (_, tex) in self.textures.drain() {
                unsafe {
                    self.gl.delete_texture(tex);
                }
            }
        }
        // ARGB (u32) -> RGBA (bytes), com flip vertical (GL tem
        // origem no canto inferior esquerdo).
        let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
        for y in (0..image.height).rev() {
            for x in 0..image.width {
                let px = image.pixels[(y * image.width + x) as usize];
                rgba.push(((px >> 16) & 0xff) as u8);
                rgba.push(((px >> 8) & 0xff) as u8);
                rgba.push((px & 0xff) as u8);
                rgba.push(((px >> 24) & 0xff) as u8);
            }
        }
        let tex = unsafe {
            let tex = self
                .gl
                .create_texture()
                .map_err(|e| Error::Renderer(format!("GLES: create_texture falhou: {e}")))?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                image.width as i32,
                image.height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&rgba)),
            );
            tex
        };
        self.textures.insert(image.id(), tex);
        Ok(tex)
    }

    /// Garante um glifo de máscara no atlas; devolve o retângulo UV
    /// (u0, v0, u1, v1) com v0 = topo. Se o atlas encher, reseta e
    /// re-empacota (o quadro atual re-sobe os glifos).
    fn atlas_glyph(
        &mut self,
        key: polvo_text::CacheKey,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> (f32, f32, f32, f32) {
        if let Some(&(x, y, w, h)) = self.atlas_map.get(&key) {
            return self.atlas_uv(x, y, w, h);
        }
        let mut pos = self.atlas.pack(width, height);
        if pos.is_none() {
            log::warn!("GLES: atlas de glifos cheio; resetando");
            self.reset_atlas();
            pos = self.atlas.pack(width, height);
        }
        let Some((x, y)) = pos else {
            // Glifo maior que o atlas: não desenhável; devolve UV vazio.
            return (0.0, 0.0, 0.0, 0.0);
        };
        unsafe {
            self.gl
                .bind_texture(glow::TEXTURE_2D, Some(self.atlas_texture));
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                x as i32,
                y as i32,
                width as i32,
                height as i32,
                glow::ALPHA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(data)),
            );
        }
        self.atlas_map.insert(key, (x, y, width, height));
        self.atlas_uv(x, y, width, height)
    }

    fn atlas_uv(&self, x: u32, y: u32, w: u32, h: u32) -> (f32, f32, f32, f32) {
        let s = self.atlas.size() as f32;
        // v0 = topo (bitmap tem origem no topo; GL, embaixo).
        (
            x as f32 / s,
            1.0 - y as f32 / s,
            (x + w) as f32 / s,
            1.0 - (y + h) as f32 / s,
        )
    }

    fn reset_atlas(&mut self) {
        log::debug!(
            "GLES: atlas resetado (ocupação {:.1}%)",
            self.atlas.occupancy() * 100.0
        );
        self.atlas.reset();
        self.atlas_map.clear();
        unsafe {
            self.gl
                .bind_texture(glow::TEXTURE_2D, Some(self.atlas_texture));
            let empty = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE) as usize];
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::ALPHA as i32,
                ATLAS_SIZE as i32,
                ATLAS_SIZE as i32,
                0,
                glow::ALPHA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&empty)),
            );
        }
    }

    /// Traduz um comando para quads, recortado por `clip`.
    fn translate(&mut self, cmd: &DrawCommand, clip: &Rect) {
        match cmd {
            DrawCommand::Clear(_) => {}
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                let pr = self.phys_rect(*rect);
                let r = (*radius as f32 * self.scale).round();
                if let Some((area, _)) = Self::clip_quad(pr, (0.0, 0.0, 0.0, 0.0), clip) {
                    self.batch.push(QuadSpec {
                        key: GroupKey::Solid,
                        rect: area,
                        sdf_rect: pr,
                        uv: (0.0, 0.0, 0.0, 0.0),
                        color: *color,
                        color2: Color::rgba(0, 0, 0, 0),
                        color_mid: Color::rgba(0, 0, 0, 0),
                        mid_pos: -1.0,
                        radius: r,
                        border_w: 0.0,
                        grad: (0.0, 0.0),
                    });
                }
            }
            DrawCommand::Gradient {
                rect,
                gradient,
                radius,
            } => {
                let pr = self.phys_rect(*rect);
                let r = (*radius as f32 * self.scale).round();
                if let Some((area, _)) = Self::clip_quad(pr, (0.0, 0.0, 0.0, 0.0), clip) {
                    self.batch.push(QuadSpec {
                        key: GroupKey::Gradient,
                        rect: area,
                        sdf_rect: pr,
                        uv: (0.0, 0.0, 0.0, 0.0),
                        color: gradient.start,
                        color2: gradient.end,
                        color_mid: gradient.mid.map(|(c, _)| c).unwrap_or(gradient.end),
                        mid_pos: gradient.mid.map(|(_, pos)| pos).unwrap_or(-1.0),
                        radius: r,
                        border_w: 0.0,
                        grad: gradient_vector(pr, gradient.angle_deg),
                    });
                }
            }
            DrawCommand::Border {
                rect,
                border,
                radius,
            } => {
                let pr = self.phys_rect(*rect);
                let r = (*radius as f32 * self.scale).round();
                let bw = (border.width as f32 * self.scale).round();
                if let Some((area, _)) = Self::clip_quad(pr, (0.0, 0.0, 0.0, 0.0), clip) {
                    self.batch.push(QuadSpec {
                        key: GroupKey::Border,
                        rect: area,
                        sdf_rect: pr,
                        uv: (0.0, 0.0, 0.0, 0.0),
                        color: Color::rgba(0, 0, 0, 0),
                        color2: border.color,
                        color_mid: Color::rgba(0, 0, 0, 0),
                        mid_pos: -1.0,
                        radius: r,
                        border_w: bw,
                        grad: (0.0, 0.0),
                    });
                }
            }
            DrawCommand::Shadow {
                rect,
                shadow,
                radius,
            } => {
                // Aproximação por camadas: da maior (mais transparente)
                // para a menor (cor cheia). Sem blur real no GLES.
                let pr = self.phys_rect(*rect);
                let r = (*radius as f32 * self.scale).round();
                let ox = self.phys(shadow.offset_x);
                let oy = self.phys(shadow.offset_y);
                let blur = (shadow.blur as f32 * self.scale).round() as i32;
                for i in (0..SHADOW_LAYERS).rev() {
                    let expand = blur * i as i32 / (SHADOW_LAYERS as i32 - 1).max(1);
                    let alpha = shadow.color.a as f32
                        * (1.0 - 0.75 * i as f32 / (SHADOW_LAYERS as i32 - 1).max(1) as f32);
                    let layer = pr.offset(ox, oy).inflate(expand, expand);
                    if let Some((area, _)) = Self::clip_quad(layer, (0.0, 0.0, 0.0, 0.0), clip) {
                        let mut c = shadow.color;
                        c.a = alpha.round() as u8;
                        self.batch.push(QuadSpec {
                            key: GroupKey::Solid,
                            rect: area,
                            sdf_rect: layer,
                            uv: (0.0, 0.0, 0.0, 0.0),
                            color: c,
                            color2: Color::rgba(0, 0, 0, 0),
                            color_mid: Color::rgba(0, 0, 0, 0),
                            mid_pos: -1.0,
                            radius: r + expand as f32,
                            border_w: 0.0,
                            grad: (0.0, 0.0),
                        });
                    }
                }
            }
            DrawCommand::Image {
                rect,
                image,
                opacity,
            } => {
                if self.upload_image(image).is_err() {
                    return;
                }
                let pr = self.phys_rect(*rect);
                // UV com flip vertical (origem GL embaixo).
                if let Some((area, uv)) = Self::clip_quad(pr, (0.0, 1.0, 1.0, 0.0), clip) {
                    let mut color = Color::rgba(255, 255, 255, 255);
                    color.a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                    self.batch.push(QuadSpec {
                        key: GroupKey::Texture(image.id()),
                        rect: area,
                        sdf_rect: pr,
                        uv,
                        color,
                        color2: Color::rgba(0, 0, 0, 0),
                        color_mid: Color::rgba(0, 0, 0, 0),
                        mid_pos: -1.0,
                        radius: 0.0,
                        border_w: 0.0,
                        grad: (0.0, 0.0),
                    });
                }
            }
            DrawCommand::Text {
                text,
                x,
                y,
                style,
                max_width,
            } => {
                self.translate_text(text, *x, *y, *style, *max_width, clip);
            }
        }
    }

    fn translate_text(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        style: TextStyle,
        max_width: Option<f32>,
        clip: &Rect,
    ) {
        let size_px = style.size_px * self.scale;
        let layout = self.text_engine.layout_styled(
            text,
            size_px,
            style.weight.value(),
            None,
            max_width.map(|w| w * self.scale),
        );
        let mut ox = self.phys(x);
        if let Some(mw) = max_width {
            let mw_phys = mw * self.scale;
            let extra = mw_phys - layout.width;
            if extra > 0.0 {
                ox += match style.align {
                    TextAlign::Left => 0,
                    TextAlign::Center => (extra / 2.0) as i32,
                    TextAlign::Right => extra as i32,
                };
            }
        }
        let oy = self.phys(y);
        for g in layout.glyphs.iter() {
            let gx = ox + g.x;
            let gy = oy + g.y;
            let gw = g.width as i32;
            let gh = g.height as i32;
            let grect = Rect::new(gx, gy, gw.max(0) as u32, gh.max(0) as u32);
            match g.kind {
                GlyphKind::Mask => {
                    let uv = self.atlas_glyph(g.cache_key, g.width, g.height, &g.data);
                    if uv == (0.0, 0.0, 0.0, 0.0) {
                        continue;
                    }
                    if let Some((area, cuv)) = Self::clip_quad(grect, uv, clip) {
                        self.batch.push(QuadSpec {
                            key: GroupKey::Atlas,
                            rect: area,
                            sdf_rect: grect,
                            uv: cuv,
                            color: style.color,
                            color2: Color::rgba(0, 0, 0, 0),
                            color_mid: Color::rgba(0, 0, 0, 0),
                            mid_pos: -1.0,
                            radius: 0.0,
                            border_w: 0.0,
                            grad: (0.0, 0.0),
                        });
                    }
                }
                GlyphKind::Color => {
                    // Emoji: sobe como textura RGBA própria (fora do
                    // atlas de alfa), com chave do conteúdo.
                    let key = hash_bytes(&g.data) ^ ((g.width as u64) << 32) ^ (g.height as u64);
                    let tex = self.upload_color_glyph(key, g.width, g.height, &g.data);
                    if tex.is_none() {
                        continue;
                    }
                    // UV com flip vertical; dados BGRA -> RGBA no upload.
                    if let Some((area, uv)) = Self::clip_quad(grect, (0.0, 1.0, 1.0, 0.0), clip) {
                        self.batch.push(QuadSpec {
                            key: GroupKey::Texture(key),
                            rect: area,
                            sdf_rect: grect,
                            uv,
                            color: Color::rgba(255, 255, 255, 255),
                            color2: Color::rgba(0, 0, 0, 0),
                            color_mid: Color::rgba(0, 0, 0, 0),
                            mid_pos: -1.0,
                            radius: 0.0,
                            border_w: 0.0,
                            grad: (0.0, 0.0),
                        });
                    }
                }
            }
        }
    }

    fn upload_color_glyph(
        &mut self,
        key: u64,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) -> Option<glow::Texture> {
        if let Some(tex) = self.textures.get(&key) {
            return Some(*tex);
        }
        if self.textures.len() >= TEXTURE_CACHE_CAP {
            for (_, tex) in self.textures.drain() {
                unsafe {
                    self.gl.delete_texture(tex);
                }
            }
        }
        let mut rgba = Vec::with_capacity(bgra.len());
        for row in (0..height).rev() {
            for x in 0..width {
                let o = ((row * width + x) * 4) as usize;
                rgba.push(bgra[o + 2]);
                rgba.push(bgra[o + 1]);
                rgba.push(bgra[o]);
                rgba.push(bgra[o + 3]);
            }
        }
        let tex = unsafe {
            let tex = self.gl.create_texture().ok()?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&rgba)),
            );
            tex
        };
        self.textures.insert(key, tex);
        Some(tex)
    }

    /// Envia o batch acumulado para a GPU e desenha por grupo.
    fn flush(&mut self) {
        if self.batch.is_empty() {
            return;
        }
        let quads = self.batch.quad_count();
        let (verts, groups) = self.batch.finish();
        let groups: Vec<(GroupKey, i32, i32)> = groups.to_vec();
        log::debug!("GLES: quadro com {quads} quads em {} grupos", groups.len());
        unsafe {
            self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            let bytes = std::slice::from_raw_parts(
                verts.as_ptr() as *const u8,
                std::mem::size_of_val(verts),
            );
            self.gl
                .buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
            self.gl.use_program(Some(self.program));
            let res_loc = self.gl.get_uniform_location(self.program, "u_resolution");
            self.gl
                .uniform_2_f32(res_loc.as_ref(), self.width as f32, self.height as f32);
            let tex_loc = self.gl.get_uniform_location(self.program, "u_texture");
            self.gl.uniform_1_i32(tex_loc.as_ref(), 0);
            self.gl.active_texture(glow::TEXTURE0);

            let stride = (batch::FLOATS_PER_VERTEX * std::mem::size_of::<f32>()) as i32;
            let program = self.program;
            let attrib = |gl: &glow::Context, name: &str, size: i32, offset: i32| {
                let Some(loc) = gl.get_attrib_location(program, name) else {
                    return;
                };
                gl.enable_vertex_attrib_array(loc);
                gl.vertex_attrib_pointer_f32(loc, size, glow::FLOAT, false, stride, offset);
            };
            attrib(&self.gl, "a_pos", 2, 0);
            attrib(&self.gl, "a_uv", 2, 2 * 4);
            attrib(&self.gl, "a_color", 4, 4 * 4);
            attrib(&self.gl, "a_color2", 4, 8 * 4);
            attrib(&self.gl, "a_color_mid", 4, 12 * 4);
            attrib(&self.gl, "a_rect", 4, 16 * 4);
            attrib(&self.gl, "a_misc", 4, 20 * 4);
            attrib(&self.gl, "a_grad", 2, 24 * 4);

            for (key, first, count) in groups {
                match key {
                    GroupKey::Solid | GroupKey::Gradient | GroupKey::Border => {}
                    GroupKey::Atlas => {
                        self.gl
                            .bind_texture(glow::TEXTURE_2D, Some(self.atlas_texture));
                    }
                    GroupKey::Texture(id) => {
                        if let Some(tex) = self.textures.get(&id) {
                            self.gl.bind_texture(glow::TEXTURE_2D, Some(*tex));
                        } else {
                            continue;
                        }
                    }
                }
                self.gl.draw_arrays(glow::TRIANGLES, first, count);
            }
        }
    }

    fn draw_with_clips(&mut self, scene: &Scene, clips: &[Rect]) -> Result<()> {
        // Cor de fundo: o primeiro Clear da cena, ou transparente.
        let mut clear = Color::rgba(0, 0, 0, 0);
        for cmd in &scene.commands {
            if let DrawCommand::Clear(c) = cmd {
                clear = *c;
                break;
            }
        }
        let full = clips.len() == 1
            && clips[0].x == 0
            && clips[0].y == 0
            && clips[0].width == self.width
            && clips[0].height == self.height;
        self.batch.clear();
        if full {
            unsafe {
                self.gl
                    .viewport(0, 0, self.width as i32, self.height as i32);
                self.gl.clear_color(
                    clear.r as f32 / 255.0,
                    clear.g as f32 / 255.0,
                    clear.b as f32 / 255.0,
                    clear.a as f32 / 255.0,
                );
                self.gl.clear(glow::COLOR_BUFFER_BIT);
            }
        } else {
            // Dano parcial: o clear cobre só o dano, com quads de cor
            // sólida (o resto do back buffer é preservado pelo swap
            // com dano). Sem Clear na cena, a cor é transparente e o
            // blend de alfa 0 não altera o buffer preservado.
            for clip in clips {
                self.batch.push(QuadSpec {
                    key: GroupKey::Solid,
                    rect: *clip,
                    sdf_rect: *clip,
                    uv: (0.0, 0.0, 0.0, 0.0),
                    color: clear,
                    color2: Color::rgba(0, 0, 0, 0),
                    color_mid: Color::rgba(0, 0, 0, 0),
                    mid_pos: -1.0,
                    radius: 0.0,
                    border_w: 0.0,
                    grad: (0.0, 0.0),
                });
            }
        }
        for clip in clips {
            for cmd in &scene.commands {
                if matches!(cmd, DrawCommand::Clear(_)) {
                    continue;
                }
                self.translate(cmd, clip);
            }
        }
        self.flush();
        self.batch.clear();
        Ok(())
    }
}

enum SurfaceKind {
    Window(*mut c_void),
    Pbuffer,
}

impl Renderer for GlesRenderer {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn draw(&mut self, scene: &Scene) -> Result<()> {
        let bounds = Rect::new(0, 0, self.width, self.height);
        self.pending_damage.clear();
        self.draw_with_clips(scene, &[bounds])
    }

    fn present(&mut self) -> Result<()> {
        if !self.visible {
            return Ok(());
        }
        if self.damage_swap {
            if let Some(f) = self.swap_damage_fn {
                if !self.pending_damage.is_empty() {
                    // EGL_KHR_swap_buffers_with_damage usa origem no
                    // canto inferior esquerdo (convenção GL): inverte y.
                    // (A verificar no alvo; ver ADR 0007.)
                    let mut rects: Vec<egl::Int> =
                        Vec::with_capacity(self.pending_damage.len() * 4);
                    for [x, y, w, h] in &self.pending_damage {
                        rects.push(*x);
                        rects.push(self.height as egl::Int - y - h);
                        rects.push(*w);
                        rects.push(*h);
                    }
                    let n = self.pending_damage.len() as egl::Int;
                    let ok = unsafe {
                        f(
                            self.display.as_ptr(),
                            self.surface.as_ptr(),
                            rects.as_ptr(),
                            n,
                        )
                    };
                    self.pending_damage.clear();
                    if ok == egl::TRUE {
                        return Ok(());
                    }
                    log::warn!("GLES: swap com dano falhou; caindo para swap cheio");
                }
            }
        }
        self.pending_damage.clear();
        self.egl
            .swap_buffers(self.display, self.surface)
            .map_err(egl_err)
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(Error::Renderer("resize com dimensão zero".to_string()));
        }
        self.width = width;
        self.height = height;
        if self.pbuffer {
            // Recria o pbuffer com o novo tamanho.
            let _ = self.egl.destroy_surface(self.display, self.surface);
            let config = Self::choose_config(&self.egl, self.display, egl::PBUFFER_BIT, false)
                .ok_or_else(|| Error::Renderer("EGL: sem config para resize".to_string()))?;
            self.surface = self
                .egl
                .create_pbuffer_surface(
                    self.display,
                    config,
                    &[
                        egl::WIDTH,
                        width as egl::Int,
                        egl::HEIGHT,
                        height as egl::Int,
                        egl::NONE,
                    ],
                )
                .map_err(egl_err)?;
            self.egl
                .make_current(
                    self.display,
                    Some(self.surface),
                    Some(self.surface),
                    Some(self.context),
                )
                .map_err(egl_err)?;
        }
        // Superfície de janela: o tamanho segue o wl_surface; o
        // próximo swap usa o novo tamanho.
        Ok(())
    }

    fn scale_factor(&self) -> f32 {
        self.scale
    }

    /// Ajusta a escala; o desenho usa `self.scale` por quadro, e
    /// `resize` não toca nela (Fase 7).
    fn set_scale_factor(&mut self, scale: f32) {
        self.scale = if scale > 0.0 { scale } else { 1.0 };
    }

    fn measure_text(&mut self, text: &str, size_px: f32) -> (f32, f32) {
        self.measure_text_styled(text, size_px, FontWeight::Regular)
    }

    fn measure_text_styled(&mut self, text: &str, size_px: f32, weight: FontWeight) -> (f32, f32) {
        self.text_engine
            .measure_styled(text, size_px, weight.value())
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn draw_damaged(&mut self, scene: &Scene, damage: &[Rect]) -> Result<()> {
        if damage.is_empty() {
            return Ok(());
        }
        let bounds = Rect::new(0, 0, self.width, self.height);
        let mut clips = std::mem::take(&mut self.damage_clips);
        clips.clear();
        for d in damage {
            let pd = self.phys_rect(*d);
            if let Some(c) = pd.intersect(&bounds) {
                clips.push(c);
            }
        }
        if clips.is_empty() {
            self.damage_clips = clips;
            return Ok(());
        }
        let mut merged = std::mem::take(&mut self.damage_merged);
        polvo_renderer::merge_damage_into(&clips, &mut merged);
        self.damage_clips = clips;
        self.pending_damage = merged
            .iter()
            .map(|r| [r.x, r.y, r.width as egl::Int, r.height as egl::Int])
            .collect();
        let result = self.draw_with_clips(scene, &merged);
        self.damage_merged = merged;
        result
    }
}

impl Drop for GlesRenderer {
    fn drop(&mut self) {
        unsafe {
            for (_, tex) in self.textures.drain() {
                self.gl.delete_texture(tex);
            }
            self.gl.delete_texture(self.atlas_texture);
            self.gl.delete_buffer(self.vbo);
            self.gl.delete_program(self.program);
        }
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_surface(self.display, self.surface);
        let _ = self.egl.destroy_context(self.display, self.context);
        let _ = self.egl.terminate(self.display);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_fails_cleanly_without_gpu() {
        // Neste host não há /dev/dri: a construção falha com
        // Error::Renderer (nunca pânico) e explica o motivo.
        let err = match GlesRenderer::new(800, 600) {
            Err(e) => e,
            Ok(_) => panic!("GlesRenderer::new devia falhar sem GPU neste host"),
        };
        assert!(
            matches!(err, Error::Renderer(_)),
            "esperava Renderer, veio: {err}"
        );
        assert!(
            err.to_string().contains("EGL"),
            "erro devia citar EGL: {err}"
        );
    }

    #[test]
    fn null_wayland_pointers_are_rejected_not_ub() {
        let err = match unsafe {
            GlesRenderer::new_from_wayland(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                800,
                600,
                1.0,
            )
        } {
            Err(e) => e,
            Ok(_) => panic!("ponteiro nulo devia falhar"),
        };
        assert!(matches!(err, Error::Renderer(_)));
        let err = match GlesRenderer::new(0, 600) {
            Err(e) => e,
            Ok(_) => panic!("dimensão zero devia falhar"),
        };
        assert!(matches!(err, Error::Renderer(_)));
    }

    #[test]
    fn clip_quad_adjusts_uvs() {
        let rect = Rect::new(0, 0, 100, 50);
        let uv = (0.0, 0.0, 1.0, 1.0);
        let clip = Rect::new(50, 0, 50, 50);
        let (area, nuv) = GlesRenderer::clip_quad(rect, uv, &clip).unwrap();
        assert_eq!(area, Rect::new(50, 0, 50, 50));
        assert!((nuv.0 - 0.5).abs() < 1e-6);
        assert!((nuv.2 - 1.0).abs() < 1e-6);
        // Sem interseção -> None.
        assert!(GlesRenderer::clip_quad(rect, uv, &Rect::new(200, 0, 10, 10)).is_none());
    }
}
