//! Renderizador do Polvo Desktop — interface, sem backend.
//!
//! O backend (GLES2 ou software) implementa `Renderer`. O shell só
//! conhece esta trait: trocar de backend não reescreve o shell.
//! Desenho é por cena (`Scene`): lista de comandos, sem acoplamento
//! com Wayland.
//!
//! Coordenadas da cena são **lógicas** (px CSS). Cada backend aplica
//! o `scale_factor()` (HiDPI) na hora de rasterizar; o tamanho
//! lógico da superfície é `size() / scale_factor()`.
//!
//! Animação é matemática pura aqui (`Animation`/`Easing`): o shell
//! calcula o valor no instante e emite a cena; quando a superfície
//! não está visível, o shell **suspende** os ticks (ver
//! `Renderer::set_visible`) — o renderizador nunca anima sozinho.

use std::sync::Arc;

use polvo_core::{Error, Result};

/// Cor RGBA, 8 bits por canal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// "#rrggbb" ou "#rrggbbaa". Qualquer outra coisa é `None`.
    pub fn from_hex(s: &str) -> Option<Self> {
        let h = s.strip_prefix('#')?;
        let (r, g, b, a) = match h.len() {
            6 => (
                u8::from_str_radix(&h[0..2], 16).ok()?,
                u8::from_str_radix(&h[2..4], 16).ok()?,
                u8::from_str_radix(&h[4..6], 16).ok()?,
                255,
            ),
            8 => (
                u8::from_str_radix(&h[0..2], 16).ok()?,
                u8::from_str_radix(&h[2..4], 16).ok()?,
                u8::from_str_radix(&h[4..6], 16).ok()?,
                u8::from_str_radix(&h[6..8], 16).ok()?,
            ),
            _ => return None,
        };
        Some(Self { r, g, b, a })
    }

    /// Empacota como ARGB (formato do framebuffer de software).
    pub const fn as_argb_u32(self) -> u32 {
        ((self.a as u32) << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Mistura (source-over) sobre `dst`, em espaço sRGB sem
    /// pré-multiplicação. Usada pelos backends e pelos testes.
    pub fn blend_over(self, dst: Color) -> Color {
        let sa = self.a as u32;
        let da = dst.a as u32;
        // Alfa resultante: sa + da * (1 - sa).
        let out_a = sa + (da * (255 - sa) + 127) / 255;
        if out_a == 0 {
            return Color::rgba(0, 0, 0, 0);
        }
        let blend = |s: u8, d: u8| -> u8 {
            let s = s as u32;
            let d = d as u32;
            // (s*sa + d*da*(255-sa)/255) / out_a
            let num = s * sa + (d * da * (255 - sa) + 127) / 255;
            (num / out_a.max(1)) as u8
        };
        Color::rgba(
            blend(self.r, dst.r),
            blend(self.g, dst.g),
            blend(self.b, dst.b),
            out_a as u8,
        )
    }
}

/// Retângulo em px lógicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x
            && py >= self.y
            && px < self.x + self.width as i32
            && py < self.y + self.height as i32
    }

    /// Interseção com outro retângulo; `None` se não se cruzam.
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let x2 = (self.x + self.width as i32).min(other.x + other.width as i32);
        let y2 = (self.y + self.height as i32).min(other.y + other.height as i32);
        if x2 <= x || y2 <= y {
            None
        } else {
            Some(Rect::new(x, y, (x2 - x) as u32, (y2 - y) as u32))
        }
    }

    /// Área em px² (0 se alguma dimensão for 0).
    pub fn area(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Desloca o retângulo.
    pub const fn offset(self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.width, self.height)
    }

    /// Expande (ou encolhe, com valores negativos) em todos os lados.
    pub fn inflate(self, dx: i32, dy: i32) -> Rect {
        let x = self.x - dx;
        let y = self.y - dy;
        let w = self.width as i32 + 2 * dx;
        let h = self.height as i32 + 2 * dy;
        if w <= 0 || h <= 0 {
            Rect::new(x, y, 0, 0)
        } else {
            Rect::new(x, y, w as u32, h as u32)
        }
    }
}

/// Gradiente linear entre duas cores, com parada do meio
/// opcional (o papel de parede do tema tem três paradas).
/// `angle_deg`: 0 = esquerda → direita, 90 = cima → baixo, no
/// sentido horário (160° = diagonal descendo para a esquerda,
/// como no mockup do usuário).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gradient {
    pub start: Color,
    /// Parada intermediária `(cor, posição em [0, 1])`.
    pub mid: Option<(Color, f32)>,
    pub end: Color,
    pub angle_deg: f32,
}

impl Gradient {
    pub const fn linear(start: Color, end: Color, angle_deg: f32) -> Self {
        Self {
            start,
            mid: None,
            end,
            angle_deg,
        }
    }

    /// Gradiente de três paradas: início, meio em `mid_pos`
    /// (0..1) e fim.
    pub const fn three(start: Color, mid: Color, mid_pos: f32, end: Color, angle_deg: f32) -> Self {
        Self {
            start,
            mid: Some((mid, mid_pos)),
            end,
            angle_deg,
        }
    }

    /// Cor interpolada em `t` (0 = start, 1 = end), com clamp.
    pub fn color_at(&self, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: Color, b: Color, u: f32| -> Color {
            let lerp =
                |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * u).round() as u8 };
            Color::rgba(
                lerp(a.r, b.r),
                lerp(a.g, b.g),
                lerp(a.b, b.b),
                lerp(a.a, b.a),
            )
        };
        match self.mid {
            Some((mid, pos)) => {
                let pos = pos.clamp(0.01, 0.99);
                if t <= pos {
                    mix(self.start, mid, t / pos)
                } else {
                    mix(mid, self.end, (t - pos) / (1.0 - pos))
                }
            }
            None => mix(self.start, self.end, t),
        }
    }
}

/// Borda (traço) ao redor de um retângulo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Border {
    pub width: u32,
    pub color: Color,
}

impl Border {
    pub const fn new(width: u32, color: Color) -> Self {
        Self { width, color }
    }
}

/// Sombra projetada de um retângulo. `blur` é o raio do desfoque em
/// px lógicos (0 = sombra nítida). O backend GLES aproxima o desfoque
/// por camadas (ver ADR 0007); o software faz box blur real.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shadow {
    pub offset_x: i32,
    pub offset_y: i32,
    pub blur: u32,
    pub color: Color,
}

impl Shadow {
    pub const fn new(offset_x: i32, offset_y: i32, blur: u32, color: Color) -> Self {
        Self {
            offset_x,
            offset_y,
            blur,
            color,
        }
    }
}

/// Imagem RGBA em RAM (pixels ARGB, linha a linha). O `id` é um hash
/// do conteúdo: backends usam-no como chave do cache de texturas, sem
/// comparar pixels. Imagens são compartilhadas por `Arc` na cena.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
    id: u64,
}

impl Image {
    /// `pixels.len()` precisa ser exatamente `width * height`.
    /// Retorna `None` se as dimensões forem inválidas.
    pub fn new(width: u32, height: u32, pixels: Vec<u32>) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        if pixels.len() as u64 != width as u64 * height as u64 {
            return None;
        }
        let mut id: u64 = 0xcbf29ce484222325; // FNV-1a
        for word in [width as u64, height as u64] {
            for byte in word.to_le_bytes() {
                id ^= byte as u64;
                id = id.wrapping_mul(0x100000001b3);
            }
        }
        for px in &pixels {
            for byte in px.to_le_bytes() {
                id ^= byte as u64;
                id = id.wrapping_mul(0x100000001b3);
            }
        }
        Some(Self {
            width,
            height,
            pixels,
            id,
        })
    }

    /// A partir de bytes RGBA8 (`len == width * height * 4`).
    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        if rgba.len() as u64 != width as u64 * height as u64 * 4 {
            return None;
        }
        let pixels = rgba
            .chunks_exact(4)
            .map(|c| {
                ((c[3] as u32) << 24) | ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32)
            })
            .collect();
        Self::new(width, height, pixels)
    }

    /// Imagem sólida de uma cor (útil para testes e placeholders).
    pub fn solid(width: u32, height: u32, color: Color) -> Option<Self> {
        let count = width.checked_mul(height)? as usize;
        Self::new(width, height, vec![color.as_argb_u32(); count])
    }

    /// Hash do conteúdo (dimensões + pixels). Duas imagens com o
    /// mesmo conteúdo têm o mesmo `id`.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(self.pixels[(y * self.width + x) as usize])
    }
}

/// Peso da fonte para texto. O tema usa 400/500/600 (Inter
/// embutida no `polvo-text`); `Bold` é o nome histórico do
/// 600 (não há face 700 embutida — peso é o do tema, não um
/// negrito pesado).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontWeight {
    #[default]
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl FontWeight {
    /// Peso numérico (escala CSS/OpenType) para o motor de texto.
    pub const fn value(self) -> u16 {
        match self {
            FontWeight::Regular => 400,
            FontWeight::Medium => 500,
            FontWeight::Semibold | FontWeight::Bold => 600,
        }
    }
}

/// Alinhamento horizontal do texto dentro de `max_width`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Estilo de um comando de texto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size_px: f32,
    pub color: Color,
    pub weight: FontWeight,
    pub align: TextAlign,
}

impl TextStyle {
    pub const fn new(size_px: f32, color: Color) -> Self {
        Self {
            size_px,
            color,
            weight: FontWeight::Regular,
            align: TextAlign::Left,
        }
    }

    pub const fn bold(mut self) -> Self {
        self.weight = FontWeight::Bold;
        self
    }

    pub const fn weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub const fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }
}

/// Curva de animação (easing). Matemática pura, sem tempo real.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Easing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl Easing {
    /// Aplica a curva a um progresso `t` em [0, 1].
    pub fn apply(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
        }
    }
}

/// Animação de um valor escalar entre dois instantes (ms, relógio
/// monotônico do shell). O shell amostra com `value_at(now_ms)` e
/// emite a cena; quando a superfície não está visível, o shell
/// **não amostra** (animações suspensas — ver `Renderer::set_visible`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Animation {
    pub from: f32,
    pub to: f32,
    pub duration_ms: u64,
    pub easing: Easing,
    pub start_ms: u64,
}

impl Animation {
    pub const fn new(from: f32, to: f32, duration_ms: u64, easing: Easing, start_ms: u64) -> Self {
        Self {
            from,
            to,
            duration_ms,
            easing,
            start_ms,
        }
    }

    /// Progresso em [0, 1] no instante dado.
    pub fn progress(&self, now_ms: u64) -> f32 {
        if self.duration_ms == 0 {
            return 1.0;
        }
        let elapsed = now_ms.saturating_sub(self.start_ms);
        (elapsed as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
    }

    /// Valor no instante dado.
    pub fn value_at(&self, now_ms: u64) -> f32 {
        self.from + (self.to - self.from) * self.easing.apply(self.progress(now_ms))
    }

    pub fn is_finished(&self, now_ms: u64) -> bool {
        self.progress(now_ms) >= 1.0
    }
}

/// Um comando de desenho da cena.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    /// Limpa tudo com a cor.
    Clear(Color),
    /// Retângulo preenchido; `radius` = raio do canto arredondado (0 = reto).
    FillRect {
        rect: Rect,
        color: Color,
        radius: u32,
    },
    /// Gradiente linear num retângulo (com cantos arredondados).
    Gradient {
        rect: Rect,
        gradient: Gradient,
        radius: u32,
    },
    /// Borda ao redor de um retângulo (com cantos arredondados).
    Border {
        rect: Rect,
        border: Border,
        radius: u32,
    },
    /// Sombra projetada do retângulo (desenhar antes do retângulo).
    Shadow {
        rect: Rect,
        shadow: Shadow,
        radius: u32,
    },
    /// Imagem escalada para `rect` (vizinho mais próximo), com
    /// opacidade em [0, 1]. Usada para ícones e texturas.
    Image {
        rect: Rect,
        image: Arc<Image>,
        opacity: f32,
    },
    /// Texto numa linha (sem quebra, salvo `max_width` com quebra).
    /// `(x, y)` é o canto superior esquerdo do bloco de texto.
    Text {
        text: String,
        x: i32,
        y: i32,
        style: TextStyle,
        max_width: Option<f32>,
    },
}

/// Cena: lista ordenada de comandos. O renderer a executa na ordem.
#[derive(Debug, Default, Clone)]
pub struct Scene {
    pub commands: Vec<DrawCommand>,
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self, color: Color) {
        self.commands.push(DrawCommand::Clear(color));
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color, radius: u32) {
        self.commands.push(DrawCommand::FillRect {
            rect,
            color,
            radius,
        });
    }

    pub fn gradient(&mut self, rect: Rect, gradient: Gradient, radius: u32) {
        self.commands.push(DrawCommand::Gradient {
            rect,
            gradient,
            radius,
        });
    }

    pub fn border(&mut self, rect: Rect, border: Border, radius: u32) {
        self.commands.push(DrawCommand::Border {
            rect,
            border,
            radius,
        });
    }

    pub fn shadow(&mut self, rect: Rect, shadow: Shadow, radius: u32) {
        self.commands.push(DrawCommand::Shadow {
            rect,
            shadow,
            radius,
        });
    }

    pub fn image(&mut self, rect: Rect, image: Arc<Image>, opacity: f32) {
        self.commands.push(DrawCommand::Image {
            rect,
            image,
            opacity: opacity.clamp(0.0, 1.0),
        });
    }

    /// Acrescenta os comandos de outra cena deslocados de
    /// `(dx, dy)` (a overview desenha a réplica do dock com a
    /// mesma cena do dock, transladada — sem duplicar o desenho).
    /// `Clear` da outra cena é ignorado.
    pub fn extend_translated(&mut self, other: &Scene, dx: i32, dy: i32) {
        for cmd in &other.commands {
            let moved = match cmd {
                DrawCommand::Clear(_) => continue,
                DrawCommand::FillRect {
                    rect,
                    color,
                    radius,
                } => DrawCommand::FillRect {
                    rect: rect.offset(dx, dy),
                    color: *color,
                    radius: *radius,
                },
                DrawCommand::Gradient {
                    rect,
                    gradient,
                    radius,
                } => DrawCommand::Gradient {
                    rect: rect.offset(dx, dy),
                    gradient: *gradient,
                    radius: *radius,
                },
                DrawCommand::Border {
                    rect,
                    border,
                    radius,
                } => DrawCommand::Border {
                    rect: rect.offset(dx, dy),
                    border: *border,
                    radius: *radius,
                },
                DrawCommand::Shadow {
                    rect,
                    shadow,
                    radius,
                } => DrawCommand::Shadow {
                    rect: rect.offset(dx, dy),
                    shadow: *shadow,
                    radius: *radius,
                },
                DrawCommand::Image {
                    rect,
                    image,
                    opacity,
                } => DrawCommand::Image {
                    rect: rect.offset(dx, dy),
                    image: Arc::clone(image),
                    opacity: *opacity,
                },
                DrawCommand::Text {
                    text,
                    x,
                    y,
                    style,
                    max_width,
                } => DrawCommand::Text {
                    text: text.clone(),
                    x: x + dx,
                    y: y + dy,
                    style: *style,
                    max_width: *max_width,
                },
            };
            self.commands.push(moved);
        }
    }

    pub fn text(&mut self, text: &str, x: i32, y: i32, style: TextStyle, max_width: Option<f32>) {
        self.commands.push(DrawCommand::Text {
            text: text.to_string(),
            x,
            y,
            style,
            max_width,
        });
    }
}

/// Junta retângulos de dano sobrepostos numa lista menor. Usado por
/// backends para atualização parcial: desenhar só o dano. Algoritmo
/// O(n²), suficiente para as poucas regiões por quadro do shell.
pub fn merge_damage(rects: &[Rect]) -> Vec<Rect> {
    let mut out = Vec::new();
    merge_damage_into(rects, &mut out);
    out
}

/// Versão de `merge_damage` que reutiliza o vetor `out` (sem alocar
/// por quadro no caminho quente).
pub fn merge_damage_into(rects: &[Rect], out: &mut Vec<Rect>) {
    out.clear();
    out.extend(
        rects
            .iter()
            .copied()
            .filter(|r| r.width > 0 && r.height > 0),
    );
    let mut i = 0;
    while i < out.len() {
        let mut j = i + 1;
        let mut merged = false;
        while j < out.len() {
            if let Some(inter) = out[i].intersect(&out[j]) {
                // Só funde se a união não inflar muito a área (evita
                // redesenhar o mundo por dois cantos distantes).
                let union = Rect::new(
                    out[i].x.min(out[j].x),
                    out[i].y.min(out[j].y),
                    ((out[i].x + out[i].width as i32).max(out[j].x + out[j].width as i32)
                        - out[i].x.min(out[j].x))
                    .max(0) as u32,
                    ((out[i].y + out[i].height as i32).max(out[j].y + out[j].height as i32)
                        - out[i].y.min(out[j].y))
                    .max(0) as u32,
                );
                let _ = inter;
                if union.area() <= (out[i].area() + out[j].area()) * 2 {
                    out[i] = union;
                    out.remove(j);
                    merged = true;
                    continue;
                }
            }
            j += 1;
        }
        if !merged {
            i += 1;
        }
    }
}

/// Interface que todo backend implementa. Métodos retornam `Err` quando
/// o backend não consegue executar (ex.: GLES sem EGL) — nunca pânico.
pub trait Renderer {
    /// Tamanho da superfície em px **físicos**.
    fn size(&self) -> (u32, u32);
    /// Executa a cena inteira.
    fn draw(&mut self, scene: &Scene) -> Result<()>;
    /// Apresenta o quadro (swap buffers / upload). Pode ser no-op.
    fn present(&mut self) -> Result<()>;

    /// Redimensiona a superfície (px físicos). O conteúdo anterior é
    /// descartado; a próxima cena redesenha tudo.
    fn resize(&mut self, width: u32, height: u32) -> Result<()>;

    /// Fator de escala HiDPI (px físicos por px lógico). Padrão 1.0.
    fn scale_factor(&self) -> f32 {
        1.0
    }

    /// Ajusta o fator de escala HiDPI (px físicos por px lógico).
    /// Padrão: sem efeito — backends que desenham em coordenadas
    /// lógicas sobrescrevem. Valores <= 0 viram 1.0 no backend. O
    /// shell usa isto quando o compositor muda a escala da
    /// superfície (Fase 7); o tamanho físico é ajustado por
    /// `resize` separadamente.
    fn set_scale_factor(&mut self, _scale: f32) {}

    /// Tamanho lógico da superfície (px lógicos).
    fn logical_size(&self) -> (u32, u32) {
        let (w, h) = self.size();
        // Sem o guarda, escala 0 dividiria por zero; o `max(1.0)`
        // antigo quebrava escalas < 1 (o Niri aceita, ex. 0.5).
        let s = self.scale_factor();
        let s = if s > 0.0 { s } else { 1.0 };
        ((w as f32 / s) as u32, (h as f32 / s) as u32)
    }

    /// Largura de uma linha de texto e altura da linha, em px lógicos.
    /// Medida real (mesma fonte do desenho), não estimativa. Precisa
    /// de `&mut` porque o cache de layout do motor de texto é mutável.
    fn measure_text(&mut self, text: &str, size_px: f32) -> (f32, f32);

    /// Mede com peso específico (o painel mede o rótulo no peso
    /// em que ele é desenhado, senão a pílula nasce torta).
    /// Padrão: ignora o peso — backends com motor de texto
    /// sobrescrevem.
    fn measure_text_styled(&mut self, text: &str, size_px: f32, _weight: FontWeight) -> (f32, f32) {
        self.measure_text(text, size_px)
    }

    /// Avisa se a superfície está visível. Quando invisível, o shell
    /// suspende animações (não amostra `Animation`) e o backend pode
    /// pular o `present` (ver `GlesRenderer`). Padrão: sem efeito.
    fn set_visible(&mut self, _visible: bool) {}

    /// Executa a cena só nas regiões de `damage` (px lógicos).
    /// Padrão: redesenha tudo — backends que suportam atualização
    /// parcial sobrescrevem.
    fn draw_damaged(&mut self, scene: &Scene, damage: &[Rect]) -> Result<()> {
        let _ = damage;
        self.draw(scene)
    }
}

impl Renderer for Box<dyn Renderer> {
    fn size(&self) -> (u32, u32) {
        (**self).size()
    }
    fn draw(&mut self, scene: &Scene) -> Result<()> {
        (**self).draw(scene)
    }
    fn present(&mut self) -> Result<()> {
        (**self).present()
    }
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        (**self).resize(width, height)
    }
    fn scale_factor(&self) -> f32 {
        (**self).scale_factor()
    }
    fn set_scale_factor(&mut self, scale: f32) {
        (**self).set_scale_factor(scale)
    }
    fn measure_text(&mut self, text: &str, size_px: f32) -> (f32, f32) {
        (**self).measure_text(text, size_px)
    }
    fn measure_text_styled(&mut self, text: &str, size_px: f32, weight: FontWeight) -> (f32, f32) {
        (**self).measure_text_styled(text, size_px, weight)
    }
    fn set_visible(&mut self, visible: bool) {
        (**self).set_visible(visible)
    }
    fn draw_damaged(&mut self, scene: &Scene, damage: &[Rect]) -> Result<()> {
        (**self).draw_damaged(scene, damage)
    }
}

/// Erro de conveniência para backends indisponíveis.
pub fn unsupported(what: &str) -> Error {
    Error::Unsupported(what.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing() {
        assert_eq!(
            Color::from_hex("#2dd4bf"),
            Some(Color::rgb(0x2d, 0xd4, 0xbf))
        );
        assert_eq!(
            Color::from_hex("#0a1929e0"),
            Some(Color::rgba(0x0a, 0x19, 0x29, 0xe0))
        );
        assert_eq!(Color::from_hex("2dd4bf"), None);
        assert_eq!(Color::from_hex("#xyz"), None);
        assert_eq!(Color::from_hex("#12345"), None);
    }

    #[test]
    fn argb_packing() {
        assert_eq!(Color::rgba(1, 2, 3, 4).as_argb_u32(), 0x04010203);
    }

    #[test]
    fn blend_over_opaque_and_transparent() {
        let red = Color::rgba(255, 0, 0, 255);
        let blue = Color::rgb(0, 0, 255);
        assert_eq!(red.blend_over(blue), red);
        let clear = Color::rgba(0, 0, 0, 0);
        assert_eq!(clear.blend_over(blue), blue);
        // 50% branco sobre preto opaco -> cinza ~128, opaco.
        let half = Color::rgba(255, 255, 255, 128).blend_over(Color::rgb(0, 0, 0));
        assert_eq!(half.a, 255);
        assert!((120..=136).contains(&half.r));
    }

    #[test]
    fn rect_contains_and_intersect() {
        let r = Rect::new(10, 10, 20, 20);
        assert!(r.contains(10, 10));
        assert!(r.contains(29, 29));
        assert!(!r.contains(30, 30));
        assert!(!r.contains(9, 10));
        let o = Rect::new(25, 25, 20, 20);
        assert_eq!(o.intersect(&r), Some(Rect::new(25, 25, 5, 5)));
        let far = Rect::new(100, 100, 5, 5);
        assert_eq!(far.intersect(&r), None);
    }

    #[test]
    fn rect_inflate_and_offset() {
        let r = Rect::new(10, 10, 20, 20);
        assert_eq!(r.offset(5, -5), Rect::new(15, 5, 20, 20));
        assert_eq!(r.inflate(2, 3), Rect::new(8, 7, 24, 26));
        assert_eq!(r.inflate(-15, -15), Rect::new(25, 25, 0, 0));
    }

    #[test]
    fn gradient_color_at() {
        let g = Gradient::linear(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255), 0.0);
        assert_eq!(g.color_at(0.0), Color::rgb(0, 0, 0));
        assert_eq!(g.color_at(1.0), Color::rgb(255, 255, 255));
        let mid = g.color_at(0.5);
        assert_eq!(mid, Color::rgb(128, 128, 128));
        assert_eq!(g.color_at(2.0), Color::rgb(255, 255, 255));
    }

    #[test]
    fn gradient_three_stops() {
        let g = Gradient::three(
            Color::rgb(0, 0, 0),
            Color::rgb(255, 0, 0),
            0.55,
            Color::rgb(255, 255, 255),
            160.0,
        );
        assert_eq!(g.color_at(0.0), Color::rgb(0, 0, 0));
        assert_eq!(g.color_at(0.55), Color::rgb(255, 0, 0));
        assert_eq!(g.color_at(1.0), Color::rgb(255, 255, 255));
        // Antes do meio só o canal vermelho sobe.
        assert_eq!(g.color_at(0.275).g, 0);
        assert_eq!(FontWeight::Medium.value(), 500);
        assert_eq!(FontWeight::Semibold.value(), 600);
        assert_eq!(FontWeight::Bold.value(), 600);
    }

    #[test]
    fn image_id_is_content_hash() {
        let a = Image::solid(2, 2, Color::rgb(1, 2, 3)).unwrap();
        let b = Image::solid(2, 2, Color::rgb(1, 2, 3)).unwrap();
        let c = Image::solid(2, 2, Color::rgb(1, 2, 4)).unwrap();
        assert_eq!(a.id(), b.id());
        assert_ne!(a.id(), c.id());
        assert!(Image::new(2, 2, vec![0; 3]).is_none());
        assert!(Image::from_rgba8(1, 1, &[255, 0, 0, 255]).is_some());
        assert!(Image::from_rgba8(1, 1, &[255, 0, 0]).is_none());
    }

    #[test]
    fn easing_and_animation() {
        assert_eq!(Easing::Linear.apply(0.25), 0.25);
        assert_eq!(Easing::EaseIn.apply(0.5), 0.25);
        assert_eq!(Easing::EaseOut.apply(0.5), 0.75);
        assert_eq!(Easing::EaseInOut.apply(0.5), 0.5);
        let a = Animation::new(0.0, 100.0, 1000, Easing::Linear, 0);
        assert_eq!(a.value_at(0), 0.0);
        assert_eq!(a.value_at(500), 50.0);
        assert_eq!(a.value_at(1000), 100.0);
        assert_eq!(a.value_at(2000), 100.0);
        assert!(a.is_finished(1000));
        assert!(!a.is_finished(999));
        let zero = Animation::new(0.0, 10.0, 0, Easing::Linear, 0);
        assert_eq!(zero.value_at(0), 10.0);
    }

    #[test]
    fn merge_damage_merges_overlap_keeps_far_apart() {
        let a = Rect::new(0, 0, 10, 10);
        let b = Rect::new(5, 5, 10, 10);
        let c = Rect::new(100, 100, 10, 10);
        let merged = merge_damage(&[a, b, c]);
        assert_eq!(merged.len(), 2);
        assert!(merged.contains(&Rect::new(0, 0, 15, 15)));
        assert!(merged.contains(&c));
        let empty = merge_damage(&[Rect::new(0, 0, 0, 5)]);
        assert!(empty.is_empty());
    }

    #[test]
    fn scene_records_commands_in_order() {
        let mut s = Scene::new();
        s.clear(Color::rgb(0, 0, 0));
        s.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(255, 0, 0), 0);
        s.text(
            "Olá",
            0,
            0,
            TextStyle::new(16.0, Color::rgb(255, 255, 255)),
            None,
        );
        assert_eq!(s.commands.len(), 3);
        assert!(matches!(s.commands[0], DrawCommand::Clear(_)));
        assert!(matches!(s.commands[2], DrawCommand::Text { .. }));
    }
}
