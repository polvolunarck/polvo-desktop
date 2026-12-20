//! Cliente Wayland de teste (só `#[cfg(test)]`).
//!
//! Um cliente in-process mínimo para dirigir o servidor:
//! registro de globais, xdg-shell, layer-shell e shm. Usado
//! pelos testes do `server.rs` (cliente contra o `Display`
//! direto) e da `local_session.rs` (cliente contra a sessão
//! com loop).
//!
//! O `exchange` faz uma volta completa sem bloquear: o
//! cliente descarrega os pedidos, o passo do servidor roda
//! (fornecido pelo chamador) e o cliente lê e despacha as
//! respostas. O teste é single-thread e o servidor não tem
//! thread própria.

use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_subcompositor, wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1,
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

/// Estado do cliente de teste: só o necessário para dirigir
/// o protocolo e registrar o que o servidor anunciou/enviou.
#[derive(Default)]
pub(crate) struct ClientState {
    /// (nome, interface, versão) de cada global anunciado.
    pub globals: Vec<(u32, String, u32)>,
    /// Seriais de `configure` do `xdg_surface`.
    pub xdg_configures: Vec<u32>,
    /// (serial, largura, altura) de cada `configure` da layer.
    pub layer_configures: Vec<(u32, u32, u32)>,
    /// (largura, altura) de cada `configure` do toplevel.
    pub toplevel_configures: Vec<(i32, i32)>,
    /// Quantos `close` do toplevel o servidor pediu.
    pub toplevel_closes: u32,
    /// Estados de cada `configure` do toplevel (bits crus do
    /// `xdg_toplevel.state`: 1=Maximized, 2=Fullscreen,
    /// 3=Resizing, 4=Activated, 5=TiledLeft, 6=TiledRight,
    /// 7=TiledTop, 8=TiledBottom, 9=Suspended).
    pub toplevel_states: Vec<Vec<u32>>,
    /// (serial, superfície) de cada `enter` do teclado.
    pub keyboard_enters: Vec<(u32, wl_surface::WlSurface)>,
    /// Quantos `leave` do teclado.
    pub keyboard_leaves: u32,
    /// (serial, tecla, estado) de cada `key` do teclado
    /// (tecla no código Wayland = evdev — o cliente soma 8
    /// para o xkb; estado 0 = solta, 1 = pressionada).
    pub keyboard_keys: Vec<(u32, u32, u32)>,
    /// (serial, x, y) de cada `enter` do ponteiro.
    pub pointer_enters: Vec<(u32, f64, f64)>,
    /// Quantos `leave` do ponteiro.
    pub pointer_leaves: u32,
    /// (x, y) de cada `motion` do ponteiro.
    pub pointer_motions: Vec<(f64, f64)>,
    /// (botão, estado) de cada `button` do ponteiro.
    pub pointer_buttons: Vec<(u32, u32)>,
    /// Serial de cada `button` do ponteiro (o `move`/`resize`
    /// do xdg-shell exige o serial do clique).
    pub pointer_button_serials: Vec<u32>,
    /// (eixo, valor) de cada `axis` do ponteiro (eixo 0 =
    /// vertical, 1 = horizontal).
    pub pointer_axes: Vec<(u32, f64)>,
    /// Tipos MIME de cada `data_offer` recebido (por oferta).
    pub data_offers: Vec<Vec<String>>,
    /// Os proxies de cada `data_offer` recebido (para o teste
    /// chamar `receive` neles).
    pub data_offer_proxies: Vec<wl_data_offer::WlDataOffer>,
    /// Cada `selection` do data device: `true` com oferta,
    /// `false` sem (seleção limpa).
    pub selection_offers: Vec<bool>,
    /// (x, y, largura, altura) de cada `configure` do popup.
    pub popup_configures: Vec<(i32, i32, i32, i32)>,
    /// Quantos `popup_done`.
    pub popup_dones: u32,
    /// Tokens de cada `repositioned` do popup.
    pub popup_repositioned: Vec<u32>,
    /// Dados de cada `wl_callback.done` recebido (o tempo do
    /// quadro, em ms — o que prova que o servidor enviou o
    /// frame callback). Fase 16.
    pub frame_dones: Vec<u32>,
    /// Modos de cada `configure` da decoração xdg
    /// (1 = client_side, 2 = server_side).
    pub decoration_modes: Vec<u32>,
    /// Escalas preferidas fractional (em 1/120).
    pub fractional_scales: Vec<u32>,
    /// Tokens de ativação recebidos (`done`).
    pub activation_tokens: Vec<String>,
    /// Tipos MIME de cada oferta de seleção primária.
    pub primary_offers: Vec<Vec<String>>,
    /// Proxies das ofertas primárias (para `receive`).
    pub primary_offer_proxies: Vec<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1>,
    /// Cada `selection` do device primário: oferta ou não.
    pub primary_selection_offers: Vec<bool>,
    /// Quantos `locked` do ext-session-lock.
    pub lock_locked: u32,
    /// Quantos `finished` do ext-session-lock (recusa).
    pub lock_finished: u32,
    /// (serial, largura, altura) de cada configure da
    /// superfície de trava.
    pub lock_configures: Vec<(u32, u32, u32)>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            state.globals.push((name, interface, version));
        }
    }
}

// Os demais globais só precisam existir no lado do cliente
// (os eventos são ignorados).
impl Dispatch<wl_compositor::WlCompositor, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_compositor::WlCompositor,
        _event: wl_compositor::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { callback_data } = event {
            state.frame_dones.push(callback_data);
        }
    }
}

impl Dispatch<wl_subcompositor::WlSubcompositor, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_subcompositor::WlSubcompositor,
        _event: wl_subcompositor::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_subsurface::WlSubsurface, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_subsurface::WlSubsurface,
        _event: wl_subsurface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter {
                serial, surface, ..
            } => state.keyboard_enters.push((serial, surface)),
            wl_keyboard::Event::Leave { .. } => state.keyboard_leaves += 1,
            wl_keyboard::Event::Key {
                serial,
                key,
                state: key_state,
                ..
            } => state
                .keyboard_keys
                .push((serial, key, u32::from(key_state))),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => state.pointer_enters.push((serial, surface_x, surface_y)),
            wl_pointer::Event::Leave { .. } => state.pointer_leaves += 1,
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.pointer_motions.push((surface_x, surface_y)),
            wl_pointer::Event::Button {
                serial,
                button,
                state: button_state,
                ..
            } => {
                state
                    .pointer_buttons
                    .push((button, u32::from(button_state)));
                state.pointer_button_serials.push(serial);
            }
            wl_pointer::Event::Axis { axis, value, .. } => {
                state.pointer_axes.push((u32::from(axis), value));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_data_device_manager::WlDataDeviceManager,
        _event: wl_data_device_manager::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.data_offers.push(Vec::new());
                state.data_offer_proxies.push(id);
            }
            wl_data_device::Event::Selection { id } => {
                state.selection_offers.push(id.is_some());
            }
            _ => {}
        }
    }

    // O evento `data_offer` (opcode 0) cria um objeto novo
    // (`WlDataOffer`): sem esta especialização o cliente
    // aborta ao receber a oferta (ver o pânico em
    // `event_queue.rs`).
    wayland_client::event_created_child!(ClientState, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_source::WlDataSource, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        // Resposta ao `receive` do destino: o conteúdo de teste
        // da seleção é "ola" (o que o teste do clipboard lê).
        if let wl_data_source::Event::Send { fd, .. } = event {
            use std::io::Write;
            let mut file = std::fs::File::from(fd);
            let _ = file.write_all(b"ola");
        }
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            if let Some(offer) = state.data_offers.last_mut() {
                offer.push(mime_type);
            }
        }
    }
}

impl Dispatch<xdg_positioner::XdgPositioner, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &xdg_positioner::XdgPositioner,
        _event: xdg_positioner::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => state.popup_configures.push((x, y, width, height)),
            xdg_popup::Event::PopupDone => state.popup_dones += 1,
            xdg_popup::Event::Repositioned { token } => state.popup_repositioned.push(token),
            _ => {}
        }
    }
}

impl Dispatch<wl_shm::WlShm, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_shm::WlShm,
        _event: wl_shm::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_shm_pool::WlShmPool,
        _event: wl_shm_pool::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        _event: wl_buffer::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_output::WlOutput,
        _event: wl_output::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ClientState {
    fn event(
        _state: &mut Self,
        proxy: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            proxy.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            state.xdg_configures.push(serial);
            proxy.ack_configure(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                state.toplevel_configures.push((width, height));
                state.toplevel_states.push(
                    states
                        .chunks_exact(4)
                        .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
                        .collect(),
                );
            }
            xdg_toplevel::Event::Close => state.toplevel_closes += 1,
            _ => {}
        }
    }
}

impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &zwlr_layer_shell_v1::ZwlrLayerShellV1,
        _event: zwlr_layer_shell_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        proxy: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                state.layer_configures.push((serial, width, height));
                proxy.ack_configure(serial);
            }
            zwlr_layer_surface_v1::Event::Closed => {}
            _ => {}
        }
    }
}

// Protocolos da etapa de protocolos (ADR 0049): decoração,
// fractional-scale, viewporter, ativação, seleção primária
// e cursor-shape.

impl Dispatch<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
        _event: zxdg_decoration_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
            state.decoration_modes.push(u32::from(mode));
        }
    }
}

impl Dispatch<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        _event: wp_fractional_scale_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.fractional_scales.push(scale);
        }
    }
}

impl Dispatch<wp_viewporter::WpViewporter, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wp_viewporter::WpViewporter,
        _event: wp_viewporter::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wp_viewport::WpViewport, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wp_viewport::WpViewport,
        _event: wp_viewport::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_activation_v1::XdgActivationV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &xdg_activation_v1::XdgActivationV1,
        _event: xdg_activation_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            state.activation_tokens.push(token);
        }
    }
}

impl Dispatch<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1, ()>
    for ClientState
{
    fn event(
        _state: &mut Self,
        _proxy: &zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
        _event: zwp_primary_selection_device_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer: id } => {
                state.primary_offers.push(Vec::new());
                state.primary_offer_proxies.push(id);
            }
            zwp_primary_selection_device_v1::Event::Selection { id } => {
                state.primary_selection_offers.push(id.is_some());
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(
        ClientState,
        zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
        [
            zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()),
        ]
    );
}

impl Dispatch<zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_source_v1::Event::Send { fd, .. } = event {
            use std::io::Write;
            let mut file = std::fs::File::from(fd);
            let _ = file.write_all(b"primario");
        }
    }
}

impl Dispatch<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            if let Some(offer) = state.primary_offers.last_mut() {
                offer.push(mime_type);
            }
        }
    }
}

impl Dispatch<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
        _event: wp_cursor_shape_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &wp_cursor_shape_device_v1::WpCursorShapeDeviceV1,
        _event: wp_cursor_shape_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_session_lock_manager_v1::ExtSessionLockManagerV1, ()> for ClientState {
    fn event(
        _state: &mut Self,
        _proxy: &ext_session_lock_manager_v1::ExtSessionLockManagerV1,
        _event: ext_session_lock_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &ext_session_lock_v1::ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_session_lock_v1::Event::Locked => state.lock_locked += 1,
            ext_session_lock_v1::Event::Finished => state.lock_finished += 1,
            _ => {}
        }
    }
}

impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _proxy: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            state.lock_configures.push((serial, width, height));
        }
    }
}

/// Cliente de teste ligado ao servidor por um par de
/// sockets Unix (a ponta do servidor já foi inserida no
/// display por quem criou o cliente).
pub(crate) struct TestClient {
    queue: EventQueue<ClientState>,
    client: ClientState,
    registry: wl_registry::WlRegistry,
}

impl TestClient {
    pub fn new(stream: UnixStream) -> Self {
        let conn = Connection::from_socket(stream).expect("connection");
        let queue = conn.new_event_queue::<ClientState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        // A `Connection` fica dentro da fila (a fila detém
        // uma cópia); o `registry` detém o proxy do display.
        TestClient {
            queue,
            client: ClientState::default(),
            registry,
        }
    }

    /// Uma volta completa: o cliente descarrega os pedidos,
    /// o passo do servidor roda e o cliente lê e despacha as
    /// respostas. A leitura é não bloqueante (`WouldBlock`
    /// quando não há dados — ok, não há nada para despachar
    /// nesta volta).
    pub fn exchange(&mut self, server_step: &mut dyn FnMut()) {
        self.queue.flush().expect("flush do cliente");
        server_step();
        if let Some(guard) = self.queue.prepare_read() {
            let _ = guard.read();
        }
        self.queue
            .dispatch_pending(&mut self.client)
            .expect("dispatch do cliente");
    }

    /// Lê e despacha as respostas do servidor SEM descarregar
    /// os pedidos do cliente (Fase 17): o que chegar aqui só
    /// chegou porque o SERVIDOR deu flush — é o que distingue
    /// a entrega do servidor do flush síncrono do `exchange`
    /// (que escondia o bug da ADR 0032). O `dispatch_pending`
    /// inicial esvazia eventos já lidos (sem ele o
    /// `prepare_read` devolve `None`).
    pub fn read_events(&mut self) {
        self.queue
            .dispatch_pending(&mut self.client)
            .expect("dispatch do cliente");
        if let Some(guard) = self.queue.prepare_read() {
            let _ = guard.read();
        }
        self.queue
            .dispatch_pending(&mut self.client)
            .expect("dispatch do cliente");
    }

    /// Liga um global pelo nome, na versão anunciada.
    pub fn bind<I, U>(&self, interface: &str, data: U) -> I
    where
        I: Proxy + 'static,
        ClientState: Dispatch<I, U>,
        U: Send + Sync + 'static,
    {
        let (name, version) = self
            .client
            .globals
            .iter()
            .find(|(_, i, _)| i == interface)
            .map(|(n, _, v)| (*n, *v))
            .unwrap_or_else(|| panic!("global {interface} não anunciado"));
        self.registry
            .bind::<I, U, ClientState>(name, version, &self.queue.handle(), data)
    }

    pub fn queue_handle(&self) -> QueueHandle<ClientState> {
        self.queue.handle()
    }

    pub fn client(&self) -> &ClientState {
        &self.client
    }
}

/// Buffer shm (memfd) para o cliente anexar. Devolve o
/// buffer e o fd do pool: o fd é enviado ao servidor só no
/// `flush` (a mensagem guarda o número cru), então o
/// chamador precisa segurá-lo vivo até depois do `exchange`
/// — soltá-lo antes fecharia o fd antes do envio.
pub(crate) fn shm_buffer(
    qh: &QueueHandle<ClientState>,
    shm: &wl_shm::WlShm,
    width: i32,
    height: i32,
) -> (wl_buffer::WlBuffer, OwnedFd) {
    let stride = width * 4;
    let size = stride * height;
    let fd = unsafe { libc::memfd_create(c"polvo-test".as_ptr(), libc::MFD_CLOEXEC) };
    assert!(fd >= 0, "memfd_create falhou");
    let ret = unsafe { libc::ftruncate(fd, size as libc::off_t) };
    assert_eq!(ret, 0, "ftruncate falhou");
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let pool = shm.create_pool(owned.as_fd(), size, qh, ());
    (
        pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, qh, ()),
        owned,
    )
}
