//! Decoração do servidor (xdg-decoration, SSD): barra de
//! título do mockup (ADR 0053): 44 px, título centrado e
//! só o botão fechar circular à direita.
//!
//! Negociação (ver ADR 0049): cliente que cria o objeto
//! `zxdg_toplevel_decoration_v1` e não pede modo (ou pede
//! `server_side`, ou faz `unset_mode`) recebe SSD — é o
//! padrão; cliente que pede `client_side` é respeitado e
//! desenha a própria decoração (CSD), sem barra nossa.
//! Cliente que nunca cria o objeto não negociou nada: pelo
//! protocolo ele continua a se decorar como quiser, e nós
//! NÃO desenhamos barra por cima (seria decoração dupla em
//! quem já se decora sem falar o protocolo). Janelas X11
//! também não ganham barra aqui (a decoração delas é do
//! cliente X11/`_MOTIF_WM_HINTS`, fora desta etapa).
//!
//! Geometria: `CompositorWindow::geometry` é o quadro
//! EXTERNO da janela. Com SSD (e fora de tela cheia) a
//! barra ocupa os [`TITLEBAR_HEIGHT`] px do topo do quadro
//! e o conteúdo do cliente começa logo abaixo: o
//! `configure` xdg pede altura = quadro − barra, a
//! superfície é posicionada em `y + barra` e o tamanho do
//! buffer do cliente volta a somar a barra no modelo
//! (`window_ops`). Trocar SSD↔CSD mantém o quadro externo
//! e só muda o tamanho pedido ao cliente. Em tela cheia a
//! barra some e o conteúdo ocupa o quadro inteiro.
//!
//! Render: shader de pixel do `visual.rs` (barra com
//! cantos superiores arredondados, círculo fechar, sombra
//! SDF atrás da janela e recorte dos cantos inferiores do
//! conteúdo), com retângulos sólidos de reserva se a GPU
//! recusar o shader. Maximizada/tela cheia: sem raio nem
//! sombra. Os `SolidColorBuffer` de reserva são criados
//! uma vez por janela decorada e reusados a cada quadro.
//!
//! Entrada: clique no círculo fecha (minimizar/maximizar
//! seguem por atalho/teclado e duplo clique), arrastar
//! pela barra move
//! (grab de `grab.rs`, com snap ao soltar), duplo clique
//! na barra maximiza/restaura e as bordas do quadro
//! redimensionam. O clique na decoração nunca é entregue
//! ao cliente.

use std::time::Instant;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::input::pointer::GrabStartData;
use smithay::reexports::wayland_server::protocol::wl_surface;
use smithay::utils::{Logical, Point, Size, SERIAL_COUNTER};
use smithay::utils::{Rectangle, Transform};

use crate::animation::{map_rect, FrameVisual};
use crate::input::{PressState, BTN_LEFT};
use crate::layout::{Edges, Rect};
use crate::server::{PolvoRenderElement, ServerState};
use crate::window::Placement;

/// Altura da barra de título SSD, em px lógicos.
pub const TITLEBAR_HEIGHT: i32 = 44;
/// Diâmetro do círculo fechar, em px lógicos.
pub const CLOSE_DIAMETER: i32 = 26;
/// Margem do círculo fechar à borda direita, em px.
pub const CLOSE_MARGIN: i32 = 12;
/// Zona de redimensionamento nas bordas do quadro, em px.
const RESIZE_BORDER: i32 = 5;
/// Janela de tempo do duplo clique na barra, em ms.
const DOUBLE_CLICK_MS: u128 = 400;
/// Largura disponível para o título centrado: quadro
/// menos o espaço do fechar dos dois lados (centrado de
/// verdade, sem encostar no botão).
fn title_max_width(frame: Rect) -> i32 {
    (frame.2 - 2 * (CLOSE_MARGIN + CLOSE_DIAMETER + 12)).max(0)
}
/// Retângulos sólidos de reserva de uma barra (fundo,
/// fundo do fechar, X) — array fixo, sem alocação.
const RECT_COUNT: usize = 7;

/// Modo de decoração negociado de uma janela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationMode {
    /// O servidor desenha a barra de título.
    ServerSide,
    /// O cliente desenha a própria decoração.
    ClientSide,
}

/// O que um ponto da decoração de uma janela é.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationHit {
    /// Botão fechar (único da barra — mockup).
    Close,
    /// Barra de título (arrastar move; duplo clique
    /// maximiza/restaura).
    Titlebar,
    /// Borda do quadro (arrastar redimensiona).
    Resize(Edges),
}

/// Estado de decoração de uma janela: modo negociado e os
/// buffers sólidos reusados no render.
pub(crate) struct WindowDecoration {
    /// Modo negociado com o cliente.
    pub(crate) mode: DecorationMode,
    /// Buffers dos retângulos da barra (criados uma vez).
    buffers: [SolidColorBuffer; RECT_COUNT],
    /// Título rasterizado (recriado só quando título, foco
    /// ou largura disponível mudam — nunca por quadro).
    title_buffer: Option<MemoryRenderBuffer>,
    /// Chave do título: (texto, focada, tema claro, largura).
    title_key: Option<(String, bool, bool, i32)>,
}

impl WindowDecoration {
    pub(crate) fn new(mode: DecorationMode) -> Self {
        Self {
            mode,
            buffers: std::array::from_fn(|_| SolidColorBuffer::new((0, 0), [0.0, 0.0, 0.0, 1.0])),
            title_buffer: None,
            title_key: None,
        }
    }
}

/// Centro do círculo fechar de um quadro externo.
pub fn close_center(frame: Rect) -> (i32, i32) {
    (
        frame.0 + frame.2 - CLOSE_MARGIN - CLOSE_DIAMETER / 2,
        frame.1 + TITLEBAR_HEIGHT / 2,
    )
}

/// Retângulo do círculo fechar (quadrado que o contém).
pub fn close_rect(frame: Rect) -> Rect {
    let (cx, cy) = close_center(frame);
    (
        cx - CLOSE_DIAMETER / 2,
        cy - CLOSE_DIAMETER / 2,
        CLOSE_DIAMETER,
        CLOSE_DIAMETER,
    )
}

fn contains(rect: Rect, x: f64, y: f64) -> bool {
    x >= rect.0 as f64
        && x < (rect.0 + rect.2) as f64
        && y >= rect.1 as f64
        && y < (rect.1 + rect.3) as f64
}

/// Hit-test puro da decoração de um quadro externo SSD.
/// `None` = conteúdo do cliente (ou fora da janela).
/// Maximizada/encaixada não redimensiona pela borda
/// superior/lateral fixa do placement — aqui só a tela
/// cheia é excluída por quem chama; bordas de maximizada
/// caem no grab, que já ignora resize de maximizada.
pub fn hit_test(frame: Rect, x: f64, y: f64) -> Option<DecorationHit> {
    if !contains(frame, x, y) {
        return None;
    }
    let (cx, cy) = close_center(frame);
    let (dx, dy) = (x - cx as f64, y - cy as f64);
    // Alvo um pouco maior que o círculo desenhado.
    if dx * dx + dy * dy <= 16.0 * 16.0 {
        return Some(DecorationHit::Close);
    }
    let edges = Edges {
        left: x < (frame.0 + RESIZE_BORDER) as f64,
        right: x >= (frame.0 + frame.2 - RESIZE_BORDER) as f64,
        top: y < (frame.1 + RESIZE_BORDER) as f64,
        bottom: y >= (frame.1 + frame.3 - RESIZE_BORDER) as f64,
    };
    if !edges.is_empty() {
        return Some(DecorationHit::Resize(edges));
    }
    if y < (frame.1 + TITLEBAR_HEIGHT) as f64 {
        return Some(DecorationHit::Titlebar);
    }
    None
}

/// Cores da barra do mockup: escura `#2a2a32`, clara
/// `#ebebeb`; fechar é branco a 10% sobre a barra (preto a
/// 8% na clara) e o glifo acompanha o tema.
pub mod colors {
    use crate::visual::hex;
    pub fn bar(light: bool, focused: bool) -> [f32; 4] {
        match (light, focused) {
            (false, true) => hex(0x2a2a32),
            (false, false) => hex(0x232329),
            (true, true) => hex(0xebebeb),
            (true, false) => hex(0xe2e2e2),
        }
    }
    pub fn glyph(light: bool, focused: bool) -> [f32; 4] {
        match (light, focused) {
            (false, true) => hex(0xffffff),
            (false, false) => hex(0xb8b8c0),
            (true, true) => hex(0x1d1d23),
            (true, false) => hex(0x5a5a62),
        }
    }
    /// Fundo do círculo fechar já composto sobre a barra
    /// (para o caminho sólido; o shader compõe sozinho).
    pub fn close_bg(light: bool, focused: bool) -> [f32; 4] {
        let bar = bar(light, focused);
        let (over, a) = if light {
            ([0.0, 0.0, 0.0], 0.08)
        } else {
            ([1.0, 1.0, 1.0], 0.10)
        };
        [
            bar[0] * (1.0 - a) + over[0] * a,
            bar[1] * (1.0 - a) + over[1] * a,
            bar[2] * (1.0 - a) + over[2] * a,
            1.0,
        ]
    }
}

/// Retângulos sólidos de reserva da barra (fundo, fundo do
/// fechar, X de quadradinhos) e silhueta do fantasma de
/// fecho. Função pura sobre array fixo — zero alocação.
pub fn titlebar_rects(frame: Rect, focused: bool, light: bool) -> [(Rect, [f32; 4]); RECT_COUNT] {
    let (cx, cy) = close_center(frame);
    let glyph = colors::glyph(light, focused);
    [
        (
            (frame.0, frame.1, frame.2, TITLEBAR_HEIGHT),
            colors::bar(light, focused),
        ),
        (close_rect(frame), colors::close_bg(light, focused)),
        ((cx - 5, cy - 5, 2, 2), glyph),
        ((cx + 3, cy - 5, 2, 2), glyph),
        ((cx - 1, cy - 1, 2, 2), glyph),
        ((cx - 5, cy + 3, 2, 2), glyph),
        ((cx + 3, cy + 3, 2, 2), glyph),
    ]
}

impl ServerState {
    /// Modo de decoração da janela (`None` = sem objeto de
    /// decoração negociado: sem barra nossa).
    pub(crate) fn decoration_mode(
        &self,
        surface: &wl_surface::WlSurface,
    ) -> Option<DecorationMode> {
        self.protocols.decorations.get(surface).map(|d| d.mode)
    }

    /// Altura da barra que a janela tem agora: SSD fora de
    /// tela cheia. É o deslocamento do conteúdo e o desconto
    /// no tamanho do `configure`.
    pub(crate) fn titlebar_height(&self, window_id: u64) -> i32 {
        let Some(surface) = self
            .window_ids
            .iter()
            .find(|(_, wid)| **wid == window_id)
            .map(|(s, _)| s.clone())
        else {
            return 0;
        };
        if self.decoration_mode(&surface) != Some(DecorationMode::ServerSide) {
            return 0;
        }
        let placement = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.placement);
        if placement == Some(Placement::Fullscreen) {
            0
        } else {
            TITLEBAR_HEIGHT
        }
    }

    /// Aplica um modo negociado: guarda, reposiciona o
    /// conteúdo (o quadro externo não muda), reconfigura o
    /// cliente com o tamanho novo e marca dano no quadro.
    pub(crate) fn set_decoration_mode(
        &mut self,
        surface: &wl_surface::WlSurface,
        mode: DecorationMode,
    ) {
        let entry = self
            .protocols
            .decorations
            .entry(surface.clone())
            .or_insert_with(|| WindowDecoration::new(mode));
        let changed = entry.mode != mode;
        entry.mode = mode;
        let Some(window_id) = self.window_ids.get(surface).copied() else {
            return;
        };
        let geometry = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.geometry);
        if let Some(geometry) = geometry {
            self.damage_window_frame(window_id);
            // Reaplica a mesma geometria: a posição da
            // superfície ganha/perde o deslocamento da barra
            // e o configure sai com o tamanho do conteúdo.
            self.apply_window_geometry(window_id, geometry);
            self.damage_window_frame(window_id);
        }
        if changed {
            log::debug!("janela {window_id}: decoração {mode:?}");
        }
    }

    /// Esquece a decoração de uma superfície destruída.
    pub(crate) fn forget_decoration(&mut self, surface: &wl_surface::WlSurface) {
        self.protocols.decorations.remove(surface);
    }

    /// Dano no quadro externo inteiro da janela (barra +
    /// conteúdo), na saída primária.
    pub(crate) fn damage_window_frame(&mut self, window_id: u64) {
        let Some(geometry) = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.geometry)
        else {
            return;
        };
        if let Some(output) = self.primary_output_name() {
            // Inclui a margem da sombra: mover/fechar não
            // deixa rastro dela no fundo.
            let m = crate::visual::SHADOW_MARGIN;
            self.damage_output(
                &output,
                (
                    geometry.0 - m,
                    geometry.1 - m,
                    geometry.2 + 2 * m,
                    geometry.3 + 2 * m,
                ),
            );
        }
    }

    /// Decoração sob o ponto, respeitando o empilhamento:
    /// a janela visível mais acima cujo quadro contém o
    /// ponto decide — se o ponto é conteúdo dela, a
    /// decoração de quem está embaixo está tapada.
    /// Devolve (janela, hit). Layer-shell/popups acima da
    /// janela não são considerados (o painel fica fora da
    /// área útil; popup sobre a barra é caso raro aceito).
    pub(crate) fn decoration_hit(&self, x: f64, y: f64) -> Option<(u64, DecorationHit)> {
        let borrowed = self.compositor.borrow();
        let mut windows: Vec<_> = borrowed
            .windows()
            .all()
            .into_iter()
            .filter(|w| self.window_visible(w.id))
            .collect();
        windows.sort_by_key(|w| borrowed.windows().stacking_index(w.id));
        for window in windows.into_iter().rev() {
            if !contains(window.geometry, x, y) {
                continue;
            }
            if self.titlebar_height(window.id) == 0 {
                return None;
            }
            return hit_test(window.geometry, x, y).map(|hit| (window.id, hit));
        }
        None
    }

    /// Elementos da barra da janela dona desta superfície,
    /// empurrados no vetor do quadro (frente→fundo dentro
    /// da barra: glifos primeiro, fundo por último).
    /// Buffers reusados; sem alocação nova. `visual` é o
    /// quadro animado da janela (ADR 0051): a barra segue
    /// posição/escala/alfa dele. Quem decide se a janela
    /// desenha é o plano de render (janela saindo no
    /// deslize/minimizando mantém a barra); aqui só a
    /// altura da barra importa.
    pub(crate) fn push_decoration_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        surface: &wl_surface::WlSurface,
        scale: f64,
        visual: Option<FrameVisual>,
        elements: &mut Vec<PolvoRenderElement>,
    ) {
        let Some(window_id) = self.window_ids.get(surface).copied() else {
            return;
        };
        if self.titlebar_height(window_id) == 0 {
            return;
        }
        let (geometry, focused, placement) = {
            let borrowed = self.compositor.borrow();
            let Some(window) = borrowed.windows().get(window_id) else {
                return;
            };
            (window.geometry, window.focused, window.placement)
        };
        let light = self.visual_light;
        let rects = titlebar_rects(geometry, focused, light);
        // Retângulos no espaço visual (animação) ou os do
        // modelo, sem animação.
        let visual = visual.unwrap_or_else(|| FrameVisual::of_frame(geometry));
        let mapped: [(crate::animation::RectF, [f32; 4]); RECT_COUNT] = std::array::from_fn(|i| {
            let (rect, color) = rects[i];
            (
                map_rect(
                    geometry,
                    visual.rect,
                    (rect.0 as f32, rect.1 as f32, rect.2 as f32, rect.3 as f32),
                ),
                color,
            )
        });
        let Some(decoration) = self.protocols.decorations.get_mut(surface) else {
            return;
        };
        for (buffer, (rect, color)) in decoration.buffers.iter_mut().zip(mapped.iter()) {
            buffer.update(
                (
                    rect.2.round().max(0.0) as i32,
                    rect.3.round().max(0.0) as i32,
                ),
                *color,
            );
        }
        // Título rasterizado (cache em `refresh_decoration_title`).
        self.refresh_decoration_title(surface);
        let title_element = self
            .protocols
            .decorations
            .get(surface)
            .and_then(|d| d.title_buffer.as_ref())
            .and_then(|buffer| {
                let title_rect = map_rect(
                    geometry,
                    visual.rect,
                    (
                        (geometry.0 + (geometry.2 - title_max_width(geometry)) / 2) as f32,
                        geometry.1 as f32,
                        title_max_width(geometry) as f32,
                        TITLEBAR_HEIGHT as f32,
                    ),
                );
                let location = Point::from((
                    (title_rect.0 as f64 * scale).round(),
                    (title_rect.1 as f64 * scale).round(),
                ));
                MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    location,
                    buffer,
                    Some(visual.alpha),
                    Some(Rectangle::new(
                        Point::from((0.0, 0.0)),
                        Size::from((title_max_width(geometry) as f64, TITLEBAR_HEIGHT as f64)),
                    )),
                    Some(
                        (
                            title_rect.2.round().max(0.0) as i32,
                            title_rect.3.round().max(0.0) as i32,
                        )
                            .into(),
                    ),
                    Kind::Unspecified,
                )
                .ok()
            });
        // Barra por shader (cantos + círculo + X): título
        // na frente, barra logo atrás. Maximizada sem raio.
        if let Some(programs) = self.visual_programs(renderer) {
            if let Some(title) = title_element {
                elements.push(PolvoRenderElement::Title(title));
            }
            let sx = if geometry.2 > 0 {
                visual.rect.2 / geometry.2 as f32
            } else {
                1.0
            };
            let radius = if placement == Placement::Maximized {
                0.0
            } else {
                crate::visual::WINDOW_RADIUS * sx
            };
            let area = Rectangle::new(
                Point::from((visual.rect.0.round() as i32, visual.rect.1.round() as i32)),
                Size::from((
                    visual.rect.2.round().max(0.0) as i32,
                    (TITLEBAR_HEIGHT as f32 * sx).round().max(0.0) as i32,
                )),
            );
            let close_over = if light {
                [0.0, 0.0, 0.0, 0.08]
            } else {
                [1.0, 1.0, 1.0, 0.10]
            };
            elements.push(PolvoRenderElement::Pixel(crate::visual::pixel_element(
                &programs,
                area,
                visual.alpha,
                crate::visual::mode::TITLEBAR,
                [
                    radius,
                    TITLEBAR_HEIGHT as f32 * sx,
                    CLOSE_DIAMETER as f32 * sx,
                    CLOSE_MARGIN as f32 * sx,
                ],
                (
                    colors::bar(light, focused),
                    close_over,
                    colors::glyph(light, focused),
                ),
            )));
            return;
        }
        let Some(decoration) = self.protocols.decorations.get_mut(surface) else {
            return;
        };
        for (buffer, (rect, _)) in decoration.buffers.iter().zip(mapped.iter()).rev() {
            let location = Point::from((
                (rect.0 as f64 * scale).round() as i32,
                (rect.1 as f64 * scale).round() as i32,
            ));
            elements.push(PolvoRenderElement::Solid(
                SolidColorRenderElement::from_buffer(
                    buffer,
                    location,
                    scale,
                    visual.alpha,
                    Kind::Unspecified,
                ),
            ));
        }
        if let Some(title) = title_element {
            // Logo antes do fundo da barra (último empurrado):
            // acima do fundo, abaixo de botões e glifos.
            let at = elements.len().saturating_sub(1);
            elements.insert(at, PolvoRenderElement::Title(title));
        }
    }

    /// (Re)rasteriza o título da barra se título, foco ou
    /// largura mudaram. Devolve `true` se rasterizou.
    /// Sem fonte no sistema, a barra fica sem texto (uma
    /// vez registrado) — nunca quebra o quadro.
    pub(crate) fn refresh_decoration_title(&mut self, surface: &wl_surface::WlSurface) -> bool {
        let Some(window_id) = self.window_ids.get(surface).copied() else {
            return false;
        };
        if self.titlebar_height(window_id) == 0 {
            return false;
        }
        let (title, focused, geometry) = {
            let borrowed = self.compositor.borrow();
            let Some(window) = borrowed.windows().get(window_id) else {
                return false;
            };
            let title = window
                .title
                .clone()
                .filter(|t| !t.is_empty())
                .or_else(|| window.app_id.clone())
                .unwrap_or_default();
            (title, window.focused, window.geometry)
        };
        let max_width = title_max_width(geometry);
        let key = (title, focused, self.visual_light, max_width);
        let Some(decoration) = self.protocols.decorations.get_mut(surface) else {
            return false;
        };
        if decoration.title_key.as_ref() == Some(&key) {
            return false;
        }
        decoration.title_key = Some(key.clone());
        if key.0.is_empty() || max_width <= 0 {
            decoration.title_buffer = None;
            return true;
        }
        if self.protocols.text_engine.is_none() {
            self.protocols.text_engine = Some(match polvo_text::TextEngine::new() {
                Ok(engine) => Some(engine),
                Err(e) => {
                    log::warn!("barra SSD sem texto do título ({e})");
                    None
                }
            });
        }
        let Some(engine) = self.protocols.text_engine.as_mut().and_then(|e| e.as_mut()) else {
            if let Some(decoration) = self.protocols.decorations.get_mut(surface) {
                decoration.title_buffer = None;
            }
            return true;
        };
        let layout = engine.layout_styled(&key.0, 14.0, 600, None, Some(max_width as f32));
        let color = colors::glyph(key.2, focused);
        let x_offset = ((max_width as f32 - layout.width) / 2.0).max(0.0) as i32;
        let mut buffer = MemoryRenderBuffer::new(
            Fourcc::Argb8888,
            (max_width, TITLEBAR_HEIGHT),
            1,
            Transform::Normal,
            None,
        );
        {
            let mut context = buffer.render();
            let _ = context.draw::<_, std::convert::Infallible>(|pixels| {
                for pixel in pixels.iter_mut() {
                    *pixel = 0;
                }
                let baseline = (TITLEBAR_HEIGHT as f32 - layout.height) / 2.0;
                for glyph in &layout.glyphs {
                    let gx = glyph.x + x_offset;
                    let gy = glyph.y + baseline as i32;
                    for row in 0..glyph.height as i32 {
                        let y = gy + row;
                        if !(0..TITLEBAR_HEIGHT).contains(&y) {
                            continue;
                        }
                        for col in 0..glyph.width as i32 {
                            let x = gx + col;
                            if !(0..max_width).contains(&x) {
                                continue;
                            }
                            let index = (row * glyph.width as i32 + col) as usize;
                            let alpha = match glyph.kind {
                                polvo_text::GlyphKind::Mask => {
                                    *glyph.data.get(index).unwrap_or(&0) as f32 / 255.0
                                }
                                polvo_text::GlyphKind::Color => {
                                    *glyph.data.get(index * 4 + 3).unwrap_or(&0) as f32 / 255.0
                                }
                            };
                            if alpha <= 0.0 {
                                continue;
                            }
                            // Argb8888 em memória (LE): B, G, R, A
                            // premultiplicado.
                            let at = ((y * max_width + x) * 4) as usize;
                            pixels[at] = (color[2] * alpha * 255.0) as u8;
                            pixels[at + 1] = (color[1] * alpha * 255.0) as u8;
                            pixels[at + 2] = (color[0] * alpha * 255.0) as u8;
                            pixels[at + 3] = (alpha * 255.0) as u8;
                        }
                    }
                }
                Ok(vec![smithay::utils::Rectangle::from_size(
                    (max_width, TITLEBAR_HEIGHT).into(),
                )])
            });
        }
        if let Some(decoration) = self.protocols.decorations.get_mut(surface) {
            decoration.title_buffer = Some(buffer);
        }
        true
    }

    /// Clique do ponteiro sobre a decoração: foca a janela
    /// e executa o botão / começa o grab de mover ou
    /// redimensionar. Devolve `true` se o clique foi da
    /// decoração (não entregar ao cliente). O soltar do
    /// botão de fechar é
    /// engolido pelo `send_pointer_button` via
    /// `protocols.decoration_press`; o soltar de um grab
    /// vai para o grab, como no mover do cliente.
    pub(crate) fn decoration_button(&mut self, button: u32, state: PressState) -> bool {
        if state == PressState::Released {
            if self.protocols.decoration_press == Some(button) {
                self.protocols.decoration_press = None;
                return true;
            }
            return false;
        }
        if button != BTN_LEFT {
            // Botão do meio/direito na barra: engole o par
            // press/release, sem ação (menu de janela é
            // fase futura).
            let (x, y) = self.compositor.borrow().input().pointer();
            if self.decoration_hit(x, y).is_some() {
                self.protocols.decoration_press = Some(button);
                return true;
            }
            return false;
        }
        let (x, y) = self.compositor.borrow().input().pointer();
        let Some((window_id, hit)) = self.decoration_hit(x, y) else {
            return false;
        };
        self.compositor.borrow_mut().focus_window(window_id);
        self.refresh_keyboard_focus();
        self.sync_toplevel_states();
        match hit {
            DecorationHit::Close => {
                self.protocols.decoration_press = Some(button);
                self.close_window(window_id);
            }
            DecorationHit::Titlebar => {
                let now = Instant::now();
                // Duplo clique: mesmo lugar, rápido. Um
                // arrasto pela barra seguido de outro clique
                // longe dali não é duplo clique.
                let double =
                    self.protocols
                        .last_titlebar_click
                        .is_some_and(|(id, at, (lx, ly))| {
                            id == window_id
                                && now.duration_since(at).as_millis() <= DOUBLE_CLICK_MS
                                && (x - lx).abs() <= 8.0
                                && (y - ly).abs() <= 8.0
                        });
                if double {
                    self.protocols.last_titlebar_click = None;
                    self.protocols.decoration_press = Some(button);
                    self.toggle_maximize(window_id);
                } else {
                    self.protocols.last_titlebar_click = Some((window_id, now, (x, y)));
                    self.start_decoration_grab(window_id, None, x, y);
                }
            }
            DecorationHit::Resize(edges) => {
                self.start_decoration_grab(window_id, Some(edges), x, y);
            }
        }
        true
    }

    /// Começa o grab de mover/redimensionar a partir da
    /// decoração (sem pedido do cliente): mesmo grab do
    /// `xdg_toplevel.move`/`resize`, com os dados do clique
    /// sintetizados a partir da posição atual do ponteiro.
    fn start_decoration_grab(&mut self, window_id: u64, edges: Option<Edges>, x: f64, y: f64) {
        let surface = self
            .window_ids
            .iter()
            .find(|(_, wid)| **wid == window_id)
            .map(|(s, _)| s.clone());
        let geometry = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.geometry)
            .unwrap_or((0, 0, 0, 0));
        let start_data = GrabStartData::<Self> {
            focus: surface.map(|s| {
                (
                    s,
                    Point::<f64, Logical>::from((geometry.0 as f64, geometry.1 as f64)),
                )
            }),
            button: BTN_LEFT,
            location: Point::from((x, y)),
        };
        let serial = SERIAL_COUNTER.next_serial();
        self.begin_move_resize_grab(window_id, edges, start_data, serial);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Quadro flutuante típico: (384, 242) 800×644
    // (conteúdo 800×600 + barra de 44).
    fn frame() -> Rect {
        (384, 242, 800, 644)
    }

    #[test]
    fn only_close_button_at_right() {
        assert_eq!(close_center(frame()), (384 + 800 - 12 - 13, 242 + 22));
        assert_eq!(close_rect(frame()).2, 26);
        // Onde ficavam minimizar/maximizar agora é barra.
        assert_eq!(
            hit_test(frame(), 384.0 + 800.0 - 90.0, 264.0),
            Some(DecorationHit::Titlebar)
        );
    }

    #[test]
    fn hit_test_close_titlebar_edges_and_content() {
        let (cx, cy) = close_center(frame());
        assert_eq!(
            hit_test(frame(), cx as f64, cy as f64),
            Some(DecorationHit::Close)
        );
        assert_eq!(
            hit_test(frame(), 500.0, 264.0),
            Some(DecorationHit::Titlebar)
        );
        assert_eq!(hit_test(frame(), 500.0, 500.0), None);
        assert_eq!(hit_test(frame(), 100.0, 100.0), None);
        assert_eq!(
            hit_test(frame(), 385.0, 500.0),
            Some(DecorationHit::Resize(Edges {
                left: true,
                ..Default::default()
            }))
        );
        assert_eq!(
            hit_test(frame(), 1183.0, 885.0),
            Some(DecorationHit::Resize(Edges {
                right: true,
                bottom: true,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn titlebar_rects_cover_bar_and_close() {
        let rects = titlebar_rects(frame(), true, false);
        assert_eq!(rects[0].0, (384, 242, 800, 44));
        assert_eq!(rects[0].1, colors::bar(false, true));
        assert_eq!(rects[1].0, close_rect(frame()));
        // Desfocada e tema claro mudam a barra.
        assert_ne!(rects[0].1, titlebar_rects(frame(), false, false)[0].1);
        assert_eq!(
            titlebar_rects(frame(), true, true)[0].1,
            crate::visual::hex(0xebebeb)
        );
    }
}
