//! Grab de mover/redimensionar janelas Wayland (xdg-shell).
//!
//! O `xdg_toplevel.move`/`resize` do cliente (arrastar pela
//! barra de título/bordas de uma janela com decoração do
//! cliente) vira um `PointerGrab` de verdade, no mesmo
//! padrão do grab X11 (`x11_grab.rs`): enquanto o botão que
//! iniciou o grab estiver pressionado, cada movimento do
//! ponteiro recalcula a geometria no modelo e manda o
//! `configure` com o tamanho novo ao cliente; soltar o botão
//! encerra — e, num mover, aplica o snap se o ponteiro
//! estiver numa borda (esquerda/direita = meia tela, topo =
//! maximiza, como no GNOME).
//!
//! A geometria é a pura de `layout.rs`; aplicar (modelo,
//! superfície, configure, dano, snap) é `window_ops.rs` —
//! este módulo só traduz o grab do Smithay.
//!
//! Limites honestos:
//!
//! - Durante o grab, o movimento NÃO é repassado ao cliente
//!   sob o cursor (o ponteiro está capturado pelo
//!   compositor — mesmo padrão do anvil/Smithay e do grab
//!   X11).
//! - Sem decoração do servidor (xdg-decoration é fase
//!   futura, fora de escopo): quem pede move/resize é o
//!   cliente, pela decoração dele. Janela sem decoração do
//!   cliente não tem por onde arrastar — os atalhos
//!   (Super+setas) continuam valendo para ela.

use smithay::input::pointer::{
    AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
    GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
    GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
    RelativeMotionEvent,
};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::utils::{Logical, Point};

use crate::layout::{self, Edges, Rect};
use crate::server::ServerState;

/// Bordas do `xdg_toplevel.resize` nas bordas do layout.
/// `None` = nenhuma borda (pedido inválido, ignorado).
pub fn edges_from_xdg(edges: xdg_toplevel::ResizeEdge) -> Option<Edges> {
    use xdg_toplevel::ResizeEdge as E;
    let result = match edges {
        E::None => return None,
        E::Top => Edges {
            top: true,
            ..Default::default()
        },
        E::Bottom => Edges {
            bottom: true,
            ..Default::default()
        },
        E::Left => Edges {
            left: true,
            ..Default::default()
        },
        E::TopLeft => Edges {
            top: true,
            left: true,
            ..Default::default()
        },
        E::BottomLeft => Edges {
            bottom: true,
            left: true,
            ..Default::default()
        },
        E::Right => Edges {
            right: true,
            ..Default::default()
        },
        E::TopRight => Edges {
            top: true,
            right: true,
            ..Default::default()
        },
        E::BottomRight => Edges {
            bottom: true,
            right: true,
            ..Default::default()
        },
        _ => return None,
    };
    Some(result)
}

/// Grab de mover (`edges = None`) ou redimensionar uma
/// janela Wayland com o ponteiro.
pub struct WaylandMoveResizeGrab {
    /// Janela do modelo.
    window_id: u64,
    /// Geometria no início do grab (já restaurada, se a
    /// janela estava maximizada/encaixada — ver
    /// `window_ops::start_wayland_grab`).
    start_rect: Rect,
    /// Posição do ponteiro no início do grab.
    start_location: Point<f64, Logical>,
    /// `None` = mover; `Some(bordas)` = redimensionar.
    edges: Option<Edges>,
    /// Tamanho mínimo do cliente (0 = sem mínimo declarado
    /// num eixo; o padrão do layout entra no lugar).
    min_size: (i32, i32),
    /// Tamanho máximo do cliente (0 = sem teto num eixo).
    max_size: (i32, i32),
    /// Dados do evento que iniciou o grab.
    start_data: GrabStartData<ServerState>,
}

impl WaylandMoveResizeGrab {
    /// Grab novo de mover (`edges = None`) ou redimensionar.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        window_id: u64,
        start_rect: Rect,
        edges: Option<Edges>,
        min_size: (i32, i32),
        max_size: (i32, i32),
        start_data: GrabStartData<ServerState>,
    ) -> Self {
        let start_location = start_data.location;
        Self {
            window_id,
            start_rect,
            start_location,
            edges,
            min_size,
            max_size,
            start_data,
        }
    }

    /// É um grab de mover (não de redimensionar)?
    pub fn is_move(&self) -> bool {
        self.edges.is_none()
    }

    /// Geometria da janela para a posição atual do ponteiro.
    pub fn geometry_for(&self, location: Point<f64, Logical>) -> Rect {
        let dx = location.x - self.start_location.x;
        let dy = location.y - self.start_location.y;
        match self.edges {
            None => layout::move_geometry(self.start_rect, dx, dy),
            Some(edges) => {
                let min = (
                    if self.min_size.0 > 0 {
                        self.min_size.0
                    } else {
                        layout::MIN_WINDOW_SIZE.0
                    },
                    if self.min_size.1 > 0 {
                        self.min_size.1
                    } else {
                        layout::MIN_WINDOW_SIZE.1
                    },
                );
                layout::resize_geometry(self.start_rect, edges, dx, dy, min, self.max_size)
            }
        }
    }
}

impl PointerGrab<ServerState> for WaylandMoveResizeGrab {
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
        let rect = self.geometry_for(event.location);
        data.apply_grab_geometry(self.window_id, rect);
        // O ponteiro está capturado: o movimento não vai para
        // o cliente sob o cursor (o foco é limpo no grab).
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
            // Soltou o botão que iniciou o grab: fecha o
            // arrasto (snap na borda, num mover) e encerra.
            // A geometria final já foi aplicada no último
            // `motion`; o `finish` só decide o placement.
            if self.is_move() {
                let location = handle.current_location();
                data.finish_move_grab(self.window_id, (location.x, location.y), self.start_rect);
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
        log::debug!(
            "grab de {} da janela {} encerrado",
            if self.is_move() {
                "mover"
            } else {
                "redimensionar"
            },
            self.window_id
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_edges_convert() {
        assert_eq!(edges_from_xdg(xdg_toplevel::ResizeEdge::None), None);
        assert_eq!(
            edges_from_xdg(xdg_toplevel::ResizeEdge::BottomRight),
            Some(Edges {
                bottom: true,
                right: true,
                ..Default::default()
            })
        );
        assert_eq!(
            edges_from_xdg(xdg_toplevel::ResizeEdge::Left),
            Some(Edges {
                left: true,
                ..Default::default()
            })
        );
    }
}
