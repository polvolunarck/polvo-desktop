//! Grab de mover/redimensionar janelas X11 (Fase 12, ADR 0023).
//!
//! O `move_request`/`resize_request` do XWayland (o cliente X11
//! pede para mover/redimensionar com o ponteiro) vira um
//! `PointerGrab` de verdade: enquanto o botão que iniciou o grab
//! estiver pressionado, cada movimento do ponteiro recalcula a
//! geometria da janela e chama `X11Surface::configure` (o X
//! reposiciona/redimensiona a janela de verdade) e atualiza a
//! geometria no modelo (`CompositorWindow::geometry`); soltar o
//! botão encerra o grab.
//!
//! A geometria é pura (`move_geometry`/`resize_geometry`) e
//! testada sem XWayland; o grab em si só compila e é ligado no
//! `XwmHandler` — sem binário Xwayland nem janela X11 real
//! neste host, nenhum mover/redimensionar real foi provado aqui
//! (só no alvo, ver STATUS.md).
//!
//! Limites honestos:
//!
//! - Tamanho mínimo 1×1 px (só contra geometria inválida — as
//!   dicas de tamanho do X11 (`size_hints`, incremento, aspecto)
//!   não são honradas nesta fase).
//! - Durante o grab, o movimento NÃO é repassado ao cliente sob
//!   o cursor (o ponteiro está capturado pelo compositor —
//!   mesmo padrão do grab de mover do anvil/Smithay).

use smithay::input::pointer::{
    AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
    GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
    GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
    RelativeMotionEvent,
};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::xwayland::xwm::{ResizeEdge, X11Surface, X11Window};

use crate::server::ServerState;

/// Tamanho mínimo de uma janela ao redimensionar (px). Só contra
/// geometria inválida (0 ou negativa, que o X rejeitaria).
pub const MIN_WINDOW_SIZE: i32 = 1;

/// Geometria nova ao mover: translada o retângulo inicial pelo
/// delta do ponteiro (arredondado para px inteiros).
pub fn move_geometry(start: Rectangle<i32, Logical>, dx: f64, dy: f64) -> Rectangle<i32, Logical> {
    Rectangle::new(
        Point::from((
            start.loc.x + dx.round() as i32,
            start.loc.y + dy.round() as i32,
        )),
        start.size,
    )
}

/// Geometria nova ao redimensionar por uma borda: ajusta o lado
/// correspondente ao delta do ponteiro, com o tamanho mínimo
/// (`MIN_WINDOW_SIZE`). Quando o lado esquerdo/superior bate no
/// mínimo, a posição é ajustada para manter o lado oposto fixo.
pub fn resize_geometry(
    start: Rectangle<i32, Logical>,
    edge: ResizeEdge,
    dx: f64,
    dy: f64,
) -> Rectangle<i32, Logical> {
    let dx = dx.round() as i32;
    let dy = dy.round() as i32;
    let (mut x, mut y, mut w, mut h) = (start.loc.x, start.loc.y, start.size.w, start.size.h);
    let left = matches!(
        edge,
        ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft
    );
    let right = matches!(
        edge,
        ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight
    );
    let top = matches!(
        edge,
        ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight
    );
    let bottom = matches!(
        edge,
        ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight
    );
    if left {
        x += dx;
        w -= dx;
    }
    if right {
        w += dx;
    }
    if top {
        y += dy;
        h -= dy;
    }
    if bottom {
        h += dy;
    }
    if w < MIN_WINDOW_SIZE {
        // O lado oposto fica fixo: a posição volta para
        // `fim - mínimo`.
        if left {
            x = start.loc.x + start.size.w - MIN_WINDOW_SIZE;
        }
        w = MIN_WINDOW_SIZE;
    }
    if h < MIN_WINDOW_SIZE {
        if top {
            y = start.loc.y + start.size.h - MIN_WINDOW_SIZE;
        }
        h = MIN_WINDOW_SIZE;
    }
    Rectangle::new(Point::from((x, y)), (w, h).into())
}

/// Grab de mover/redimensionar uma janela X11 com o ponteiro.
pub struct X11MoveResizeGrab {
    /// A superfície X11 (o `configure` vai para o X).
    surface: X11Surface,
    /// A janela X11 (para atualizar o modelo).
    x11_window: X11Window,
    /// Geometria no início do grab.
    start_rect: Rectangle<i32, Logical>,
    /// Posição do ponteiro no início do grab.
    start_location: Point<f64, Logical>,
    /// `None` = mover; `Some(borda)` = redimensionar.
    edge: Option<ResizeEdge>,
    /// Dados do evento que iniciou o grab.
    start_data: GrabStartData<ServerState>,
}

impl X11MoveResizeGrab {
    /// Grab novo de mover (`edge = None`) ou redimensionar.
    pub fn new(
        surface: X11Surface,
        x11_window: X11Window,
        start_rect: Rectangle<i32, Logical>,
        edge: Option<ResizeEdge>,
        start_data: GrabStartData<ServerState>,
    ) -> Self {
        let start_location = start_data.location;
        Self {
            surface,
            x11_window,
            start_rect,
            start_location,
            edge,
            start_data,
        }
    }

    /// É um grab de mover (não de redimensionar)?
    pub fn is_move(&self) -> bool {
        self.edge.is_none()
    }

    /// A borda do redimensionar, se houver.
    pub fn edge(&self) -> Option<ResizeEdge> {
        self.edge
    }

    /// Geometria da janela para a posição atual do ponteiro.
    pub fn geometry_for(&self, location: Point<f64, Logical>) -> Rectangle<i32, Logical> {
        let dx = location.x - self.start_location.x;
        let dy = location.y - self.start_location.y;
        match self.edge {
            None => move_geometry(self.start_rect, dx, dy),
            Some(edge) => resize_geometry(self.start_rect, edge, dx, dy),
        }
    }

    /// Aplica a geometria da posição atual: configura a janela
    /// no X e atualiza o modelo. Falha do `configure` é só
    /// registrada (o X pode recusar — ex.: janela destruída).
    fn apply(&self, data: &mut ServerState, location: Point<f64, Logical>) {
        let rect = self.geometry_for(location);
        if let Err(e) = self.surface.configure(Some(rect)) {
            log::warn!("xwayland: configure do grab recusado ({e})");
        }
        data.set_window_geometry_for_x11(self.x11_window, rect);
    }
}

impl PointerGrab<ServerState> for X11MoveResizeGrab {
    fn motion(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        _focus: Option<(
            <ServerState as smithay::input::SeatHandler>::PointerFocus,
            Point<f64, Logical>,
        )>,
        event: &MotionEvent,
    ) {
        self.apply(data, event.location);
        // O ponteiro está capturado: o movimento não vai para o
        // cliente sob o cursor (o foco é limpo no grab).
        handle.motion(data, None, event);
    }

    fn relative_motion(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        focus: Option<(
            <ServerState as smithay::input::SeatHandler>::PointerFocus,
            Point<f64, Logical>,
        )>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, focus, event);
    }

    fn button(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &ButtonEvent,
    ) {
        use smithay::backend::input::ButtonState;
        if event.state == ButtonState::Released && event.button == self.start_data.button {
            // Soltou o botão que iniciou o grab: num mover,
            // aplica o snap de borda (mesmo do Wayland) antes
            // de encerrar e devolver o foco.
            if self.is_move() {
                let location = handle.current_location();
                data.finish_x11_move(
                    self.x11_window,
                    (location.x, location.y),
                    (
                        self.start_rect.loc.x,
                        self.start_rect.loc.y,
                        self.start_rect.size.w,
                        self.start_rect.size.h,
                    ),
                );
            }
            handle.unset_grab(self, data, event.serial, event.time, true);
            return;
        }
        handle.button(data, event);
    }

    fn axis(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        details: AxisFrame,
    ) {
        handle.axis(data, details);
    }

    fn frame(&mut self, data: &mut ServerState, handle: &mut PointerInnerHandle<'_, ServerState>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(data, event);
    }

    fn gesture_swipe_update(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(data, event);
    }

    fn gesture_swipe_end(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(data, event);
    }

    fn gesture_pinch_begin(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(data, event);
    }

    fn gesture_pinch_update(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(data, event);
    }

    fn gesture_pinch_end(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(data, event);
    }

    fn gesture_hold_begin(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(data, event);
    }

    fn gesture_hold_end(
        &mut self,
        data: &mut ServerState,
        handle: &mut PointerInnerHandle<'_, ServerState>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(data, event);
    }

    fn start_data(&self) -> &GrabStartData<ServerState> {
        &self.start_data
    }

    fn unset(&mut self, _data: &mut ServerState) {
        log::debug!("xwayland: grab de mover/redimensionar encerrado");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::Size;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((x, y)), Size::from((w, h)))
    }

    #[test]
    fn move_translates_by_pointer_delta() {
        let start = rect(100, 200, 800, 600);
        assert_eq!(move_geometry(start, 50.0, -30.0), rect(150, 170, 800, 600));
        // Arredonda o delta (meio pixel não move a janela).
        assert_eq!(move_geometry(start, 0.4, 0.6), rect(100, 201, 800, 600));
    }

    #[test]
    fn resize_adjusts_the_right_edges() {
        let start = rect(100, 200, 800, 600);
        assert_eq!(
            resize_geometry(start, ResizeEdge::Right, 50.0, 0.0),
            rect(100, 200, 850, 600)
        );
        assert_eq!(
            resize_geometry(start, ResizeEdge::Bottom, 0.0, 40.0),
            rect(100, 200, 800, 640)
        );
        assert_eq!(
            resize_geometry(start, ResizeEdge::BottomRight, 50.0, 40.0),
            rect(100, 200, 850, 640)
        );
        // Encolher pela direita não move a posição.
        assert_eq!(
            resize_geometry(start, ResizeEdge::Right, -100.0, 0.0),
            rect(100, 200, 700, 600)
        );
    }

    #[test]
    fn resize_adjusts_the_left_and_top_edges() {
        let start = rect(100, 200, 800, 600);
        // Puxar a esquerda para a direita encolhe e move x.
        assert_eq!(
            resize_geometry(start, ResizeEdge::Left, 50.0, 0.0),
            rect(150, 200, 750, 600)
        );
        assert_eq!(
            resize_geometry(start, ResizeEdge::TopLeft, 50.0, 40.0),
            rect(150, 240, 750, 560)
        );
    }

    #[test]
    fn resize_never_goes_below_minimum() {
        let start = rect(100, 200, 800, 600);
        // Encolher além do mínimo pela esquerda: o lado direito
        // fica fixo (x = fim - 1, largura 1).
        assert_eq!(
            resize_geometry(start, ResizeEdge::Left, 900.0, 0.0),
            rect(899, 200, 1, 600)
        );
        assert_eq!(
            resize_geometry(start, ResizeEdge::Top, 0.0, 700.0),
            rect(100, 799, 800, 1)
        );
        assert_eq!(
            resize_geometry(start, ResizeEdge::Right, -900.0, 0.0),
            rect(100, 200, 1, 600)
        );
    }
}
