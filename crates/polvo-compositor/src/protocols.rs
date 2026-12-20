//! Protocolos Wayland além do xdg-shell/layer-shell:
//! xdg-decoration, fractional-scale, viewporter,
//! xdg-activation, primary-selection e cursor-shape.
//!
//! Tudo vem do Smithay 0.7.0 pinado — nenhuma dependência
//! nova. Este módulo guarda os estados dos globais e os
//! handlers; o `server.rs` só cria o [`ProtocolsState`],
//! declara os `delegate_*!` e chama os pontos de wiring
//! (foco, clique, sync de saídas). A decoração em si
//! (barra, botões, render) vive em `decoration.rs`.
//!
//! Decisões (ADR 0049):
//!
//! - **xdg-decoration:** padrão SSD quando o cliente cria
//!   o objeto e não pede modo; CSD quando pede
//!   `client_side`; sem objeto, sem barra nossa.
//! - **fractional-scale + viewporter:** a escala
//!   preferida anunciada é a da saída primária
//!   (`scale_120` do modelo, a mesma do `wl_output`); o
//!   tamanho lógico de uma superfície no modelo é o
//!   destino do viewport, ou o buffer dividido pelo
//!   `buffer_scale` — cliente sem os protocolos continua
//!   como antes (buffer_scale inteiro, sem viewport).
//! - **xdg-activation:** token de uso único, válido por
//!   10 s; ativar foca a janela (restaurando minimizada e
//!   trocando para o workspace dela). Token desconhecido
//!   ou velho é ignorado — sem roubo de foco por token
//!   fabricado.
//! - **primary-selection:** anunciada entre clientes
//!   Wayland, com o foco seguindo o teclado como o
//!   clipboard. NÃO é ponteada para o X11: a Fase 21
//!   (ADR 0040) decidiu não pontear o Primary, e isso
//!   continua — `allow_selection_access` segue só
//!   Clipboard e a seleção primária do X11 segue
//!   ignorada. O que muda é que clientes Wayland agora
//!   têm seleção primária entre si.
//! - **cursor-shape:** o pedido vira a forma do cursor
//!   software existente (tamanho/cor por categoria);
//!   `hidden` esconde. Cursor de superfície do cliente
//!   (`wl_pointer.set_cursor`) continua sem render
//!   próprio — o cursor software segue como reserva,
//!   como antes desta etapa.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use smithay::input::pointer::{CursorIcon, CursorImageStatus};
use smithay::output::Scale;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_server::protocol::wl_surface;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::compositor::{with_states, SurfaceAttributes};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::fractional_scale::{
    with_fractional_scale, FractionalScaleHandler, FractionalScaleManagerState,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState,
};
use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::wayland::viewporter::{ViewportCachedState, ViewporterState};
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};

use crate::decoration::{DecorationMode, WindowDecoration};
use crate::server::{SelectionInfo, ServerState};

/// Validade de um token de ativação: passado disto, o
/// pedido é ignorado (o token é removido de qualquer
/// forma — uso único).
const ACTIVATION_TOKEN_MAX_AGE: Duration = Duration::from_secs(10);

/// Estados dos globais de protocolo + estado por janela/
/// cursor que eles precisam. Um campo só no `ServerState`.
pub(crate) struct ProtocolsState {
    /// `zxdg_decoration_manager_v1`.
    #[allow(dead_code)]
    decoration_state: XdgDecorationState,
    /// `wp_fractional_scale_manager_v1`.
    #[allow(dead_code)]
    fractional_scale_state: FractionalScaleManagerState,
    /// `wp_viewporter`.
    #[allow(dead_code)]
    viewporter_state: ViewporterState,
    /// `xdg_activation_v1` (+ tokens conhecidos).
    activation_state: XdgActivationState,
    /// `zwp_primary_selection_device_manager_v1`.
    primary_selection_state: PrimarySelectionState,
    /// `wp_cursor_shape_manager_v1`.
    #[allow(dead_code)]
    cursor_shape_state: CursorShapeManagerState,
    /// Decoração negociada por superfície toplevel.
    pub(crate) decorations: HashMap<wl_surface::WlSurface, WindowDecoration>,
    /// Botão cujo press foi engolido pela decoração (o
    /// release correspondente também é engolido).
    pub(crate) decoration_press: Option<u32>,
    /// Último clique na barra (janela, instante) para o
    /// duplo clique maximizar/restaurar.
    pub(crate) last_titlebar_click: Option<(u64, Instant, (f64, f64))>,
    /// Forma de cursor pedida pelo cliente focado
    /// (`None` = padrão). `cursor_hidden` é o `hidden`.
    cursor_icon: Option<CursorIcon>,
    /// O cliente pediu cursor escondido.
    cursor_hidden: bool,
    /// Seleção primária corrente entre clientes Wayland
    /// (registro para teste/log; o conteúdo nunca passa
    /// pelo compositor). Separada do clipboard: uma não
    /// apaga a outra.
    primary_selection: Option<SelectionInfo>,
    /// Motor de texto do título da barra SSD, preguiçoso:
    /// `None` = ainda não tentou, `Some(None)` = sem fonte
    /// (barra sem texto, registrado uma vez).
    pub(crate) text_engine: Option<Option<polvo_text::TextEngine>>,
}

impl ProtocolsState {
    /// Cria todos os globais no display.
    pub(crate) fn new(display_handle: &DisplayHandle) -> Self {
        Self {
            decoration_state: XdgDecorationState::new::<ServerState>(display_handle),
            fractional_scale_state: FractionalScaleManagerState::new::<ServerState>(display_handle),
            viewporter_state: ViewporterState::new::<ServerState>(display_handle),
            activation_state: XdgActivationState::new::<ServerState>(display_handle),
            primary_selection_state: PrimarySelectionState::new::<ServerState>(display_handle),
            cursor_shape_state: CursorShapeManagerState::new::<ServerState>(display_handle),
            decorations: HashMap::new(),
            decoration_press: None,
            last_titlebar_click: None,
            cursor_icon: None,
            cursor_hidden: false,
            primary_selection: None,
            text_engine: None,
        }
    }
}

/// Tamanho lógico de uma superfície a partir do tamanho
/// do buffer em px: destino do viewport quando o cliente
/// usa viewporter; senão buffer ÷ `buffer_scale` (o
/// caminho clássico, também o do cliente fractional que
/// ainda não commitou com viewport). É este tamanho que
/// entra no modelo (hit-test, geometria, dano) — o render
/// do Smithay já honra o viewport no elemento.
pub(crate) fn surface_logical_size(
    surface: &wl_surface::WlSurface,
    buffer_px: (u32, u32),
) -> (u32, u32) {
    with_states(surface, |states| {
        let viewport = states
            .cached_state
            .get::<ViewportCachedState>()
            .current()
            .size();
        if let Some(size) = viewport {
            if size.w > 0 && size.h > 0 {
                return (size.w as u32, size.h as u32);
            }
        }
        let buffer_scale = states
            .cached_state
            .get::<SurfaceAttributes>()
            .current()
            .buffer_scale
            .max(1) as u32;
        (
            (buffer_px.0 / buffer_scale).max(1),
            (buffer_px.1 / buffer_scale).max(1),
        )
    })
}

/// Geometria do cursor software por forma pedida:
/// (tamanho do contorno, deslocamento do miolo, tamanho
/// do miolo) em px lógicos. Categorias, não um desenho
/// por forma: texto é uma barrinha vertical, redimensionar
/// horizontal/vertical é uma barra no eixo, o resto usa a
/// seta padrão ou um quadrado — honesto para um cursor de
/// retângulos sólidos, sem tema de cursor.
pub(crate) fn cursor_geometry(icon: Option<CursorIcon>) -> ((i32, i32), i32, (i32, i32)) {
    use CursorIcon::*;
    match icon {
        Some(Text) | Some(VerticalText) => ((4, 18), 1, (2, 14)),
        Some(EResize) | Some(WResize) | Some(EwResize) | Some(ColResize) => ((18, 6), 2, (14, 2)),
        Some(NResize) | Some(SResize) | Some(NsResize) | Some(RowResize) => ((6, 18), 2, (2, 14)),
        Some(NeResize) | Some(SwResize) | Some(NwResize) | Some(SeResize) | Some(NeswResize)
        | Some(NwseResize) | Some(AllResize) | Some(Move) | Some(Grab) | Some(Grabbing)
        | Some(AllScroll) => ((14, 14), 2, (10, 10)),
        Some(Wait) | Some(Progress) => ((12, 12), 2, (8, 8)),
        Some(Pointer) => ((10, 14), 2, (6, 10)),
        _ => ((12, 18), 2, (8, 14)),
    }
}

impl ServerState {
    /// Escala preferida (em 1/120) anunciada aos clientes
    /// fractional: a da saída primária do modelo.
    pub(crate) fn preferred_scale_120(&self) -> u32 {
        self.primary_output_name()
            .and_then(|name| {
                self.compositor
                    .borrow()
                    .outputs()
                    .get(&name)
                    .map(|o| o.scale_120)
            })
            .unwrap_or(120)
    }

    /// Anuncia a escala preferida a uma superfície (só
    /// envia evento se ela tiver objeto fractional e a
    /// escala tiver mudado — o Smithay guarda a última).
    fn apply_fractional_scale(&self, surface: &wl_surface::WlSurface) {
        let scale = self.preferred_scale_120() as f64 / 120.0;
        with_states(surface, |states| {
            with_fractional_scale(states, |fractional| {
                fractional.set_preferred_scale(scale);
            });
        });
    }

    /// Depois do `sync_outputs`: atualiza escala/modo das
    /// saídas já anunciadas se o modelo mudou (antes, uma
    /// saída anunciada nunca mudava) e reanuncia a escala
    /// preferida a todas as superfícies registradas.
    pub(crate) fn refresh_output_scales(&mut self) {
        let mut changed = false;
        for (name, output) in &self.outputs {
            let Some(model) = self.compositor.borrow().outputs().get(name).cloned() else {
                continue;
            };
            let scale = model.scale_120 as f64 / 120.0;
            let current = match output.current_scale() {
                Scale::Fractional(value) => value,
                Scale::Integer(value) => value as f64,
                Scale::Custom { .. } => scale,
            };
            if (current - scale).abs() > f64::EPSILON {
                output.change_current_state(None, None, Some(Scale::Fractional(scale)), None);
                changed = true;
                log::info!("saída {name}: escala {current} -> {scale}");
            }
        }
        let surfaces: Vec<_> = self.surface_ids.keys().cloned().collect();
        for surface in &surfaces {
            self.apply_fractional_scale(surface);
        }
        if changed {
            // A escala muda o tamanho físico de tudo.
            if let Some(output) = self.primary_output_name() {
                let size = self
                    .compositor
                    .borrow()
                    .outputs()
                    .get(&output)
                    .map(|o| o.logical_size())
                    .unwrap_or((1920, 1080));
                self.damage_output(&output, (0, 0, size.0 as i32, size.1 as i32));
            }
        }
    }

    /// Forma de cursor vigente (para teste/log).
    pub fn cursor_icon(&self) -> Option<CursorIcon> {
        self.protocols.cursor_icon
    }

    /// O cursor está escondido a pedido do cliente?
    pub fn cursor_hidden(&self) -> bool {
        self.protocols.cursor_hidden
    }

    /// Aplica o pedido de cursor do cliente (cursor-shape
    /// ou `wl_pointer.set_cursor`, via `SeatHandler`):
    /// forma nomeada muda a geometria do cursor software,
    /// `hidden` esconde, superfície do cliente mantém o
    /// cursor software como reserva (sem render de cursor
    /// do cliente nesta etapa — documentado na ADR).
    pub(crate) fn set_cursor_image(&mut self, image: CursorImageStatus) {
        match image {
            CursorImageStatus::Hidden => {
                self.protocols.cursor_hidden = true;
            }
            CursorImageStatus::Named(icon) => {
                self.protocols.cursor_hidden = false;
                self.protocols.cursor_icon = Some(icon);
            }
            CursorImageStatus::Surface(_) => {
                self.protocols.cursor_hidden = false;
                self.protocols.cursor_icon = None;
            }
        }
        // Redimensiona os buffers já (fora do quadro): o
        // render só lê tamanhos prontos.
        let (outer, inner_offset, inner) = cursor_geometry(self.protocols.cursor_icon);
        self.cursor_outer.resize(outer);
        self.cursor_inner.resize(inner);
        self.cursor_inner_offset = inner_offset;
        if let Some(output) = self.primary_output_name() {
            let (x, y) = self.compositor.borrow().input().pointer();
            self.damage_output(&output, (x as i32 - 2, y as i32 - 2, 24, 24));
        }
    }

    /// Registra a seleção primária corrente (chamado pelo
    /// `SelectionHandler` quando o alvo é Primary).
    pub(crate) fn note_primary_selection(&mut self, info: SelectionInfo) {
        self.protocols.primary_selection = Some(info);
    }

    /// A seleção primária corrente, se algum cliente
    /// Wayland a definiu.
    pub fn primary_selection_info(&self) -> Option<&SelectionInfo> {
        self.protocols.primary_selection.as_ref()
    }

    /// Ativa a janela da superfície (xdg-activation):
    /// troca para o workspace dela, restaura se minimizada
    /// e foca. `false` sem janela no modelo.
    fn activate_surface(&mut self, surface: &wl_surface::WlSurface) -> bool {
        let Some(window_id) = self.window_ids.get(surface).copied() else {
            return false;
        };
        let workspace_id = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.workspace_id);
        if let Some(workspace_id) = workspace_id {
            let index = self
                .compositor
                .borrow()
                .workspaces()
                .index_on_output(workspace_id);
            if let Some(index) = index {
                self.compositor.borrow_mut().focus_workspace_by_index(index);
            }
        }
        // focus_window desminimiza e traz para a frente.
        self.restore_window(window_id);
        self.tick_animations();
        self.refresh_keyboard_focus();
        self.sync_toplevel_states();
        log::debug!("ativação: janela {window_id} focada");
        true
    }
}

impl XdgDecorationHandler for ServerState {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        // Padrão SSD: o cliente criou o objeto e ainda não
        // pediu modo — a barra é nossa até ele pedir CSD.
        let surface = toplevel.wl_surface().clone();
        self.set_decoration_mode(&surface, DecorationMode::ServerSide);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: Mode) {
        let surface = toplevel.wl_surface().clone();
        let mode = match mode {
            Mode::ClientSide => DecorationMode::ClientSide,
            Mode::ServerSide => DecorationMode::ServerSide,
            _ => DecorationMode::ServerSide,
        };
        self.set_decoration_mode(&surface, mode);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        // Sem preferência: volta ao padrão SSD.
        let surface = toplevel.wl_surface().clone();
        self.set_decoration_mode(&surface, DecorationMode::ServerSide);
    }
}

impl FractionalScaleHandler for ServerState {
    fn new_fractional_scale(&mut self, surface: wl_surface::WlSurface) {
        self.apply_fractional_scale(&surface);
    }
}

impl XdgActivationHandler for ServerState {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.protocols.activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, _data: XdgActivationTokenData) -> bool {
        // Poda tokens velhos nunca usados: a lista não
        // cresce sem limite numa sessão longa.
        self.protocols
            .activation_state
            .retain_tokens(|_, data| data.timestamp.elapsed() <= ACTIVATION_TOKEN_MAX_AGE);
        true
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        token_data: XdgActivationTokenData,
        surface: wl_surface::WlSurface,
    ) {
        // Uso único: o token sai da lista quer ative ou não.
        self.protocols.activation_state.remove_token(&token);
        if token_data.timestamp.elapsed() > ACTIVATION_TOKEN_MAX_AGE {
            log::debug!("ativação ignorada: token velho demais");
            return;
        }
        if !self.activate_surface(&surface) {
            log::debug!("ativação ignorada: superfície sem janela no modelo");
        }
    }
}

impl PrimarySelectionHandler for ServerState {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.protocols.primary_selection_state
    }
}

/// Sem mesa digitalizadora anunciada: o trait só é
/// exigido pelo cursor-shape para o caminho de tablet,
/// que nunca dispara sem `zwp_tablet_manager_v2`.
impl TabletSeatHandler for ServerState {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_geometry_varies_by_shape_category() {
        let default = cursor_geometry(None);
        assert_eq!(default, ((12, 18), 2, (8, 14)));
        assert_eq!(cursor_geometry(Some(CursorIcon::Default)), default);
        // Texto: barrinha vertical fina.
        assert_eq!(cursor_geometry(Some(CursorIcon::Text)).0, (4, 18));
        // Redimensionar: barra no eixo do arrasto.
        assert_eq!(cursor_geometry(Some(CursorIcon::EwResize)).0, (18, 6));
        assert_eq!(cursor_geometry(Some(CursorIcon::NsResize)).0, (6, 18));
        assert_eq!(cursor_geometry(Some(CursorIcon::Move)).0, (14, 14));
    }

    // ---- Integração com cliente Wayland in-process ----

    use crate::input::{CompositorInputEvent, PressState, BTN_LEFT};
    use crate::layout::Rect;
    use crate::server::{same_surface, Harness};
    use crate::test_client::shm_buffer;
    use crate::window::Placement;
    use std::os::fd::{AsFd, AsRawFd, FromRawFd};
    use wayland_client::protocol::{wl_compositor, wl_seat, wl_shm, wl_surface as client_surface};
    use wayland_protocols::wp::cursor_shape::v1::client::{
        wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
    };
    use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1;
    use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_manager_v1;
    use wayland_protocols::wp::viewporter::client::wp_viewporter;
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;
    use wayland_protocols::xdg::decoration::zv1::client::{
        zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
    };
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

    struct Window {
        surface: client_surface::WlSurface,
        #[allow(dead_code)]
        xdg_surface: xdg_surface::XdgSurface,
        #[allow(dead_code)]
        toplevel: xdg_toplevel::XdgToplevel,
        decoration: Option<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1>,
        id: u64,
    }

    fn bind_seat(
        h: &mut Harness,
    ) -> (
        wl_seat::WlSeat,
        wayland_client::protocol::wl_pointer::WlPointer,
    ) {
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let pointer = seat.get_pointer(&qh, ());
        (seat, pointer)
    }

    /// Janela mapeada com buffer 800×600; com decoração, o
    /// objeto é criado antes do commit (como um cliente
    /// real) e nenhum modo é pedido.
    fn make_window(h: &mut Harness, app_id: &str, decoration: bool) -> Window {
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = h
            .client
            .bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let qh = h.client.queue_handle();
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id(app_id.to_string());
        let decoration = if decoration {
            let manager = h
                .client
                .bind::<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1, ()>(
                    "zxdg_decoration_manager_v1",
                    (),
                );
            Some(manager.get_toplevel_decoration(&toplevel, &qh, ()))
        } else {
            None
        };
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        let id = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some(app_id))
            .map(|(id, _, _)| id)
            .expect("janela no modelo");
        Window {
            surface,
            xdg_surface,
            toplevel,
            decoration,
            id,
        }
    }

    fn geometry(h: &Harness, id: u64) -> Rect {
        h.state
            .compositor_handle()
            .borrow()
            .windows()
            .get(id)
            .expect("janela")
            .geometry
    }

    fn placement(h: &Harness, id: u64) -> Placement {
        h.state
            .compositor_handle()
            .borrow()
            .windows()
            .get(id)
            .expect("janela")
            .placement
    }

    fn focused_id(h: &Harness) -> Option<u64> {
        h.state
            .compositor_handle()
            .borrow()
            .windows()
            .focused()
            .map(|w| w.id)
    }

    fn move_pointer(h: &mut Harness, x: f64, y: f64) {
        h.state
            .apply_input(CompositorInputEvent::PointerMotion { x, y });
        h.state.send_pointer_motion(x, y);
        h.pump_n(2);
    }

    fn press(h: &mut Harness) {
        h.state.apply_input(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Pressed,
        });
        h.state.send_pointer_button(BTN_LEFT, PressState::Pressed);
        h.pump_n(2);
    }

    fn release(h: &mut Harness) {
        h.state.apply_input(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Released,
        });
        h.state.send_pointer_button(BTN_LEFT, PressState::Released);
        h.pump_n(2);
    }

    fn click(h: &mut Harness, x: f64, y: f64) {
        move_pointer(h, x, y);
        press(h);
        release(h);
    }

    #[test]
    fn decoration_defaults_to_ssd_and_respects_csd() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Deco", true);
        // Sem pedir modo: SSD (2) é o padrão negociado.
        assert_eq!(h.client.client().decoration_modes.last(), Some(&2));
        // Quadro externo = conteúdo 800×600 + barra de 32;
        // o configure pediu o conteúdo (1200×666 do quadro
        // inicial 1200×698) e a superfície fica abaixo da
        // barra.
        assert_eq!(geometry(&h, a.id), (360, 207, 800, 632));
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(1200, 666))
        );
        let surface_id = h.surface_id_for_app("org.example.Deco").unwrap();
        assert_eq!(h.state.surface_position(surface_id), Some((360, 239)));
        // O clique na barra não chega ao cliente.
        let buttons_before = h.client.client().pointer_buttons.len();
        click(&mut h, 500.0, 223.0);
        assert_eq!(h.client.client().pointer_buttons.len(), buttons_before);
        // Pedir CSD é respeitado: modo 1, configure com o
        // quadro inteiro e conteúdo no topo do quadro.
        let decoration = a.decoration.clone().expect("objeto de decoração");
        decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide);
        h.pump_n(3);
        assert_eq!(h.client.client().decoration_modes.last(), Some(&1));
        assert_eq!(geometry(&h, a.id), (360, 207, 800, 632));
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(800, 632))
        );
        assert_eq!(h.state.surface_position(surface_id), Some((360, 207)));
        // unset_mode volta ao padrão SSD.
        decoration.unset_mode();
        h.pump_n(3);
        assert_eq!(h.client.client().decoration_modes.last(), Some(&2));
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(800, 600))
        );
        assert_eq!(h.state.surface_position(surface_id), Some((360, 239)));
    }

    #[test]
    fn ssd_buttons_maximize_minimize_and_close() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Buttons", true);
        assert_eq!(geometry(&h, a.id), (360, 207, 800, 632));
        // Maximizar pelo botão (centro do botão do meio).
        click(&mut h, 1094.0, 223.0);
        assert_eq!(placement(&h, a.id), Placement::Maximized);
        assert_eq!(geometry(&h, a.id), (0, 32, 1920, 1048));
        // Conteúdo maximizado desconta a barra.
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(1920, 1016))
        );
        // O mesmo botão (agora restaurar) volta ao flutuante.
        click(&mut h, 1854.0, 48.0);
        assert_eq!(placement(&h, a.id), Placement::Floating);
        assert_eq!(geometry(&h, a.id), (360, 207, 800, 632));
        // Minimizar pelo botão: some do plano de render.
        click(&mut h, 1050.0, 223.0);
        assert!(h.state.render_plan("HDMI-A-1").is_empty());
        h.state.restore_window(a.id);
        h.pump_n(2);
        assert_eq!(h.state.render_plan("HDMI-A-1").len(), 1);
        // Fechar pelo botão pede o fecho ao cliente.
        click(&mut h, 1138.0, 223.0);
        assert_eq!(h.client.client().toplevel_closes, 1);
    }

    #[test]
    fn ssd_titlebar_drag_moves_snaps_and_double_click_maximizes() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.DragBar", true);
        // Arrastar pela barra move a janela.
        move_pointer(&mut h, 500.0, 223.0);
        press(&mut h);
        move_pointer(&mut h, 600.0, 323.0);
        assert_eq!(geometry(&h, a.id), (460, 307, 800, 632));
        release(&mut h);
        assert_eq!(placement(&h, a.id), Placement::Floating);
        // Arrastar até a borda esquerda encaixa (snap).
        move_pointer(&mut h, 600.0, 323.0);
        press(&mut h);
        move_pointer(&mut h, 0.0, 400.0);
        release(&mut h);
        assert_eq!(placement(&h, a.id), Placement::SnappedLeft);
        assert_eq!(geometry(&h, a.id), (0, 32, 960, 1048));
        // Restaurar pelo atalho interno e duplo clique na
        // barra maximiza.
        h.state.set_window_placement(a.id, Placement::Floating);
        h.pump_n(2);
        let (gx, gy, _, _) = geometry(&h, a.id);
        click(&mut h, gx as f64 + 140.0, gy as f64 + 16.0);
        click(&mut h, gx as f64 + 140.0, gy as f64 + 16.0);
        assert_eq!(placement(&h, a.id), Placement::Maximized);
    }

    #[test]
    fn ssd_border_drag_resizes() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Border", true);
        // Borda direita do quadro (x=360+800): arrastar
        // +100 redimensiona e reconfigura o conteúdo.
        move_pointer(&mut h, 1158.0, 500.0);
        press(&mut h);
        move_pointer(&mut h, 1258.0, 500.0);
        release(&mut h);
        assert_eq!(geometry(&h, a.id), (360, 207, 900, 632));
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(900, 600))
        );
    }

    #[test]
    fn fractional_scale_announced_and_updated() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Frac", false);
        let manager = h
            .client
            .bind::<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, ()>(
                "wp_fractional_scale_manager_v1",
                (),
            );
        let qh = h.client.queue_handle();
        let _fractional = manager.get_fractional_scale(&a.surface, &qh, ());
        h.pump_n(3);
        // Escala da saída primária (1.0 = 120/120).
        assert_eq!(h.client.client().fractional_scales, vec![120]);
        // A saída muda para 1.5x: o cliente é avisado.
        let mut output = h
            .state
            .compositor_handle()
            .borrow()
            .outputs()
            .get("HDMI-A-1")
            .cloned()
            .unwrap();
        output.set_scale_120(180).unwrap();
        h.state.compositor_handle().borrow_mut().add_output(output);
        h.state.sync_outputs();
        h.pump_n(3);
        assert_eq!(h.client.client().fractional_scales, vec![120, 180]);
    }

    #[test]
    fn viewport_destination_is_the_logical_size() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Viewport", false);
        assert_eq!(geometry(&h, a.id), (360, 207, 800, 600));
        // Cliente fractional: buffer 600×450 (1.5x) com
        // destino lógico 400×300 via viewporter.
        let viewporter = h
            .client
            .bind::<wp_viewporter::WpViewporter, ()>("wp_viewporter", ());
        let qh = h.client.queue_handle();
        let viewport = viewporter.get_viewport(&a.surface, &qh, ());
        viewport.set_destination(400, 300);
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 600, 450);
        a.surface.attach(Some(&buffer), 0, 0);
        a.surface.commit();
        h.pump_n(4);
        // O modelo guarda o tamanho lógico, não o do buffer.
        assert_eq!(geometry(&h, a.id), (360, 207, 400, 300));
        let surface_id = h.surface_id_for_app("org.example.Viewport").unwrap();
        let record = h
            .state
            .compositor_handle()
            .borrow()
            .surfaces()
            .get(surface_id)
            .cloned()
            .unwrap();
        assert_eq!((record.width, record.height), (400, 300));
        // Hit-test usa o tamanho lógico.
        assert!(h.state.surface_at(700.0, 450.0).is_some());
        assert!(h.state.surface_at(800.0, 450.0).is_none());
        // Sem viewport, buffer_scale inteiro continua a
        // dividir: buffer 800×600 com escala 2 = 400×300.
        viewport.destroy();
        a.surface.set_buffer_scale(2);
        let (buffer2, _pool2) = shm_buffer(&qh, &shm, 800, 600);
        a.surface.attach(Some(&buffer2), 0, 0);
        a.surface.commit();
        h.pump_n(4);
        assert_eq!(geometry(&h, a.id), (360, 207, 400, 300));
    }

    #[test]
    fn xdg_activation_focuses_once_and_rejects_bogus_token() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.First", false);
        let b = make_window(&mut h, "org.example.Second", false);
        assert_eq!(focused_id(&h), Some(b.id));
        let activation = h
            .client
            .bind::<xdg_activation_v1::XdgActivationV1, ()>("xdg_activation_v1", ());
        let qh = h.client.queue_handle();
        let token_obj = activation.get_activation_token(&qh, ());
        token_obj.set_app_id("org.example.First".to_string());
        token_obj.commit();
        h.pump_n(3);
        let token = h
            .client
            .client()
            .activation_tokens
            .last()
            .cloned()
            .expect("token de ativação");
        activation.activate(token.clone(), &a.surface);
        h.pump_n(3);
        assert_eq!(focused_id(&h), Some(a.id));
        assert!(h
            .state
            .keyboard_focus_surface()
            .as_ref()
            .is_some_and(|s| same_surface(s, &a.surface)));
        // Token de uso único: reusar não foca a outra.
        activation.activate(token, &b.surface);
        h.pump_n(3);
        assert_eq!(focused_id(&h), Some(a.id));
        // Token fabricado também não.
        activation.activate("token-fabricado".to_string(), &b.surface);
        h.pump_n(3);
        assert_eq!(focused_id(&h), Some(a.id));
    }

    #[test]
    fn primary_selection_between_wayland_clients() {
        let mut h = Harness::new();
        h.pump_n(3);
        let (seat_a, _pointer_a) = bind_seat(&mut h);
        let _a = make_window(&mut h, "org.example.PrimarySource", false);
        let qh = h.client.queue_handle();
        let manager_a = h.client.bind::<
            zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
            (),
        >("zwp_primary_selection_device_manager_v1", ());
        let device_a = manager_a.get_device(&seat_a, &qh, ());
        let source = manager_a.create_source(&qh, ());
        source.offer("text/plain".to_string());
        let serial = h.client.client().keyboard_enters[0].0;
        device_a.set_selection(Some(&source), serial);
        h.pump_n(3);
        let primary = h
            .state
            .primary_selection_info()
            .expect("sem seleção primária registrada");
        assert!(primary.has_source);
        assert_eq!(primary.mime_types, vec!["text/plain".to_string()]);
        // A seleção primária não vira clipboard.
        assert!(h.state.selection_info().is_none());
        // Cliente B focado recebe a oferta e lê o conteúdo.
        let b_idx = h.add_client();
        h.pump_n_extra(b_idx, 3);
        let seat_b = h.extra[b_idx].bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh_b = h.extra[b_idx].queue_handle();
        let _keyboard_b = seat_b.get_keyboard(&qh_b, ());
        let manager_b = h.extra[b_idx].bind::<
            zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
            (),
        >("zwp_primary_selection_device_manager_v1", ());
        let _device_b = manager_b.get_device(&seat_b, &qh_b, ());
        let compositor_b =
            h.extra[b_idx].bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm_b = h.extra[b_idx].bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg_b = h.extra[b_idx].bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let surface_b = compositor_b.create_surface(&qh_b, ());
        let xdg_surface_b = xdg_b.get_xdg_surface(&surface_b, &qh_b, ());
        let toplevel_b = xdg_surface_b.get_toplevel(&qh_b, ());
        toplevel_b.set_app_id("org.example.PrimaryTarget".to_string());
        let (buffer_b, _pool_b) = shm_buffer(&qh_b, &shm_b, 800, 600);
        surface_b.attach(Some(&buffer_b), 0, 0);
        surface_b.commit();
        h.pump_n_extra(b_idx, 5);
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        h.pump_n_extra(b_idx, 3);
        assert_eq!(
            h.extra[b_idx].client().primary_offers,
            vec![vec!["text/plain".to_string()]]
        );
        assert_eq!(h.extra[b_idx].client().primary_selection_offers, vec![true]);
        let offer = h.extra[b_idx].client().primary_offer_proxies[0].clone();
        let mut pipe_fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
        let read_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[0]) };
        let write_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[1]) };
        unsafe {
            libc::fcntl(read_fd.as_fd().as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
        }
        offer.receive("text/plain".to_string(), write_fd.as_fd());
        let mut content = Vec::new();
        let mut buf = [0u8; 16];
        for _ in 0..20 {
            h.pump_n(2);
            h.pump_n_extra(b_idx, 2);
            let n = unsafe {
                libc::read(
                    read_fd.as_fd().as_raw_fd(),
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n > 0 {
                content.extend_from_slice(&buf[..n as usize]);
            }
            if content == b"primario" {
                break;
            }
        }
        assert_eq!(content, b"primario");
    }

    #[test]
    fn cursor_shape_changes_software_cursor() {
        let mut h = Harness::new();
        h.pump_n(3);
        let (_seat, pointer) = bind_seat(&mut h);
        let _a = make_window(&mut h, "org.example.Cursor", false);
        move_pointer(&mut h, 500.0, 400.0);
        let enter_serial = h
            .client
            .client()
            .pointer_enters
            .last()
            .map(|(serial, _, _)| *serial)
            .expect("enter do ponteiro");
        let manager = h
            .client
            .bind::<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1, ()>(
                "wp_cursor_shape_manager_v1",
                (),
            );
        let qh = h.client.queue_handle();
        let device = manager.get_pointer(&pointer, &qh, ());
        device.set_shape(enter_serial, wp_cursor_shape_device_v1::Shape::Text);
        h.pump_n(3);
        assert_eq!(h.state.cursor_icon(), Some(CursorIcon::Text));
        assert!(!h.state.cursor_hidden());
        // Serial inválido não muda a forma.
        device.set_shape(999_999, wp_cursor_shape_device_v1::Shape::Pointer);
        h.pump_n(3);
        assert_eq!(h.state.cursor_icon(), Some(CursorIcon::Text));
        // Esconder via wl_pointer.set_cursor sem superfície.
        pointer.set_cursor(enter_serial, None, 0, 0);
        h.pump_n(3);
        assert!(h.state.cursor_hidden());
    }

    #[test]
    fn ssd_title_rasterizes_once_per_title_focus_and_width() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Title", true);
        a.toplevel.set_title("Janela de teste".to_string());
        h.pump_n(3);
        let surface = h
            .state
            .window_ids
            .iter()
            .find(|(_, wid)| **wid == a.id)
            .map(|(s, _)| s.clone())
            .expect("superfície da janela");
        // Primeira vez rasteriza; sem mudança, não de novo
        // (é o que mantém o quadro sem alocação da barra).
        assert!(h.state.refresh_decoration_title(&surface));
        assert!(!h.state.refresh_decoration_title(&surface));
        // Título novo rasteriza de novo.
        a.toplevel.set_title("Outro título".to_string());
        h.pump_n(3);
        assert!(h.state.refresh_decoration_title(&surface));
        assert!(!h.state.refresh_decoration_title(&surface));
    }
}
