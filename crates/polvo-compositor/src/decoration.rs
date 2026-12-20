//! Decoração do servidor (xdg-decoration, SSD): barra de
//! título leve com botões fechar/maximizar/minimizar.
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
//! Render: retângulos sólidos pelo caminho existente
//! (`SolidColorRenderElement`, como o cursor software),
//! intercalados na ordem de empilhamento logo acima da
//! superfície da janela. Os `SolidColorBuffer` são criados
//! uma vez por janela decorada e reusados a cada quadro
//! (`update` só muda tamanho/cor quando mudam); a lista de
//! retângulos é um array fixo — a decoração não aloca por
//! quadro (os `Vec` do plano/elementos já existiam).
//!
//! Entrada: clique nos botões fecha/maximiza/minimiza
//! (reaproveita `window_ops`), arrastar pela barra move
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
pub const TITLEBAR_HEIGHT: i32 = 32;
/// Largura de cada botão da barra, em px lógicos.
const BUTTON_WIDTH: i32 = 44;
/// Zona de redimensionamento nas bordas do quadro, em px.
const RESIZE_BORDER: i32 = 5;
/// Janela de tempo do duplo clique na barra, em ms.
const DOUBLE_CLICK_MS: u128 = 400;
/// Respiro do título à esquerda da barra, em px.
const TITLE_PADDING: i32 = 12;

/// Largura disponível para o título: quadro menos os três
/// botões e os respiros.
fn title_max_width(frame: Rect) -> i32 {
    (frame.2 - 3 * BUTTON_WIDTH - 2 * TITLE_PADDING).max(0)
}
/// Retângulos sólidos de uma barra (fundo, 3 botões,
/// glifos) — array fixo, sem alocação por quadro.
const RECT_COUNT: usize = 12;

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
    /// Botão fechar.
    Close,
    /// Botão maximizar/restaurar.
    Maximize,
    /// Botão minimizar.
    Minimize,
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
    /// Chave do título rasterizado: (texto, focada, largura).
    title_key: Option<(String, bool, i32)>,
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

/// Retângulos dos botões (minimizar, maximizar, fechar —
/// ordem GNOME, fechar encostado à direita) para um quadro
/// externo. Janela estreita demais pode sobrepor botões ao
/// título; os botões vencem no hit-test.
pub fn button_rects(frame: Rect) -> [Rect; 3] {
    let (x, y, w, _) = frame;
    let close = (x + w - BUTTON_WIDTH, y, BUTTON_WIDTH, TITLEBAR_HEIGHT);
    let maximize = (close.0 - BUTTON_WIDTH, y, BUTTON_WIDTH, TITLEBAR_HEIGHT);
    let minimize = (maximize.0 - BUTTON_WIDTH, y, BUTTON_WIDTH, TITLEBAR_HEIGHT);
    [minimize, maximize, close]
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
    let [minimize, maximize, close] = button_rects(frame);
    if contains(close, x, y) {
        return Some(DecorationHit::Close);
    }
    if contains(maximize, x, y) {
        return Some(DecorationHit::Maximize);
    }
    if contains(minimize, x, y) {
        return Some(DecorationHit::Minimize);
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

/// Cores da barra (tema escuro do Polvo, como o painel e
/// o cursor): fundo focado/desfocado, botão, fechar e
/// glifo.
mod colors {
    pub const BAR_FOCUSED: [f32; 4] = [0.10, 0.14, 0.20, 1.0];
    pub const BAR_UNFOCUSED: [f32; 4] = [0.07, 0.09, 0.13, 1.0];
    pub const BUTTON: [f32; 4] = [0.16, 0.21, 0.29, 1.0];
    pub const CLOSE: [f32; 4] = [0.62, 0.18, 0.16, 1.0];
    pub const GLYPH: [f32; 4] = [0.90, 0.93, 0.95, 1.0];
    pub const GLYPH_DIM: [f32; 4] = [0.55, 0.60, 0.66, 1.0];
}

/// Retângulos (posição/tamanho lógicos + cor) da barra de
/// um quadro: fundo, fundo dos 3 botões e glifos
/// (minimizar = traço, maximizar = quadrado, restaurar =
/// dois quadrados deslocados, fechar = X de quadradinhos).
/// Função pura sobre array fixo — zero alocação.
pub fn titlebar_rects(
    frame: Rect,
    focused: bool,
    maximized: bool,
) -> [(Rect, [f32; 4]); RECT_COUNT] {
    let bar = if focused {
        colors::BAR_FOCUSED
    } else {
        colors::BAR_UNFOCUSED
    };
    let glyph = if focused {
        colors::GLYPH
    } else {
        colors::GLYPH_DIM
    };
    let [minimize, maximize, close] = button_rects(frame);
    let center = |rect: Rect| (rect.0 + rect.2 / 2, rect.1 + rect.3 / 2);
    let (min_cx, min_cy) = center(minimize);
    let (max_cx, max_cy) = center(maximize);
    let (close_cx, close_cy) = center(close);
    // Maximizar: quadrado de 10 px (contorno via quadrado
    // do glifo + miolo da cor do botão). Restaurar: o
    // mesmo par deslocado para o canto.
    let (max_glyph, max_inner) = if maximized {
        (
            (max_cx - 3, max_cy - 7, 10, 10),
            (max_cx - 1, max_cy - 5, 6, 6),
        )
    } else {
        (
            (max_cx - 5, max_cy - 5, 10, 10),
            (max_cx - 3, max_cy - 3, 6, 6),
        )
    };
    [
        // Fundo da barra.
        ((frame.0, frame.1, frame.2, TITLEBAR_HEIGHT), bar),
        // Fundo dos botões.
        (inset(minimize, 6, 6), colors::BUTTON),
        (inset(maximize, 6, 6), colors::BUTTON),
        (inset(close, 6, 6), colors::CLOSE),
        // Minimizar: traço horizontal.
        ((min_cx - 5, min_cy + 3, 10, 2), glyph),
        // Maximizar/restaurar.
        (max_glyph, glyph),
        (max_inner, colors::BUTTON),
        // Fechar: X de 5 quadradinhos de 2 px.
        ((close_cx - 5, close_cy - 5, 2, 2), glyph),
        ((close_cx + 3, close_cy - 5, 2, 2), glyph),
        ((close_cx - 1, close_cy - 1, 2, 2), glyph),
        ((close_cx - 5, close_cy + 3, 2, 2), glyph),
        ((close_cx + 3, close_cy + 3, 2, 2), glyph),
    ]
}

fn inset(rect: Rect, dx: i32, dy: i32) -> Rect {
    (rect.0 + dx, rect.1 + dy, rect.2 - 2 * dx, rect.3 - 2 * dy)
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
            self.damage_output(&output, geometry);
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
        let rects = titlebar_rects(geometry, focused, placement == Placement::Maximized);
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
                        (geometry.0 + TITLE_PADDING) as f32,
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
        let key = (title, focused, max_width);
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
        let layout = engine.layout(&key.0, 13.0, false, Some(max_width as f32));
        let color = if focused {
            colors::GLYPH
        } else {
            colors::GLYPH_DIM
        };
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
                    let gx = glyph.x;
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
    /// botão de uma ação (fechar/minimizar/maximizar) é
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
            DecorationHit::Minimize => {
                self.protocols.decoration_press = Some(button);
                self.minimize_window(window_id);
                self.refresh_keyboard_focus();
            }
            DecorationHit::Maximize => {
                self.protocols.decoration_press = Some(button);
                self.toggle_maximize(window_id);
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

    // Quadro flutuante típico: (360, 207) 800×632 (conteúdo
    // 800×600 + barra de 32).
    fn frame() -> Rect {
        (360, 207, 800, 632)
    }

    #[test]
    fn buttons_are_minimize_maximize_close_from_the_right() {
        let [minimize, maximize, close] = button_rects(frame());
        assert_eq!(close, (1116, 207, 44, 32));
        assert_eq!(maximize, (1072, 207, 44, 32));
        assert_eq!(minimize, (1028, 207, 44, 32));
    }

    #[test]
    fn hit_test_buttons_titlebar_edges_and_content() {
        assert_eq!(hit_test(frame(), 1138.0, 223.0), Some(DecorationHit::Close));
        assert_eq!(
            hit_test(frame(), 1094.0, 223.0),
            Some(DecorationHit::Maximize)
        );
        assert_eq!(
            hit_test(frame(), 1050.0, 223.0),
            Some(DecorationHit::Minimize)
        );
        assert_eq!(
            hit_test(frame(), 500.0, 223.0),
            Some(DecorationHit::Titlebar)
        );
        // Conteúdo do cliente: sem hit de decoração.
        assert_eq!(hit_test(frame(), 500.0, 400.0), None);
        // Fora da janela.
        assert_eq!(hit_test(frame(), 100.0, 100.0), None);
        // Bordas redimensionam, cantos nas duas direções.
        assert_eq!(
            hit_test(frame(), 361.0, 400.0),
            Some(DecorationHit::Resize(Edges {
                left: true,
                ..Default::default()
            }))
        );
        assert_eq!(
            hit_test(frame(), 1159.0, 838.0),
            Some(DecorationHit::Resize(Edges {
                right: true,
                bottom: true,
                ..Default::default()
            }))
        );
    }

    #[test]
    fn titlebar_rects_cover_bar_and_buttons() {
        let rects = titlebar_rects(frame(), true, false);
        assert_eq!(rects[0].0, (360, 207, 800, 32));
        // Fundo dos botões dentro dos retângulos de clique.
        let [minimize, maximize, close] = button_rects(frame());
        for (rect, button) in rects[1..4].iter().zip([minimize, maximize, close]) {
            assert!(rect.0 .0 >= button.0 && rect.0 .1 >= button.1);
            assert!(rect.0 .0 + rect.0 .2 <= button.0 + button.2);
            assert!(rect.0 .1 + rect.0 .3 <= button.1 + button.3);
        }
        // Desfocada muda a cor da barra e do glifo.
        let unfocused = titlebar_rects(frame(), false, false);
        assert_ne!(rects[0].1, unfocused[0].1);
        assert_ne!(rects[4].1, unfocused[4].1);
        // Maximizada muda o glifo (restaurar).
        let maximized = titlebar_rects(frame(), true, true);
        assert_ne!(rects[5].0, maximized[5].0);
    }
}
