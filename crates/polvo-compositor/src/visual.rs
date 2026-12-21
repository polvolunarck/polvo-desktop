//! Visual do mockup no compositor (ADR 0053): papel de
//! parede em gradiente com círculos suaves, sombra SDF das
//! janelas SSD, barra arredondada com botão fechar circular
//! e recorte dos cantos inferiores do conteúdo SSD.
//!
//! Tudo em dois programas GLSL compilados uma vez (cache em
//! `ServerState::visual_programs`) e reusados por quadro —
//! sem alocação nova além dos elementos que o plano já
//! criava. Se a compilação falhar (GPU antiga), quem chama
//! cai para os retângulos sólidos de antes e o papel de
//! parede vira a cor sólida de fundo: nunca quebra o quadro.

use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture,
};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::gles::{
    GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, Uniform, UniformName,
    UniformType,
};
use smithay::backend::renderer::utils::{DamageSet, OpaqueRegions};
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Transform};

/// Raio dos cantos da janela (mockup).
pub const WINDOW_RADIUS: f32 = 12.0;
/// Margem do elemento de sombra ao redor do quadro: cobre
/// o desfoque focado (34) + deslocamento (10).
pub const SHADOW_MARGIN: i32 = 48;

/// Cor sRGB 0xRRGGBB → [f32;4] opaca.
pub const fn hex(rgb: u32) -> [f32; 4] {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
        1.0,
    ]
}

/// Papel de parede: gradiente 160° de três paradas.
pub const WALLPAPER: ([f32; 4], [f32; 4], [f32; 4]) = (hex(0x2a2352), hex(0x1e3a63), hex(0x17606a));
/// Fundo da tela de bloqueio: preto sólido (pedido do usuário).
pub const LOCK_BG: [f32; 4] = hex(0x000000);
/// Fundo da overview (mais escuro).
pub const OVERVIEW_BG: ([f32; 4], [f32; 4], [f32; 4]) =
    (hex(0x1b1740), hex(0x152a49), hex(0x10454d));

/// Modos do shader de pixel.
pub mod mode {
    pub const WALLPAPER: f32 = 0.0;
    pub const SHADOW: f32 = 1.0;
    pub const TITLEBAR: f32 = 2.0;
    /// Placa de fundo da janela (atrás de barra+conteúdo).
    pub const BACKING: f32 = 3.0;
}

const PIXEL_SHADER: &str = r#"
precision highp float;
varying vec2 v_coords;
uniform vec2 size;
uniform float alpha;
uniform float u_mode;
uniform vec4 u_params;
uniform vec4 u_color_a;
uniform vec4 u_color_b;
uniform vec4 u_color_c;

float rounded_box(vec2 p, vec2 half_size, float radius) {
    vec2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
float segment(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}
vec3 gradient3(float t) {
    vec3 c = mix(u_color_a.rgb, u_color_b.rgb, smoothstep(0.0, 0.55, t));
    return mix(c, u_color_c.rgb, smoothstep(0.55, 1.0, t));
}
void main() {
    vec2 pos = v_coords * size;
    vec4 color = vec4(0.0);
    if (u_mode < 0.5) {
        // Papel de parede: gradiente 160 graus + circulos
        // suaves grandes translucidos (referencia).
        vec2 dir = vec2(-0.9397, 0.3420);
        float half_extent = (size.x * 0.9397 + size.y * 0.3420) * 0.5;
        float t = dot(pos - size * 0.5, dir) / max(half_extent, 1.0) * 0.5 + 0.5;
        vec3 rgb = gradient3(clamp(t, 0.0, 1.0));
        float d1 = max(size.x, size.y) * 0.75;
        vec2 c1 = vec2(-d1 / 3.0 + d1 * 0.5, size.y - d1 * 2.0 / 3.0 + d1 * 0.5);
        float a1 = smoothstep(d1 * 0.5, d1 * 0.5 - 2.0, length(pos - c1)) * 0.12;
        rgb = mix(rgb, vec3(0.55, 0.85, 0.88), a1);
        float d2 = max(size.x, size.y) * 0.55;
        vec2 c2 = vec2(size.x - d2 * 0.15, size.y * 0.42);
        float a2 = smoothstep(d2 * 0.5, d2 * 0.5 - 2.0, length(pos - c2)) * 0.10;
        rgb = mix(rgb, vec3(0.45, 0.65, 0.95), a2);
        color = vec4(rgb, 1.0);
    } else if (u_mode < 1.5) {
        // Sombra: params = (raio, desfoque, alfa max, dy).
        vec2 frame_size = size - vec2(u_params.w * 0.0 + 96.0, 96.0);
        vec2 center = size * 0.5 + vec2(0.0, u_params.w);
        float d = rounded_box(pos - center, frame_size * 0.5, u_params.x);
        float a = u_params.z * (1.0 - smoothstep(-u_params.y * 0.5, u_params.y, d));
        color = vec4(0.0, 0.0, 0.0, a);
    } else if (u_mode > 2.5) {
        // Placa de fundo: params.x = raio. Preenche o quadro
        // inteiro na cor da barra, atrás do conteúdo — sem
        // ela, a fresta de 1px entre barra e conteúdo (e o
        // AA dos cantos) mostrava o papel de parede azul
        // como uma linha clara nos cantos superiores.
        float d = rounded_box(pos - size * 0.5, size * 0.5, u_params.x);
        float cover = 1.0 - smoothstep(-0.5, 0.5, d);
        color = vec4(u_color_a.rgb, cover);
    } else {
        // Barra SSD: params = (raio, altura barra, diametro
        // fechar, margem fechar). Cantos superiores
        // arredondados; circulo fechar + X.
        float radius = u_params.x;
        vec2 center = vec2(size.x * 0.5, (size.y + radius) * 0.5);
        float d = rounded_box(pos - center, vec2(size.x * 0.5, (size.y + radius) * 0.5), radius);
        float cover = 1.0 - smoothstep(-0.5, 0.5, d);
        vec3 rgb = u_color_a.rgb;
        float a = cover;
        vec2 close_c = vec2(size.x - u_params.w - u_params.z * 0.5, size.y * 0.5);
        float dc = length(pos - close_c) - u_params.z * 0.5;
        float close_cover = 1.0 - smoothstep(-0.5, 0.5, dc);
        rgb = mix(rgb, u_color_b.rgb, close_cover * u_color_b.a);
        float half_x = u_params.z * 0.19;
        float dx = min(
            segment(pos, close_c - vec2(half_x), close_c + vec2(half_x)),
            segment(pos, close_c + vec2(-half_x, half_x), close_c + vec2(half_x, -half_x))
        );
        float x_cover = 1.0 - smoothstep(0.8, 1.6, dx);
        rgb = mix(rgb, u_color_c.rgb, x_cover * u_color_c.a);
        color = vec4(rgb, a);
    }
    gl_FragColor = color * alpha;
}
"#;

const TEXTURE_SHADER: &str = r#"
//_DEFINES
precision highp float;
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
varying vec2 v_coords;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
uniform vec2 u_size_px;
uniform float u_radius;
void main() {
    vec4 color = texture2D(tex, v_coords);
    #if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
    #endif
    // Recorta so os cantos inferiores (os superiores sao
    // da barra SSD): SDF de caixa com raio so embaixo.
    vec2 pos = v_coords * u_size_px;
    vec2 q = abs(pos - u_size_px * 0.5) - u_size_px * 0.5 + u_radius;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - u_radius;
    float cover = pos.y < u_size_px.y - u_radius
        ? 1.0
        : 1.0 - smoothstep(-0.5, 0.5, d);
    gl_FragColor = color * alpha * cover;
}
"#;

/// Programas compilados (uma vez por renderer).
#[derive(Clone)]
pub struct VisualPrograms {
    pub pixel: GlesPixelProgram,
    pub texture: GlesTexProgram,
}

impl VisualPrograms {
    /// Compila os dois programas. `None` se a GPU recusar
    /// (quem chama usa o caminho sólido).
    pub fn compile(renderer: &mut GlesRenderer) -> Option<Self> {
        let pixel = renderer
            .compile_custom_pixel_shader(
                PIXEL_SHADER,
                &[
                    UniformName::new("u_mode", UniformType::_1f),
                    UniformName::new("u_params", UniformType::_4f),
                    UniformName::new("u_color_a", UniformType::_4f),
                    UniformName::new("u_color_b", UniformType::_4f),
                    UniformName::new("u_color_c", UniformType::_4f),
                ],
            )
            .map_err(|e| log::warn!("shader visual (pixel) não compilou ({e}); caminho sólido"))
            .ok()?;
        let texture = renderer
            .compile_custom_texture_shader(
                TEXTURE_SHADER,
                &[
                    UniformName::new("u_size_px", UniformType::_2f),
                    UniformName::new("u_radius", UniformType::_1f),
                ],
            )
            .map_err(|e| log::warn!("shader visual (textura) não compilou ({e}); caminho sólido"))
            .ok()?;
        Some(Self { pixel, texture })
    }
}

/// Elemento de pixel do visual (papel de parede, sombra,
/// barra) sobre a área lógica dada.
pub fn pixel_element(
    programs: &VisualPrograms,
    area: Rectangle<i32, Logical>,
    alpha: f32,
    mode_value: f32,
    params: [f32; 4],
    colors: ([f32; 4], [f32; 4], [f32; 4]),
) -> smithay::backend::renderer::gles::element::PixelShaderElement {
    smithay::backend::renderer::gles::element::PixelShaderElement::new(
        programs.pixel.clone(),
        area,
        None,
        alpha,
        vec![
            Uniform::new("u_mode", mode_value),
            Uniform::new("u_params", params),
            Uniform::new("u_color_a", colors.0),
            Uniform::new("u_color_b", colors.1),
            Uniform::new("u_color_c", colors.2),
        ],
        Kind::Unspecified,
    )
}

/// Superfície do cliente com os cantos inferiores
/// recortados pelo raio da janela (conteúdo SSD).
pub struct RoundedSurfaceElement {
    inner: WaylandSurfaceRenderElement<GlesRenderer>,
    program: GlesTexProgram,
    size_px: (f32, f32),
    radius: f32,
}

impl RoundedSurfaceElement {
    pub fn new(
        inner: WaylandSurfaceRenderElement<GlesRenderer>,
        program: GlesTexProgram,
        size_px: (f32, f32),
        radius: f32,
    ) -> Self {
        Self {
            inner,
            program,
            size_px,
            radius,
        }
    }
}

impl Element for RoundedSurfaceElement {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> smithay::backend::renderer::utils::CommitCounter {
        self.inner.current_commit()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<smithay::backend::renderer::utils::CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // Cantos recortados não são opacos: sem região
        // opaca, o dano redesenha o que está embaixo.
        let _ = scale;
        OpaqueRegions::default()
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }
}

impl RenderElement<GlesRenderer> for RoundedSurfaceElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        match self.inner.texture() {
            WaylandSurfaceTexture::Texture(texture) => frame.render_texture_from_to(
                texture,
                src,
                dst,
                damage,
                opaque_regions,
                self.inner.transform(),
                self.inner.alpha(),
                Some(&self.program),
                &[
                    Uniform::new("u_size_px", [self.size_px.0, self.size_px.1]),
                    Uniform::new("u_radius", self.radius),
                ],
            ),
            WaylandSurfaceTexture::SolidColor(color) => {
                frame.draw_solid(dst, damage, *color * self.inner.alpha())
            }
        }
    }
    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_is_exact() {
        assert_eq!(WALLPAPER.0, hex(0x2a2352));
        assert_eq!(WALLPAPER.1, hex(0x1e3a63));
        assert_eq!(WALLPAPER.2, hex(0x17606a));
        assert_eq!(OVERVIEW_BG.0, hex(0x1b1740));
        assert_eq!(hex(0xffffff), [1.0, 1.0, 1.0, 1.0]);
    }
}
