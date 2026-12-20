//! Backend de renderização por software.
//!
//! Desenha num framebuffer `Vec<u32>` (ARGB) em RAM. É o backend de
//! referência e de testes: não precisa de GPU, EGL ou Wayland. Também é
//! o fallback real para hardware sem aceleração (ex.: o alvo Ironlake,
//! se o GLES2 falhar).
//!
//! Primitivas implementadas: retângulos com cantos arredondados,
//! gradientes lineares, bordas, sombras (box blur real, 3 passes),
//! imagens (vizinho mais próximo), texto (via `polvo-text`) e
//! atualização parcial por dano. Sem antialiasing (cantos são
//! serrilhados em 1 px — o GLES faz AA no shader; ver ADR 0007).
//!
//! Sem alocação por quadro no caminho quente: o buffer de sombra é
//! reutilizado e só cresce; o layout de texto vive no cache do
//! `TextEngine` (`Rc`). A lista de dano é reutilizada internamente.

use polvo_core::Result;
use polvo_renderer::{Border, Color, DrawCommand, Gradient, Rect, Renderer, Scene, Shadow};
use polvo_text::{GlyphKind, TextEngine};

/// Sprite de sombra em cache: o alfa já desfocado de uma forma
/// (`width` × `height`, raio `radius`, blur `blur`). A cor e a
/// posição **não** entram na chave: a cor é aplicada na composição
/// e a posição só desloca o retângulo de destino. Na grade, os 24
/// cartões têm a mesma forma — 1 blur em vez de 24 por quadro
/// (Fase 8: era ~70% do tempo do quadro; ver
/// `docs/benchmarks/fase8.md`).
#[derive(Debug)]
struct ShadowSprite {
    width: u32,
    height: u32,
    radius: u32,
    blur: u32,
    /// Alfa desfocado, tamanho (width + 2*blur + 2) ×
    /// (height + 2*blur + 2) — determinado pela chave.
    alpha: Vec<u8>,
}

/// Renderizador por software sobre um framebuffer ARGB.
pub struct SoftwareRenderer {
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    scale: f32,
    visible: bool,
    text_engine: Option<TextEngine>,
    text_warned: bool,
    /// Buffer de alfa reutilizado para sombras (tamanho = sombra+blur).
    shadow_alpha: Vec<u8>,
    shadow_tmp: Vec<u8>,
    shadow_w: usize,
    shadow_h: usize,
    /// Cache de sprites de sombra por (largura, altura, raio, blur).
    /// Limitado a poucos sprites pequenos (ver `SHADOW_CACHE_MAX_*`):
    /// sombras grandes demais não entram e seguem o caminho antigo
    /// (re-blur por quadro), para o cache nunca crescer sem limite.
    shadow_cache: Vec<ShadowSprite>,
    /// Lista de dano reutilizada por `draw_damaged`.
    damage_buf: Vec<Rect>,
    /// Dano já fundido, reutilizado por `draw_damaged`.
    damage_merged: Vec<Rect>,
}

/// Máximo de sprites no cache de sombra (LRU: o mais antigo sai).
const SHADOW_CACHE_MAX_ENTRIES: usize = 8;
/// Só entram no cache sprites de até 256 KiB de alfa (ex.: um cartão
/// de grade 160×160 com blur 8 tem ~178×178 ≈ 31 KiB). Sombras de
/// tela cheia (~2 MiB) ficam fora — o custo delas é o de antes.
const SHADOW_CACHE_MAX_BYTES: usize = 256 * 1024;

impl SoftwareRenderer {
    /// Cria um framebuffer `width x height`, zerado (transparente).
    /// Dimensão zero é erro de programação: retorna `None`.
    /// O motor de texto é criado aqui; se não houver fonte no
    /// sistema, o renderizador continua sem texto (avisa por log na
    /// primeira tentativa de desenhar texto).
    pub fn new(width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let count = width.checked_mul(height)? as usize;
        let text_engine = match TextEngine::new() {
            Ok(e) => Some(e),
            Err(err) => {
                log::warn!("SoftwareRenderer sem texto: {err}");
                None
            }
        };
        Some(Self {
            width,
            height,
            pixels: vec![0; count],
            scale: 1.0,
            visible: true,
            text_engine,
            text_warned: false,
            shadow_alpha: Vec::new(),
            shadow_tmp: Vec::new(),
            shadow_w: 0,
            shadow_h: 0,
            shadow_cache: Vec::new(),
            damage_buf: Vec::new(),
            damage_merged: Vec::new(),
        })
    }

    /// Pixel em (x, y), ou `None` fora dos limites.
    pub fn pixel(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(self.pixels[(y * self.width + x) as usize])
    }

    /// Acesso direto ao framebuffer (leitura, para testes e para o
    /// futuro upload para uma superfície Wayland).
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Quantos sprites há no cache de sombra (só para testes).
    #[cfg(test)]
    fn shadow_cache_len(&self) -> usize {
        self.shadow_cache.len()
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

    /// Mistura source-over de `src` (ARGB) sobre o pixel do destino.
    /// Caminho rápido para destino opaco (o caso do shell: o
    /// framebuffer fica opaco após o primeiro `Clear` opaco): mistura
    /// os canais R/B em paralelo com u64 e sem divisão — erro de no
    /// máximo 1 LSB por canal (usa `>> 8` em vez de `/ 255`). O
    /// caminho geral (destino translúcido) continua exato.
    #[inline]
    fn blend_pixel(dst: &mut u32, src: u32) {
        let sa = src >> 24;
        if sa == 0 {
            return;
        }
        if sa == 255 {
            *dst = src;
            return;
        }
        let d = *dst;
        if d >> 24 == 255 {
            let inv = 255 - sa;
            let rb = (((src & 0x00FF_00FF) as u64 * sa as u64
                + (d & 0x00FF_00FF) as u64 * inv as u64)
                >> 8) as u32
                & 0x00FF_00FF;
            let g = (((((src >> 8) & 0xFF) * sa + ((d >> 8) & 0xFF) * inv) >> 8) & 0xFF) << 8;
            *dst = 0xFF00_0000 | rb | g;
            return;
        }
        let da = d >> 24;
        let out_a = sa + (da * (255 - sa) + 127) / 255;
        let blend = |s: u32, dd: u32| -> u32 {
            (s * sa + (dd * da * (255 - sa) + 127) / 255) / out_a.max(1)
        };
        *dst = (out_a << 24)
            | (blend((src >> 16) & 0xff, (d >> 16) & 0xff) << 16)
            | (blend((src >> 8) & 0xff, (d >> 8) & 0xff) << 8)
            | blend(src & 0xff, d & 0xff);
    }

    /// Intervalo horizontal [x0, x1) de um retângulo arredondado na
    /// linha `y` (coordenadas já físicas). Fora do retângulo: `None`.
    fn rounded_row_span(rect: Rect, radius: u32, y: i32) -> Option<(i32, i32)> {
        if y < rect.y || y >= rect.y + rect.height as i32 {
            return None;
        }
        let r = (radius as i32)
            .min((rect.width / 2) as i32)
            .min((rect.height / 2) as i32);
        if r <= 0 {
            return Some((rect.x, rect.x + rect.width as i32));
        }
        let top = rect.y;
        let bottom = rect.y + rect.height as i32;
        let inset = |center_y: f32| -> f32 {
            // Distância do centro da linha ao centro do círculo do canto.
            let dyc = (y as f32 + 0.5) - center_y;
            if dyc.abs() >= r as f32 {
                return 0.0;
            }
            let half_chord = ((r * r) as f32 - dyc * dyc).sqrt();
            r as f32 - half_chord
        };
        let top_inset = if y < top + r {
            inset(top as f32 + r as f32 - 0.5)
        } else {
            0.0
        };
        // Centro do círculo inferior: bottom - r (o sinal
        // trocado aqui deixava os cantos de baixo quadrados).
        let bot_inset = if y >= bottom - r {
            inset(bottom as f32 - r as f32 + 0.5)
        } else {
            0.0
        };
        let ins = top_inset.max(bot_inset);
        let x0 = (rect.x as f32 + ins).ceil() as i32;
        let x1 = (rect.x as f32 + rect.width as f32 - ins).floor() as i32;
        if x1 <= x0 {
            None
        } else {
            Some((x0, x1))
        }
    }

    /// Preenche um retângulo arredondado com `color`, recortado por
    /// `clip`. Cor opaca usa `fill` por linha (rápido); translúcida
    /// mistura pixel a pixel.
    fn fill_rounded(&mut self, rect: Rect, color: Color, radius: u32, clip: &Rect) {
        let Some(area) = rect.intersect(clip) else {
            return;
        };
        let argb = color.as_argb_u32();
        for y in area.y..area.y + area.height as i32 {
            let Some((mut x0, mut x1)) = Self::rounded_row_span(rect, radius, y) else {
                continue;
            };
            x0 = x0.max(area.x);
            x1 = x1.min(area.x + area.width as i32);
            if x1 <= x0 {
                continue;
            }
            let start = (y * self.width as i32 + x0) as usize;
            let end = start + (x1 - x0) as usize;
            if color.a == 255 {
                self.pixels[start..end].fill(argb);
            } else {
                for px in &mut self.pixels[start..end] {
                    Self::blend_pixel(px, argb);
                }
            }
        }
    }

    fn fill_gradient(&mut self, rect: Rect, grad: Gradient, radius: u32, clip: &Rect) {
        let Some(area) = rect.intersect(clip) else {
            return;
        };
        // Direção do gradiente (0° = esquerda→direita).
        let angle = grad.angle_deg.to_radians();
        let (dx, dy) = (angle.cos(), angle.sin());
        let (cx, cy) = (
            rect.x as f32 + rect.width as f32 / 2.0,
            rect.y as f32 + rect.height as f32 / 2.0,
        );
        let half = (rect.width as f32 * dx.abs() + rect.height as f32 * dy.abs()) / 2.0;
        // Só o gradiente vertical (direção ~90°) tem `t` constante na
        // linha e permite preencher a linha com uma cor só. O
        // horizontal varia `t` ao longo de x e precisa do loop por pixel.
        let vertical = dx.abs() < 0.01;
        for y in area.y..area.y + area.height as i32 {
            let Some((mut x0, mut x1)) = Self::rounded_row_span(rect, radius, y) else {
                continue;
            };
            x0 = x0.max(area.x);
            x1 = x1.min(area.x + area.width as i32);
            if x1 <= x0 {
                continue;
            }
            let row_t = |x: i32| -> f32 {
                if half <= 0.0 {
                    return 0.0;
                }
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                ((px - cx) * dx + (py - cy) * dy) / half * 0.5 + 0.5
            };
            let start = (y * self.width as i32 + x0) as usize;
            if vertical {
                // Gradiente alinhado ao eixo: `t` é constante na linha.
                let c = grad.color_at(row_t(x0));
                let argb = c.as_argb_u32();
                if c.a == 255 {
                    self.pixels[start..start + (x1 - x0) as usize].fill(argb);
                } else {
                    for px in &mut self.pixels[start..start + (x1 - x0) as usize] {
                        Self::blend_pixel(px, argb);
                    }
                }
            } else {
                for (i, px) in self.pixels[start..start + (x1 - x0) as usize]
                    .iter_mut()
                    .enumerate()
                {
                    let c = grad.color_at(row_t(x0 + i as i32));
                    Self::blend_pixel(px, c.as_argb_u32());
                }
            }
        }
    }

    fn draw_border(&mut self, rect: Rect, border: Border, radius: u32, clip: &Rect) {
        if border.width == 0 {
            return;
        }
        let Some(area) = rect.intersect(clip) else {
            return;
        };
        let inner = rect.inflate(-(border.width as i32), -(border.width as i32));
        let inner_radius = radius.saturating_sub(border.width);
        let argb = border.color.as_argb_u32();
        for y in area.y..area.y + area.height as i32 {
            let Some((mut ox0, mut ox1)) = Self::rounded_row_span(rect, radius, y) else {
                continue;
            };
            ox0 = ox0.max(area.x);
            ox1 = ox1.min(area.x + area.width as i32);
            if ox1 <= ox0 {
                continue;
            }
            let inner_span = Self::rounded_row_span(inner, inner_radius, y);
            let (ix0, ix1) = match inner_span {
                Some((a, b)) => (a.max(area.x), b.min(area.x + area.width as i32)),
                // Linha fora do retângulo interno: tudo é borda.
                None => (ox1, ox1),
            };
            let row = y * self.width as i32;
            let fill = |pixels: &mut [u32], x0: i32, x1: i32| {
                if x1 <= x0 {
                    return;
                }
                let s = (row + x0) as usize;
                let e = s + (x1 - x0) as usize;
                if border.color.a == 255 {
                    pixels[s..e].fill(argb);
                } else {
                    for px in &mut pixels[s..e] {
                        Self::blend_pixel(px, argb);
                    }
                }
            };
            fill(&mut self.pixels, ox0, ix0.min(ox1));
            fill(&mut self.pixels, ix1.max(ox0), ox1);
        }
    }

    /// Box blur separável (3 passes) sobre um buffer de alfa.
    fn blur_alpha(buf: &mut Vec<u8>, tmp: &mut Vec<u8>, w: usize, h: usize, radius: usize) {
        if radius == 0 || w == 0 || h == 0 {
            return;
        }
        let passes = 3;
        let r = radius.div_ceil(passes);
        for _ in 0..passes {
            // Horizontal.
            for y in 0..h {
                let row = &buf[y * w..(y + 1) * w];
                let out = &mut tmp[y * w..(y + 1) * w];
                let mut sum: u32 = 0;
                for x in 0..w {
                    let add = row[(x + r).min(w - 1)] as u32;
                    let sub = if x > r { row[x - r - 1] as u32 } else { 0 };
                    // Janela deslizante: soma dos 2r+1 vizinhos.
                    if x == 0 {
                        sum = 0;
                        for k in 0..=(2 * r) {
                            sum += row[k.min(w - 1)] as u32;
                        }
                    } else {
                        sum = sum + add - sub;
                    }
                    out[x] = (sum / (2 * r + 1) as u32) as u8;
                }
            }
            std::mem::swap(buf, tmp);
            // Vertical.
            for x in 0..w {
                let mut sum: u32 = 0;
                for y in 0..h {
                    let add = buf[((y + r).min(h - 1)) * w + x] as u32;
                    let sub = if y > r {
                        buf[(y - r - 1) * w + x] as u32
                    } else {
                        0
                    };
                    if y == 0 {
                        sum = 0;
                        for k in 0..=(2 * r) {
                            sum += buf[k.min(h - 1) * w + x] as u32;
                        }
                    } else {
                        sum = sum + add - sub;
                    }
                    tmp[y * w + x] = (sum / (2 * r + 1) as u32) as u8;
                }
            }
            std::mem::swap(buf, tmp);
        }
    }

    /// Rasteriza a forma da sombra no buffer de alfa e aplica o box
    /// blur. O resultado fica em `self.shadow_alpha[..bw * bh]`.
    /// (`blur_alpha` faz 3 passes com 2 trocas cada — o resultado
    /// volta para `shadow_alpha`.)
    fn build_shadow_alpha(
        &mut self,
        shape: &Rect,
        bounds: &Rect,
        radius: u32,
        blur: usize,
        bw: usize,
        bh: usize,
    ) {
        if self.shadow_w < bw || self.shadow_h < bh {
            self.shadow_alpha = vec![0; bw * bh];
            self.shadow_tmp = vec![0; bw * bh];
            self.shadow_w = bw;
            self.shadow_h = bh;
        } else {
            self.shadow_alpha[..bw * bh].fill(0);
        }
        // Desenha a forma da sombra no buffer de alfa.
        for y in 0..bh as i32 {
            let gy = bounds.y + y;
            let Some((x0, x1)) = Self::rounded_row_span(*shape, radius, gy) else {
                continue;
            };
            let lx0 = (x0 - bounds.x).max(0) as usize;
            let lx1 = (x1 - bounds.x).min(bw as i32).max(0) as usize;
            if lx1 > lx0 {
                self.shadow_alpha[y as usize * bw + lx0..y as usize * bw + lx1].fill(255);
            }
        }
        Self::blur_alpha(&mut self.shadow_alpha, &mut self.shadow_tmp, bw, bh, blur);
    }

    fn draw_shadow(&mut self, rect: Rect, shadow: Shadow, radius: u32, clip: &Rect) {
        let blur = shadow.blur as usize;
        let shape = rect.offset(shadow.offset_x, shadow.offset_y);
        let bounds = shape.inflate(blur as i32 + 1, blur as i32 + 1);
        let Some(area) = bounds.intersect(clip) else {
            return;
        };
        let bw = bounds.width as usize;
        let bh = bounds.height as usize;
        // Sprite pequeno o bastante para o cache? Se sim, o blur é
        // pago uma vez por forma distinta; as repetições (os 24
        // cartões idênticos da grade) só compõem.
        let cacheable = bw.saturating_mul(bh) <= SHADOW_CACHE_MAX_BYTES;
        let cached = if cacheable {
            self.shadow_cache.iter().position(|s| {
                s.width == rect.width
                    && s.height == rect.height
                    && s.radius == radius
                    && s.blur == shadow.blur
            })
        } else {
            None
        };
        let alpha: &[u8] = match cached {
            Some(pos) => {
                // Acerto: move para o fim (mais recente, LRU).
                let sprite = self.shadow_cache.remove(pos);
                self.shadow_cache.push(sprite);
                &self.shadow_cache[self.shadow_cache.len() - 1].alpha
            }
            None => {
                self.build_shadow_alpha(&shape, &bounds, radius, blur, bw, bh);
                if cacheable {
                    // Guarda uma cópia no cache (uma alocação por
                    // forma distinta, amortizada nos quadros
                    // seguintes); o scratch segue como buffer de
                    // trabalho para a próxima forma nova.
                    if self.shadow_cache.len() >= SHADOW_CACHE_MAX_ENTRIES {
                        self.shadow_cache.remove(0);
                    }
                    self.shadow_cache.push(ShadowSprite {
                        width: rect.width,
                        height: rect.height,
                        radius,
                        blur: shadow.blur,
                        alpha: self.shadow_alpha[..bw * bh].to_vec(),
                    });
                }
                &self.shadow_alpha[..bw * bh]
            }
        };
        // Compõe a sombra no framebuffer, por linha (fatias evitam o
        // `y * width + x` por pixel — a composição de 24 sombras
        // passa por ~760 mil px por quadro na grade).
        let a = shadow.color.a;
        let fb_w = self.width as usize;
        let color_rgb = ((shadow.color.r as u32) << 16)
            | ((shadow.color.g as u32) << 8)
            | (shadow.color.b as u32);
        for y in area.y..area.y + area.height as i32 {
            let ly = (y - bounds.y) as usize;
            let lx0 = (area.x - bounds.x) as usize;
            let row_start = y as usize * fb_w + area.x as usize;
            let px_row = &mut self.pixels[row_start..row_start + area.width as usize];
            let al_row = &alpha[ly * bw + lx0..ly * bw + lx0 + area.width as usize];
            for (px, &av) in px_row.iter_mut().zip(al_row.iter()) {
                let sa = av as u32 * a as u32 / 255;
                if sa == 0 {
                    continue;
                }
                Self::blend_pixel(px, (sa << 24) | color_rgb);
            }
        }
    }

    fn draw_image(&mut self, rect: Rect, image: &polvo_renderer::Image, opacity: f32, clip: &Rect) {
        if opacity <= 0.0 || rect.width == 0 || rect.height == 0 {
            return;
        }
        let Some(area) = rect.intersect(clip) else {
            return;
        };
        for y in area.y..area.y + area.height as i32 {
            let sy = ((y - rect.y) as u32 * image.height / rect.height).min(image.height - 1);
            for x in area.x..area.x + area.width as i32 {
                let sx = ((x - rect.x) as u32 * image.width / rect.width).min(image.width - 1);
                let src = image.pixels[(sy * image.width + sx) as usize];
                let sa = ((src >> 24) as f32 * opacity).round() as u32;
                if sa == 0 {
                    continue;
                }
                let argb = if sa == 255 {
                    src
                } else {
                    (sa << 24) | (src & 0x00ff_ffff)
                };
                let idx = (y * self.width as i32 + x) as usize;
                Self::blend_pixel(&mut self.pixels[idx], argb);
            }
        }
    }

    fn draw_text(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        style: polvo_renderer::TextStyle,
        max_width: Option<f32>,
        clip: &Rect,
    ) {
        let Some(engine) = self.text_engine.as_mut() else {
            if !self.text_warned {
                self.text_warned = true;
                log::warn!("SoftwareRenderer: texto ignorado (sem fonte no sistema)");
            }
            return;
        };
        let size_px = style.size_px * self.scale;
        let layout = engine.layout_styled(
            text,
            size_px,
            style.weight.value(),
            None,
            max_width.map(|w| w * self.scale),
        );
        // Alinhamento dentro de max_width.
        let mut ox = self.phys(x);
        if let Some(mw) = max_width {
            let mw_phys = mw * self.scale;
            let extra = mw_phys - layout.width;
            if extra > 0.0 {
                ox += match style.align {
                    polvo_renderer::TextAlign::Left => 0,
                    polvo_renderer::TextAlign::Center => (extra / 2.0) as i32,
                    polvo_renderer::TextAlign::Right => extra as i32,
                };
            }
        }
        let oy = self.phys(y);
        let color = style.color;
        for g in &layout.glyphs {
            let gx = ox + g.x;
            let gy = oy + g.y;
            let gw = g.width as i32;
            let gh = g.height as i32;
            // Recorte do glifo contra o clip e os limites.
            let cx0 = gx.max(clip.x).max(0);
            let cy0 = gy.max(clip.y).max(0);
            let cx1 = (gx + gw)
                .min(clip.x + clip.width as i32)
                .min(self.width as i32);
            let cy1 = (gy + gh)
                .min(clip.y + clip.height as i32)
                .min(self.height as i32);
            if cx1 <= cx0 || cy1 <= cy0 {
                continue;
            }
            for py in cy0..cy1 {
                for px in cx0..cx1 {
                    let lx = (px - gx) as usize;
                    let ly = (py - gy) as usize;
                    let idx = (py * self.width as i32 + px) as usize;
                    match g.kind {
                        GlyphKind::Mask => {
                            let a = g.data[ly * g.width as usize + lx] as u32;
                            if a == 0 {
                                continue;
                            }
                            let sa = a * color.a as u32 / 255;
                            let argb = (sa << 24)
                                | ((color.r as u32) << 16)
                                | ((color.g as u32) << 8)
                                | (color.b as u32);
                            Self::blend_pixel(&mut self.pixels[idx], argb);
                        }
                        GlyphKind::Color => {
                            // BGRA -> ARGB.
                            let o = (ly * g.width as usize + lx) * 4;
                            let (b, gg, r, a) = (
                                g.data[o] as u32,
                                g.data[o + 1] as u32,
                                g.data[o + 2] as u32,
                                g.data[o + 3] as u32,
                            );
                            if a == 0 {
                                continue;
                            }
                            let argb = (a << 24) | (r << 16) | (gg << 8) | b;
                            Self::blend_pixel(&mut self.pixels[idx], argb);
                        }
                    }
                }
            }
        }
    }

    fn draw_impl(&mut self, scene: &Scene, clips: &[Rect]) {
        for clip in clips {
            for cmd in &scene.commands {
                match cmd {
                    DrawCommand::Clear(color) => {
                        let argb = color.as_argb_u32();
                        let bounds = Rect::new(0, 0, self.width, self.height);
                        if let Some(area) = clip.intersect(&bounds) {
                            if color.a == 255 {
                                for y in area.y..area.y + area.height as i32 {
                                    let s = (y * self.width as i32 + area.x) as usize;
                                    self.pixels[s..s + area.width as usize].fill(argb);
                                }
                            } else {
                                for y in area.y..area.y + area.height as i32 {
                                    for x in area.x..area.x + area.width as i32 {
                                        let idx = (y * self.width as i32 + x) as usize;
                                        Self::blend_pixel(&mut self.pixels[idx], argb);
                                    }
                                }
                            }
                        }
                    }
                    DrawCommand::FillRect {
                        rect,
                        color,
                        radius,
                    } => {
                        self.fill_rounded(
                            self.phys_rect(*rect),
                            *color,
                            (*radius as f32 * self.scale) as u32,
                            clip,
                        );
                    }
                    DrawCommand::Gradient {
                        rect,
                        gradient,
                        radius,
                    } => {
                        self.fill_gradient(
                            self.phys_rect(*rect),
                            *gradient,
                            (*radius as f32 * self.scale) as u32,
                            clip,
                        );
                    }
                    DrawCommand::Border {
                        rect,
                        border,
                        radius,
                    } => {
                        let b = Border::new(
                            (border.width as f32 * self.scale).round() as u32,
                            border.color,
                        );
                        self.draw_border(
                            self.phys_rect(*rect),
                            b,
                            (*radius as f32 * self.scale) as u32,
                            clip,
                        );
                    }
                    DrawCommand::Shadow {
                        rect,
                        shadow,
                        radius,
                    } => {
                        let s = Shadow::new(
                            self.phys(shadow.offset_x),
                            self.phys(shadow.offset_y),
                            (shadow.blur as f32 * self.scale).round() as u32,
                            shadow.color,
                        );
                        self.draw_shadow(
                            self.phys_rect(*rect),
                            s,
                            (*radius as f32 * self.scale) as u32,
                            clip,
                        );
                    }
                    DrawCommand::Image {
                        rect,
                        image,
                        opacity,
                    } => {
                        self.draw_image(self.phys_rect(*rect), image, *opacity, clip);
                    }
                    DrawCommand::Text {
                        text,
                        x,
                        y,
                        style,
                        max_width,
                    } => {
                        self.draw_text(text, *x, *y, *style, *max_width, clip);
                    }
                }
            }
        }
    }
}

impl Renderer for SoftwareRenderer {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn draw(&mut self, scene: &Scene) -> Result<()> {
        let bounds = Rect::new(0, 0, self.width, self.height);
        self.draw_impl(scene, &[bounds]);
        Ok(())
    }

    fn present(&mut self) -> Result<()> {
        // Sem saída: o framebuffer é lido por quem chamou. O upload
        // para Wayland (shm) chega na Fase 4, com o shell.
        Ok(())
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 {
            return Err(polvo_core::Error::Renderer(
                "resize com dimensão zero".to_string(),
            ));
        }
        let count = width
            .checked_mul(height)
            .ok_or_else(|| polvo_core::Error::Renderer("resize overflow".to_string()))?
            as usize;
        self.width = width;
        self.height = height;
        self.pixels = vec![0; count];
        Ok(())
    }

    fn scale_factor(&self) -> f32 {
        self.scale
    }

    /// Ajusta a escala; `resize` não toca nela (Fase 7): trocar
    /// o tamanho físico não muda a escala lógica.
    fn set_scale_factor(&mut self, scale: f32) {
        self.scale = if scale > 0.0 { scale } else { 1.0 };
    }

    fn measure_text(&mut self, text: &str, size_px: f32) -> (f32, f32) {
        self.measure_text_styled(text, size_px, polvo_renderer::FontWeight::Regular)
    }

    fn measure_text_styled(
        &mut self,
        text: &str,
        size_px: f32,
        weight: polvo_renderer::FontWeight,
    ) -> (f32, f32) {
        match self.text_engine.as_mut() {
            Some(engine) => engine.measure_styled(text, size_px, weight.value()),
            None => (0.0, 0.0),
        }
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn draw_damaged(&mut self, scene: &Scene, damage: &[Rect]) -> Result<()> {
        if damage.is_empty() {
            return Ok(());
        }
        self.damage_buf.clear();
        let bounds = Rect::new(0, 0, self.width, self.height);
        for d in damage {
            let pd = self.phys_rect(*d);
            if let Some(c) = pd.intersect(&bounds) {
                self.damage_buf.push(c);
            }
        }
        let mut merged = std::mem::take(&mut self.damage_merged);
        polvo_renderer::merge_damage_into(&self.damage_buf, &mut merged);
        self.draw_impl(scene, &merged);
        self.damage_merged = merged;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use polvo_renderer::{FontWeight, Gradient, Image, Shadow, TextAlign, TextStyle};

    fn renderer(w: u32, h: u32) -> SoftwareRenderer {
        SoftwareRenderer::new(w, h).unwrap()
    }

    #[test]
    fn zero_size_is_rejected() {
        assert!(SoftwareRenderer::new(0, 10).is_none());
        assert!(SoftwareRenderer::new(10, 0).is_none());
    }

    #[test]
    fn clear_and_fill_pixels() {
        let mut r = renderer(4, 4);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(10, 20, 30));
        scene.fill_rect(Rect::new(1, 1, 2, 2), Color::rgb(255, 0, 0), 0);
        r.draw(&scene).unwrap();
        assert_eq!(r.pixel(0, 0), Some(Color::rgb(10, 20, 30).as_argb_u32()));
        assert_eq!(r.pixel(1, 1), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(2, 2), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(3, 3), Some(Color::rgb(10, 20, 30).as_argb_u32()));
    }

    #[test]
    fn rect_partly_outside_is_clipped_not_panicking() {
        let mut r = renderer(4, 4);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.fill_rect(Rect::new(3, 3, 10, 10), Color::rgb(0, 255, 0), 0);
        scene.fill_rect(Rect::new(-5, -5, 2, 2), Color::rgb(0, 0, 255), 0);
        r.draw(&scene).unwrap();
        assert_eq!(r.pixel(3, 3), Some(Color::rgb(0, 255, 0).as_argb_u32()));
        assert_eq!(r.pixel(0, 0), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(4, 0), None);
    }

    #[test]
    fn rounded_corners_cut_the_corner_pixel() {
        // Raio 4 num quadrado 10x10: o pixel (0,0) fica fora do círculo.
        let mut r = renderer(10, 10);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(255, 255, 255), 4);
        r.draw(&scene).unwrap();
        assert_eq!(r.pixel(0, 0), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(9, 0), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(5, 5), Some(Color::rgb(255, 255, 255).as_argb_u32()));
        assert_eq!(r.pixel(5, 0), Some(Color::rgb(255, 255, 255).as_argb_u32()));
        // Cantos inferiores também cortam.
        assert_eq!(r.pixel(0, 9), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(9, 9), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(5, 9), Some(Color::rgb(255, 255, 255).as_argb_u32()));
        // Raio 0 não corta nada.
        let mut r2 = renderer(4, 4);
        let mut s2 = Scene::new();
        s2.fill_rect(Rect::new(0, 0, 4, 4), Color::rgb(255, 255, 255), 0);
        r2.draw(&s2).unwrap();
        assert_eq!(
            r2.pixel(0, 0),
            Some(Color::rgb(255, 255, 255).as_argb_u32())
        );
    }

    #[test]
    fn translucent_fill_blends_over_clear() {
        let mut r = renderer(2, 2);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.fill_rect(Rect::new(0, 0, 2, 2), Color::rgba(255, 255, 255, 128), 0);
        r.draw(&scene).unwrap();
        let p = r.pixel(0, 0).unwrap();
        let diff = |a: u32, b: u32| a.abs_diff(b);
        assert!(diff((p >> 16) & 0xff, 128) <= 1, "got {p:#x}");
        assert_eq!(p >> 24, 255);
    }

    #[test]
    fn translucent_blend_matches_reference_within_one_lsb() {
        // O caminho rápido (destino opaco) pode errar 1 LSB por canal
        // (usa >> 8 em vez de / 255); o teste confere o limite.
        for (src, dst) in [
            (Color::rgba(255, 255, 255, 128), Color::rgb(0, 0, 0)),
            (Color::rgba(200, 30, 90, 200), Color::rgb(10, 25, 41)),
            (Color::rgba(0, 255, 0, 1), Color::rgb(255, 255, 255)),
            (Color::rgba(10, 20, 30, 254), Color::rgb(250, 240, 230)),
        ] {
            let mut r = renderer(1, 1);
            let mut scene = Scene::new();
            scene.clear(dst);
            scene.fill_rect(Rect::new(0, 0, 1, 1), src, 0);
            r.draw(&scene).unwrap();
            let got = r.pixel(0, 0).unwrap();
            let want = src.blend_over(dst).as_argb_u32();
            for shift in [24, 16, 8, 0] {
                let g = (got >> shift) & 0xff;
                let w = (want >> shift) & 0xff;
                assert!(
                    g.abs_diff(w) <= 1,
                    "src {src:?} sobre dst {dst:?}: canal {shift} = {g}, esperado {w}"
                );
            }
        }
    }

    #[test]
    fn gradient_endpoints_match() {
        let mut r = renderer(10, 1);
        let mut scene = Scene::new();
        scene.gradient(
            Rect::new(0, 0, 10, 1),
            Gradient::linear(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255), 0.0),
            0,
        );
        r.draw(&scene).unwrap();
        let left = r.pixel(0, 0).unwrap();
        let right = r.pixel(9, 0).unwrap();
        assert!(
            ((left >> 16) & 0xff) < 32,
            "esquerda devia ser escura: {left:#x}"
        );
        assert!(
            ((right >> 16) & 0xff) > 220,
            "direita devia ser clara: {right:#x}"
        );
    }

    #[test]
    fn border_draws_only_the_edge() {
        let mut r = renderer(10, 10);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.border(
            Rect::new(0, 0, 10, 10),
            Border::new(2, Color::rgb(255, 0, 0)),
            0,
        );
        r.draw(&scene).unwrap();
        assert_eq!(r.pixel(0, 0), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(1, 5), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(5, 5), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(7, 7), Some(Color::rgb(0, 0, 0).as_argb_u32()));
        // Borda de 2 px: linhas 8-9 e colunas 8-9 são borda.
        assert_eq!(r.pixel(8, 8), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(8, 5), Some(Color::rgb(255, 0, 0).as_argb_u32()));
    }

    #[test]
    fn shadow_appears_offset_from_the_rect() {
        let mut r = renderer(20, 20);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(255, 255, 255));
        scene.shadow(
            Rect::new(2, 2, 8, 8),
            Shadow::new(2, 2, 2, Color::rgba(0, 0, 0, 200)),
            0,
        );
        scene.fill_rect(Rect::new(2, 2, 8, 8), Color::rgb(0, 0, 255), 0);
        r.draw(&scene).unwrap();
        // Dentro do retângulo: azul. Fora, à direita/abaixo: sombra escura.
        assert_eq!(r.pixel(5, 5), Some(Color::rgb(0, 0, 255).as_argb_u32()));
        let sh = r.pixel(11, 11).unwrap();
        assert!(((sh >> 16) & 0xff) < 200, "sombra devia escurecer: {sh:#x}");
        // Longe da sombra: branco.
        assert_eq!(
            r.pixel(19, 19),
            Some(Color::rgb(255, 255, 255).as_argb_u32())
        );
    }

    #[test]
    fn image_blit_scales_and_clips() {
        let mut r = renderer(4, 4);
        let img = Image::solid(2, 2, Color::rgb(0, 255, 0)).unwrap();
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.image(Rect::new(1, 1, 2, 2), Arc::new(img), 1.0);
        r.draw(&scene).unwrap();
        assert_eq!(r.pixel(1, 1), Some(Color::rgb(0, 255, 0).as_argb_u32()));
        assert_eq!(r.pixel(2, 2), Some(Color::rgb(0, 255, 0).as_argb_u32()));
        assert_eq!(r.pixel(0, 0), Some(Color::rgb(0, 0, 0).as_argb_u32()));
    }

    #[test]
    fn text_draws_visible_pixels() {
        let mut r = renderer(200, 40);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.text(
            "Polvo",
            2,
            2,
            TextStyle::new(24.0, Color::rgb(255, 255, 255)),
            None,
        );
        r.draw(&scene).unwrap();
        let any_white = r.pixels().iter().any(|&p| (p & 0x00ff_ffff) > 0x808080);
        assert!(any_white, "texto deveria ter desenhado pixels claros");
    }

    #[test]
    fn damage_only_redraws_the_damaged_region() {
        let mut r = renderer(10, 10);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(0, 0, 0));
        scene.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(255, 0, 0), 0);
        r.draw(&scene).unwrap();
        // Segunda cena, mas só o canto superior esquerdo é dano.
        let mut scene2 = Scene::new();
        scene2.clear(Color::rgb(0, 0, 255));
        scene2.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(0, 255, 0), 0);
        r.draw_damaged(&scene2, &[Rect::new(0, 0, 5, 5)]).unwrap();
        assert_eq!(r.pixel(0, 0), Some(Color::rgb(0, 255, 0).as_argb_u32()));
        assert_eq!(r.pixel(9, 9), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        // Dano vazio não muda nada nem falha.
        r.draw_damaged(&scene2, &[]).unwrap();
        assert_eq!(r.pixel(9, 9), Some(Color::rgb(255, 0, 0).as_argb_u32()));
    }

    #[test]
    fn resize_clears_and_changes_size() {
        let mut r = renderer(4, 4);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(255, 0, 0));
        r.draw(&scene).unwrap();
        r.resize(2, 2).unwrap();
        assert_eq!(r.size(), (2, 2));
        assert_eq!(r.pixel(0, 0), Some(0));
        assert!(r.resize(0, 2).is_err());
    }

    #[test]
    fn scale_factor_applies_to_logical_coords() {
        let mut r = renderer(20, 20);
        r.set_scale_factor(2.0);
        assert_eq!(r.scale_factor(), 2.0);
        assert_eq!(r.logical_size(), (10, 10));
        let mut scene = Scene::new();
        scene.fill_rect(Rect::new(0, 0, 5, 5), Color::rgb(255, 0, 0), 0);
        r.draw(&scene).unwrap();
        assert_eq!(r.pixel(9, 9), Some(Color::rgb(255, 0, 0).as_argb_u32()));
        assert_eq!(r.pixel(10, 10), Some(0));
    }

    #[test]
    fn fractional_scale_and_resize_keep_scale() {
        // Fase 7: escala fracionária (ex. 1.5) e sub-1.0 (o Niri
        // aceita, ex. 0.5); `resize` não muda a escala.
        let mut r = renderer(30, 30);
        r.set_scale_factor(1.5);
        assert_eq!(r.scale_factor(), 1.5);
        assert_eq!(r.logical_size(), (20, 20));
        r.resize(45, 15).unwrap();
        assert_eq!(r.scale_factor(), 1.5);
        assert_eq!(r.logical_size(), (30, 10));
        r.set_scale_factor(0.5);
        assert_eq!(r.scale_factor(), 0.5);
        assert_eq!(r.logical_size(), (90, 30));
        // Valores inválidos viram 1.0, nunca 0.
        r.set_scale_factor(0.0);
        assert_eq!(r.scale_factor(), 1.0);
        r.set_scale_factor(-2.0);
        assert_eq!(r.scale_factor(), 1.0);
    }

    #[test]
    fn shadow_cache_reuses_identical_shape() {
        // Fase 8: 24 cartões idênticos da grade = 1 sprite no cache,
        // e o quadro com o cache quente é pixel-idêntico ao frio.
        let mut r = renderer(40, 40);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(255, 255, 255));
        for i in 0..4 {
            scene.shadow(
                Rect::new(2 + i * 9, 2, 8, 8),
                Shadow::new(1, 1, 2, Color::rgba(0, 0, 0, 200)),
                0,
            );
            scene.fill_rect(Rect::new(2 + i * 9, 2, 8, 8), Color::rgb(0, 0, 255), 0);
        }
        r.draw(&scene).unwrap();
        let cold = r.pixels().to_vec();
        assert_eq!(r.shadow_cache_len(), 1, "uma forma distinta = 1 sprite");
        r.draw(&scene).unwrap();
        assert_eq!(
            r.pixels(),
            cold.as_slice(),
            "cache quente = pixels idênticos"
        );
        assert_eq!(r.shadow_cache_len(), 1);
    }

    #[test]
    fn shadow_cache_ignores_color_and_offset() {
        // Mesma forma, cor e deslocamento diferentes: 1 sprite, mas
        // os pixels mudam (cor/posição entram na composição, não na
        // chave).
        let mut r = renderer(40, 40);
        let mut s1 = Scene::new();
        s1.clear(Color::rgb(255, 255, 255));
        s1.shadow(
            Rect::new(2, 2, 8, 8),
            Shadow::new(2, 2, 2, Color::rgba(0, 0, 0, 200)),
            0,
        );
        r.draw(&s1).unwrap();
        assert_eq!(r.shadow_cache_len(), 1);
        let mut s2 = Scene::new();
        s2.clear(Color::rgb(255, 255, 255));
        s2.shadow(
            Rect::new(2, 2, 8, 8),
            Shadow::new(5, 5, 2, Color::rgba(255, 0, 0, 200)),
            0,
        );
        r.draw(&s2).unwrap();
        assert_eq!(r.shadow_cache_len(), 1, "só a forma é chave");
        // Sombra vermelha deslocada: pixel (13,13) tem vermelho.
        let p = r.pixel(13, 13).unwrap();
        assert!(((p >> 16) & 0xff) > 200, "sombra vermelha: {p:#x}");
    }

    #[test]
    fn shadow_cache_bounded_with_many_shapes() {
        // Fase 8: o cache nunca cresce sem limite (cap 8); formas
        // distintas continuam desenhando certo depois da evicção.
        let mut r = renderer(400, 400);
        for i in 0..20 {
            let mut scene = Scene::new();
            scene.clear(Color::rgb(255, 255, 255));
            scene.shadow(
                Rect::new(2, 2, 10 + i as u32, 10 + i as u32),
                Shadow::new(1, 1, 2, Color::rgba(0, 0, 0, 200)),
                0,
            );
            r.draw(&scene).unwrap();
            assert!(
                r.shadow_cache_len() <= 8,
                "cache estourou o cap: {}",
                r.shadow_cache_len()
            );
        }
        // Última forma (29x29) ainda desenha sombra à direita.
        let p = r.pixel(33, 10).unwrap();
        assert!(((p >> 16) & 0xff) < 250, "sombra da última forma: {p:#x}");
    }

    #[test]
    fn shadow_cache_skips_huge_sprites() {
        // Sombra de tela cheia (~2 MiB de alfa) não entra no cache
        // e continua desenhando pelo caminho antigo.
        let mut r = renderer(1920, 1080);
        let mut scene = Scene::new();
        scene.clear(Color::rgb(255, 255, 255));
        scene.shadow(
            Rect::new(0, 0, 1920, 1080),
            Shadow::new(0, 4, 8, Color::rgba(0, 0, 0, 120)),
            0,
        );
        r.draw(&scene).unwrap();
        assert_eq!(r.shadow_cache_len(), 0, "sprite grande fica fora do cache");
    }

    #[test]
    fn text_style_helpers_compile() {
        let _ = TextStyle::new(16.0, Color::rgb(0, 0, 0))
            .bold()
            .align(TextAlign::Center);
        let _ = FontWeight::Bold;
    }
}
