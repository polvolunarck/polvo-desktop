//! Display Wayland servidor (xdg-shell + layer-shell).
//!
//! Fase 11 (ADR 0020): o `ServerState` é o estado do servidor
//! Wayland do compositor próprio, sobre o `wayland-server` via
//! Smithay. Ele anuncia os globais `wl_compositor`,
//! `xdg_wm_base`, `zwlr_layer_shell_v1`, `wl_seat`, `wl_shm`,
//! `wl_output` (um por saída do modelo) e
//! `zwp_xwayland_shell_v1`, e liga cada superfície que um
//! cliente cria ao modelo puro da Fase 10 (`SurfaceRegistry` +
//! janelas do `Compositor`).
//!
//! Fase 12 (ADRs 0022–0023): o servidor distribui entrada aos
//! clientes focados (teclado e ponteiro, com hit-test sobre as
//! superfícies mapeadas), honra o grab de popup (via
//! `PopupManager`), implementa clipboard/DnD (`wl_data_device`,
//! com a seleção seguindo o foco do teclado), apresenta
//! quadros com os elementos das superfícies (`DrmCompositor`
//! por saída, com vblank no loop) e modela a geometria das
//! janelas X11 (mover/redimensionar com grab de ponteiro).
//!
//! O que este módulo NÃO faz (limite honesto, ver STATUS.md):
//!
//! - Não prova nenhum quadro real neste host: o caminho de
//!   apresentação compila e linka, mas sem GPU não há
//!   `DrmCompositor` ativo — os quadros só serão provados no
//!   alvo (ISO/hardware real).
//! - O layout é flutuante estilo GNOME (janela nova
//!   centralizada na área útil, mover/redimensionar Wayland
//!   e X11 com grab, snap nas bordas, maximizar/tela
//!   cheia/minimizar, atalhos configuráveis) — a lógica vive
//!   em `layout.rs`/`grab.rs`/`shortcuts.rs`/`window_ops.rs`;
//!   aqui fica só o wiring dos handlers. Tiling não existe.
//! - A seleção do compositor (o compositor como fonte de
//!   clipboard) existe SÓ como ponte do X11 (Fase 21, ADR
//!   0040): quando um cliente X11 define a seleção, o
//!   compositor oferece-a aos clientes Wayland
//!   (`set_data_device_selection`, com o `XwmId` como
//!   `SelectionUserData`) e serve as leituras pedindo os
//!   bytes ao dono X (`X11Wm::send_selection`); quando um
//!   cliente Wayland define a seleção, o XWayland passa a
//!   ser o dono do CLIPBOARD no X e serve as leituras dos
//!   clientes X11 a partir da seleção Wayland corrente.
//!   A seleção primária existe entre clientes Wayland,
//!   mas NÃO é ponteada para o X11 (ADR 0049).
//! - Protocolos além do xdg/layer-shell (decoração SSD,
//!   fractional-scale, viewporter, ativação, seleção
//!   primária, cursor-shape) vivem em `protocols.rs` +
//!   `decoration.rs` (ADR 0049); aqui só o wiring.
//! - Buffers dmabuf não mapeiam tamanho (só no caminho do
//!   renderer, quando o elemento é importado).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Tolerância do reparo de foco (`refresh_keyboard_focus`):
/// a janela X11 focada só é dada como morta depois de ficar
/// este tempo sem apresentar quadro nenhum (desde a última
/// apresentação). Ciclo 5c: o Firefox apresentou um quadro
/// transitório e ficou 129 s sem quadro (05:52:05 ->
/// 05:54:14, sob TCG); 180 s cobre esse intervalo e ainda
/// resgata o Ciclo 4 (o usuário digitou ~4 min com o foco
/// preso na janela morta). Em hardware real os quadros vêm
/// a ~60 Hz, então 180 s sem quadro é janela morta.
const REPAIR_GRACE: Duration = Duration::from_secs(180);

use calloop::LoopHandle;
use drm::control::crtc;
use polvo_core::Error;
use smithay::backend::drm::DrmDeviceNotifier;
use smithay::backend::input::{
    AxisRelativeDirection, AxisSource, ButtonState as BackendButtonState, KeyState,
};
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::render_elements;
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::RescaleRenderElement;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state};
use smithay::desktop::{PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab};
use smithay::input::keyboard::{FilterResult, Keycode};
use smithay::input::pointer::CursorImageStatus;
use smithay::input::pointer::{AxisFrame, ButtonEvent, Focus, GrabStartData, MotionEvent};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode as SmithayMode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::{
    wl_buffer, wl_output, wl_seat, wl_shm, wl_surface,
};
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{
    Logical, Physical, Point, Rectangle, Scale as ElementScale, Serial, Size, SERIAL_COUNTER,
};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    add_post_commit_hook, add_pre_commit_hook, with_states, with_surface_tree_downward,
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
    SubsurfaceCachedState, SurfaceAttributes, TraversalAction,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, request_data_device_client_selection, set_data_device_focus,
    set_data_device_selection, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState,
    ServerDndGrabHandler,
};
use smithay::wayland::selection::primary_selection::set_primary_focus;
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::shell::wlr_layer::{
    Layer as WlrLayer, LayerSurface, LayerSurfaceCachedState, WlrLayerShellHandler,
    WlrLayerShellState,
};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
    XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{with_buffer_contents, ShmHandler, ShmState};
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{ResizeEdge, X11Surface, X11Window, X11Wm, XwmHandler, XwmId};
use smithay::xwayland::XWaylandClientData;

use crate::animation::{map_rect, Animations, FrameVisual, GhostItem};
use crate::backend::{self, EglBackend};
use crate::compositor::{Compositor, LocalWindowManager};
use crate::dmabuf::DmabufProtocolState;
use crate::drm_output::{FrameState, OutputCompositor};
use crate::frame_stats::{stats_path, FrameStats};
use crate::grab::edges_from_xdg;
use crate::input::{CompositorInputEvent, PressState, BTN_LEFT};
use crate::ipc_server::IpcServer;
use crate::layout;
use crate::lock::LockManager;
use crate::protocols::{surface_logical_size, ProtocolsState};
use crate::shortcuts::{ShortcutMap, SuperTap};
use crate::surface::{Layer, SurfaceRole, SurfaceState as ModelSurface};
use crate::window::Placement;
use crate::window_ops::AltTabState;
use crate::x11_grab::X11MoveResizeGrab;
use crate::xwayland::XWaylandIntegration;

render_elements! {
    /// Elementos de um quadro do Polvo, em ordem
    /// frente→fundo (a ordem que o `render_frame` do
    /// Smithay exige): cursor software (Fase 28) na frente
    /// das superfícies dos clientes.
    pub PolvoRenderElement<=GlesRenderer>;
    // Cursor software e decoração SSD: retângulos sólidos.
    Solid=SolidColorRenderElement,
    Title=MemoryRenderBufferRenderElement<GlesRenderer>,
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    // Visual do mockup (ADR 0053): papel de parede, sombra
    // e barra SSD por shader de pixel; conteúdo SSD com
    // cantos inferiores recortados.
    Pixel=smithay::backend::renderer::gles::element::PixelShaderElement,
    Rounded=crate::visual::RoundedSurfaceElement,
    // Superfície escalada pela animação (abrir/minimizar/
    // geometria — ADR 0051): mesma textura, geometria
    // interpolada; sem animação o elemento vai direto.
    Scaled=RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
}

/// Um item do plano de renderização de uma saída: a superfície
/// Wayland e a sua posição (canto superior esquerdo) em px
/// físicos na saída. A ordem do vetor é a ordem de
/// empilhamento (fundo → topo).
#[derive(Debug, Clone)]
pub struct RenderItem {
    /// A superfície Wayland.
    pub surface: wl_surface::WlSurface,
    /// Posição visual em px físicos na saída (com a
    /// animação aplicada — sem animação, a do modelo).
    pub location: Point<f64, Physical>,
    /// Alfa do elemento (animação; 1 sem animação).
    pub alpha: f32,
    /// Escala do elemento em relação ao tamanho do buffer
    /// (animação de abertura/geometria; `(1, 1)` sem
    /// animação — o elemento nem é embrulhado).
    pub scale: (f64, f64),
    /// Janela dona da superfície, se houver (toplevel e
    /// filhos dela; layer-shell não tem).
    pub window_id: Option<u64>,
    /// Quadro visual da janela dona (para a decoração SSD
    /// seguir a animação); `None` sem janela dona.
    pub visual: Option<FrameVisual>,
}

/// Plano de renderização de uma saída: superfícies em
/// ordem de empilhamento (fundo → topo) mais os fantasmas
/// de janelas fechadas ainda desvanecendo (ADR 0051).
/// Deref para a fatia de itens — quem só quer as
/// superfícies usa o plano como antes.
#[derive(Debug, Clone, Default)]
pub struct RenderPlan {
    /// Superfícies do plano, fundo → topo.
    pub items: Vec<RenderItem>,
    /// Fantasmas de fecho vivos neste instante.
    pub ghosts: Vec<GhostItem>,
}

impl std::ops::Deref for RenderPlan {
    type Target = [RenderItem];

    fn deref(&self) -> &[RenderItem] {
        &self.items
    }
}

impl IntoIterator for RenderPlan {
    type Item = RenderItem;
    type IntoIter = std::vec::IntoIter<RenderItem>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

/// A seleção (clipboard) corrente, como o servidor a conhece:
/// quem a definiu (só clientes, nesta fase) e os tipos MIME
/// oferecidos. O conteúdo em si nunca passa pelo compositor —
/// ele vai direto da fonte ao destino, por fd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionInfo {
    /// Alvo da seleção (clipboard ou primária).
    pub target: SelectionTarget,
    /// Tipos MIME oferecidos pela fonte.
    pub mime_types: Vec<String>,
    /// Havia fonte (`None` = seleção limpa).
    pub has_source: bool,
}

/// Dados de um cliente do servidor (o estado por cliente que o
/// `CompositorHandler` exige). O cliente do XWayland usa o
/// `XWaylandClientData` do Smithay, não este — ver
/// `client_compositor_state`.
pub struct ServerClientData {
    /// Estado por cliente do `wl_compositor`.
    pub compositor_state: CompositorClientState,
}

impl ClientData for ServerClientData {
    fn initialized(&self, _client_id: ClientId) {}

    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

/// Estado do servidor Wayland do compositor próprio.
///
/// O `Compositor` é compartilhado (`Rc<RefCell>`) com o
/// `LocalWindowManager` da sessão local: o servidor e o shell
/// veem o mesmo modelo de janelas (ver `local_session.rs`).
/// O `Display` em si NÃO vive aqui — a sessão o move para
/// dentro do loop (fonte `Generic`); aqui fica só o handle,
/// para inserir clientes de teste (`insert_client`).
pub struct ServerState {
    /// Handle do display (para `insert_client` e novos globais).
    pub(crate) display_handle: DisplayHandle,
    /// O modelo puro da Fase 10 (compartilhado com o shell).
    pub(crate) compositor: Rc<RefCell<Compositor>>,
    /// Estado do `wl_compositor`.
    compositor_state: CompositorState,
    /// Estado do `xdg_wm_base`.
    xdg_shell_state: XdgShellState,
    /// Estado do `zwlr_layer_shell_v1`.
    layer_shell_state: WlrLayerShellState,
    /// Estado do `wl_seat`.
    seat_state: SeatState<Self>,
    /// O seat ("seat0", com teclado + ponteiro).
    pub(crate) seat: Seat<Self>,
    /// Estado do `wl_shm`.
    shm_state: ShmState,
    /// Estado do `wl_output` / `xdg_output`.
    ///
    /// Justificativa do `#[allow(dead_code)]`: o campo não é
    /// lido por nenhum método — ele existe para manter o
    /// global `zxdg_output_manager_v1` registrado enquanto o
    /// servidor viver; soltá-lo desregistraria o protocolo.
    /// (O mesmo vale para os demais `*_state`: eles são
    /// lidos pelas macros `delegate_*`, este não é.)
    #[allow(dead_code)]
    output_manager_state: OutputManagerState,
    /// Estado do `zwp_xwayland_shell_v1`.
    xwayland_shell_state: XWaylandShellState,
    /// XWayland: máquina de estado + instância, se lançada.
    xwayland: XWaylandIntegration,
    /// Gerenciadores de janelas X11 ativos, por id.
    xwms: HashMap<XwmId, X11Wm>,
    /// Janelas X11 aguardando o pedido de mapa (criadas, mas
    /// ainda não mapeadas — sem janela no modelo até o mapa).
    x11_pending: HashMap<X11Window, X11Surface>,
    /// Janela X11 → janela do modelo, para as mapeadas.
    pub(crate) x11_windows: HashMap<X11Window, u64>,
    /// Janela X11 override-redirect → a sua `wl_surface`
    /// (registrada como Popup em `surface_ids`, NUNCA em
    /// `window_ids` — um popup X11 não é janela focável; ver
    /// `register_x11_popup_surface`, Fase 18, ADR 0035).
    pub(crate) x11_popup_surfaces: HashMap<X11Window, wl_surface::WlSurface>,
    /// Saídas Wayland anunciadas, por nome do modelo.
    pub(crate) outputs: HashMap<String, Output>,
    /// `wl_surface` → id no `SurfaceRegistry`.
    pub(crate) surface_ids: HashMap<wl_surface::WlSurface, u64>,
    /// `wl_surface` → toplevel, para reconfigurar/fechar.
    pub(crate) toplevels: HashMap<wl_surface::WlSurface, ToplevelSurface>,
    /// `wl_surface` → layer surface, para reconfigurar.
    layer_surfaces: HashMap<wl_surface::WlSurface, LayerSurface>,
    /// `wl_surface` → popup, para o grab e o reposicionamento.
    popups: HashMap<wl_surface::WlSurface, PopupSurface>,
    /// `wl_surface` do popup → deslocamento do positioner
    /// relativo ao pai (px lógicos), na criação e a cada
    /// `reposition_request`.
    popup_offsets: HashMap<wl_surface::WlSurface, (i32, i32)>,
    /// Gerenciador de popups (grab explícito, rastreio).
    popup_manager: PopupManager,
    /// Estado do `wl_data_device` (clipboard + DnD).
    data_device_state: DataDeviceState,
    /// A seleção corrente, se algum cliente a definiu (ou se
    /// veio do X11 — ver `x11_selection`).
    selection: Option<SelectionInfo>,
    /// O XWM dono da seleção corrente, quando ela veio de um
    /// cliente X11 (Fase 21, ADR 0040): a seleção do
    /// compositor é a ponte do X11, e só ela pode ser limpa
    /// pelo `cleared_selection` — um cliente Wayland pode já
    /// a ter substituído (e o XWayland já ser o dono no X).
    x11_selection: Option<XwmId>,
    /// Os tipos MIME da seleção Wayland corrente encaminhada
    /// ao XWayland (`None` = sem seleção / limpa — Fase 21,
    /// ADR 0040). É o registo do que o XWayland deve
    /// oferecer como dono do CLIPBOARD no X; também serve
    /// aos testes, que não têm XWM real para observar o
    /// encaminhamento.
    xwayland_forwarded_selection: Option<Vec<String>>,
    /// Handle do loop de eventos, quando a sessão local o
    /// instalou (Fase 21, ADR 0040): o `X11Wm::send_selection`
    /// precisa dele para registar a fonte que escreve os
    /// bytes do X11 no fd do leitor Wayland. `None` nos
    /// testes (sem loop) e antes do arranque da sessão.
    loop_handle: Option<LoopHandle<'static, ServerState>>,
    /// Um DnD iniciado por cliente está em curso?
    dnd_active: bool,
    /// `wl_surface` → janela do modelo (só toplevels).
    pub(crate) window_ids: HashMap<wl_surface::WlSurface, u64>,
    /// Última superfície viva que recebeu o foco de teclado
    /// para a janela focada do modelo (Fase 19, ADR 0037 —
    /// seat grudento): (id da janela do modelo, `wl_surface`).
    /// O `focused_window_surface` devolve-a nos intervalos
    /// em que a janela focada está sem superfície viva (ex.:
    /// o buffer do Firefox foi consumido entre quadros e o
    /// `buffer_destroyed` desmapou a superfície — Ciclo 5d),
    /// em vez de cair para outra janela viva e oscilar o
    /// seat. Só vale enquanto a superfície existe (não
    /// destruída) e a janela não está morta (ver
    /// `focused_window_dead_for_seat`); a atualização é feita
    /// no `refresh_keyboard_focus`, quando o foco resolvido é
    /// uma superfície viva da janela focada do modelo.
    sticky_focus: Option<(u64, wl_surface::WlSurface)>,
    /// `wl_buffer` → superfície que o anexou (para desmapear
    /// quando o buffer é destruído — ver `BufferHandler`).
    buffer_surfaces: HashMap<wl_buffer::WlBuffer, u64>,
    /// Atribuição de buffer pendente por superfície, fotografada
    /// pelo hook pré-commit (`new_surface`) antes do estado ser
    /// aplicado. `Some(buffer)` = buffer novo; `None` = remoção.
    /// Sem este snapshot, o `commit()` veria sempre "nada": o
    /// `on_commit_buffer_handler` (hook pós-commit) TOMA o
    /// buffer do estado corrente (`update_buffer`), então ler
    /// `attrs.current().buffer` no `commit()` — como o código
    /// fazia antes da Fase 16 — devolve `None` sempre. A foto
    /// é consumida (`remove`) no `commit()`; sem commit (ex.:
    /// superfície destruída antes da transação aplicar), a
    /// entrada é limpa no `destroyed`.
    pending_buffers: HashMap<wl_surface::WlSurface, Option<wl_buffer::WlBuffer>>,
    /// Backend gráfico (EGL + GLES) para apresentar quadros,
    /// se a sessão tem GPU. `None` sem GPU (a sessão local
    /// roda sem saída gráfica — ver `init_graphics`).
    pub(crate) graphics: Option<EglBackend>,
    /// Um `DrmCompositor` por saída com GPU, por nome do modelo.
    output_compositors: HashMap<String, OutputCompositor>,
    /// A sessão libseat está ativa (em primeiro plano)? `false`
    /// quando o seat pausa: nenhum quadro novo é apresentado
    /// até a retomada (que força dano total).
    session_active: bool,
    /// Quantos eventos de pausa/retomada chegaram do notifier.
    session_events: u64,
    /// Contadores de quadros da sessão (Fase 14, ADR 0025):
    /// enfileirados/apresentados/vblanks/dano, para o log e o
    /// arquivo de estado legível de fora.
    frame_stats: FrameStats,
    /// Onde o arquivo de estado dos quadros vive
    /// (`$XDG_RUNTIME_DIR/polvo-compositor-frames.txt`, ou o
    /// `/tmp` sem ele). `None` nunca acontece na prática —
    /// `stats_path` sempre devolve um caminho —, mas o campo
    /// é `Option` para os testes o desligarem.
    stats_path: Option<std::path::PathBuf>,
    /// Próximo total de quadros enfileirados em que o resumo
    /// vai para o log (`info`, a cada 60 quadros).
    stats_log_next: u64,
    /// Base dos timestamps de entrada (ms desde a criação do
    /// servidor — os eventos Wayland usam `u32` ms).
    started: Instant,
    /// O shell da sessão local (mesmo processo, Fase 11). No
    /// alvo, o shell será um processo separado (cliente
    /// layer-shell); aqui ele roda junto para a sessão local
    /// de ponta a ponta sem GPU (ver `local_session.rs`).
    pub shell: Option<polvo_shell::Shell>,
    /// Cursor software (Fase 28): dois retângulos sólidos
    /// (contorno escuro + miolo claro) desenhados pelo
    /// compositor na posição do ponteiro, na frente de tudo.
    /// Antes nenhum cursor era renderizado — no hardware
    /// real, "nem o cursor do mouse aparece". É um cursor
    /// mínimo honesto (não é o cursor do cliente via
    /// `wl_pointer.set_cursor`, nem plano de hardware):
    /// ele prova onde o ponteiro está e segue o movimento;
    /// o desenho de seta/tema fica para fase futura.
    pub(crate) cursor_outer: SolidColorBuffer,
    /// Miolo claro do cursor software (ver `cursor_outer`).
    pub(crate) cursor_inner: SolidColorBuffer,
    /// Deslocamento do miolo do cursor (muda com a forma
    /// pedida via cursor-shape — ver `protocols.rs`).
    pub(crate) cursor_inner_offset: i32,
    /// Protocolos além do xdg/layer-shell (decoração,
    /// fractional-scale, viewporter, ativação, seleção
    /// primária, cursor-shape — ver `protocols.rs`).
    pub(crate) protocols: ProtocolsState,
    /// Atalhos resolvidos da config (`window_ops::set_config`
    /// troca; o padrão é o conjunto GNOME).
    pub(crate) shortcuts: ShortcutMap,
    /// Troca de janela em curso (Alt+Tab com Alt pressionado).
    pub(crate) alt_tab: Option<AltTabState>,
    /// Toque em Super em curso (overview — ADR 0050;
    /// lógica em `shortcuts::SuperTap`/`window_ops`).
    pub(crate) super_tap: SuperTap,
    /// Servidor IPC para o shell como processo separado
    /// (overview/painel/dock reais — ADR 0050; lógica em
    /// `ipc_server.rs`, servido no tick do loop).
    pub(crate) ipc: IpcServer,
    /// Janelas X11 mapeadas → a `X11Surface` (para close/
    /// maximize/geometria pedidos por atalho ou placement).
    pub(crate) x11_surfaces: HashMap<X11Window, X11Surface>,
    /// Animações (abrir/fechar/minimizar/geometria/deslize
    /// de workspace — ADR 0051; lógica em `animation.rs`,
    /// desligável pela config `animations`).
    pub(crate) animations: Animations,
    /// Tela de bloqueio (interna com relógio+PAM e
    /// `ext-session-lock-v1` — ADR 0052; lógica em
    /// `lock.rs`/`pam.rs`).
    pub(crate) lock: LockManager,
    /// Protocolo `linux-dmabuf` (ADR 0052; lógica em
    /// `dmabuf.rs` — o global só nasce com GPU).
    pub(crate) dmabuf: DmabufProtocolState,
    /// `wl_output` ligado por um cliente → nome da saída
    /// (para a superfície de trava de protocolo saber em
    /// que saída está; o Smithay não expõe o caminho
    /// inverso).
    pub(crate) bound_outputs: HashMap<wl_output::WlOutput, String>,
    /// Tema claro da config (barra SSD clara — ADR 0053).
    pub(crate) visual_light: bool,
    /// Programas do visual, compilados preguiçosamente no
    /// primeiro quadro com GPU. `Some(None)` = a GPU
    /// recusou: caminho sólido para sempre (sem retentar
    /// por quadro).
    pub(crate) visual_programs: Option<Option<crate::visual::VisualPrograms>>,
}

/// Tamanho lógico do cursor software (contorno), em px.
const CURSOR_SIZE: (i32, i32) = (12, 18);
/// Deslocamento/tamanho do miolo claro dentro do contorno.
const CURSOR_INNER_OFFSET: i32 = 2;
/// Tamanho lógico do miolo do cursor, em px.
const CURSOR_INNER_SIZE: (i32, i32) = (8, 14);

impl ServerState {
    /// Estado novo do servidor, com todos os globais criados
    /// no display. Não anuncia `wl_output` aqui: as saídas
    /// são anunciadas por `sync_outputs`, a partir do modelo.
    pub fn new(display_handle: &DisplayHandle, compositor: Rc<RefCell<Compositor>>) -> Self {
        let compositor_state = CompositorState::new::<Self>(display_handle);
        let xdg_shell_state = XdgShellState::new::<Self>(display_handle);
        let layer_shell_state = WlrLayerShellState::new::<Self>(display_handle);
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(display_handle, "seat0");
        seat.add_pointer();
        // Teclado com o keymap padrão do sistema; se o xkb
        // falhar, o seat fica só com ponteiro (registrado).
        if let Err(e) = seat.add_keyboard(smithay::input::keyboard::XkbConfig::default(), 500, 25) {
            log::warn!("seat sem teclado ({e}); só ponteiro anunciado");
        }
        let shm_state = ShmState::new::<Self>(
            display_handle,
            vec![wl_shm::Format::Argb8888, wl_shm::Format::Xrgb8888],
        );
        let output_manager_state = OutputManagerState::new();
        let xwayland_shell_state = XWaylandShellState::new::<Self>(display_handle);
        let data_device_state = DataDeviceState::new::<Self>(display_handle);
        Self {
            display_handle: display_handle.clone(),
            compositor,
            compositor_state,
            xdg_shell_state,
            layer_shell_state,
            seat_state,
            seat,
            shm_state,
            output_manager_state,
            xwayland_shell_state,
            xwayland: XWaylandIntegration::new(),
            xwms: HashMap::new(),
            x11_pending: HashMap::new(),
            x11_windows: HashMap::new(),
            x11_popup_surfaces: HashMap::new(),
            outputs: HashMap::new(),
            surface_ids: HashMap::new(),
            toplevels: HashMap::new(),
            layer_surfaces: HashMap::new(),
            popups: HashMap::new(),
            popup_offsets: HashMap::new(),
            popup_manager: PopupManager::default(),
            data_device_state,
            selection: None,
            x11_selection: None,
            xwayland_forwarded_selection: None,
            loop_handle: None,
            dnd_active: false,
            window_ids: HashMap::new(),
            sticky_focus: None,
            buffer_surfaces: HashMap::new(),
            pending_buffers: HashMap::new(),
            graphics: None,
            output_compositors: HashMap::new(),
            session_active: true,
            session_events: 0,
            frame_stats: FrameStats::default(),
            stats_path: Some(stats_path()),
            stats_log_next: 60,
            started: Instant::now(),
            shell: None,
            // Contorno escuro do tema (#0a1929) + miolo claro
            // (#e6edf3, o texto do painel): visível sobre o
            // fundo do tema e sobre janelas claras/escuras.
            cursor_outer: SolidColorBuffer::new(
                CURSOR_SIZE,
                [10.0 / 255.0, 25.0 / 255.0, 41.0 / 255.0, 1.0],
            ),
            cursor_inner: SolidColorBuffer::new(
                CURSOR_INNER_SIZE,
                [230.0 / 255.0, 237.0 / 255.0, 243.0 / 255.0, 1.0],
            ),
            cursor_inner_offset: CURSOR_INNER_OFFSET,
            protocols: ProtocolsState::new(display_handle),
            shortcuts: ShortcutMap::defaults(),
            alt_tab: None,
            super_tap: SuperTap::default(),
            ipc: IpcServer::new(),
            x11_surfaces: HashMap::new(),
            animations: Animations::default(),
            lock: LockManager::new(display_handle),
            dmabuf: DmabufProtocolState::new(),
            bound_outputs: HashMap::new(),
            visual_light: false,
            visual_programs: None,
        }
    }

    /// Handle do display (para inserir clientes).
    pub fn display_handle(&self) -> DisplayHandle {
        self.display_handle.clone()
    }

    /// O seat (teclado + ponteiro anunciados aos clientes).
    /// A Fase 12 envia as teclas/ponteiro aos clientes focados
    /// (`send_key`/`send_pointer_*`, com o foco sincronizado
    /// pelo `refresh_keyboard_focus`/`sync_focus`).
    pub fn seat(&self) -> &Seat<Self> {
        &self.seat
    }

    /// O modelo puro compartilhado com o shell.
    pub fn compositor_handle(&self) -> Rc<RefCell<Compositor>> {
        Rc::clone(&self.compositor)
    }

    /// `LocalWindowManager` sobre o mesmo modelo que o
    /// servidor (o que a sessão local instala no shell).
    pub fn local_window_manager(&self) -> LocalWindowManager {
        LocalWindowManager::from_shared(Rc::clone(&self.compositor))
    }

    /// Nome da saída primária do modelo, se houver.
    pub fn primary_output_name(&self) -> Option<String> {
        self.compositor
            .borrow()
            .outputs()
            .primary()
            .map(|o| o.name.clone())
    }

    /// Anuncia um global `wl_output` por saída do modelo que
    /// ainda não foi anunciada (e remove as que sumiram do
    /// modelo — o global é destruído junto com o `Output`).
    /// Sem saída no modelo, nenhum `wl_output` é anunciado
    /// (honesto: sem saída, não há saída a anunciar).
    pub fn sync_outputs(&mut self) {
        let names: Vec<String> = self
            .compositor
            .borrow()
            .outputs()
            .names()
            .into_iter()
            .map(str::to_string)
            .collect();
        for name in &names {
            if self.outputs.contains_key(name) {
                continue;
            }
            let Some(model) = self.compositor.borrow().outputs().get(name).cloned() else {
                continue;
            };
            let make = if model.make.is_empty() {
                "desconhecido".to_string()
            } else {
                model.make.clone()
            };
            let model_name = if model.model.is_empty() {
                "desconhecido".to_string()
            } else {
                model.model.clone()
            };
            let output = Output::new(
                name.clone(),
                PhysicalProperties {
                    size: Size::from((0, 0)),
                    make,
                    model: model_name,
                    subpixel: Subpixel::Unknown,
                },
            );
            let mode = model.current().map(|m| SmithayMode {
                size: Size::from((m.width as i32, m.height as i32)),
                refresh: m.refresh_millihz as i32,
            });
            if let Some(mode) = mode {
                output.set_preferred(mode);
            }
            output.change_current_state(
                mode,
                None,
                Some(Scale::Fractional(model.scale_120 as f64 / 120.0)),
                None,
            );
            output.create_global::<Self>(&self.display_handle);
            self.outputs.insert(name.clone(), output);
        }
        self.outputs.retain(|name, _| names.contains(name));
        // Escala/modo de saídas já anunciadas + escala
        // preferida fractional das superfícies.
        self.refresh_output_scales();
    }

    /// Quantas saídas Wayland anunciadas.
    pub fn announced_outputs(&self) -> usize {
        self.outputs.len()
    }

    /// Aplica um evento de entrada ao modelo (o que a fonte
    /// libinput do loop chama, ver `input_loop.rs`). O clique
    /// com o botão esquerdo (`BTN_LEFT` = 272, pressionar — até
    /// à Fase 22 este código exigia 274, que é o botão do MEIO,
    /// e o clique esquerdo real nunca focava; ver ADR 0042) foca
    /// a janela
    /// sob o ponteiro no modelo (Fase 17, ADR 0033): antes, o
    /// clique não mudava o foco do modelo — a tecla seguinte
    /// ia para a janela antes focada (ou para "nenhum", no
    /// caso X11). Só o pressionar foca (o soltar não refoca);
    /// o foco de teclado do seat segue o modelo no próximo
    /// `sync_focus` (timer de 16 ms). Sem superfície sob o
    /// cursor, o foco não muda (clique no vazio não desfoca).
    pub fn apply_input(&mut self, event: CompositorInputEvent) {
        // Toda entrada conta como atividade (trava por
        // inatividade — ADR 0052).
        self.note_activity();
        // Super+clique não é toque em Super (overview).
        if matches!(
            event,
            CompositorInputEvent::PointerButton {
                state: PressState::Pressed,
                ..
            }
        ) {
            self.super_tap.pointer_button();
        }
        // Travado, clique não foca janela escondida (ADR 0052).
        if !self.is_locked() {
            if let CompositorInputEvent::PointerButton {
                button: BTN_LEFT,
                state: PressState::Pressed,
            } = event
            {
                let (x, y) = self.compositor.borrow().input().pointer();
                // Clique na decoração SSD foca a dona da barra
                // (a ação do botão é do `send_pointer_button`).
                if let Some((window_id, _)) = self.decoration_hit(x, y) {
                    self.compositor.borrow_mut().focus_window(window_id);
                }
                match self
                    .surface_at(x, y)
                    .and_then(|(surface, _)| self.window_ids.get(&surface).copied())
                {
                    Some(window_id) => {
                        log::debug!(
                        "libinput: clique esquerdo em ({x:.0},{y:.0}) foca a janela {window_id}"
                    );
                        self.compositor.borrow_mut().focus_window(window_id);
                    }
                    None => {
                        log::debug!(
                            "libinput: clique esquerdo em ({x:.0},{y:.0}) sem janela sob o cursor"
                        );
                    }
                }
            }
        }
        // Travado (interna): o ponteiro só alcança os
        // controles da trava (clique/arrastar abre a senha,
        // botões respondem) — cliente nenhum recebe.
        if self.is_locked() {
            if let CompositorInputEvent::PointerButton {
                button: BTN_LEFT,
                state,
            } = event
            {
                let (x, y) = self.compositor.borrow().input().pointer();
                let output = self
                    .primary_output_name()
                    .and_then(|name| {
                        self.compositor
                            .borrow()
                            .outputs()
                            .get(&name)
                            .map(|o| o.logical_size())
                    })
                    .unwrap_or((1920, 1080));
                self.lock_pointer(
                    x,
                    y,
                    state == PressState::Pressed,
                    (output.0 as i32, output.1 as i32),
                );
            }
        }
        // Fase 28: mover o ponteiro marca dano nas posições
        // antiga e nova do cursor software — sem isto o
        // cursor só se mexia quando um cliente gerava dano.
        let old_pointer = self.compositor.borrow().input().pointer();
        self.compositor.borrow_mut().apply_input(event);
        if !self.is_locked() && matches!(event, CompositorInputEvent::PointerMotion { .. }) {
            let new_pointer = self.compositor.borrow().input().pointer();
            if new_pointer != old_pointer {
                if let Some(output) = self.primary_output_name() {
                    for (x, y) in [old_pointer, new_pointer] {
                        self.damage_output(
                            &output,
                            (x as i32, y as i32, CURSOR_SIZE.0, CURSOR_SIZE.1),
                        );
                    }
                }
            }
        }
    }

    /// Elementos do cursor software na posição atual do
    /// ponteiro (frente→fundo: miolo claro, depois o
    /// contorno). Só na saída primária — o modelo de
    /// ponteiro é único (sem layout multi-monitor).
    /// Programas do visual (cache; compila no primeiro
    /// quadro com GPU, `None` para sempre se recusar).
    pub(crate) fn visual_programs(
        &mut self,
        renderer: &mut GlesRenderer,
    ) -> Option<crate::visual::VisualPrograms> {
        if self.visual_programs.is_none() {
            self.visual_programs = Some(crate::visual::VisualPrograms::compile(renderer));
        }
        self.visual_programs.clone().flatten()
    }

    /// Sombra da janela SSD dona da superfície, empurrada
    /// logo ATRÁS do conteúdo (ordem frente→fundo).
    /// Maximizada/tela cheia/CSD/X11: sem sombra nossa.
    pub(crate) fn push_window_shadow(
        &mut self,
        renderer: &mut GlesRenderer,
        item: &RenderItem,
        elements: &mut Vec<PolvoRenderElement>,
    ) {
        let Some(window_id) = item.window_id else {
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
        if matches!(placement, Placement::Maximized | Placement::Fullscreen) {
            return;
        }
        let Some(programs) = self.visual_programs(renderer) else {
            return;
        };
        let visual = item
            .visual
            .unwrap_or_else(|| FrameVisual::of_frame(geometry));
        let m = crate::visual::SHADOW_MARGIN as f32;
        let area = Rectangle::new(
            Point::from((
                (visual.rect.0 - m).round() as i32,
                (visual.rect.1 - m).round() as i32,
            )),
            Size::from((
                (visual.rect.2 + 2.0 * m).round().max(0.0) as i32,
                (visual.rect.3 + 2.0 * m).round().max(0.0) as i32,
            )),
        );
        // Mockup: focada 0 10px 34px rgba(0,0,0,.5);
        // outras 0 6px 22px rgba(0,0,0,.35).
        let (blur, alpha_max, dy) = if focused {
            (34.0, 0.5, 10.0)
        } else {
            (22.0, 0.35, 6.0)
        };
        // Placa de fundo na cor da barra, atrás do conteúdo
        // e na frente da sombra: fecha a fresta que mostrava
        // o papel de parede azul nos cantos superiores.
        let plate_area = Rectangle::new(
            Point::from((visual.rect.0.round() as i32, visual.rect.1.round() as i32)),
            Size::from((
                visual.rect.2.round().max(0.0) as i32,
                visual.rect.3.round().max(0.0) as i32,
            )),
        );
        elements.push(PolvoRenderElement::Pixel(crate::visual::pixel_element(
            &programs,
            plate_area,
            visual.alpha,
            crate::visual::mode::BACKING,
            [crate::visual::WINDOW_RADIUS, 0.0, 0.0, 0.0],
            (
                crate::decoration::colors::bar(self.visual_light, focused),
                [0.0; 4],
                [0.0; 4],
            ),
        )));
        elements.push(PolvoRenderElement::Pixel(crate::visual::pixel_element(
            &programs,
            area,
            visual.alpha,
            crate::visual::mode::SHADOW,
            [crate::visual::WINDOW_RADIUS, blur, alpha_max, dy],
            ([0.0; 4], [0.0; 4], [0.0; 4]),
        )));
    }

    /// Papel de parede atrás de tudo (gradiente+círculos).
    pub(crate) fn push_wallpaper(
        &mut self,
        renderer: &mut GlesRenderer,
        output_name: &str,
        elements: &mut Vec<PolvoRenderElement>,
    ) {
        let (w, h) = self
            .compositor
            .borrow()
            .outputs()
            .get(output_name)
            .map(|o| o.logical_size())
            .unwrap_or((1920, 1080));
        if let Some(programs) = self.visual_programs(renderer) {
            elements.push(PolvoRenderElement::Pixel(crate::visual::pixel_element(
                &programs,
                Rectangle::new(Point::from((0, 0)), Size::from((w as i32, h as i32))),
                1.0,
                crate::visual::mode::WALLPAPER,
                [0.0; 4],
                crate::visual::WALLPAPER,
            )));
        }
    }

    fn cursor_elements(&self, output_name: &str) -> Vec<PolvoRenderElement> {
        // Travado: sem cursor sobre o relógio (ADR 0052).
        // Sem movimento ainda: sem cursor — ele nasce em
        // (0,0) e o miolo claro virava o pixel claro no
        // canto superior esquerdo sobre o painel.
        if self.is_locked()
            || self.cursor_hidden()
            || !self.compositor.borrow().input().pointer_seen()
        {
            return Vec::new();
        }
        if self.primary_output_name().as_deref() != Some(output_name) {
            return Vec::new();
        }
        let scale = self
            .compositor
            .borrow()
            .outputs()
            .get(output_name)
            .map(|o| o.scale_120 as f64 / 120.0)
            .unwrap_or(1.0);
        let (x, y) = self.compositor.borrow().input().pointer();
        let outer = Point::from(((x * scale) as i32, (y * scale) as i32));
        let inner = Point::from((
            ((x + f64::from(self.cursor_inner_offset)) * scale) as i32,
            ((y + f64::from(self.cursor_inner_offset)) * scale) as i32,
        ));
        vec![
            PolvoRenderElement::Solid(SolidColorRenderElement::from_buffer(
                &self.cursor_inner,
                inner,
                scale,
                1.0,
                Kind::Cursor,
            )),
            PolvoRenderElement::Solid(SolidColorRenderElement::from_buffer(
                &self.cursor_outer,
                outer,
                scale,
                1.0,
                Kind::Cursor,
            )),
        ]
    }

    /// O estado do XWayland (para a sessão decidir o spawn).
    pub fn xwayland_state(&self) -> &XWaylandIntegration {
        &self.xwayland
    }

    /// O estado do XWayland, mutável.
    pub fn xwayland_state_mut(&mut self) -> &mut XWaylandIntegration {
        &mut self.xwayland
    }

    /// Guarda um `X11Wm` ativo (chamado pela sessão quando o
    /// XWayland fica pronto e o `start_wm` devolve o wm).
    pub fn add_xwm(&mut self, id: XwmId, wm: X11Wm) {
        self.xwms.insert(id, wm);
    }

    /// Instala o handle do loop de eventos (chamado pela
    /// sessão local no arranque — Fase 21, ADR 0040): sem
    /// ele, a ponte X11→Wayland não consegue pedir os bytes
    /// ao dono X (`X11Wm::send_selection` exige o handle) e
    /// as leituras da seleção X11 recebem EOF.
    pub fn set_loop_handle(&mut self, handle: LoopHandle<'static, ServerState>) {
        self.loop_handle = Some(handle);
    }

    /// Tamanho do buffer anexado a uma superfície, se
    /// houver. Do conteúdo shm (px exatos) ou, para dmabuf,
    /// do `RendererSurfaceState` (tamanho lógico × escala).
    /// `None` sem buffer ou com buffer sem tamanho legível.
    fn attached_buffer_size(
        surface: &wl_surface::WlSurface,
        buffer: &wl_buffer::WlBuffer,
    ) -> Option<(u32, u32)> {
        if let Ok(size) =
            with_buffer_contents(buffer, |_, _, data| (data.width as u32, data.height as u32))
        {
            return Some(size);
        }
        with_renderer_surface_state(surface, |state| {
            state.buffer_size().map(|size| {
                let scale = state.buffer_scale().max(1);
                ((size.w * scale) as u32, (size.h * scale) as u32)
            })
        })
        .flatten()
    }

    /// Registra uma superfície nova no modelo e devolve o id
    /// do registro. O mapa (tamanho/saída) vem no `commit`.
    fn register_surface(&mut self, role: SurfaceRole, app_id: Option<String>) -> u64 {
        self.compositor
            .borrow_mut()
            .surfaces_mut()
            .create(role, app_id)
    }

    /// Mapeia uma superfície registrada com o tamanho do
    /// buffer, na saída primária do modelo. `false` sem saída
    /// no modelo (a superfície fica registrada, desmapeada).
    fn map_registered(&mut self, id: u64, width: u32, height: u32) -> bool {
        let Some(output) = self.primary_output_name() else {
            return false;
        };
        self.compositor
            .borrow_mut()
            .surfaces_mut()
            .map(id, width, height, &output)
    }

    /// Posição de uma superfície recém-mapeada, pelo papel:
    ///
    /// - toplevel: a geometria da janela do modelo;
    /// - layer-shell: a âncora no tamanho da saída;
    /// - popup: a posição do pai + o deslocamento do positioner.
    fn position_surface(&mut self, wl_surface: &wl_surface::WlSurface, id: u64) {
        let Some(record) = self.compositor.borrow().surfaces().get(id).cloned() else {
            return;
        };
        let (x, y) = match &record.role {
            SurfaceRole::Toplevel => {
                let geometry = self.window_ids.get(wl_surface).copied().and_then(|wid| {
                    self.compositor
                        .borrow()
                        .windows()
                        .get(wid)
                        .map(|w| w.geometry)
                });
                match geometry {
                    // Com SSD o conteúdo começa abaixo da barra.
                    Some((x, y, _, _)) => {
                        let (ox, oy) = self
                            .window_ids
                            .get(wl_surface)
                            .map(|wid| self.surface_offset(*wid))
                            .unwrap_or((0, 0));
                        (x + ox, y + oy)
                    }
                    None => (0, 0),
                }
            }
            SurfaceRole::LayerShell { anchor, .. } => {
                let output_size = record
                    .output
                    .as_deref()
                    .and_then(|name| self.compositor.borrow().outputs().get(name).cloned())
                    .and_then(|o| o.current().map(|m| (m.width, m.height)))
                    .unwrap_or((1920, 1080));
                layout::layer_position(*anchor, output_size, (record.width, record.height))
            }
            SurfaceRole::Popup { parent } => {
                let parent_pos = self
                    .compositor
                    .borrow()
                    .surfaces()
                    .get(*parent)
                    .map(|p| (p.x, p.y))
                    .unwrap_or((0, 0));
                let (ox, oy) = self
                    .popup_offsets
                    .get(wl_surface)
                    .copied()
                    .unwrap_or((0, 0));
                (parent_pos.0 + ox, parent_pos.1 + oy)
            }
            SurfaceRole::Subsurface { .. } => (record.x, record.y),
        };
        self.compositor
            .borrow_mut()
            .surfaces_mut()
            .set_position(id, x, y);
    }

    /// Atualiza a posição de uma subsuperfície a partir do
    /// `SubsurfaceCachedState` (deslocamento relativo ao pai)
    /// somado à posição do pai no modelo. Devolve `true` se a
    /// posição mudou, `false` sem pai, sem registro ou quando
    /// a superfície não é subsuperfície. Fase 16: sem isto a
    /// subsuperfície ficava em (0,0) — o `position_surface`
    /// só lia o (x, y) do registro, que nunca era atualizado.
    fn update_subsurface_position(&mut self, wl_surface: &wl_surface::WlSurface, id: u64) -> bool {
        let Some(parent_id) =
            self.compositor
                .borrow()
                .surfaces()
                .get(id)
                .and_then(|s| match s.role {
                    SurfaceRole::Subsurface { parent } => Some(parent),
                    _ => None,
                })
        else {
            return false;
        };
        let Some((px, py)) = self
            .compositor
            .borrow()
            .surfaces()
            .get(parent_id)
            .map(|p| (p.x, p.y))
        else {
            return false;
        };
        let (ox, oy) = with_states(wl_surface, |states| {
            let location = states
                .cached_state
                .get::<SubsurfaceCachedState>()
                .current()
                .location;
            (location.x, location.y)
        });
        let (nx, ny) = (px + ox, py + oy);
        let changed = self
            .compositor
            .borrow()
            .surfaces()
            .get(id)
            .is_some_and(|s| (s.x, s.y) != (nx, ny));
        if changed {
            self.compositor
                .borrow_mut()
                .surfaces_mut()
                .set_position(id, nx, ny);
        }
        changed
    }

    /// Marca dano no retângulo atual de uma superfície, na
    /// saída onde ela está (o próximo quadro a redesenha).
    /// Sem saída gráfica, não faz nada.
    pub(crate) fn damage_surface(&mut self, id: u64) {
        let Some(record) = self.compositor.borrow().surfaces().get(id).cloned() else {
            return;
        };
        let Some(output) = record.output.clone() else {
            return;
        };
        self.damage_output(
            &output,
            (
                record.x,
                record.y,
                record.width as i32,
                record.height as i32,
            ),
        );
    }

    /// Marca dano num retângulo de uma saída (px lógicos; o
    /// `OutputCompositor` acumula e o quadro o consome).
    pub(crate) fn damage_output(&mut self, output: &str, rect: (i32, i32, i32, i32)) {
        if let Some(oc) = self.output_compositors.get_mut(output) {
            oc.damage_rect(rect);
        }
    }

    /// A `wl_surface` de um registro do modelo, se houver.
    pub(crate) fn wl_surface_for(&self, id: u64) -> Option<wl_surface::WlSurface> {
        self.surface_ids
            .iter()
            .find(|(_, sid)| **sid == id)
            .map(|(s, _)| s.clone())
    }

    /// Posição (x, y) de uma superfície do modelo, se existir.
    /// (Acessor para testes e para o `reposition_request`.)
    pub fn surface_position(&self, id: u64) -> Option<(i32, i32)> {
        self.compositor
            .borrow()
            .surfaces()
            .get(id)
            .map(|s| (s.x, s.y))
    }
}

impl ServerState {
    /// Inicializa o backend gráfico da sessão (best-effort):
    /// abre o EGL/GLES no primeiro dispositivo DRM e cria um
    /// `OutputCompositor` por saída do modelo. Devolve os
    /// notificadores de vblank das saídas ativas, para o loop
    /// inserir como fontes. Sem GPU, devolve vazio e a sessão
    /// segue sem saída gráfica (registrado, não escondido).
    ///
    /// O DRM é aberto diretamente aqui (caminho sem sessão —
    /// ver `init_graphics_with_session` para o caminho da
    /// Fase 15, via `TakeDevice`).
    pub fn init_graphics(&mut self) -> Vec<DrmDeviceNotifier> {
        let Some(path) = backend::drm_candidates()
            .into_iter()
            .find(|p| std::path::Path::new(p).exists())
        else {
            log::info!("sem dispositivo DRM; sessão sem saída gráfica");
            return Vec::new();
        };
        match backend::init_egl(&path) {
            Ok(egl) => self.init_graphics_inner(egl, &path, None),
            Err(e) => {
                log::warn!("EGL indisponível em {path} ({e}); sessão sem saída gráfica");
                Vec::new()
            }
        }
    }

    /// Inicializa o backend gráfico pela sessão libseat
    /// (Fase 15, ADR 0028/0029): o DRM é aberto **uma só
    /// vez** via `TakeDevice` da sessão e o fd é clonado
    /// (`dup`: mesma descrição de arquivo aberto) para o
    /// EGL e para cada `DrmCompositor` — é o seatd/logind
    /// quem abre o nó para a sessão ativa. A 2ª abertura
    /// concorrente do mesmo nó falhava com EAGAIN (Ciclo 1
    /// da Fase 15), por isso não há uma abertura por
    /// consumidor. Sem GPU ou sem sessão, como
    /// `init_graphics`: devolve vazio e a sessão segue sem
    /// saída gráfica.
    pub fn init_graphics_with_session(
        &mut self,
        session: &mut smithay::backend::session::libseat::LibSeatSession,
    ) -> Vec<DrmDeviceNotifier> {
        let Some(path) = backend::drm_candidates()
            .into_iter()
            .find(|p| std::path::Path::new(p).exists())
        else {
            log::info!("sem dispositivo DRM; sessão sem saída gráfica");
            return Vec::new();
        };
        let fd = match backend::open_device_via_session(session, &path) {
            Ok(fd) => fd,
            Err(e) => {
                log::warn!("DRM via sessão indisponível em {path} ({e}); sessão sem saída gráfica");
                return Vec::new();
            }
        };
        let egl_fd = match fd.try_clone() {
            Ok(fd) => fd,
            Err(e) => {
                log::warn!("clonar fd do DRM ({e}); sessão sem saída gráfica");
                return Vec::new();
            }
        };
        match backend::init_egl_from_fd(egl_fd, &path) {
            Ok(egl) => self.init_graphics_inner(egl, &path, Some(fd)),
            Err(e) => {
                log::warn!("EGL via sessão indisponível em {path} ({e}); sessão sem saída gráfica");
                Vec::new()
            }
        }
    }

    /// Núcleo comum de `init_graphics` e
    /// `init_graphics_with_session`: com o EGL pronto, cria um
    /// `OutputCompositor` por saída do modelo. Com `drm_fd`
    /// (caminho da sessão), o fd é clonado para cada saída
    /// (`try_create_from_fd`); sem ele (caminho direto), cada
    /// saída abre o dispositivo por conta própria
    /// (`try_create`).
    fn init_graphics_inner(
        &mut self,
        egl: EglBackend,
        path: &str,
        drm_fd: Option<std::os::fd::OwnedFd>,
    ) -> Vec<DrmDeviceNotifier> {
        self.graphics = Some(egl);
        // Com GPU, anuncia o linux-dmabuf (ADR 0052): device
        // = dev_t do nó DRM aberto, formatos = os do renderer.
        {
            use std::os::unix::fs::MetadataExt;
            if let Ok(metadata) = std::fs::metadata(path) {
                self.announce_dmabuf(metadata.rdev());
            } else {
                log::warn!("dmabuf: sem dev_t de {path}; global não anunciado");
            }
        }
        let outputs: Vec<crate::output::OutputState> = {
            let borrowed = self.compositor.borrow();
            borrowed
                .outputs()
                .names()
                .iter()
                .filter_map(|name| borrowed.outputs().get(name).cloned())
                .collect()
        };
        let mut notifiers = Vec::new();
        for output in outputs {
            let name = output.name.clone();
            let mut oc = OutputCompositor::new_pending(path, output);
            let created = match &drm_fd {
                Some(fd) => match fd.try_clone() {
                    Ok(clone) => oc.try_create_from_fd(clone),
                    Err(e) => Err(Error::Compositor(format!("clonar fd do DRM: {e}"))),
                },
                None => oc.try_create(),
            };
            match created {
                Ok(()) => {
                    log::info!("saída gráfica pronta: {name}");
                    if let Some(notifier) = oc.take_notifier() {
                        notifiers.push(notifier);
                    }
                    self.output_compositors.insert(name, oc);
                }
                Err(e) => {
                    log::warn!("saída {name} sem compositor ({e})");
                    self.output_compositors.insert(name, oc);
                }
            }
        }
        notifiers
    }

    /// Há backend gráfico (EGL + ao menos uma saída ativa)?
    pub fn graphics_available(&self) -> bool {
        self.graphics.is_some() && self.output_compositors.values().any(|oc| oc.is_active())
    }

    /// Quantos `DrmCompositor`s por saída existem (ativos ou não).
    ///
    /// ATENÇÃO: isto conta também os que falharam (`Unavailable`)
    /// — a Fase 13 leu "1" aqui como modeset provado, mas o
    /// `try_create` pode ter falhado sem deixar rastro (sem
    /// logger). Para a prova, use `output_compositor_active_count`.
    pub fn output_compositor_count(&self) -> usize {
        self.output_compositors.len()
    }

    /// Quantos `DrmCompositor`s por saída estão ATIVOS (o
    /// `try_create` teve sucesso e o modeset aconteceu). É
    /// este o número que prova saída gráfica real.
    pub fn output_compositor_active_count(&self) -> usize {
        self.output_compositors
            .values()
            .filter(|oc| oc.is_active())
            .count()
    }

    /// Total de quadros apresentados por todas as saídas.
    pub fn frames_presented_total(&self) -> u64 {
        self.output_compositors
            .values()
            .map(|oc| oc.frames_presented())
            .sum()
    }

    /// Total de quadros enfileirados por todas as saídas.
    pub fn frames_queued_total(&self) -> u64 {
        self.output_compositors
            .values()
            .map(|oc| oc.frames_queued())
            .sum()
    }

    /// Contadores de quadros da sessão (Fase 14).
    pub fn frame_stats(&self) -> FrameStats {
        self.frame_stats
    }

    /// Caminho do arquivo de estado dos quadros, se houver.
    pub fn frame_stats_path(&self) -> Option<&std::path::Path> {
        self.stats_path.as_deref()
    }

    /// Escreve o estado dos quadros no arquivo (best-effort:
    /// falhar aqui não para a sessão — só registra). O binário
    /// a chama uma vez no início da sessão (para o arquivo
    /// existir mesmo antes do primeiro quadro) e o servidor a
    /// cada quadro/vblank.
    pub fn write_frame_stats(&self) {
        if let Some(path) = &self.stats_path {
            if let Err(e) = self.frame_stats.write_to(path) {
                log::warn!("arquivo de quadros {path:?}: {e}");
            }
        }
    }

    /// Vblank/page-flip de um CRTC: a saída dona dele avança a
    /// máquina de quadros (`Queued` → `Presented` → `Idle`,
    /// com o `frame_submitted` do `DrmCompositor`). CRTC sem
    /// saída conhecida é ignorado (não é erro).
    pub fn on_vblank(&mut self, crtc_handle: crtc::Handle) {
        for oc in self.output_compositors.values_mut() {
            if oc.crtc() == Some(crtc_handle) {
                if oc.frame_state() == FrameState::Queued {
                    match oc.frame_presented() {
                        Ok(()) => {
                            oc.acknowledge_presented();
                            // O vblank prova que o CRTC varreu o
                            // quadro — o conteúdo chegou ao
                            // scanout (Fase 14).
                            self.frame_stats.record_vblank();
                            self.frame_stats.record_presented();
                            log::debug!("vblank: {}", self.frame_stats.summary());
                            self.write_frame_stats();
                        }
                        Err(e) => {
                            log::warn!("vblank sem quadro enfileirado ({e})");
                        }
                    }
                }
                return;
            }
        }
    }

    /// Apresenta os quadros pendentes (um por saída com dano e
    /// máquina ociosa), com os elementos reais das superfícies.
    /// Devolve quantos quadros foram enfileirados. Sem GPU, sem
    /// dano ou com o seat pausado, devolve 0 — sem erro.
    pub fn present_frames(&mut self) -> usize {
        // Animações avançam e marcam o dano da região
        // animada antes de decidir o quadro (ADR 0051) —
        // mesmo sem GPU/sessão ativa, para os registos do
        // modelo serem consumidos e nada ficar preso.
        self.tick_animations();
        if !self.session_active {
            return 0;
        }
        let Some(mut graphics) = self.graphics.take() else {
            return 0;
        };
        let mut presented = 0;
        let names: Vec<String> = self.output_compositors.keys().cloned().collect();
        for name in names {
            let ready = self
                .output_compositors
                .get(&name)
                .is_some_and(|oc| oc.frame_state() == FrameState::Idle && !oc.damage().is_empty());
            if !ready {
                continue;
            }
            // Quantos retângulos de dano este quadro consome
            // (para o contador — lido antes de apresentar).
            let damage_rects = self
                .output_compositors
                .get(&name)
                .map(|oc| {
                    // Dano total conta como 1 (o quadro inteiro):
                    // sem isto o quadro inicial da Fase 28
                    // registrava dano_rects=0.
                    if oc.damage().is_full() {
                        1
                    } else {
                        oc.damage().len() as u64
                    }
                })
                .unwrap_or(0);
            // O plano é calculado uma vez e reusado para os
            // elementos e para os frame callbacks.
            let plan = self.render_plan(&name);
            let surface_elements = self.render_elements_for_plan(&mut graphics.renderer, &plan);
            // Fase 28: o `render_frame` do Smithay exige
            // elementos frente→fundo; o plano é fundo→topo.
            // Sem inverter, o painel (Top) ficava ATRÁS do
            // toplevel em tela cheia e o dock (Bottom) na
            // frente dele. O cursor software vai na frente
            // de tudo.
            let mut elements = self.cursor_elements(&name);
            // Frente→fundo: cada superfície é precedida da
            // sua decoração SSD (logo acima dela, abaixo da
            // janela seguinte no empilhamento).
            let scale = self
                .compositor
                .borrow()
                .outputs()
                .get(&name)
                .map(|o| o.scale_120 as f64 / 120.0)
                .unwrap_or(1.0);
            if self.is_locked() {
                // Travado: só a trava desenha (relógio ou
                // superfície do cliente de protocolo, sobre o
                // papel de parede — ADR 0053). Plano vazio.
                self.push_lock_elements(&mut graphics.renderer, &name, scale, &mut elements);
            }
            // Fantasmas de fecho logo abaixo do cursor
            // (silhueta desvanecendo — ADR 0051).
            self.push_ghost_elements(&plan, scale, &mut elements);
            for (item, element) in plan.iter().zip(surface_elements).rev() {
                self.push_decoration_elements(
                    &mut graphics.renderer,
                    &item.surface,
                    scale,
                    item.visual,
                    &mut elements,
                );
                if let Some(element) = element {
                    // Conteúdo SSD com cantos inferiores
                    // recortados (só sem animação de escala;
                    // maximizada sem raio).
                    let rounded = if item.scale == (1.0, 1.0) {
                        item.window_id.and_then(|wid| {
                            if self.titlebar_height(wid) == 0 {
                                return None;
                            }
                            let placement = self
                                .compositor
                                .borrow()
                                .windows()
                                .get(wid)
                                .map(|w| w.placement);
                            if matches!(
                                placement,
                                Some(Placement::Maximized | Placement::Fullscreen)
                            ) {
                                return None;
                            }
                            self.visual_programs(&mut graphics.renderer)
                        })
                    } else {
                        None
                    };
                    if let Some(programs) = rounded {
                        let size = element.buffer_size();
                        elements.push(PolvoRenderElement::Rounded(
                            crate::visual::RoundedSurfaceElement::new(
                                element,
                                programs.texture.clone(),
                                (size.w as f32, size.h as f32),
                                crate::visual::WINDOW_RADIUS,
                            ),
                        ));
                    } else if item.scale == (1.0, 1.0) {
                        elements.push(PolvoRenderElement::Surface(element));
                    } else {
                        // Escala da animação em torno do canto
                        // visual do elemento (a posição já é a
                        // visual; só o tamanho interpola).
                        let origin = Point::from((
                            item.location.x.round() as i32,
                            item.location.y.round() as i32,
                        ));
                        elements.push(PolvoRenderElement::Scaled(
                            RescaleRenderElement::from_element(
                                element,
                                origin,
                                ElementScale::from((item.scale.0, item.scale.1)),
                            ),
                        ));
                    }
                }
                // Sombra logo atrás do conteúdo desta janela.
                self.push_window_shadow(&mut graphics.renderer, item, &mut elements);
            }
            if !self.is_locked() {
                self.push_wallpaper(&mut graphics.renderer, &name, &mut elements);
            }
            log::debug!(
                "quadro {name}: plano={} superfícies, elementos={} dano_rects={damage_rects}",
                plan.len(),
                elements.len()
            );
            let outcome = self
                .output_compositors
                .get_mut(&name)
                .expect("saída listada acima")
                .present_frame(&mut graphics.renderer, &elements);
            match outcome {
                Ok(true) => {
                    presented += 1;
                    self.frame_stats.record_queued(damage_rects);
                    // O quadro foi enfileirado: libera o ritmo
                    // dos clientes apresentados (ver
                    // `send_frame_callbacks`).
                    self.send_frame_callbacks(&plan);
                    // Resumo no log a cada 60 quadros (info) —
                    // a cada quadro seria spam a 60 Hz; o
                    // arquivo de estado tem o valor exato.
                    if self.frame_stats.queued >= self.stats_log_next {
                        log::info!("quadros: {}", self.frame_stats.summary());
                        self.stats_log_next += 60;
                    }
                    self.write_frame_stats();
                }
                Ok(false) => {
                    self.frame_stats.record_empty();
                    // Sem mudança visual, mas o cliente pediu o
                    // callback: libera o throttle dele, senão
                    // um commit sem dano o travaria para sempre
                    // (ele já commitou; nada mais geraria dano).
                    self.send_frame_callbacks(&plan);
                    self.write_frame_stats();
                }
                Err(e) => {
                    self.frame_stats.record_failed();
                    log::warn!("quadro da saída {name} falhou ({e})");
                    self.write_frame_stats();
                }
            }
        }
        self.graphics = Some(graphics);
        presented
    }

    /// Plano de renderização de uma saída: as superfícies
    /// mapeadas nela, em ordem de empilhamento (fundo → topo),
    /// com a posição em px físicos. É a parte testável sem
    /// GPU do `render_elements` (que só importa os buffers).
    pub fn render_plan(&self, output_name: &str) -> RenderPlan {
        self.render_plan_at(output_name, Instant::now())
    }

    /// Plano de renderização num instante (o relógio é
    /// injetado para os testes provarem início/meio/fim da
    /// interpolação sem dormir). Com animações desligadas,
    /// o plano é exatamente o de antes da ADR 0051:
    /// posição do modelo, alfa 1, escala 1, sem fantasmas e
    /// sem janela de outro workspace/minimizada.
    pub fn render_plan_at(&self, output_name: &str, now: Instant) -> RenderPlan {
        // Travado: plano vazio — janela nenhuma desenha (nem
        // shell, nem fantasma), e nenhum frame callback sai
        // para cliente escondido (ADR 0052). Quem desenha é
        // `push_lock_elements`, no `present_frames`.
        if self.is_locked() {
            return RenderPlan::default();
        }
        let scale = self
            .compositor
            .borrow()
            .outputs()
            .get(output_name)
            .map(|o| o.scale_120 as f64 / 120.0)
            .unwrap_or(1.0);
        let output_width = self
            .compositor
            .borrow()
            .outputs()
            .get(output_name)
            .map(|o| o.logical_size().0 as f32)
            .unwrap_or(0.0);
        let borrowed = self.compositor.borrow();
        let mut records: Vec<&ModelSurface> = borrowed
            .surfaces()
            .mapped()
            .into_iter()
            .filter(|s| s.output.as_deref() == Some(output_name))
            // Janela minimizada ou de outro workspace não
            // desenha — exceto enquanto a animação dela (ou
            // o deslize do workspace dela) está em curso
            // (ADR 0051). O hit-test filtra à parte: só a
            // janela visível de verdade recebe clique.
            .filter(|s| self.surface_renderable_at(s.id, now))
            .collect();
        // Ordem de empilhamento: Background < Bottom < toplevel
        // < Top < popup < Overlay; dentro da mesma classe, a
        // ordem de empilhamento do modelo (focar traz para a
        // frente); subsuperfície fica logo acima do pai.
        let stacking = |s: &ModelSurface| {
            self.owner_window_id(s)
                .map(|id| borrowed.windows().stacking_index(id))
                .unwrap_or(0)
        };
        records.sort_by_key(|s| {
            let class = match &s.role {
                SurfaceRole::LayerShell {
                    layer: Layer::Background,
                    ..
                } => 0,
                SurfaceRole::LayerShell {
                    layer: Layer::Bottom,
                    ..
                } => 1,
                SurfaceRole::Toplevel => 2,
                SurfaceRole::LayerShell {
                    layer: Layer::Top, ..
                } => 3,
                SurfaceRole::Popup { .. } => 4,
                SurfaceRole::LayerShell {
                    layer: Layer::Overlay,
                    ..
                } => 5,
                SurfaceRole::Subsurface { .. } => 2,
            };
            let above_parent = matches!(s.role, SurfaceRole::Subsurface { .. }) as usize;
            (class, stacking(s), above_parent, s.id)
        });
        let mut items = Vec::with_capacity(records.len());
        for record in records {
            let Some(surface) = self.wl_surface_for(record.id) else {
                continue;
            };
            let window_id = self.owner_window_id(record);
            let mut location = Point::from((record.x as f64 * scale, record.y as f64 * scale));
            let mut alpha = 1.0;
            let mut element_scale = (1.0, 1.0);
            let mut visual = None;
            if self.animations.enabled() {
                if let Some(window_id) = window_id {
                    if let Some(frame_visual) = self.window_visual_at(window_id, now) {
                        visual = Some(frame_visual);
                        let frame = borrowed
                            .windows()
                            .get(window_id)
                            .map(|w| w.geometry)
                            .unwrap_or((0, 0, 0, 0));
                        if !frame_visual.is_identity(frame) {
                            // Totalmente fora da saída no
                            // deslize: não desenha (a camada
                            // já saiu; o elemento só custaria)
                            // — exceto o workspace ativo: a
                            // janela que está entrando fica no
                            // plano (hit-test do modelo e frame
                            // callbacks não esperam o deslize).
                            let workspace_id =
                                borrowed.windows().get(window_id).map(|w| w.workspace_id);
                            let sliding_out = workspace_id.is_some_and(|ws| {
                                self.animations.workspace_offset(ws, now).is_some()
                                    && borrowed
                                        .workspaces()
                                        .active_on(output_name)
                                        .is_some_and(|active| active.id != ws)
                            });
                            if sliding_out
                                && output_width > 0.0
                                && (frame_visual.rect.0 + frame_visual.rect.2 <= 0.0
                                    || frame_visual.rect.0 >= output_width)
                            {
                                continue;
                            }
                            // Toplevel: a referência é o
                            // retângulo de conteúdo do quadro
                            // (quadro menos a barra), não o
                            // tamanho do buffer — no
                            // maximizar, o buffer novo ainda
                            // não chegou e o conteúdo tem de
                            // esticar até o quadro visual, não
                            // ficar no tamanho antigo dentro
                            // dele. Filhos (popup/subsurface)
                            // mapeiam pelo retângulo deles.
                            let reference = if matches!(record.role, SurfaceRole::Toplevel) {
                                let bar = self.titlebar_height(window_id);
                                (
                                    frame.0 as f32,
                                    (frame.1 + bar) as f32,
                                    frame.2 as f32,
                                    (frame.3 - bar).max(0) as f32,
                                )
                            } else {
                                (
                                    record.x as f32,
                                    record.y as f32,
                                    record.width as f32,
                                    record.height as f32,
                                )
                            };
                            let mapped = map_rect(frame, frame_visual.rect, reference);
                            location =
                                Point::from((mapped.0 as f64 * scale, mapped.1 as f64 * scale));
                            element_scale = (
                                if record.width > 0 {
                                    mapped.2 as f64 / record.width as f64
                                } else {
                                    1.0
                                },
                                if record.height > 0 {
                                    mapped.3 as f64 / record.height as f64
                                } else {
                                    1.0
                                },
                            );
                            alpha = frame_visual.alpha;
                        }
                    }
                }
            }
            items.push(RenderItem {
                surface,
                location,
                alpha,
                scale: element_scale,
                window_id,
                visual,
            });
        }
        // Fantasmas só na saída primária (o layout é de uma
        // saída; o fantasma nasceu nela).
        let ghosts = if self.primary_output_name().as_deref() == Some(output_name) {
            self.animations.ghost_items(now)
        } else {
            Vec::new()
        };
        RenderPlan { items, ghosts }
    }

    /// Elementos de renderização de uma saída, a partir do
    /// plano (`render_plan`): cada superfície mapeada vira um
    /// `WaylandSurfaceRenderElement` (o buffer é importado
    /// aqui). Superfícies sem buffer/textura ainda são puladas
    /// (não é erro); falha de importação é registrada.
    pub fn render_elements(
        &self,
        renderer: &mut GlesRenderer,
        output_name: &str,
    ) -> Vec<WaylandSurfaceRenderElement<GlesRenderer>> {
        let plan = self.render_plan(output_name);
        self.render_elements_for_plan(renderer, &plan)
            .into_iter()
            .flatten()
            .collect()
    }

    /// Elementos de renderização a partir de um plano já
    /// calculado (o `present_frames` calcula o plano uma vez
    /// e o reusa para os elementos e para os frame callbacks).
    /// Um elemento por item do plano (`None` = superfície
    /// sem buffer importado), na mesma ordem — o
    /// `present_frames` intercala a decoração SSD de cada
    /// janela na posição certa do empilhamento.
    fn render_elements_for_plan(
        &self,
        renderer: &mut GlesRenderer,
        plan: &[RenderItem],
    ) -> Vec<Option<WaylandSurfaceRenderElement<GlesRenderer>>> {
        let mut elements = Vec::with_capacity(plan.len());
        for item in plan {
            let element = with_states(&item.surface, |states| {
                WaylandSurfaceRenderElement::from_surface(
                    renderer,
                    &item.surface,
                    states,
                    item.location,
                    item.alpha,
                    Kind::Unspecified,
                )
            });
            match element {
                Ok(Some(element)) => elements.push(Some(element)),
                Ok(None) => {
                    elements.push(None);
                    // Antes da Fase 16, TODAS as superfícies
                    // caíam aqui em silêncio (sem o hook de
                    // `on_commit_buffer_handler`, nenhum buffer
                    // era importado) e o quadro saía preto —
                    // ver `new_surface`. O `None` agora é
                    // registrado com a identidade da superfície.
                    let id = self.surface_ids.get(&item.surface).copied();
                    let desc = id.and_then(|id| {
                        self.compositor
                            .borrow()
                            .surfaces()
                            .get(id)
                            .map(|s| format!("{:?} {:?}", s.role, s.app_id))
                    });
                    log::debug!(
                        "elemento ausente (sem buffer importado) para a superfície id={id:?} {desc:?}"
                    );
                }
                Err(e) => {
                    elements.push(None);
                    log::warn!("elemento da superfície falhou ({e:?})");
                }
            }
        }
        elements
    }

    /// Envia `wl_callback.done` às superfícies de um plano de
    /// renderização (com as suas subsurfaces), com o tempo do
    /// quadro. Chamado depois que o quadro da saída foi
    /// enfileirado (ou consumido sem mudança visual).
    ///
    /// Fase 16 — CAUSA RAIZ de "só o primeiro buffer produz
    /// um quadro" no Ciclo 2 da Fase 15: o servidor nunca
    /// enviava o `done` — o foot pedia
    /// `wl_surface.frame(wl_callback#47)` e travava o loop de
    /// render esperando o callback, então nunca commitava um
    /// segundo buffer (e a entrada ficava represada junto: o
    /// foot nunca redesenhava depois das teclas). O `done` é
    /// enviado ao enfileirar (o padrão do anvil/Smithay: o
    /// quadro já está no page-flip; o `done` é o sinal de
    /// ritmo do cliente, não a prova de varredura — o vblank
    /// continua sendo registrado em `on_vblank`). Os
    /// callbacks são drenados (`take`): uma subsuperfície
    /// que aparece no plano e na árvore do pai só recebe um
    /// `done`.
    fn send_frame_callbacks(&self, plan: &[RenderItem]) {
        let time = self.time_ms();
        let mut sent = 0usize;
        for item in plan {
            with_surface_tree_downward(
                &item.surface,
                (),
                |_, _, _| TraversalAction::DoChildren(()),
                |_, states, _| {
                    let callbacks = std::mem::take(
                        &mut states
                            .cached_state
                            .get::<SurfaceAttributes>()
                            .current()
                            .frame_callbacks,
                    );
                    sent += callbacks.len();
                    for callback in callbacks {
                        callback.done(time);
                    }
                },
                |_, _, _| true,
            );
        }
        if sent > 0 {
            log::debug!("frame callbacks enviados: {sent} (tempo {time} ms)");
        }
    }

    /// Envia os frame callbacks das superfícies mapeadas numa
    /// saída (plano recalculado). Sem GPU, é o caminho que os
    /// testes usam para provar o mecanismo sem apresentar.
    pub fn send_frame_callbacks_for_output(&self, output_name: &str) {
        let plan = self.render_plan(output_name);
        self.send_frame_callbacks(&plan);
    }

    /// Timestamp de entrada (ms desde a criação do servidor).
    pub(crate) fn time_ms(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    /// A superfície da janela focada do modelo, se houver.
    ///
    /// Fase 18 (ADR 0035): só devolve superfícies toplevel ou
    /// popup VIVAS (mapeadas, com buffer) — NUNCA subsuperfície
    /// ou layer-shell. E, se a janela focada não tem superfície
    /// viva (ex.: janela X11 morta sem aviso do XWM — o
    /// Ciclo 4: o Firefox sumiu da tela, a superfície ficou
    /// registrada e o foco do teclado ficou preso nela até o
    /// shutdown), cai para a próxima janela viva do mesmo
    /// workspace (menor id). Sem janela viva, `None` — o
    /// teclado fica sem foco em vez de ir para uma superfície
    /// morta. O reparo do foco do MODELO (quando a janela
    /// focada é X11 e morreu) é feito no
    /// `refresh_keyboard_focus`, não aqui (esta função é
    /// `&self` e serve também aos testes).
    ///
    /// Fase 19 (ADR 0037 — seat grudento): antes de cair
    /// para outra janela viva, devolve a última superfície
    /// viva da janela focada (`sticky_focus`) quando ela
    /// ainda existe e a janela não está morta — é o intervalo
    /// sem buffer entre quadros (o `buffer_destroyed`
    /// desmapou a superfície, o próximo buffer ainda não
    /// chegou — Ciclo 5d: o Firefox apresentava quadros
    /// regulares, mas o seat oscilava para o foot1 a cada
    /// poucos segundos e as teclas do intervalo iam para
    /// lá). Sem o grude, "sem superfície viva" e "janela
    /// morta" são indistinguíveis neste ponto, e o seat
    /// oscila. A morte é decidida pelo mesmo critério do
    /// reparo do modelo (`focused_window_dead_for_seat`).
    /// Só para janelas X11 (`is_x11_window`): a oscilação
    /// observada é do ciclo de vida do buffer do XWayland;
    /// para janelas Wayland, a ADR 0035 fixou o fallback
    /// imediato (a morte sempre chega com aviso) — o teste
    /// `focus_falls_back_to_live_toplevel_when_focused_window_dies_silently`
    /// é o guarda desse comportamento.
    fn focused_window_surface(&self) -> Option<wl_surface::WlSurface> {
        let focused = self.compositor.borrow().windows().focused().cloned()?;
        if let Some(surface) = self.live_window_surface(focused.id) {
            return Some(surface);
        }
        if let Some((window_id, surface)) = &self.sticky_focus {
            if *window_id == focused.id
                && self.is_x11_window(focused.id)
                && self.sticky_surface_alive(surface)
                && !self.focused_window_dead_for_seat(focused.id)
            {
                return Some(surface.clone());
            }
        }
        // Fallback para a próxima janela viva do workspace
        // (menor id, ADR 0041), sem minimizadas. O foco após
        // FECHAR é outra regra (MRU, no modelo) — aqui a
        // janela focada ainda existe, só está sem superfície
        // viva, e o comportamento provado nos ciclos é este.
        let workspace_id = focused.workspace_id;
        let mut others: Vec<u64> = self
            .compositor
            .borrow()
            .windows()
            .windows_on(workspace_id)
            .iter()
            .filter(|w| w.id != focused.id && !w.minimized)
            .map(|w| w.id)
            .collect();
        others.sort_unstable();
        others
            .into_iter()
            .find_map(|id| self.live_window_surface(id))
    }

    /// A superfície toplevel/popup VIVA (mapeada) de uma
    /// janela, se houver. Candidatas: as superfícies em
    /// `window_ids` com esse id de janela; a primeira que
    /// passa no `is_focusable_surface` vence.
    fn live_window_surface(&self, window_id: u64) -> Option<wl_surface::WlSurface> {
        self.window_ids
            .iter()
            .filter(|(_, wid)| **wid == window_id)
            .map(|(surface, _)| surface.clone())
            .find(|surface| self.is_focusable_surface(surface))
    }

    /// A janela do modelo `window_id` é uma janela X11
    /// (mapeada pelo XWM)? (Fase 19, ADR 0037.) O grude do
    /// seat e o reparo do modelo só se aplicam a janelas
    /// X11: a morte silenciosa sem aviso é um problema do
    /// XWayland; janelas Wayland morrem sempre com aviso
    /// (`toplevel_destroyed`/`destroyed`).
    fn is_x11_window(&self, window_id: u64) -> bool {
        self.x11_windows.values().any(|xid| *xid == window_id)
    }

    /// A superfície grudenta ainda existe para receber foco?
    /// (Fase 19, ADR 0037.) Verdadeiro quando ela continua
    /// registrada em `surface_ids` com papel toplevel/popup
    /// e registro vivo no modelo — o `destroyed` remove o
    /// registro, e aí o grude expira: a superfície não existe
    /// mais, e segurar o foco nela seria o bug do Ciclo 4
    /// (foco preso numa superfície morta). Não exige
    /// `mapped`: a superfície grudenta está, por definição,
    /// no intervalo sem buffer.
    fn sticky_surface_alive(&self, surface: &wl_surface::WlSurface) -> bool {
        let Some(id) = self.surface_ids.get(surface).copied() else {
            return false;
        };
        let borrowed = self.compositor.borrow();
        let Some(record) = borrowed.surfaces().get(id) else {
            return false;
        };
        matches!(
            record.role,
            SurfaceRole::Toplevel | SurfaceRole::Popup { .. }
        )
    }

    /// A janela focada do modelo está morta para o seat?
    /// (Fase 19, ADR 0037.) Só janelas X11 podem estar
    /// "mortas" sem aviso: apresentaram um quadro e estão
    /// sem quadro vivo há mais que a tolerância do reparo
    /// (`REPAIR_GRACE`) — o mesmo critério do
    /// `refresh_keyboard_focus`. Uma janela Wayland viva no
    /// modelo nunca está morta aqui: a morte dela sempre
    /// chega pelo `toplevel_destroyed`/`destroyed` e tira a
    /// janela do modelo (ou o registro da superfície, o que
    /// o `sticky_surface_alive` apanha).
    fn focused_window_dead_for_seat(&self, window_id: u64) -> bool {
        self.is_x11_window(window_id)
            && self.x11_window_ever_presented(window_id)
            && self
                .x11_window_last_presented_at(window_id)
                .is_some_and(|at| at.elapsed() > REPAIR_GRACE)
    }

    /// Uma superfície pode receber foco de teclado: está
    /// registrada como toplevel ou popup E mapeada (com
    /// buffer). Subsuperfícies (ex.: bordas/scrollbar do
    /// foot) e layer-shell nunca recebem foco — e uma
    /// superfície desmapeada (buffer destruído, janela X11
    /// morta sem aviso do XWM) também não. O Ciclo 4 mostrou
    /// o segundo caso: a superfície do Firefox ficou
    /// registrada mas sem buffer, e o teclado ficou preso
    /// nela (`foco=true`, teclas perdidas).
    fn is_focusable_surface(&self, surface: &wl_surface::WlSurface) -> bool {
        let Some(id) = self.surface_ids.get(surface).copied() else {
            return false;
        };
        let borrowed = self.compositor.borrow();
        let Some(record) = borrowed.surfaces().get(id) else {
            return false;
        };
        if !record.mapped
            || !matches!(
                record.role,
                SurfaceRole::Toplevel | SurfaceRole::Popup { .. }
            )
        {
            return false;
        }
        // Janela minimizada ou de outro workspace não recebe
        // foco de teclado (popup sem janela dona segue a
        // regra antiga: mapeado basta).
        match self.window_ids.get(surface) {
            Some(window_id) => self.window_visible(*window_id),
            None => true,
        }
    }

    /// A superfície com foco de teclado agora (via o seat).
    pub fn keyboard_focus_surface(&self) -> Option<wl_surface::WlSurface> {
        self.seat.get_keyboard().and_then(|k| k.current_focus())
    }

    /// A superfície com foco de ponteiro agora (via o seat).
    pub fn pointer_focus_surface(&self) -> Option<wl_surface::WlSurface> {
        self.seat.get_pointer().and_then(|p| p.current_focus())
    }

    /// A janela X11 `window_id` já apresentou um quadro
    /// alguma vez? Verdadeiro quando alguma superfície
    /// registrada para ela tem `ever_presented` (um buffer
    /// foi anexado no `commit` ao menos uma vez). O reparo
    /// de foco do `refresh_keyboard_focus` só dispara nesse
    /// caso: uma janela sem superfície registrada — ou com
    /// superfície registrada mas nunca apresentada — ainda
    /// está a chegar (o Firefox do Ciclo 5 levou ~17 s
    /// entre a criação da janela X11 e o primeiro buffer),
    /// e roubar-lhe o foco é o bug que este reparo
    /// introduziu. A morte silenciosa do Ciclo 4 é o
    /// contrário: a superfície apresentou quadros durante
    /// minutos e depois ficou registrada sem buffer.
    fn x11_window_ever_presented(&self, window_id: u64) -> bool {
        let borrowed = self.compositor.borrow();
        self.window_ids
            .iter()
            .filter(|(_, wid)| **wid == window_id)
            .filter_map(|(surface, _)| self.surface_ids.get(surface).copied())
            .any(|id| {
                borrowed
                    .surfaces()
                    .get(id)
                    .map(|record| record.ever_presented)
                    .unwrap_or(false)
            })
    }

    /// Quando a janela X11 `window_id` apresentou um quadro
    /// pela última vez (o mais recente entre as superfícies
    /// registradas para ela). `None` se nunca apresentou.
    /// O reparo de foco mede a tolerância a partir daqui.
    fn x11_window_last_presented_at(&self, window_id: u64) -> Option<std::time::Instant> {
        let borrowed = self.compositor.borrow();
        self.window_ids
            .iter()
            .filter(|(_, wid)| **wid == window_id)
            .filter_map(|(surface, _)| self.surface_ids.get(surface).copied())
            .filter_map(|id| {
                borrowed
                    .surfaces()
                    .get(id)
                    .and_then(|record| record.last_presented_at)
            })
            .max()
    }

    /// Sincroniza o foco de teclado com a janela focada do
    /// modelo. `set_focus` só envia `leave`/`enter` quando o
    /// foco muda — chamar sempre é barato. Com um grab de
    /// popup ativo, o grab intercepta e mantém o popup focado.
    /// A mudança de foco vai para o log (`info`): sem ela, um
    /// cliente sem foco é indistinguível de uma tecla perdida
    /// (foi o que travou a prova de tecla da Fase 13).
    pub fn refresh_keyboard_focus(&mut self) {
        // Travado: o foco sai das janelas (interna: ninguém;
        // protocolo: a superfície de trava) e o reparo/grude
        // X11 não roda — o modelo fica como estava para o
        // desbloqueio devolver o foco (ADR 0052).
        if self.is_locked() {
            let focus = self.locked_keyboard_focus();
            if focus != self.keyboard_focus_surface() {
                let serial = SERIAL_COUNTER.next_serial();
                if let Some(keyboard) = self.seat.get_keyboard() {
                    keyboard.set_focus(self, focus, serial);
                }
            }
            return;
        }
        let focus = self.focused_window_surface();
        // Repara o foco do MODELO quando a janela focada morreu
        // sem aviso do XWM (Ciclo 4): o `focused_window_surface`
        // caiu para outra janela viva, mas o modelo ainda diz
        // que a morta é a focada — sem o reparo, o shell e o
        // próximo `close_window` trabalhariam com a janela
        // morta. Só repara janelas X11: um toplevel Wayland
        // desmapeado pode ser transitório (o cliente remove o
        // buffer e re-anexa), e a morte dele sempre chega pelo
        // `toplevel_destroyed`/`destroyed` — mexer no modelo
        // ali roubaria o foco à toa. E só repara quando a
        // janela X11 JÁ apresentou um quadro
        // (`x11_window_ever_presented`) E está sem quadro vivo
        // há mais que a tolerância (`REPAIR_GRACE`, medida
        // desde a última apresentação): sem superfície
        // registrada — ou com superfície nunca apresentada —
        // a janela ainda está a chegar e o foco do modelo tem
        // de ficar nela (Ciclo 5: o reparo sem este portão
        // roubou o foco do Firefox antes do primeiro quadro
        // e a tecla no Firefox ficou sem caminho). Ciclo 5c:
        // o portão "já apresentou" SOZINHO não bastou — o
        // Firefox apresentou um quadro transitório e ficou
        // 129 s sem quadro (05:52:05 -> 05:54:14, sob TCG) e
        // o reparo disparou aos 14 s (05:52:19); a tolerância
        // de 180 s cobre esse intervalo e ainda resgata o
        // Ciclo 4 (o usuário digitou ~4 min com o foco preso
        // na janela morta). Em hardware real os quadros vêm
        // a ~60 Hz, então 180 s sem quadro é janela morta.
        if let Some(surface) = &focus {
            if let Some(window_id) = self.window_ids.get(surface).copied() {
                let model_focused = self.compositor.borrow().windows().focused().map(|w| w.id);
                if model_focused != Some(window_id)
                    && model_focused.is_some_and(|id| {
                        self.x11_windows.values().any(|xid| *xid == id)
                            && self.x11_window_ever_presented(id)
                            && self
                                .x11_window_last_presented_at(id)
                                .is_some_and(|at| at.elapsed() > REPAIR_GRACE)
                    })
                {
                    let elapsed = model_focused
                        .and_then(|id| self.x11_window_last_presented_at(id))
                        .map(|at| at.elapsed().as_secs())
                        .unwrap_or(0);
                    log::info!(
                        "foco de teclado: janela X11 {model_focused:?} sem superfície viva há {elapsed}s (tolerância {}s); modelo refocado para a janela {window_id}",
                        REPAIR_GRACE.as_secs()
                    );
                    self.compositor.borrow_mut().focus_window(window_id);
                }
            }
        }
        // Grude do seat (Fase 19, ADR 0037): quando o foco
        // resolvido é uma superfície viva da janela focada do
        // modelo, ela vira a superfície grudenta — é ela que
        // o `focused_window_surface` devolve nos intervalos
        // sem buffer (buffer consumido entre quadros), em vez
        // de cair para outra janela viva e oscilar o seat. A
        // gravação é depois do reparo acima: se o reparo
        // mudou o modelo para outra janela, o grude segue a
        // janela nova, não a morta. Só para janelas X11: a
        // oscilação observada (Ciclo 5d) é do ciclo de vida
        // do buffer do XWayland; para janelas Wayland, a
        // morte sempre chega pelos handlers de destruição e
        // a ADR 0035 fixou o fallback imediato — ver o
        // `is_x11_window` e a ADR 0037.
        if let Some(surface) = &focus {
            if let Some(window_id) = self.window_ids.get(surface).copied() {
                let model_focused = self.compositor.borrow().windows().focused().map(|w| w.id);
                if model_focused == Some(window_id)
                    && self.is_x11_window(window_id)
                    && self.is_focusable_surface(surface)
                {
                    self.sticky_focus = Some((window_id, surface.clone()));
                }
            }
        }
        let previous = self.keyboard_focus_surface();
        if focus != previous {
            // O log traz o id de modelo + o papel, não só o
            // app_id: no Ciclo 4, o id de objeto Wayland
            // (`wl_surface@17`, do log do Smithay) foi
            // confundido com o id de modelo 17 (uma
            // subsuperfície do foot) — são namespaces
            // diferentes, e a confusão custou um diagnóstico
            // errado (ADR 0035).
            let describe = |s: &Option<wl_surface::WlSurface>| match s {
                Some(surface) => {
                    let id = self.surface_ids.get(surface).copied();
                    let (app, role) = id
                        .and_then(|id| {
                            self.compositor
                                .borrow()
                                .surfaces()
                                .get(id)
                                .map(|r| (r.app_id.clone(), format!("{:?}", r.role)))
                        })
                        .unwrap_or((None, "?".to_string()));
                    match (app, id) {
                        (Some(app), Some(id)) => format!("{app} (id={id} {role})"),
                        (Some(app), None) => format!("{app} (sem registro)"),
                        (None, Some(id)) => format!("superfície sem app_id (id={id} {role})"),
                        (None, None) => "superfície sem app_id (sem registro)".to_string(),
                    }
                }
                None => "nenhum".to_string(),
            };
            log::info!(
                "foco de teclado: {} -> {}",
                describe(&previous),
                describe(&focus)
            );
        }
        if focus != previous {
            // A cor da barra SSD segue o foco: dano nas
            // janelas que perderam/ganharam o foco.
            for surface in [&previous, &focus].into_iter().flatten() {
                if let Some(window_id) = self.window_ids.get(surface).copied() {
                    self.damage_window_frame(window_id);
                }
            }
        }
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, focus, serial);
        }
    }

    /// Envia uma tecla (keycode evdev PURO) ao cliente
    /// focado. Sem teclado no seat ou sem foco, não faz nada
    /// (a tecla já foi aplicada ao modelo pelo chamador).
    ///
    /// O `code` aqui TEM de ser evdev puro: o
    /// `translate_input_event` normaliza o keycode xkb do
    /// Smithay (evdev+8) tirando 8 na borda. Se chegar
    /// evdev+8 aqui, o cliente recebe +8 no fio e nada
    /// funciona (Ciclo 1 da Fase 15: 'c' virava RSHIFT,
    /// Enter virava J). O `Keycode` do Smithay é o do
    /// xkbcommon (evdev + 8 — é o que o keymap entende); o
    /// fio Wayland carrega o código evdev e o cliente soma 8
    /// para o xkb, por isso o `+ 8` aqui e `raw() - 8` no
    /// `WaylandFocus::key` do Smithay — os dois lados
    /// concordam.
    pub fn send_key(&mut self, code: u32, state: PressState) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            log::debug!("tecla evdev={code} {state:?} descartada: sem teclado no seat");
            return;
        };
        // Sem foco, o Smithay não entrega a tecla a ninguém —
        // registrar (debug) em vez de sumir em silêncio.
        log::debug!(
            "tecla evdev={code} {state:?} foco={}",
            self.keyboard_focus_surface().is_some()
        );
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time_ms();
        let key_state = match state {
            PressState::Pressed => KeyState::Pressed,
            PressState::Released => KeyState::Released,
        };
        keyboard.input(
            self,
            Keycode::new(code + 8),
            key_state,
            serial,
            time,
            |_, _, _| FilterResult::<()>::Forward,
        );
    }

    /// Superfície sob o ponto (x, y) em px lógicos, na saída
    /// primária, com a sua origem — a mais acima na ordem de
    /// empilhamento. `None` fora de qualquer superfície.
    /// (Hit-test só na saída primária: o modelo não tem layout
    /// multi-monitor — todas as superfícies mapeiam nela.)
    pub fn surface_at(
        &self,
        x: f64,
        y: f64,
    ) -> Option<(wl_surface::WlSurface, Point<f64, Logical>)> {
        // Travado: o ponteiro só alcança a superfície de
        // trava de protocolo (na interna, ninguém — ADR
        // 0052). Janela escondida não recebe clique.
        if self.is_locked() {
            let output = self.primary_output_name()?;
            return self
                .protocol_lock_surface(&output)
                .map(|surface| (surface, Point::from((0.0, 0.0))));
        }
        // Sobre a decoração SSD não há superfície do
        // cliente: o ponteiro está na barra/bordas nossas.
        if self.decoration_hit(x, y).is_some() {
            return None;
        }
        let output = self.primary_output_name()?;
        let borrowed = self.compositor.borrow();
        for item in self.render_plan(&output).into_iter().rev() {
            // Hit-test é do modelo, não do desenho: janela
            // saindo no deslize ou minimizando aparece no
            // plano, mas não recebe clique (ADR 0051).
            if let Some(window_id) = item.window_id {
                if !self.window_visible(window_id) {
                    continue;
                }
            }
            let Some(id) = self.surface_ids.get(&item.surface).copied() else {
                continue;
            };
            let Some(record) = borrowed.surfaces().get(id) else {
                continue;
            };
            // O registro guarda o tamanho lógico (viewport
            // ou buffer/buffer_scale) — sem dividir pela
            // escala da saída outra vez.
            let (w, h) = (record.width as f64, record.height as f64);
            if x < record.x as f64
                || x >= record.x as f64 + w
                || y < record.y as f64
                || y >= record.y as f64 + h
            {
                continue;
            }
            // Janela: clique na margem de sombra CSD (fora
            // do quadro) não é do cliente.
            if let Some(window_id) = item.window_id {
                if let Some(window) = borrowed.windows().get(window_id) {
                    let (gx, gy, gw, gh) = window.geometry;
                    if x < gx as f64
                        || x >= (gx + gw) as f64
                        || y < gy as f64
                        || y >= (gy + gh) as f64
                    {
                        continue;
                    }
                }
            }
            // Região de entrada declarada (dock flutuante:
            // só a pílula recebe clique, o resto atravessa).
            let in_region = with_states(&item.surface, |states| {
                let mut attrs = states.cached_state.get::<SurfaceAttributes>();
                match &attrs.current().input_region {
                    Some(region) => region
                        .contains(((x - record.x as f64) as i32, (y - record.y as f64) as i32)),
                    None => true,
                }
            });
            if in_region {
                return Some((
                    item.surface,
                    Point::from((record.x as f64, record.y as f64)),
                ));
            }
        }
        None
    }

    /// Envia o movimento do ponteiro ao cliente sob o cursor
    /// (com `enter`/`leave` quando o foco muda). Sem ponteiro
    /// no seat, não faz nada.
    pub fn send_pointer_motion(&mut self, x: f64, y: f64) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let focus = self.surface_at(x, y);
        let event = MotionEvent {
            location: Point::from((x, y)),
            serial: SERIAL_COUNTER.next_serial(),
            time: self.time_ms(),
        };
        pointer.motion(self, focus, &event);
        pointer.frame(self);
    }

    /// Envia um botão do ponteiro ao cliente focado.
    pub fn send_pointer_button(&mut self, button: u32, state: PressState) {
        // Travado: nada de decoração SSD (janela escondida);
        // o botão vai para a superfície de trava de
        // protocolo pelo foco do ponteiro, ou para ninguém
        // na trava interna (ADR 0052).
        if !self.is_locked() && self.decoration_button(button, state) {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let event = ButtonEvent {
            button,
            state: match state {
                PressState::Pressed => BackendButtonState::Pressed,
                PressState::Released => BackendButtonState::Released,
            },
            serial: SERIAL_COUNTER.next_serial(),
            time: self.time_ms(),
        };
        pointer.button(self, &event);
        pointer.frame(self);
    }

    /// Envia um eixo (roda) ao cliente focado.
    pub fn send_pointer_axis(&mut self, horizontal: f64, vertical: f64) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let frame = AxisFrame {
            source: Some(AxisSource::Wheel),
            relative_direction: (
                AxisRelativeDirection::Identical,
                AxisRelativeDirection::Identical,
            ),
            time: self.time_ms(),
            axis: (horizontal, vertical),
            v120: Some(((horizontal * 120.0) as i32, (vertical * 120.0) as i32)),
            stop: (false, false),
        };
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    /// Sincroniza o foco com o modelo (chamado no tick do
    /// loop, depois do tick do shell): o teclado segue a janela
    /// focada e o ponteiro re-avalia a superfície sob o cursor
    /// (a janela sob ele pode ter mudado por ação do shell).
    /// Só envia movimento se a superfície sob o cursor mudou —
    /// sem spam de `motion` a 60 Hz.
    pub fn sync_focus(&mut self) {
        self.drain_close_requests();
        // Animações: consome troca de workspace/desminimizar
        // do modelo (inclusive do shell embutido) e marca o
        // dano da região animada antes do quadro do tick.
        self.tick_animations();
        self.refresh_keyboard_focus();
        let (x, y) = self.compositor.borrow().input().pointer();
        let current = self.pointer_focus_surface();
        let under = self.surface_at(x, y).map(|(s, _)| s);
        if current != under {
            self.send_pointer_motion(x, y);
        }
    }

    /// Descarrega as respostas enfileiradas para os clientes
    /// (Fase 17, ADR 0032): o servidor é responsável por
    /// entregar o que ele mesmo enfileirou — teclas do
    /// libinput, frame callbacks do `present_frames` — sem
    /// depender de tráfego do cliente para o flush. O
    /// `DisplayHandle` dá flush em todos os clientes; o erro
    /// é aviso, não falha do loop (um cliente lento não pode
    /// parar o servidor). Quem chama: a fonte do libinput
    /// (após os eventos) e o timer de 16 ms (após
    /// `sync_focus` + `present_frames`), ver `local_session.rs`.
    pub fn flush_clients(&mut self) {
        if let Err(e) = self.display_handle.flush_clients() {
            log::warn!("flush de clientes: {e}");
        }
    }

    /// A sessão libseat está ativa (em primeiro plano)?
    pub fn session_active(&self) -> bool {
        self.session_active
    }

    /// Quantos eventos de pausa/retomada chegaram do notifier.
    pub fn session_events(&self) -> u64 {
        self.session_events
    }

    /// Marca a sessão como ativa/pausada (o notifier do loop
    /// chama isto). Na retomada, força dano total: o conteúdo
    /// do front buffer pode ter sido perdido no pause.
    pub fn set_session_active(&mut self, active: bool) {
        if self.session_active == active {
            return;
        }
        self.session_active = active;
        self.session_events += 1;
        if active {
            for oc in self.output_compositors.values_mut() {
                oc.force_full_damage();
            }
            log::info!("sessão retomada (dano total forçado)");
        } else {
            // PauseSession (troca de VT): só suspendemos os
            // quadros aqui. Quem revoga/pausa os dispositivos
            // (DRM master incluído) é o libseat/logind por
            // baixo do Smithay — não soltamos os compositores
            // porque a retomada precisa deles (ADR 0055).
            log::info!("sessão pausada (quadros suspensos; dispositivos com o libseat/logind)");
        }
    }

    /// Encerramento explícito da parte gráfica/X11 do
    /// servidor (ADR 0055), na sequência de saída da sessão:
    /// depois de parar o loop e matar os filhos do autostart,
    /// antes de restaurar o VT (`KD_TEXT`). Solta, nesta
    /// ordem e com log: os `X11Wm` (a ligação de gestão ao
    /// XWayland; o processo XWayland em si morre com a fonte
    /// dele no loop, que a sessão solta antes disto — ele é
    /// cliente Wayland rootless, não detém DRM master), os
    /// `DrmCompositor` por saída (planos/CRTC e o fd DRM —
    /// é aqui que o master sai das nossas mãos) e o backend
    /// EGL/GLES. Apps do usuário não são filhos nossos e não
    /// detêm master: perdem o socket Wayland quando o display
    /// cai e o logind recolhe o cgroup da sessão. Idempotente.
    pub fn shutdown_graphics(&mut self) {
        self.session_active = false;
        let xwms = self.xwms.len();
        self.xwms.clear();
        self.x11_pending.clear();
        self.x11_windows.clear();
        self.x11_popup_surfaces.clear();
        log::info!("encerramento: X11Wm soltos ({xwms})");
        let compositors = self.output_compositors.len();
        self.output_compositors.clear();
        log::info!("encerramento: DrmCompositor soltos ({compositors}); DRM master libertado");
        let had_egl = self.graphics.take().is_some();
        log::info!("encerramento: backend EGL/GLES solto ({had_egl})");
        self.flush_clients();
    }

    /// A seleção corrente, se algum cliente a definiu.
    pub fn selection_info(&self) -> Option<&SelectionInfo> {
        self.selection.as_ref()
    }

    /// Um DnD iniciado por cliente está em curso?
    pub fn dnd_active(&self) -> bool {
        self.dnd_active
    }

    /// Registra a `wl_surface` de uma janela X11 já mapeada
    /// (Fase 17, ADR 0033): a superfície entra em
    /// `window_ids` como as dos toplevels Wayland — é o que
    /// faz o `focused_window_surface` devolver a superfície
    /// da janela X11 ativa (e a `position_surface` e o
    /// `set_window_geometry_for_x11` acharem-na). Idempotente:
    /// numa re-associação (remapa com a mesma superfície) o
    /// registro de superfície é mantido e só o `window_ids`
    /// passa a apontar para a janela nova.
    fn register_x11_surface(
        &mut self,
        wl_surface: wl_surface::WlSurface,
        window_id: u64,
        class: String,
    ) {
        if !self.surface_ids.contains_key(&wl_surface) {
            let id = self.register_surface(SurfaceRole::Toplevel, Some(class));
            self.surface_ids.insert(wl_surface.clone(), id);
        }
        self.window_ids.insert(wl_surface, window_id);
    }

    /// Registra a `wl_surface` de uma janela X11
    /// override-redirect (popup/menu — ex.: o dropdown da
    /// barra de endereço do Firefox) como Popup no modelo
    /// (Fase 18, ADR 0035). Diferenças para o
    /// `register_x11_surface`: o popup NÃO entra em
    /// `window_ids` (nunca vira foco de teclado nem janela do
    /// modelo — a janela do modelo já existe desde o
    /// `mapped_override_redirect_window`) e NÃO rouba o foco
    /// ao abrir; mas ENTRA em `surface_ids`, para o `commit`
    /// não cair no "ignorado" e o `render_plan` o desenhar.
    /// Antes, o popup não tinha caminho nenhum para o modelo:
    /// a `surface_associated` o descartava (janela ainda sem
    /// mapa) e o `mapped_override_redirect_window` nunca
    /// olhava a superfície existente — os commits dele eram
    /// "commit ignorado" (196× no Ciclo 4) e ele só aparecia
    /// na tela porque o XWayland o compõe dentro do buffer da
    /// janela principal. Idempotente.
    fn register_x11_popup_surface(
        &mut self,
        wl_surface: wl_surface::WlSurface,
        window: X11Window,
        class: String,
    ) {
        if !self.surface_ids.contains_key(&wl_surface) {
            // Pai desconhecido no modelo (o popup X11 não tem
            // pai xdg): 0, como no `new_popup` sem pai.
            let id = self.register_surface(SurfaceRole::Popup { parent: 0 }, Some(class));
            self.surface_ids.insert(wl_surface.clone(), id);
        }
        self.x11_popup_surfaces.insert(window, wl_surface);
    }

    /// Mapeia a superfície popup de uma janela X11 com a
    /// geometria X11 (posição + tamanho), na saída primária.
    /// `false` sem superfície registrada ou sem saída.
    fn map_x11_popup_surface(&mut self, window: X11Window, x: i32, y: i32, w: u32, h: u32) -> bool {
        let Some(wl_surface) = self.x11_popup_surfaces.get(&window).cloned() else {
            return false;
        };
        let Some(id) = self.surface_ids.get(&wl_surface).copied() else {
            return false;
        };
        if !self.map_registered(id, w, h) {
            return false;
        }
        self.compositor
            .borrow_mut()
            .surfaces_mut()
            .set_position(id, x, y);
        self.damage_surface(id);
        true
    }

    /// Tira a superfície popup de uma janela X11 do modelo
    /// (desmapa + remove o registro, com dano para limpar a
    /// área). Usado no `unmapped_window`/`destroyed_window`.
    fn remove_x11_popup_surface(&mut self, window: X11Window) {
        if let Some(wl_surface) = self.x11_popup_surfaces.remove(&window) {
            if let Some(id) = self.surface_ids.remove(&wl_surface) {
                self.damage_surface(id);
                self.compositor.borrow_mut().surfaces_mut().destroy(id);
            }
        }
    }

    /// Atualiza a geometria da janela do modelo ligada a uma
    /// janela X11 (o `configure_notify` e o grab de
    /// mover/redimensionar usam isto). `false` sem janela.
    pub fn set_window_geometry_for_x11(
        &mut self,
        x11_window: X11Window,
        rect: Rectangle<i32, Logical>,
    ) -> bool {
        let Some(window_id) = self.x11_windows.get(&x11_window).copied() else {
            return false;
        };
        let geometry = (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h);
        if !self
            .compositor
            .borrow_mut()
            .set_window_geometry(window_id, geometry)
        {
            return false;
        }
        // A superfície do toplevel herda a posição nova.
        if let Some(wl_surface) = self
            .window_ids
            .iter()
            .find(|(_, wid)| **wid == window_id)
            .map(|(s, _)| s.clone())
        {
            if let Some(id) = self.surface_ids.get(&wl_surface).copied() {
                self.compositor
                    .borrow_mut()
                    .surfaces_mut()
                    .set_position(id, rect.loc.x, rect.loc.y);
                self.damage_surface(id);
            }
        }
        // Popup OR da janela (não está em `window_ids`):
        // herda a posição nova do mesmo jeito.
        if let Some(wl_surface) = self.x11_popup_surfaces.get(&x11_window).cloned() {
            if let Some(id) = self.surface_ids.get(&wl_surface).copied() {
                self.compositor
                    .borrow_mut()
                    .surfaces_mut()
                    .set_position(id, rect.loc.x, rect.loc.y);
                self.damage_surface(id);
            }
        }
        true
    }

    /// A raiz da árvore de um popup (o toplevel no topo da
    /// cadeia de pais). `None` sem pai ou com cadeia inválida
    /// — o grab é recusado sem pânico (o `grab_popup` do
    /// Smithay daria `assert` com a raiz errada).
    fn popup_root(&self, popup_surface: &wl_surface::WlSurface) -> Option<wl_surface::WlSurface> {
        let mut current = popup_surface.clone();
        for _ in 0..16 {
            let parent = self
                .popups
                .get(&current)
                .and_then(|p| p.get_parent_surface())?;
            if self.popups.contains_key(&parent) {
                current = parent;
            } else {
                return Some(parent);
            }
        }
        None
    }

    /// Inicia um grab de mover (`edge = None`) ou redimensionar
    /// uma janela X11 com o ponteiro (ver `x11_grab.rs`). Sem
    /// ponteiro no seat, não faz nada (o pedido é perdido —
    /// registrado, não escondido).
    fn start_x11_grab(&mut self, window: X11Surface, button: u32, edge: Option<ResizeEdge>) {
        let Some(pointer) = self.seat.get_pointer() else {
            log::warn!("xwayland: mover/redimensionar sem ponteiro no seat");
            return;
        };
        // Arrastar cancela a animação da janela: o desenho
        // segue o ponteiro, não a interpolação.
        if let Some(window_id) = self.x11_windows.get(&window.window_id()).copied() {
            self.animations.cancel_window(window_id);
        }
        let start_rect = window.geometry();
        let location = pointer.current_location();
        let focus = pointer.current_focus().map(|surface| (surface, location));
        let start_data = GrabStartData {
            focus,
            button,
            location,
        };
        let grab = X11MoveResizeGrab::new(
            window.clone(),
            window.window_id(),
            start_rect,
            edge,
            start_data,
        );
        let serial = SERIAL_COUNTER.next_serial();
        pointer.set_grab(self, grab, serial, Focus::Keep);
        log::debug!(
            "xwayland: grab de {} iniciado na janela {:?}",
            if edge.is_some() {
                "redimensionar"
            } else {
                "mover"
            },
            window.window_id()
        );
    }
}

impl CompositorHandler for ServerState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // Clientes normais usam `ServerClientData`; o cliente
        // do XWayland usa o `XWaylandClientData` do Smithay.
        // Ambos guardam o mesmo estado por cliente.
        if let Some(data) = client.get_data::<ServerClientData>() {
            &data.compositor_state
        } else {
            &client
                .get_data::<XWaylandClientData>()
                .expect("cliente sem estado do compositor")
                .compositor_state
        }
    }

    fn commit(&mut self, surface: &wl_surface::WlSurface) {
        // Superfície de trava de protocolo: não vive no
        // modelo de janelas; o commit só marca dano na saída
        // dela para o quadro da trava sair (ADR 0052).
        if let Some(output) = self.lock_surface_output(surface) {
            let size = self
                .compositor
                .borrow()
                .outputs()
                .get(&output)
                .map(|o| o.logical_size())
                .unwrap_or((1920, 1080));
            self.damage_output(&output, (0, 0, size.0 as i32, size.1 as i32));
            return;
        }
        let Some(id) = self.surface_ids.get(surface).copied() else {
            // Superfície sem registro (ex.: subsuperfície antes
            // do `new_subsurface`, ou superfície destruída): o
            // commit é ignorado — registrado, não escondido.
            log::debug!("commit ignorado: superfície sem registro no modelo");
            return;
        };
        // O `PopupManager` precisa saber do commit para mover o
        // popup de "não mapeado" para a árvore.
        self.popup_manager.commit(surface);
        // Âncora pedida pelo cliente (layer-shell): chega no
        // commit, depois da criação da superfície.
        let layer_anchor = with_states(surface, |states| {
            states
                .cached_state
                .get::<LayerSurfaceCachedState>()
                .current()
                .anchor
        });
        let is_layer = self
            .compositor
            .borrow()
            .surfaces()
            .get(id)
            .is_some_and(|s| matches!(s.role, SurfaceRole::LayerShell { .. }));
        if is_layer {
            let anchor_bits = layer_anchor.bits();
            self.compositor
                .borrow_mut()
                .surfaces_mut()
                .set_layer_anchor(id, anchor_bits);
        }
        // O que o cliente anexou neste commit (buffer novo,
        // remoção, ou nada): a foto tirada pelo hook pré-commit
        // (`pending_buffers`), consumida aqui. Ler
        // `attrs.current().buffer` NÃO funciona: o hook
        // pós-commit (`on_commit_buffer_handler`) já tomou o
        // buffer do estado corrente antes deste `commit()` rodar
        // (ver `new_surface`).
        enum BufferChange {
            New(wl_buffer::WlBuffer),
            Removed,
            None,
        }
        let assignment = match self.pending_buffers.remove(surface) {
            Some(Some(buffer)) => BufferChange::New(buffer),
            Some(None) => BufferChange::Removed,
            None => BufferChange::None,
        };
        // Instrumentação da Fase 16 (a causa raiz do Ciclo 2
        // da Fase 15 foi achada com o log do Smithay + o
        // WAYLAND_DEBUG do foot, não com este log — mas sem
        // ele o `commit` era uma caixa-preta: cada commit
        // registra id, papel, mudança de buffer, tamanho e
        // dano, para o próximo ciclo não precisar adivinhar).
        let (role_desc, app_desc) = self
            .compositor
            .borrow()
            .surfaces()
            .get(id)
            .map(|s| (format!("{:?}", s.role), s.app_id.clone()))
            .unwrap_or_else(|| ("?".to_string(), None));
        match assignment {
            BufferChange::New(buffer) => {
                // Só o buffer ATUAL da superfície fica no mapa:
                // o cliente destrói o substituído logo depois
                // (double-buffer normal, ex.: resize no foot/
                // GTK) e esse `buffer_destroyed` não pode
                // desmapear a superfície que já tem buffer novo
                // (prova na VM, 2026-12-20: a janela sumia para
                // sempre). Destruir o atual continua
                // desmapeando (ADR 0035).
                self.buffer_surfaces.retain(|_, sid| *sid != id);
                self.buffer_surfaces.insert(buffer.clone(), id);
                // Primeiro buffer de um toplevel = abertura da
                // janela (animação de abrir — ADR 0051).
                // Remapa depois de desmapar não reanima: só a
                // primeira apresentação conta.
                let first_present = self
                    .compositor
                    .borrow()
                    .surfaces()
                    .get(id)
                    .is_some_and(|s| matches!(s.role, SurfaceRole::Toplevel) && !s.ever_presented);
                // Apresentação real (buffer anexado): marca o
                // quadro e a hora — é o que o reparo de foco
                // lê (Ciclo 5c). Não depende do `map()`
                // abaixo: mesmo sem saída no modelo, o buffer
                // chegou e a janela está viva.
                self.compositor
                    .borrow_mut()
                    .surfaces_mut()
                    .mark_presented(id);
                if let Some(buffer_px) = Self::attached_buffer_size(surface, &buffer) {
                    // Tamanho LÓGICO no modelo: destino do
                    // viewport ou buffer/buffer_scale (ver
                    // `protocols::surface_logical_size`).
                    let (width, height) = surface_logical_size(surface, buffer_px);
                    let mapped = self.map_registered(id, width, height);
                    if mapped {
                        // Janela flutuante: a geometria acompanha
                        // o tamanho real do buffer do cliente.
                        self.note_toplevel_buffer_size(surface, width, height);
                        // Subsuperfície: a posição é pai +
                        // deslocamento — antes do
                        // `position_surface`, que lê o registro.
                        self.update_subsurface_position(surface, id);
                        self.position_surface(surface, id);
                        self.damage_surface(id);
                        if first_present {
                            if let Some(window_id) = self.window_ids.get(surface).copied() {
                                if self.window_visible(window_id) {
                                    if let Some(frame) = self.window_frame(window_id) {
                                        self.animations.start_open(
                                            window_id,
                                            frame,
                                            Instant::now(),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    log::debug!(
                        "commit id={id} papel={role_desc} app={app_desc:?} buffer=novo {width}x{height} mapeou={mapped}"
                    );
                } else {
                    log::debug!(
                        "commit id={id} papel={role_desc} app={app_desc:?} buffer=novo sem tamanho legível"
                    );
                }
            }
            BufferChange::Removed => {
                self.damage_surface(id);
                self.buffer_surfaces.retain(|_, sid| *sid != id);
                self.compositor.borrow_mut().surfaces_mut().unmap(id);
                log::debug!("commit id={id} papel={role_desc} app={app_desc:?} buffer=removido");
            }
            BufferChange::None => {
                // Um commit sem buffer novo ainda pode mover uma
                // subsuperfície (`set_position`): atualiza a
                // posição e marca dano se ela mudou.
                if self.update_subsurface_position(surface, id) {
                    self.damage_surface(id);
                    log::debug!(
                        "commit id={id} papel={role_desc} app={app_desc:?} buffer=nada (subsuperfície moveu)"
                    );
                } else {
                    log::debug!("commit id={id} papel={role_desc} app={app_desc:?} buffer=nada");
                }
            }
        }
    }

    /// Hooks de superfície nova (dois, em ordem de execução):
    ///
    /// 1. Pré-commit: fotografa a atribuição de buffer pendente
    ///    (`pending_buffers`). É o único momento em que ela
    ///    existe: o hook pós-commit (abaixo) TOMA o buffer do
    ///    estado corrente, então o `commit()` não a veria.
    /// 2. Pós-commit: o `on_commit_buffer_handler` do Smithay
    ///    (cria o `RendererSurfaceState` e importa o buffer).
    ///
    /// Fase 16 — CAUSA RAIZ da tela preta do Ciclo 2 da
    /// Fase 15: sem o hook (2), nenhum `RendererSurfaceState`
    /// é criado para as superfícies, o `import_surface` não
    /// importa buffer nenhum e o
    /// `WaylandSurfaceRenderElement::from_surface` devolve
    /// `Ok(None)` para TODAS as superfícies — em silêncio
    /// (o `render_elements` só logava o `Err`). O
    /// `DrmCompositor` então apresentava só a cor de fundo
    /// (preto) sobre o dano, e o contador marcava o quadro
    /// como apresentado. O hook é pós-commit porque o
    /// `update_buffer` lê o estado `current()` (só válido
    /// depois do commit do estado — ver a ordem em
    /// `wayland::compositor`, Smithay 0.7.0).
    fn new_surface(&mut self, surface: &wl_surface::WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _dh, surface| {
            let assignment = with_states(surface, |states| {
                let mut attrs = states.cached_state.get::<SurfaceAttributes>();
                match &attrs.pending().buffer {
                    Some(BufferAssignment::NewBuffer(buffer)) => Some(Some(buffer.clone())),
                    Some(BufferAssignment::Removed) => Some(None),
                    None => None,
                }
            });
            if let Some(assignment) = assignment {
                state.pending_buffers.insert(surface.clone(), assignment);
            }
        });
        add_post_commit_hook::<Self, _>(surface, |_state, _dh, surface| {
            on_commit_buffer_handler::<Self>(surface);
        });
    }

    /// Subsuperfície nova: registra-a no modelo, ligada ao
    /// pai. Fase 16: antes, não havia este override — as
    /// subsurfaces do foot (barras de rolagem, cursor) nunca
    /// entravam em `surface_ids` e os commits delas caíam no
    /// `return` inicial do `commit()` (sem dano, sem render).
    /// Não há `SubcompositorHandler` separado no Smithay
    /// 0.7.0 — o `new_subsurface` é um método do
    /// `CompositorHandler` (o `delegate_compositor!` já
    /// delega o `wl_subcompositor`/`wl_subsurface`).
    fn new_subsurface(&mut self, surface: &wl_surface::WlSurface, parent: &wl_surface::WlSurface) {
        let Some(parent_id) = self.surface_ids.get(parent).copied() else {
            log::debug!("subsuperfície ignorada: pai sem registro no modelo");
            return;
        };
        let app_id = self
            .compositor
            .borrow()
            .surfaces()
            .get(parent_id)
            .and_then(|p| p.app_id.clone());
        let id = self.register_surface(SurfaceRole::Subsurface { parent: parent_id }, app_id);
        self.surface_ids.insert(surface.clone(), id);
        log::debug!("subsuperfície registrada: id={id} pai={parent_id}");
    }

    /// Superfície destruída: tira-a do modelo (com dano, para
    /// o próximo quadro limpar a área). Fase 16: sem isto, uma
    /// subsuperfície destruída deixava um registro mapeado
    /// para sempre no `render_plan` — o `from_surface` numa
    /// superfície morta não é um caminho testado. Os papéis
    /// com destruidor próprio (toplevel/popup/layer) já
    /// removem o registro lá; aqui o `remove` é idempotente.
    fn destroyed(&mut self, surface: &wl_surface::WlSurface) {
        self.pending_buffers.remove(surface);
        if let Some(window_id) = self.window_ids.get(surface).copied() {
            // Fantasma de fecho antes de a janela sair do
            // modelo (ADR 0051; dedupe com o
            // `toplevel_destroyed` no estado de animações).
            self.capture_close_ghost(window_id);
            self.damage_window_frame(window_id);
        }
        self.forget_decoration(surface);
        self.x11_popup_surfaces.retain(|_, s| s != surface);
        if let Some(id) = self.surface_ids.remove(surface) {
            self.damage_surface(id);
            self.compositor.borrow_mut().surfaces_mut().destroy(id);
            if let Some(window_id) = self.window_ids.remove(surface) {
                self.compositor.borrow_mut().close_window(window_id);
            }
            self.toplevels.remove(surface);
            self.layer_surfaces.remove(surface);
            self.popups.remove(surface);
            self.popup_offsets.remove(surface);
            log::debug!("superfície destruída: id={id}");
        }
    }
}

impl XdgShellHandler for ServerState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let wl_surface = surface.wl_surface().clone();
        let id = self.register_surface(SurfaceRole::Toplevel, None);
        let window_id = self.compositor.borrow_mut().open_window(None, None, None);
        self.surface_ids.insert(wl_surface.clone(), id);
        self.window_ids.insert(wl_surface.clone(), window_id);
        self.toplevels.insert(wl_surface, surface.clone());
        // Configure inicial com o tamanho flutuante sugerido,
        // os limites da área útil e os estados (Activated) —
        // o cliente pode escolher menor; o `commit` com o
        // buffer mapeia e a geometria acompanha o tamanho
        // real (`note_toplevel_buffer_size`).
        self.configure_toplevel(window_id);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        let wl_surface = surface.wl_surface().clone();
        let parent = surface
            .get_parent_surface()
            .and_then(|p| self.surface_ids.get(&p).copied())
            .unwrap_or(0);
        let id = self.register_surface(SurfaceRole::Popup { parent }, None);
        self.surface_ids.insert(wl_surface.clone(), id);
        // O deslocamento do positioner relativo ao pai (a
        // posição final vem no `commit`, quando o pai já tem
        // posição — ver `position_surface`).
        let geometry = positioner.get_geometry();
        self.popup_offsets
            .insert(wl_surface.clone(), (geometry.loc.x, geometry.loc.y));
        if let Err(e) = self
            .popup_manager
            .track_popup(PopupKind::Xdg(surface.clone()))
        {
            log::warn!("popup não rastreado ({e:?})");
        }
        self.popups.insert(wl_surface, surface.clone());
        if let Err(e) = surface.send_configure() {
            log::warn!("popup sem configure ({e:?})");
        }
    }

    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        // Grab explícito de popup (xdg-shell): o teclado e o
        // ponteiro passam para o popup até ele ser dispensado
        // (clique fora, `popup_done` ou destruição) — ver
        // `PopupManager`/`PopupKeyboardGrab`/`PopupPointerGrab`.
        let Some(seat) = Seat::<Self>::from_resource(&seat) else {
            log::warn!("grab de popup com seat desconhecido");
            return;
        };
        let wl_surface = surface.wl_surface().clone();
        let Some(root) = self.popup_root(&wl_surface) else {
            log::warn!("grab de popup sem raiz (pai desconhecido)");
            return;
        };
        match self
            .popup_manager
            .grab_popup(root, PopupKind::Xdg(surface), &seat, serial)
        {
            Ok(grab) => {
                let keyboard_grab = PopupKeyboardGrab::new(&grab);
                let pointer_grab = PopupPointerGrab::new(&grab);
                if let Some(keyboard) = seat.get_keyboard() {
                    keyboard.set_grab(self, keyboard_grab, serial);
                    // O grab sozinho NÃO move o foco (o
                    // `PopupKeyboardGrab` ignora `set_focus`
                    // enquanto ativo — só o move no próximo
                    // `input`): o compositor foca o popup
                    // explicitamente — o grab aceita porque o
                    // foco é o próprio popup agarrado.
                    keyboard.set_focus(self, Some(wl_surface.clone()), serial);
                }
                if let Some(pointer) = seat.get_pointer() {
                    pointer.set_grab(self, pointer_grab, serial, Focus::Keep);
                }
                log::debug!("grab de popup ativo");
            }
            Err(e) => log::warn!("grab de popup recusado ({e})"),
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        // Reposicionamento de verdade: a geometria nova é a do
        // positioner com o ajuste de contenção na saída
        // primária (em coordenadas do pai), e a posição da
        // superfície é atualizada (o próximo quadro a move).
        let wl_surface = surface.wl_surface().clone();
        let (parent_pos, output_size) = {
            let parent_surface = surface.get_parent_surface();
            let parent_pos = parent_surface
                .as_ref()
                .and_then(|p| self.surface_ids.get(p).copied())
                .and_then(|id| {
                    self.compositor
                        .borrow()
                        .surfaces()
                        .get(id)
                        .map(|s| (s.x, s.y))
                })
                .unwrap_or((0, 0));
            let output_size = self
                .primary_output_name()
                .and_then(|name| {
                    self.compositor
                        .borrow()
                        .outputs()
                        .get(&name)
                        .and_then(|o| o.current().map(|m| (m.width, m.height)))
                })
                .unwrap_or((1920, 1080));
            (parent_pos, output_size)
        };
        let target = Rectangle::new(
            Point::from((-parent_pos.0, -parent_pos.1)),
            Size::from((output_size.0 as i32, output_size.1 as i32)),
        );
        let geometry = positioner.get_unconstrained_geometry(target);
        self.popup_offsets
            .insert(wl_surface.clone(), (geometry.loc.x, geometry.loc.y));
        if let Some(id) = self.surface_ids.get(&wl_surface).copied() {
            self.compositor.borrow_mut().surfaces_mut().set_position(
                id,
                parent_pos.0 + geometry.loc.x,
                parent_pos.1 + geometry.loc.y,
            );
            self.damage_surface(id);
        }
        surface.send_repositioned(token);
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: wl_seat::WlSeat, serial: Serial) {
        self.start_wayland_grab(surface, seat, serial, None);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        seat: wl_seat::WlSeat,
        serial: Serial,
        edges: smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge,
    ) {
        match edges_from_xdg(edges) {
            Some(edges) => self.start_wayland_grab(surface, seat, serial, Some(edges)),
            None => log::warn!("resize sem bordas; ignorado"),
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.toplevel_placement_request(surface, Some(Placement::Maximized), None);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.toplevel_placement_request(surface, Some(Placement::Floating), None);
    }

    fn fullscreen_request(
        &mut self,
        surface: ToplevelSurface,
        output: Option<wl_output::WlOutput>,
    ) {
        self.toplevel_placement_request(surface, Some(Placement::Fullscreen), output);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.toplevel_placement_request(surface, Some(Placement::Floating), None);
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        self.toplevel_placement_request(surface, None, None);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let wl_surface = surface.wl_surface().clone();
        if let Some(window_id) = self.window_ids.get(&wl_surface).copied() {
            self.capture_close_ghost(window_id);
            self.damage_window_frame(window_id);
        }
        self.forget_decoration(&wl_surface);
        if let Some(id) = self.surface_ids.remove(&wl_surface) {
            self.damage_surface(id);
            self.compositor.borrow_mut().surfaces_mut().destroy(id);
        }
        if let Some(window_id) = self.window_ids.remove(&wl_surface) {
            self.compositor.borrow_mut().close_window(window_id);
        }
        self.toplevels.remove(&wl_surface);
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        let wl_surface = surface.wl_surface().clone();
        if let Some(id) = self.surface_ids.remove(&wl_surface) {
            self.damage_surface(id);
            self.compositor.borrow_mut().surfaces_mut().destroy(id);
        }
        self.popups.remove(&wl_surface);
        self.popup_offsets.remove(&wl_surface);
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.sync_toplevel_identity(&surface);
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.sync_toplevel_identity(&surface);
    }
}

impl ServerState {
    /// Lê app_id/título do toplevel (estado do `wl_surface`)
    /// e atualiza o registro de superfície e a janela do
    /// modelo. O cliente define ambos depois de criar o
    /// toplevel — sem isto, o shell nunca veria o título.
    fn sync_toplevel_identity(&mut self, surface: &ToplevelSurface) {
        let wl_surface = surface.wl_surface().clone();
        let (app_id, title) = with_states(&wl_surface, |states| {
            let data = states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .expect("toplevel sem dados xdg");
            let data = data.lock().unwrap();
            (data.app_id.clone(), data.title.clone())
        });
        if let Some(id) = self.surface_ids.get(&wl_surface).copied() {
            if let Some(title) = &title {
                self.compositor
                    .borrow_mut()
                    .surfaces_mut()
                    .set_title(id, title.clone());
            }
        }
        if let Some(window_id) = self.window_ids.get(&wl_surface).copied() {
            self.compositor
                .borrow_mut()
                .rename_window(window_id, app_id, title);
            // O título da barra SSD muda com ele.
            self.damage_window_frame(window_id);
        }
    }
}

impl WlrLayerShellHandler for ServerState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: LayerSurface,
        _output: Option<wl_output::WlOutput>,
        layer: WlrLayer,
        namespace: String,
    ) {
        let wl_surface = surface.wl_surface().clone();
        let layer = match layer {
            WlrLayer::Background => Layer::Background,
            WlrLayer::Bottom => Layer::Bottom,
            WlrLayer::Top => Layer::Top,
            WlrLayer::Overlay => Layer::Overlay,
        };
        let id = self.register_surface(SurfaceRole::LayerShell { layer, anchor: 0 }, None);
        self.compositor
            .borrow_mut()
            .surfaces_mut()
            .set_namespace(id, namespace);
        self.surface_ids.insert(wl_surface.clone(), id);
        self.layer_surfaces.insert(wl_surface, surface.clone());
        surface.send_configure();
    }

    fn layer_destroyed(&mut self, surface: LayerSurface) {
        let wl_surface = surface.wl_surface().clone();
        if let Some(id) = self.surface_ids.remove(&wl_surface) {
            self.damage_surface(id);
            self.compositor.borrow_mut().surfaces_mut().destroy(id);
        }
        self.layer_surfaces.remove(&wl_surface);
    }
}

impl SeatHandler for ServerState {
    type KeyboardFocus = wl_surface::WlSurface;
    type PointerFocus = wl_surface::WlSurface;
    type TouchFocus = wl_surface::WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&wl_surface::WlSurface>) {
        // A seleção (clipboard) segue o foco do teclado: o
        // cliente focado recebe a oferta da seleção corrente
        // (ver `set_data_device_focus`).
        let client = focused.and_then(|s| s.client());
        set_data_device_focus(&self.display_handle, seat, client.clone());
        // A seleção primária segue o mesmo foco (só entre
        // clientes Wayland — sem ponte para o X11, ADR 0040).
        set_primary_focus(&self.display_handle, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.set_cursor_image(image);
    }
}

impl SelectionHandler for ServerState {
    /// A `user_data` da seleção do compositor é o `XwmId`
    /// dono da seleção no X (Fase 21, ADR 0040): é ele que o
    /// `send_selection` usa para pedir os bytes ao XWayland.
    /// Só a seleção vinda do X11 usa esta variante — as
    /// seleções de clientes Wayland carregam a fonte do
    /// cliente e nunca passam por aqui.
    type SelectionUserData = XwmId;

    fn new_selection(
        &mut self,
        ty: SelectionTarget,
        source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
        // A seleção é guardada pelo `DataDeviceState`; aqui só
        // se registra o que foi oferecido (para teste e log).
        // O conteúdo nunca passa pelo compositor: vai da fonte
        // ao destino por fd, quando o destino pede.
        let mime_types = source.as_ref().map(|s| s.mime_types()).unwrap_or_default();
        let has_source = source.is_some();
        log::debug!("seleção nova ({ty:?}): {} mime(s)", mime_types.len());
        if ty == SelectionTarget::Primary {
            // Seleção primária entre clientes Wayland: o
            // Smithay guarda a fonte e serve as leituras;
            // aqui só o registro. Não apaga o clipboard e
            // NÃO é ponteada para o X11 (ADR 0040).
            self.note_primary_selection(SelectionInfo {
                target: ty,
                mime_types,
                has_source,
            });
            return;
        }
        self.selection = Some(SelectionInfo {
            target: ty,
            mime_types: mime_types.clone(),
            has_source,
        });
        // Ponte X11↔Wayland (Fase 21, ADR 0040): a seleção
        // Wayland vira seleção X11 — o XWayland passa a ser o
        // dono do CLIPBOARD no X, com estes tipos MIME, para
        // os clientes X11 a lerem. Sem XWM ligado, o registo
        // (`xwayland_forwarded_selection`) guarda o que seria
        // encaminhado. A seleção primária existe entre
        // clientes Wayland, mas não é ponteada (ADR 0049).
        // Uma seleção Wayland substitui
        // qualquer seleção vinda do X11 (o `x11_selection`
        // expira — a seleção corrente já não é do X11).
        if ty == SelectionTarget::Clipboard {
            self.x11_selection = None;
            self.xwayland_forwarded_selection = if has_source {
                Some(mime_types.clone())
            } else {
                None
            };
            for xwm in self.xwms.values_mut() {
                let result = if has_source {
                    xwm.new_selection(SelectionTarget::Clipboard, Some(mime_types.clone()))
                } else {
                    xwm.new_selection(SelectionTarget::Clipboard, None)
                };
                if let Err(e) = result {
                    log::warn!("xwayland: seleção Wayland não encaminhada ({e})");
                }
            }
        }
    }

    fn send_selection(
        &mut self,
        ty: SelectionTarget,
        mime_type: String,
        fd: std::os::unix::io::OwnedFd,
        _seat: Seat<Self>,
        user_data: &Self::SelectionUserData,
    ) {
        if ty != SelectionTarget::Clipboard {
            // O compositor nunca é fonte da seleção
            // primária (sem ponte X11 dela — ADR 0040).
            return;
        }
        // A seleção do compositor É a ponte do X11 (Fase 21,
        // ADR 0040): o cliente Wayland que a lê está a ler a
        // seleção de um cliente X11 — o XWM vai buscar os
        // bytes ao dono X e escrevê-los no fd. Sem XWM (ou sem
        // loop handle, nos testes), o fd é solto e o leitor
        // recebe EOF — sem pânico e sem fingir conteúdo.
        let Some(xwm) = self.xwms.get_mut(user_data) else {
            log::warn!("seleção X11 pedida sem XWM; leitura com EOF");
            return;
        };
        let Some(handle) = self.loop_handle.clone() else {
            log::warn!("seleção X11 pedida sem loop handle; leitura com EOF");
            return;
        };
        if let Err(e) = xwm.send_selection(SelectionTarget::Clipboard, mime_type, fd, handle) {
            log::warn!("xwayland: envio da seleção falhou ({e}); leitura com EOF");
        }
    }
}

impl ClientDndGrabHandler for ServerState {
    fn started(
        &mut self,
        source: Option<smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource>,
        _icon: Option<wl_surface::WlSurface>,
        _seat: Seat<Self>,
    ) {
        // O grab de DnD em si é criado pelo módulo de data
        // device (`DnDGrab` no ponteiro); aqui só se registra
        // que um arrastar está em curso.
        self.dnd_active = true;
        log::debug!("DnD iniciado (fonte: {})", source.is_some());
    }

    fn dropped(
        &mut self,
        target: Option<wl_surface::WlSurface>,
        validated: bool,
        _seat: Seat<Self>,
    ) {
        self.dnd_active = false;
        log::debug!(
            "DnD encerrado (alvo: {}, validado: {validated})",
            target.is_some()
        );
    }
}

impl ServerDndGrabHandler for ServerState {}

impl DataDeviceHandler for ServerState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ShmHandler for ServerState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl OutputHandler for ServerState {
    fn output_bound(&mut self, output: Output, wl_output: wl_output::WlOutput) {
        // Mapa wl_output → nome da saída, para a superfície
        // de trava de protocolo (ADR 0052). Entradas mortas
        // são limpas aqui mesmo.
        self.bound_outputs.retain(|bound, _| bound.is_alive());
        self.bound_outputs.insert(wl_output, output.name());
    }
}

impl BufferHandler for ServerState {
    fn buffer_destroyed(&mut self, buffer: &wl_buffer::WlBuffer) {
        // O buffer morreu: a superfície que o usava perde o
        // conteúdo (o próximo `commit` com `Removed` também a
        // desmapearia — aqui o desmapa é imediato).
        if let Some(id) = self.buffer_surfaces.remove(buffer) {
            // Fase 18 (ADR 0035): o desmapa por morte de buffer
            // é o que tirou o Firefox da tela no Ciclo 4
            // (plano 19 -> 18 às 03:38:22) sem nenhum aviso do
            // XWM. Fase 19 (ADR 0037): se era a superfície do
            // foco, o próximo `refresh_keyboard_focus` NÃO cai
            // mais para outra janela viva — o seat gruda na
            // última superfície viva dela enquanto a janela
            // existir e não estiver morta (é só o intervalo
            // sem buffer entre quadros); a queda só acontece
            // na morte de verdade.
            if self
                .keyboard_focus_surface()
                .and_then(|s| self.surface_ids.get(&s).copied())
                == Some(id)
            {
                log::info!("buffer destruído da superfície do foco (id={id}); foco cairá para outra janela viva");
            }
            self.damage_surface(id);
            self.compositor.borrow_mut().surfaces_mut().unmap(id);
        }
    }
}

impl XWaylandShellHandler for ServerState {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }

    fn surface_associated(
        &mut self,
        _xwm: XwmId,
        wl_surface: wl_surface::WlSurface,
        surface: X11Surface,
    ) {
        // Uma janela X11 ganhou uma `wl_surface`: registra a
        // superfície no modelo, ligada à janela X11 (a janela
        // do modelo já existe desde o mapa). Fase 17 (ADR
        // 0033): o registro entra em `window_ids` — sem isto
        // o `focused_window_surface` devolvia `None` para
        // janelas X11 e o teclado ficava sem foco quando uma
        // delas era a ativa.
        //
        // Fase 18 (ADR 0035): janelas override-redirect
        // (popups) seguem outro caminho — `register_x11_popup_surface`
        // (Popup, sem `window_ids`, sem roubo de foco) — e a
        // associação é registrada no log (info): no Ciclo 4,
        // a associação do popup do Firefox nunca apareceu em
        // log nenhum, e os 196 "commit ignorado" ficaram sem
        // autor. O `log::info!` aqui é o que permite, no
        // próximo ciclo, dizer qual janela X11 é dona de cada
        // superfície que comita.
        let x11_window = surface.window_id();
        let class = surface.class();
        let override_redirect = surface.is_override_redirect();
        if override_redirect {
            log::info!(
                "xwayland: popup OR associado: janela {x11_window:?} classe={class} (sem mapa ainda ou já mapeado)"
            );
            self.register_x11_popup_surface(wl_surface, x11_window, class);
            return;
        }
        let Some(window_id) = self.x11_windows.get(&x11_window).copied() else {
            log::debug!("xwayland: superfície associada a janela X11 sem mapa");
            return;
        };
        log::info!("xwayland: superfície associada: janela X11 {x11_window:?} -> janela do modelo {window_id} classe={class}");
        self.register_x11_surface(wl_surface, window_id, surface.class());
    }
}

impl XwmHandler for ServerState {
    fn xwm_state(&mut self, xwm: XwmId) -> &mut X11Wm {
        self.xwms
            .get_mut(&xwm)
            .expect("XWM chamado com id desconhecido")
    }

    fn new_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // Só registra a pendência: a janela do modelo só é
        // criada no pedido de mapa (a janela pode nunca mapear).
        self.x11_pending.insert(window.window_id(), window);
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_pending.insert(window.window_id(), window);
    }

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let id = window.window_id();
        if self.x11_windows.contains_key(&id) {
            return;
        }
        if window.set_mapped(true).is_err() {
            log::warn!("xwayland: mapa recusado para a janela {id:?}");
            return;
        }
        let window_id = self.compositor.borrow_mut().open_window(
            Some(window.class()),
            Some(window.title()),
            None,
        );
        self.x11_pending.remove(&id);
        self.x11_windows.insert(id, window_id);
        self.register_mapped_x11(id, window.clone());
        // A geometria que o X deu é a flutuante da janela
        // (não a inicial centralizada do modelo).
        let geometry = window.geometry();
        if geometry.size.w > 0 && geometry.size.h > 0 {
            self.compositor.borrow_mut().set_window_geometry(
                window_id,
                (
                    geometry.loc.x,
                    geometry.loc.y,
                    geometry.size.w,
                    geometry.size.h,
                ),
            );
        }
        log::info!(
            "xwayland: janela mapeada: {id:?} classe={} título={:?} -> janela do modelo {window_id}",
            window.class(),
            window.title()
        );
        // A superfície pode já existir (criada antes do
        // mapa): registra-a já aqui; se chegar depois, a
        // `surface_associated` registra (Fase 17, ADR 0033).
        if let Some(wl_surface) = window.wl_surface() {
            self.register_x11_surface(wl_surface, window_id, window.class());
        }
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        let id = window.window_id();
        if self.x11_windows.contains_key(&id) {
            return;
        }
        let window_id = self.compositor.borrow_mut().open_window(
            Some(window.class()),
            Some(window.title()),
            None,
        );
        self.compositor
            .borrow_mut()
            .set_window_floating(window_id, true);
        self.x11_pending.remove(&id);
        self.x11_windows.insert(id, window_id);
        self.register_mapped_x11(id, window.clone());
        // Fase 18 (ADR 0035): a superfície pode já existir
        // (associada antes do mapa — a `surface_associated`
        // já a registrou como Popup) ou chegar agora: nos dois
        // casos, ela entra no modelo com a geometria X11, para
        // o `render_plan` a desenhar. Antes, este handler
        // nunca olhava a superfície — o popup ficava fora do
        // modelo e os seus commits caíam no "ignorado".
        let geometry = window.geometry();
        if let Some(wl_surface) = window.wl_surface() {
            self.register_x11_popup_surface(wl_surface, id, window.class());
            self.map_x11_popup_surface(
                id,
                geometry.loc.x,
                geometry.loc.y,
                geometry.size.w as u32,
                geometry.size.h as u32,
            );
        }
        log::info!(
            "xwayland: popup OR mapeado: janela {id:?} classe={} geometria={}x{}+{}+{} -> janela do modelo {window_id}",
            window.class(),
            geometry.size.w,
            geometry.size.h,
            geometry.loc.x,
            geometry.loc.y
        );
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // Simplificação documentada: o modelo não tem estado
        // "desmapeada" para janelas — o desmapa fecha a janela
        // no modelo; um novo mapa a recria.
        //
        // Fase 18 (ADR 0035): log `info` (antes, silencioso)
        // — no Ciclo 4, nenhum desmapa/destruição do Firefox
        // apareceu no log, e foi impossível dizer se o XWM
        // avisou ou não; o foco ficou preso na janela morta.
        // O popup OR da janela (se houver) sai do modelo junto.
        log::info!(
            "xwayland: janela desmapeada: {id:?} classe={}",
            window.class(),
            id = window.window_id()
        );
        self.remove_x11_popup_surface(window.window_id());
        self.forget_x11(window.window_id());
        if let Some(window_id) = self.x11_windows.remove(&window.window_id()) {
            self.capture_close_ghost(window_id);
            self.compositor.borrow_mut().close_window(window_id);
            // A janela fechou: nenhuma superfície pode mais
            // apontar para ela no `window_ids` (Fase 17) —
            // senão o foco iria para uma janela morta.
            self.window_ids.retain(|_, wid| *wid != window_id);
        }
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        let id = window.window_id();
        log::info!(
            "xwayland: janela destruída: {id:?} classe={}",
            window.class()
        );
        self.x11_pending.remove(&id);
        self.remove_x11_popup_surface(id);
        self.forget_x11(id);
        if let Some(window_id) = self.x11_windows.remove(&id) {
            self.capture_close_ghost(window_id);
            self.compositor.borrow_mut().close_window(window_id);
            self.window_ids.retain(|_, wid| *wid != window_id);
        }
    }

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<smithay::xwayland::xwm::Reorder>,
    ) {
        // Concede o pedido com os valores pedidos, completando
        // os ausentes com a geometria atual — e GUARDA a
        // geometria no modelo (a janela do modelo e a superfície
        // herdam a posição/tamanho novos).
        let current = window.geometry();
        let rect = smithay::utils::Rectangle::new(
            Point::from((x.unwrap_or(current.loc.x), y.unwrap_or(current.loc.y))),
            Size::from((
                w.map(|w| w as i32).unwrap_or(current.size.w),
                h.map(|h| h as i32).unwrap_or(current.size.h),
            )),
        );
        self.set_window_geometry_for_x11(window.window_id(), rect);
        if let Err(e) = window.configure(Some(rect)) {
            log::warn!("xwayland: configure recusado ({e})");
        }
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        geometry: smithay::utils::Rectangle<i32, Logical>,
        _above: Option<X11Window>,
    ) {
        // O X avisou a geometria final: o modelo a reflete
        // (o `configure_request` já a tinha concedido; aqui
        // chega a confirmação — ex.: após o grab de
        // mover/redimensionar).
        self.set_window_geometry_for_x11(window.window_id(), geometry);
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_placement_request(window, Some(Placement::Maximized));
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_placement_request(window, Some(Placement::Floating));
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_placement_request(window, Some(Placement::Fullscreen));
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_placement_request(window, Some(Placement::Floating));
    }

    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_placement_request(window, None);
    }

    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(window_id) = self.x11_windows.get(&window.window_id()).copied() {
            self.restore_window(window_id);
            self.refresh_keyboard_focus();
        }
    }

    fn resize_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        button: u32,
        resize_edge: smithay::xwayland::xwm::ResizeEdge,
    ) {
        // Redimensionar interativo com o ponteiro: um grab de
        // verdade (ver `x11_grab.rs`) — não mais no-op.
        self.start_x11_grab(window, button, Some(resize_edge));
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, button: u32) {
        // Mover interativo com o ponteiro: um grab de verdade.
        self.start_x11_grab(window, button, None);
    }

    /// Ponte de seleção X11↔Wayland (Fase 21, ADR 0040).
    /// Só o Clipboard é ponteado: a seleção primária
    /// existe entre clientes Wayland (`zwp_primary_selection`,
    /// ADR 0049), mas não é oferecida aos clientes X11 —
    /// devolver `false` aqui faz o XWayland
    /// recusar o acesso (o comportamento antigo, por omissão,
    /// era `false` para tudo — o Ciclo 7 provou que nem o
    /// Clipboard chegava).
    fn allow_selection_access(&mut self, _xwm: XwmId, selection: SelectionTarget) -> bool {
        selection == SelectionTarget::Clipboard
    }

    /// Um cliente X11 definiu a seleção (o caso do Ciclo 7:
    /// Ctrl+C no Firefox). O compositor passa a oferecê-la
    /// aos clientes Wayland como seleção do compositor — com
    /// o `XwmId` como `user_data`, para o `send_selection`
    /// do `SelectionHandler` saber a que XWM pedir os bytes
    /// quando um cliente Wayland ler. O conteúdo nunca passa
    /// por aqui: vai do dono X ao leitor Wayland por fd.
    fn new_selection(&mut self, xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        if selection != SelectionTarget::Clipboard {
            log::debug!("xwayland: seleção Primary do X11 ignorada (não ponteada)");
            return;
        }
        log::info!(
            "xwayland: seleção nova do X11 (Clipboard): {} mime(s)",
            mime_types.len()
        );
        self.x11_selection = Some(xwm);
        self.selection = Some(SelectionInfo {
            target: selection,
            mime_types: mime_types.clone(),
            has_source: true,
        });
        set_data_device_selection(&self.display_handle, &self.seat, mime_types, xwm);
    }

    /// Um cliente X11 está a ler a seleção que o XWayland
    /// detém como dono (o caso inverso: um cliente Wayland
    /// definiu a seleção e o `new_selection` do
    /// `SelectionHandler` fê-lo dono no X). Serve-se a
    /// partir da seleção Wayland corrente: se a fonte é um
    /// cliente Wayland, o Smithay pede-lhe os bytes no fd.
    /// Se a seleção corrente é a do próprio X11 (fonte do
    /// compositor), o pedido não devia chegar aqui — o
    /// XWayland só é dono quando um cliente Wayland definiu
    /// a seleção — e o pedido falha com EOF (aviso no log).
    fn send_selection(
        &mut self,
        _xwm: XwmId,
        selection: SelectionTarget,
        mime_type: String,
        fd: std::os::unix::io::OwnedFd,
    ) {
        if selection != SelectionTarget::Clipboard {
            log::debug!("xwayland: leitura de seleção Primary ignorada");
            return;
        }
        if let Err(e) = request_data_device_client_selection(&self.seat, mime_type, fd) {
            log::warn!("xwayland: leitura da seleção Wayland falhou ({e}); cliente X11 recebe EOF");
        }
    }

    /// A seleção de um cliente X11 foi limpa. Só limpa a
    /// oferta do compositor se a seleção corrente ainda é a
    /// vinda do X11: um cliente Wayland pode já a ter
    /// substituído (e o XWayland já ser o dono no X) — nesse
    /// caso, limpar era apagar a seleção Wayland (a corrida
    /// entre o `set_selection` do cliente e o aviso do X).
    fn cleared_selection(&mut self, xwm: XwmId, selection: SelectionTarget) {
        if selection != SelectionTarget::Clipboard {
            return;
        }
        if self.x11_selection != Some(xwm) {
            log::debug!("xwayland: seleção limpa ignorada (a corrente já não é do X11)");
            return;
        }
        log::info!("xwayland: seleção do X11 limpa (Clipboard)");
        self.x11_selection = None;
        self.selection = Some(SelectionInfo {
            target: selection,
            mime_types: Vec::new(),
            has_source: false,
        });
        clear_data_device_selection(&self.display_handle, &self.seat);
    }
}

smithay::delegate_compositor!(ServerState);
smithay::delegate_xdg_shell!(ServerState);
smithay::delegate_layer_shell!(ServerState);
smithay::delegate_seat!(ServerState);
smithay::delegate_shm!(ServerState);
smithay::delegate_output!(ServerState);
smithay::delegate_xwayland_shell!(ServerState);
smithay::delegate_data_device!(ServerState);
smithay::delegate_xdg_decoration!(ServerState);
smithay::delegate_fractional_scale!(ServerState);
smithay::delegate_viewporter!(ServerState);
smithay::delegate_xdg_activation!(ServerState);
smithay::delegate_primary_selection!(ServerState);
smithay::delegate_cursor_shape!(ServerState);
smithay::delegate_session_lock!(ServerState);
smithay::delegate_dmabuf!(ServerState);

/// Harness de teste compartilhado com os testes de
/// `window_ops.rs` (mesmo cliente in-process).
#[cfg(test)]
pub(crate) use tests::{same_surface, Harness};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::PressState;
    use crate::output::{OutputMode, OutputState};
    use crate::test_client::{shm_buffer, TestClient};
    use smithay::reexports::wayland_server::Display;
    use std::os::fd::{AsFd, AsRawFd, FromRawFd};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use wayland_client::protocol::{
        wl_compositor, wl_data_device_manager, wl_output, wl_seat, wl_shm,
    };
    use wayland_client::Proxy;
    use wayland_protocols::xdg::shell::client::{xdg_positioner, xdg_surface, xdg_wm_base};
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1, zwlr_layer_surface_v1,
    };

    /// Servidor + cliente in-process. O `pump` faz uma volta
    /// completa (cliente → servidor → cliente) sem bloquear:
    /// o teste é single-thread e o servidor não tem thread
    /// própria.
    pub(crate) struct Harness {
        pub(crate) display: Display<ServerState>,
        pub(crate) state: ServerState,
        pub(crate) client: TestClient,
        /// Clientes extras (ex.: o segundo cliente do teste de
        /// clipboard) — cada um é bombeado por `pump_extra`.
        pub(crate) extra: Vec<TestClient>,
    }

    impl Harness {
        pub(crate) fn new() -> Self {
            let display = Display::<ServerState>::new().expect("display");
            let mut dh = display.handle();
            let compositor = Rc::new(RefCell::new(Compositor::new()));
            let mut output = OutputState::new("HDMI-A-1");
            output.modes = vec![OutputMode {
                width: 1920,
                height: 1080,
                refresh_millihz: 60000,
            }];
            output.current_mode = Some(0);
            compositor.borrow_mut().add_output(output);
            let mut state = ServerState::new(&dh, Rc::clone(&compositor));
            // Os testes de lógica assumem o comportamento
            // imediato; os de animação ligam explicitamente
            // (`set_animations_enabled(true)` — ADR 0051).
            state.animations.set_enabled(false);
            state.sync_outputs();
            let (server_stream, client_stream) = UnixStream::pair().expect("socket");
            dh.insert_client(
                server_stream,
                Arc::new(ServerClientData {
                    compositor_state: CompositorClientState::default(),
                }),
            )
            .expect("insert_client");
            Harness {
                display,
                state,
                client: TestClient::new(client_stream),
                extra: Vec::new(),
            }
        }

        /// Insere um cliente extra no display e devolve o seu
        /// índice em `extra` (o teste o usa via `h.extra[i]`).
        pub(crate) fn add_client(&mut self) -> usize {
            let (server_stream, client_stream) = UnixStream::pair().expect("socket");
            self.display
                .handle()
                .insert_client(
                    server_stream,
                    Arc::new(ServerClientData {
                        compositor_state: CompositorClientState::default(),
                    }),
                )
                .expect("insert_client");
            self.extra.push(TestClient::new(client_stream));
            self.extra.len() - 1
        }

        /// Uma volta completa do cliente extra `index`.
        pub(crate) fn pump_extra(&mut self, index: usize) {
            let Self {
                display,
                state,
                extra,
                ..
            } = self;
            let client = &mut extra[index];
            client.exchange(&mut || {
                display
                    .dispatch_clients(state)
                    .expect("dispatch do servidor");
                display.flush_clients().expect("flush do servidor");
            });
        }

        pub(crate) fn pump_n_extra(&mut self, index: usize, n: usize) {
            for _ in 0..n {
                self.pump_extra(index);
            }
        }

        pub(crate) fn pump(&mut self) {
            let Self {
                display,
                state,
                client,
                ..
            } = self;
            client.exchange(&mut || {
                display
                    .dispatch_clients(state)
                    .expect("dispatch do servidor");
                display.flush_clients().expect("flush do servidor");
            });
        }

        pub(crate) fn pump_n(&mut self, n: usize) {
            for _ in 0..n {
                self.pump();
            }
        }

        /// Janelas do modelo (cópia dos campos relevantes).
        pub(crate) fn windows(&self) -> Vec<(u64, Option<String>, Option<String>)> {
            let borrowed = self.state.compositor_handle();
            let borrowed = borrowed.borrow();
            borrowed
                .windows()
                .all()
                .into_iter()
                .map(|w| (w.id, w.app_id.clone(), w.title.clone()))
                .collect()
        }

        /// Id de registro da superfície da janela com este
        /// app_id (`None` sem janela/superfície).
        pub(crate) fn surface_id_for_app(&self, app_id: &str) -> Option<u64> {
            let window_id = self
                .windows()
                .into_iter()
                .find(|(_, app, _)| app.as_deref() == Some(app_id))
                .map(|(id, _, _)| id)?;
            let wl_surface = self
                .state
                .window_ids
                .iter()
                .find(|(_, wid)| **wid == window_id)
                .map(|(s, _)| s.clone())?;
            self.state.surface_ids.get(&wl_surface).copied()
        }
    }

    #[test]
    fn server_announces_expected_globals() {
        let mut h = Harness::new();
        h.pump_n(3);
        for iface in [
            "wl_compositor",
            "wl_seat",
            "wl_shm",
            "wl_output",
            "xdg_wm_base",
            "zwlr_layer_shell_v1",
            "zxdg_decoration_manager_v1",
            "wp_fractional_scale_manager_v1",
            "wp_viewporter",
            "xdg_activation_v1",
            "zwp_primary_selection_device_manager_v1",
            "wp_cursor_shape_manager_v1",
        ] {
            assert!(
                h.client.client().globals.iter().any(|(_, i, _)| i == iface),
                "global {iface} não anunciado (anunciados: {:?})",
                h.client
                    .client()
                    .globals
                    .iter()
                    .map(|(_, i, _)| i.clone())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn toplevel_registers_window_and_maps_with_shm_buffer() {
        let mut h = Harness::new();
        h.pump_n(3);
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
        toplevel.set_app_id("org.example.Test".to_string());
        toplevel.set_title("Teste".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 200, 100);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        // O servidor mandou ao menos um configure e o cliente
        // respondeu (o protocolo andou nos dois sentidos).
        assert!(
            !h.client.client().xdg_configures.is_empty(),
            "sem configure xdg"
        );
        // A janela chegou ao modelo com app_id e título.
        let windows = h.windows();
        assert_eq!(windows.len(), 1, "janelas no modelo: {windows:?}");
        assert_eq!(windows[0].1.as_deref(), Some("org.example.Test"));
        assert_eq!(windows[0].2.as_deref(), Some("Teste"));
        // A superfície mapeou com o tamanho do buffer shm, na
        // saída primária do modelo.
        let id = h
            .surface_id_for_app("org.example.Test")
            .expect("superfície do toplevel");
        let borrowed = h.state.compositor_handle();
        let borrowed = borrowed.borrow();
        let s = borrowed.surfaces().get(id).expect("registro da superfície");
        assert!(s.mapped, "superfície não mapeou");
        assert_eq!((s.width, s.height), (200, 100));
        assert_eq!(s.output.as_deref(), Some("HDMI-A-1"));
    }

    /// Fase 16 — o hook pós-commit (`on_commit_buffer_handler`)
    /// importa o buffer commitado: sem ele, o
    /// `RendererSurfaceState` nunca existe e o
    /// `render_elements` devolve `Ok(None)` para tudo (a tela
    /// preta do Ciclo 2 da Fase 15). Este teste prova o
    /// mecanismo sem GPU: depois do commit com buffer shm, o
    /// estado de renderer da superfície existe e tem buffer.
    #[test]
    fn commit_buffer_handler_imports_shm_buffer() {
        use smithay::backend::renderer::utils::with_renderer_surface_state;
        let mut h = Harness::new();
        h.pump_n(3);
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
        toplevel.set_app_id("org.example.Import".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 200, 100);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        let server_surface = h
            .state
            .window_ids
            .keys()
            .next()
            .expect("superfície do toplevel no servidor")
            .clone();
        let has_buffer =
            with_renderer_surface_state(&server_surface, |state| state.buffer().is_some());
        assert_eq!(
            has_buffer,
            Some(true),
            "o buffer commitado não foi importado (hook pós-commit ausente?)"
        );
    }

    /// Prova na VM (2026-12-20): destruir o buffer ANTIGO
    /// depois de commitar um novo (o double-buffer normal de
    /// foot/GTK ao redimensionar) NÃO pode desmapear a
    /// superfície — na VM, a janela sumia da tela para sempre
    /// (modelo focado, processo vivo, sem buffer), porque o
    /// `buffer_destroyed` desmapeava por qualquer buffer já
    /// visto da superfície. Destruir o buffer ATUAL continua
    /// desmapeando (o caso Firefox/X11 da ADR 0035).
    #[test]
    fn destroying_superseded_buffer_keeps_surface_mapped() {
        let mut h = Harness::new();
        h.pump_n(3);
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
        toplevel.set_app_id("org.example.DoubleBuffer".to_string());
        let (old_buffer, _old_pool) = shm_buffer(&qh, &shm, 200, 100);
        surface.attach(Some(&old_buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        let id = h
            .surface_id_for_app("org.example.DoubleBuffer")
            .expect("superfície do toplevel");
        // Buffer novo (outro tamanho, como num resize): o
        // antigo fica substituído e o cliente o destrói.
        let (new_buffer, _new_pool) = shm_buffer(&qh, &shm, 240, 120);
        surface.attach(Some(&new_buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        old_buffer.destroy();
        h.pump_n(5);
        let mapped = h
            .state
            .compositor_handle()
            .borrow()
            .surfaces()
            .get(id)
            .map(|s| s.mapped);
        assert_eq!(
            mapped,
            Some(true),
            "destruir o buffer substituído desmapeou a superfície"
        );
        // Destruir o buffer atual desmapeia (ADR 0035).
        new_buffer.destroy();
        h.pump_n(5);
        let mapped = h
            .state
            .compositor_handle()
            .borrow()
            .surfaces()
            .get(id)
            .map(|s| s.mapped);
        assert_eq!(
            mapped,
            Some(false),
            "destruir o buffer atual devia desmapear a superfície"
        );
    }

    /// Fase 16 — o frame callback chega ao cliente: o cliente
    /// pede `wl_surface.frame`, commita, e o servidor envia
    /// o `done` ao apresentar. Sem isto, o foot trava o loop
    /// de render no primeiro quadro (Ciclo 2 da Fase 15).
    #[test]
    fn frame_callback_reaches_client_after_present() {
        let mut h = Harness::new();
        h.pump_n(3);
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
        toplevel.set_app_id("org.example.Frame".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 200, 100);
        surface.attach(Some(&buffer), 0, 0);
        let _callback = surface.frame(&qh, ());
        surface.commit();
        h.pump_n(5);
        assert!(
            h.client.client().frame_dones.is_empty(),
            "done chegou antes de qualquer quadro"
        );
        // Sem GPU, o `present_frames` não apresenta — o teste
        // chama o envio direto (o mecanismo é o mesmo).
        h.state.send_frame_callbacks_for_output("HDMI-A-1");
        h.pump_n(2);
        assert_eq!(
            h.client.client().frame_dones.len(),
            1,
            "o frame callback não chegou ao cliente: {:?}",
            h.client.client().frame_dones
        );
        // O callback é drenado: um segundo envio sem novo
        // pedido não manda `done` de novo.
        h.state.send_frame_callbacks_for_output("HDMI-A-1");
        h.pump_n(2);
        assert_eq!(
            h.client.client().frame_dones.len(),
            1,
            "o callback foi enviado duas vezes"
        );
    }

    /// Fase 16 — subsuperfície: registrada no modelo, mapeada
    /// com o buffer, posicionada em pai + deslocamento e
    /// presente no plano de render acima do pai. Antes, os
    /// commits dela caíam no `return` do `commit()`.
    #[test]
    fn subsurface_registers_maps_and_enters_render_plan() {
        use wayland_client::protocol::wl_subcompositor;
        let mut h = Harness::new();
        h.pump_n(3);
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = h
            .client
            .bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let subcompositor = h
            .client
            .bind::<wl_subcompositor::WlSubcompositor, ()>("wl_subcompositor", ());
        let qh = h.client.queue_handle();
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id("org.example.Sub".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        // Subsuperfície filha (desync: o commit dela aplica
        // sozinho, sem esperar o commit do pai).
        let child = compositor.create_surface(&qh, ());
        let subsurface = subcompositor.get_subsurface(&child, &surface, &qh, ());
        subsurface.set_desync();
        subsurface.set_position(10, 20);
        let (child_buffer, _child_pool) = shm_buffer(&qh, &shm, 100, 50);
        child.attach(Some(&child_buffer), 0, 0);
        child.commit();
        h.pump_n(5);
        let plan = h.state.render_plan("HDMI-A-1");
        assert_eq!(
            plan.len(),
            2,
            "o plano deveria ter pai + subsuperfície: {} item(ns)",
            plan.len()
        );
        // O pai é o primeiro (fundo), na geometria flutuante
        // inicial centralizada (384, 242); a subsuperfície
        // fica acima dele, em pai + (10, 20) = (394, 262).
        let sub_item = &plan[1];
        assert!(
            (sub_item.location.x - 394.0).abs() < 0.01
                && (sub_item.location.y - 262.0).abs() < 0.01,
            "a subsuperfície não está em pai + deslocamento: {:?}",
            sub_item.location
        );
        let sub_id = h
            .state
            .surface_ids
            .get(&sub_item.surface)
            .copied()
            .expect("subsuperfície sem registro");
        let borrowed = h.state.compositor_handle();
        let borrowed = borrowed.borrow();
        let record = borrowed.surfaces().get(sub_id).expect("registro");
        assert!(record.mapped, "a subsuperfície não mapeou");
        assert!(
            matches!(record.role, SurfaceRole::Subsurface { .. }),
            "papel errado: {:?}",
            record.role
        );
        assert_eq!((record.x, record.y), (394, 262));
    }

    #[test]
    fn layer_surface_registers_with_layer_and_namespace() {
        let mut h = Harness::new();
        h.pump_n(3);
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let output = h.client.bind::<wl_output::WlOutput, ()>("wl_output", ());
        let layer_shell = h
            .client
            .bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()>("zwlr_layer_shell_v1", ());
        let qh = h.client.queue_handle();
        let surface = compositor.create_surface(&qh, ());
        let layer_surface = layer_shell.get_layer_surface(
            &surface,
            Some(&output),
            zwlr_layer_shell_v1::Layer::Top,
            "panel".to_string(),
            &qh,
            (),
        );
        layer_surface.set_size(1920, 32);
        layer_surface.set_anchor(
            zwlr_layer_surface_v1::Anchor::Top
                | zwlr_layer_surface_v1::Anchor::Left
                | zwlr_layer_surface_v1::Anchor::Right,
        );
        layer_surface.set_exclusive_zone(32);
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 1920, 32);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        assert!(
            !h.client.client().layer_configures.is_empty(),
            "sem configure da layer surface"
        );
        // Uma só superfície no servidor, com camada Top,
        // namespace "panel" e mapeada com o tamanho do buffer.
        let id = *h
            .state
            .surface_ids
            .values()
            .next()
            .expect("superfície da layer");
        let borrowed = h.state.compositor_handle();
        let borrowed = borrowed.borrow();
        let s = borrowed.surfaces().get(id).expect("registro da superfície");
        assert!(matches!(
            s.role,
            SurfaceRole::LayerShell {
                layer: Layer::Top,
                ..
            }
        ));
        assert_eq!(s.namespace.as_deref(), Some("panel"));
        assert!(s.mapped, "layer surface não mapeou");
        assert_eq!((s.width, s.height), (1920, 32));
        assert_eq!(s.output.as_deref(), Some("HDMI-A-1"));
    }

    #[test]
    fn destroying_toplevel_removes_window_and_surface() {
        let mut h = Harness::new();
        h.pump_n(3);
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
        toplevel.set_app_id("org.example.Bye".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 100, 50);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        assert_eq!(h.windows().len(), 1, "a janela não chegou ao modelo");
        toplevel.destroy();
        xdg_surface.destroy();
        surface.destroy();
        h.pump_n(5);
        assert!(h.windows().is_empty(), "a janela não saiu do modelo");
        assert!(h.state.surface_ids.is_empty(), "a superfície não saiu");
        assert!(h.state.window_ids.is_empty(), "o mapa janela não saiu");
    }

    /// Compara uma superfície do servidor com uma do cliente
    /// pelo id de protocolo: os dois tipos `WlSurface` são
    /// distintos (wayland-server vs wayland-client) e não se
    /// comparam diretamente.
    pub(crate) fn same_surface(
        server: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
        client: &wayland_client::protocol::wl_surface::WlSurface,
    ) -> bool {
        server.id().protocol_id() == client.id().protocol_id()
    }

    /// Cria um toplevel com buffer no cliente principal e o
    /// foca no servidor. Devolve a superfície Wayland (lado do
    /// cliente) e o `xdg_surface` correspondente (o popup
    /// precisa dele como pai).
    pub(crate) fn focused_toplevel(
        h: &mut Harness,
        app_id: &str,
    ) -> (
        wayland_client::protocol::wl_surface::WlSurface,
        xdg_surface::XdgSurface,
    ) {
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
        toplevel.set_title("Teste".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        // O toplevel recém-criado é o focado do modelo; o foco
        // de teclado do seat o segue.
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        (surface, xdg_surface)
    }

    #[test]
    fn keyboard_and_pointer_reach_focused_client() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let _pointer = seat.get_pointer(&qh, ());
        let (surface, _) = focused_toplevel(&mut h, "org.example.Keys");
        // O foco de teclado chegou ao toplevel (enter).
        assert!(
            h.client
                .client()
                .keyboard_enters
                .iter()
                .any(|(_, s)| *s == surface),
            "sem enter do teclado no toplevel"
        );
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &surface))
                .unwrap_or(false),
            "o seat não focou o toplevel"
        );
        // Tecla A (evdev 30 — o fio carrega o evdev):
        // pressionar e soltar.
        h.state.send_key(30, PressState::Pressed);
        h.state.send_key(30, PressState::Released);
        h.pump_n(3);
        assert!(
            h.client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 1),
            "tecla pressionada não chegou: {:?}",
            h.client.client().keyboard_keys
        );
        assert!(
            h.client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 0),
            "tecla solta não chegou"
        );
        // Ponteiro sobre a janela: o primeiro motion sobre
        // uma superfície nova só gera `enter` (o Smithay só
        // manda `motion` quando o foco se mantém); o segundo
        // gera o `motion`. Botão esquerdo; roda para cima
        // (vertical -3).
        h.state.send_pointer_motion(484.0, 292.0);
        h.pump_n(3);
        assert!(
            h.client
                .client()
                .pointer_enters
                .iter()
                .any(|(_, x, y)| (*x - 100.0).abs() < 0.01 && (*y - 50.0).abs() < 0.01),
            "sem enter do ponteiro: {:?}",
            h.client.client().pointer_enters
        );
        h.state.send_pointer_motion(504.0, 302.0);
        h.pump_n(3);
        assert!(
            h.client
                .client()
                .pointer_motions
                .iter()
                .any(|(x, y)| (*x - 120.0).abs() < 0.01 && (*y - 60.0).abs() < 0.01),
            "sem motion do ponteiro: {:?}",
            h.client.client().pointer_motions
        );
        assert!(
            h.state
                .pointer_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &surface))
                .unwrap_or(false),
            "o ponteiro não focou o toplevel"
        );
        h.state.send_pointer_button(BTN_LEFT, PressState::Pressed);
        h.pump_n(2);
        assert!(
            h.client
                .client()
                .pointer_buttons
                .iter()
                .any(|(b, s)| *b == BTN_LEFT && *s == 1),
            "botão não chegou: {:?}",
            h.client.client().pointer_buttons
        );
        h.state.send_pointer_axis(0.0, -3.0);
        h.pump_n(2);
        assert!(
            h.client
                .client()
                .pointer_axes
                .iter()
                .any(|(axis, v)| *axis == 0 && (*v - -3.0).abs() < 0.01),
            "eixo vertical não chegou: {:?}",
            h.client.client().pointer_axes
        );
    }

    /// Fase 17 (ADR 0032): a tecla enviada pelo servidor
    /// chega ao cliente SÓ com o flush do servidor — sem o
    /// flush síncrono do cliente (`exchange`). Antes da
    /// correção, a tecla ficava enfileirada no servidor até
    /// outro cliente mandar dados; o `exchange` (que dá flush
    /// no lado do cliente) escondia o bug na suíte.
    #[test]
    fn server_flush_delivers_key_without_client_flush() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (surface, _) = focused_toplevel(&mut h, "org.example.Flush");
        assert!(
            h.client
                .client()
                .keyboard_enters
                .iter()
                .any(|(_, s)| *s == surface),
            "sem enter do teclado no toplevel"
        );
        let before = h.client.client().keyboard_keys.len();
        // Tecla A (evdev 30) enviada pelo servidor.
        h.state.send_key(30, PressState::Pressed);
        h.state.send_key(30, PressState::Released);
        // Leitura SEM flush do cliente: nada pode ter chegado
        // — o servidor ainda não descarregou.
        h.client.read_events();
        assert_eq!(
            h.client.client().keyboard_keys.len(),
            before,
            "a tecla chegou sem flush do servidor — o teste não prova nada"
        );
        // O flush do servidor entrega.
        h.state.flush_clients();
        h.client.read_events();
        assert!(
            h.client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 1),
            "tecla pressionada não chegou após o flush do servidor: {:?}",
            h.client.client().keyboard_keys
        );
        assert!(
            h.client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 0),
            "tecla solta não chegou após o flush do servidor"
        );
    }

    /// Fase 17 (ADR 0033): a superfície de uma janela X11,
    /// registrada em `window_ids` pelo `register_x11_surface`,
    /// vira o foco de teclado quando a janela X11 é a focada
    /// do modelo — e a tecla chega ao cliente dela. Sem o
    /// registro, o foco ia para "nenhum" (o sintoma do Ciclo
    /// 3). O XWayland real não existe neste host: o teste
    /// simula o mapa X11 no nível do modelo (janela do modelo
    /// + superfície já conhecida do servidor).
    #[test]
    fn x11_surface_in_window_ids_gets_keyboard_focus() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (_foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        // Segunda superfície: fará o papel da superfície X11
        // (a do firefox). A do lado do servidor é achada pelo
        // id de protocolo.
        let (x11_client_surface, _) = focused_toplevel(&mut h, "org.example.Firefox");
        let x11_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &x11_client_surface))
            .expect("superfície X11 sem registro no servidor")
            .clone();
        // Simula o mapa X11: janela do modelo (focada ao
        // abrir, como no `map_window_request`) + superfície
        // fora do `window_ids` — o estado pré-correção, em que
        // a `surface_associated` antiga só registrava em
        // `surface_ids`.
        h.state.window_ids.remove(&x11_surface);
        let x11_window_id = h.state.compositor_handle().borrow_mut().open_window(
            Some("firefox-esr".to_string()),
            Some("Firefox".to_string()),
            None,
        );
        // Pré-condição (Fase 18, ADR 0035): sem o registro, o
        // foco NÃO vai para "nenhum" — cai para a janela viva
        // restante (o foot), em vez de se perder. O estado
        // pré-correção da Fase 17 ("nenhum") era o sintoma do
        // Ciclo 3; o fallback para uma janela viva é o
        // comportamento novo (e o que o Ciclo 4 precisava).
        h.state.refresh_keyboard_focus();
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &_foot))
                .unwrap_or(false),
            "o foco devia cair para o foot antes do registro X11"
        );
        h.state.register_x11_surface(
            x11_surface.clone(),
            x11_window_id,
            "firefox-esr".to_string(),
        );
        // O foco de teclado segue o modelo: a janela X11.
        h.state.refresh_keyboard_focus();
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &x11_client_surface))
                .unwrap_or(false),
            "o seat não focou a superfície X11"
        );
        // A tecla chega ao cliente da superfície X11.
        let before = h.client.client().keyboard_keys.len();
        h.state.send_key(30, PressState::Pressed);
        h.state.send_key(30, PressState::Released);
        h.state.flush_clients();
        h.client.read_events();
        assert!(
            h.client.client().keyboard_keys.len() > before,
            "tecla não chegou à janela X11: {:?}",
            h.client.client().keyboard_keys
        );
    }

    /// Fase 17 (ADR 0033): o clique com o botão esquerdo
    /// foca a janela sob o ponteiro no modelo — antes, o
    /// clique não mudava o foco do modelo e a tecla seguinte
    /// ia para a janela antes focada.
    #[test]
    fn pointer_click_focuses_window_under_cursor() {
        let mut h = Harness::new();
        h.pump_n(3);
        let (first, _) = focused_toplevel(&mut h, "org.example.First");
        let (second, _) = focused_toplevel(&mut h, "org.example.Second");
        // A segunda é a focada (a mais recente). Move-a para
        // a direita no modelo (geometria + novo commit, para
        // a posição da superfície acompanhar) — sem isto as
        // duas ocupariam a tela cheia e o clique não
        // distinguiria nada.
        let second_id = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Second"))
            .map(|(id, _, _)| id)
            .expect("janela da segunda superfície");
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .set_window_geometry(second_id, (1000, 0, 920, 1080)),
            "geometria da segunda janela não aplicada"
        );
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let qh = h.client.queue_handle();
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        second.attach(Some(&buffer), 0, 0);
        second.commit();
        h.pump_n(5);
        // Ponteiro sobre a primeira (geometria inicial
        // centralizada, buffer 800x600 em (360,207)). O botão do
        // MEIO (274) NÃO foca — era esse o código que o
        // `apply_input` exigia até à Fase 22 (ADR 0042), e o
        // teste antigo clicava com ele, escondendo o bug.
        h.state
            .apply_input(CompositorInputEvent::PointerMotion { x: 400.0, y: 250.0 });
        h.state.apply_input(CompositorInputEvent::PointerButton {
            button: crate::input::BTN_MIDDLE,
            state: PressState::Pressed,
        });
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(second_id),
            "o clique do meio focou a janela (regressão da Fase 23)"
        );
        // Clique esquerdo REAL (evdev BTN_LEFT = 272, o que o
        // libinput entrega): o foco do modelo volta para a
        // primeira janela.
        h.state.apply_input(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Pressed,
        });
        let first_id = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.First"))
            .map(|(id, _, _)| id)
            .expect("janela da primeira superfície");
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(first_id),
            "o clique não focou a janela sob o ponteiro"
        );
        // O foco de teclado do seat segue no próximo
        // `sync_focus`.
        h.state.sync_focus();
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &first))
                .unwrap_or(false),
            "o seat não seguiu o clique"
        );
    }

    /// Fase 18 (ADR 0035): reprodução do Ciclo 4 no nível do
    /// modelo — a janela focada morre SEM aviso do XWM (a
    /// superfície fica registrada mas desmapeada, como o
    /// Firefox às 03:38:22, quando o plano caiu de 19 para
    /// 18) e o foco de teclado tem de cair para o toplevel
    /// Wayland restante, NUNCA para uma subsuperfície nem
    /// para a superfície morta. Antes da correção, o
    /// `focused_window_surface` devolvia a superfície morta
    /// (o `window_ids` ainda a apontava) e as teclas se
    /// perdiam com `foco=true` até o shutdown.
    #[test]
    fn focus_falls_back_to_live_toplevel_when_focused_window_dies_silently() {
        use wayland_client::protocol::wl_subcompositor;
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot1, _) = focused_toplevel(&mut h, "org.example.Foot1");
        let (_foot2, _) = focused_toplevel(&mut h, "org.example.Foot2");
        // Subsuperfície do foot1 (como a borda 706x5 do foot
        // no Ciclo 4): comita o tempo todo e é a superfície
        // "mais recente" — o candidato errado.
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let subcompositor = h
            .client
            .bind::<wl_subcompositor::WlSubcompositor, ()>("wl_subcompositor", ());
        let child = compositor.create_surface(&qh, ());
        let subsurface = subcompositor.get_subsurface(&child, &foot1, &qh, ());
        subsurface.set_desync();
        subsurface.set_position(0, 0);
        let (child_buffer, _child_pool) = shm_buffer(&qh, &shm, 706, 5);
        child.attach(Some(&child_buffer), 0, 0);
        child.commit();
        h.pump_n(5);
        // A janela focada é a do foot2.
        let foot2_window = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Foot2"))
            .map(|(id, _, _)| id)
            .expect("janela foot2");
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(foot2_window),
            "o foco do modelo não está no foot2"
        );
        // A janela focada morre SEM aviso: desmapa a
        // superfície (o que o `buffer_destroyed` faz quando o
        // buffer morre) sem fechar a janela no modelo.
        let foot2_surface_id = h
            .surface_id_for_app("org.example.Foot2")
            .expect("superfície foot2");
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .unmap(foot2_surface_id),
            "desmapa do foot2 falhou"
        );
        // O foco resolvido é o toplevel do foot1 — nem a
        // superfície morta do foot2, nem a subsuperfície.
        let resolved = h
            .state
            .focused_window_surface()
            .expect("o foco devia cair para o foot1");
        assert!(
            same_surface(&resolved, &foot1),
            "o foco não caiu no toplevel do foot1"
        );
        // Envenenamento: a subsuperfície entra em `window_ids`
        // apontando para a janela do foot1 (o estado que a ADR
        // 0034 imaginava) — o resolvedor tem de ignorá-la.
        let foot1_window = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Foot1"))
            .map(|(id, _, _)| id)
            .expect("janela foot1");
        let child_server = h
            .state
            .surface_ids
            .keys()
            .find(|s| same_surface(s, &child))
            .expect("subsuperfície sem registro no servidor")
            .clone();
        h.state.window_ids.insert(child_server, foot1_window);
        let resolved = h
            .state
            .focused_window_surface()
            .expect("o foco devia cair para o foot1");
        assert!(
            same_surface(&resolved, &foot1),
            "o foco caiu na subsuperfície envenenada"
        );
        // O seat segue: o enter vai para o foot1 e a tecla
        // chega ao cliente dele (o que o Ciclo 4 não conseguiu
        // — o `stop` digitado nunca executou).
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot1))
                .unwrap_or(false),
            "o seat não focou o foot1"
        );
        let before = h.client.client().keyboard_keys.len();
        h.state.send_key(30, PressState::Pressed);
        h.state.send_key(30, PressState::Released);
        h.state.flush_clients();
        h.client.read_events();
        assert!(
            h.client.client().keyboard_keys.len() > before,
            "tecla não chegou ao foot1: {:?}",
            h.client.client().keyboard_keys
        );
    }

    /// Fase 18 (Ciclo 5, regressão do reparo): uma janela
    /// X11 focada no modelo ANTES da primeira apresentação
    /// não pode ter o foco roubado pelo reparo — a
    /// superfície dela ainda nem chegou (no Ciclo 5, o
    /// Firefox levou ~17 s entre a criação da janela X11 e
    /// o primeiro buffer, e o `refresh_keyboard_focus` sem
    /// portão refocou o modelo para o foot1; sem ponteiro
    /// funcional e sem ciclo de foco por tecla, a tecla no
    /// Firefox ficou sem caminho). Quando a superfície
    /// chega e apresenta o primeiro quadro, o seat segue
    /// para ela. E quando ela morre depois de ter
    /// apresentado (o caso do Ciclo 4), o reparo continua
    /// a disparar — o portão é `ever_presented` + a
    /// tolerância (`REPAIR_GRACE`) desde a última
    /// apresentação, não a ausência de superfície.
    #[test]
    fn x11_focus_before_first_present_keeps_model_focus() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        // Stand-in da superfície do Firefox: outro toplevel,
        // retirado do modelo (como no teste do popup).
        let (standin, _) = focused_toplevel(&mut h, "org.example.Standin");
        let server_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &standin))
            .expect("stand-in sem registro")
            .clone();
        h.state.window_ids.remove(&server_surface);
        h.state.toplevels.remove(&server_surface);
        let standin_model = h
            .state
            .surface_ids
            .remove(&server_surface)
            .expect("registro do stand-in");
        h.state
            .compositor_handle()
            .borrow_mut()
            .surfaces_mut()
            .destroy(standin_model);
        // Janela X11 criada e focada no modelo, sem
        // superfície registrada (o `open_window` foca a
        // janela nova — é o que acontece no `map_window_request`).
        let x11_model = h.state.compositor_handle().borrow_mut().open_window(
            Some("firefox-esr".to_string()),
            Some("Polvo test".to_string()),
            None,
        );
        let x11_window = X11Window::from(0x0042_0001u32);
        h.state.x11_windows.insert(x11_window, x11_model);
        // (Sem closure para o foco do modelo: ela capturaria
        // `&h` e conflitaria com os `&mut h` abaixo.)
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o foco do modelo não foi para a janela X11"
        );
        // O refresh NÃO rouba o foco do modelo: a janela
        // ainda está a chegar (sem superfície registrada).
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o reparo roubou o foco da janela X11 antes do primeiro quadro"
        );
        // O seat cai transitoriamente para o foot (única
        // superfície viva) — aceitável; o modelo fica no Firefox.
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot))
                .unwrap_or(false),
            "o seat não caiu para o foot durante a chegada da janela X11"
        );
        // A superfície chega e apresenta o primeiro quadro.
        h.state
            .register_x11_surface(server_surface.clone(), x11_model, "firefox-esr".to_string());
        let x11_surface_id = h
            .state
            .surface_ids
            .get(&server_surface)
            .copied()
            .expect("superfície X11 sem registro");
        assert!(
            h.state.compositor_handle().borrow_mut().surfaces_mut().map(
                x11_surface_id,
                1152,
                720,
                "HDMI-A-1"
            ),
            "primeiro mapa da superfície X11 falhou"
        );
        // A apresentação é antiga (200 s, além da tolerância
        // de 180 s): quando a superfície morrer abaixo, o
        // reparo tem de disparar — é o caso do Ciclo 4.
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented_at(x11_surface_id, Instant::now() - Duration::from_secs(200)),
            "marcação da apresentação da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s == &server_surface)
                .unwrap_or(false),
            "o seat não seguiu para a superfície X11 após o primeiro quadro"
        );
        // Morte silenciosa DEPOIS de ter apresentado: o
        // reparo continua a disparar (o caso do Ciclo 4).
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .unmap(x11_surface_id),
            "desmapa da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        let foot_window = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Foot"))
            .map(|(id, _, _)| id)
            .expect("janela foot");
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(foot_window),
            "o reparo não devolveu o foco ao foot após a morte da janela X11"
        );
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot))
                .unwrap_or(false),
            "o seat não voltou ao foot após a morte da janela X11"
        );
    }

    /// Fase 18 (Ciclo 5c, regressão da tolerância): o
    /// Firefox apresentou um quadro transitório às 05:52:05
    /// e ficou 129 s sem quadro (até 05:54:14, sob TCG); o
    /// reparo sem tolerância disparou aos 14 s (05:52:19)
    /// e roubou o foco antes do primeiro quadro estável.
    /// O reparo só pode disparar depois da tolerância
    /// (`REPAIR_GRACE` = 180 s) sem quadro: dentro dela, o
    /// foco do modelo fica na janela X11 (viva, só lenta);
    /// depois dela, o reparo dispara (morte silenciosa).
    #[test]
    fn x11_focus_repair_waits_grace_after_last_present() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        let (standin, _) = focused_toplevel(&mut h, "org.example.Standin");
        let server_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &standin))
            .expect("stand-in sem registro")
            .clone();
        h.state.window_ids.remove(&server_surface);
        h.state.toplevels.remove(&server_surface);
        let standin_model = h
            .state
            .surface_ids
            .remove(&server_surface)
            .expect("registro do stand-in");
        h.state
            .compositor_handle()
            .borrow_mut()
            .surfaces_mut()
            .destroy(standin_model);
        let x11_model = h.state.compositor_handle().borrow_mut().open_window(
            Some("firefox-esr".to_string()),
            Some("Polvo test".to_string()),
            None,
        );
        let x11_window = X11Window::from(0x0042_0001u32);
        h.state.x11_windows.insert(x11_window, x11_model);
        h.state
            .register_x11_surface(server_surface.clone(), x11_model, "firefox-esr".to_string());
        let x11_surface_id = h
            .state
            .surface_ids
            .get(&server_surface)
            .copied()
            .expect("superfície X11 sem registro");
        // Quadro transitório AGORA (dentro da tolerância):
        // mapa + apresentação.
        assert!(
            h.state.compositor_handle().borrow_mut().surfaces_mut().map(
                x11_surface_id,
                1152,
                720,
                "HDMI-A-1"
            ),
            "mapa da superfície X11 falhou"
        );
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented(x11_surface_id),
            "marcação da apresentação da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s == &server_surface)
                .unwrap_or(false),
            "o seat não seguiu para a superfície X11 após o quadro transitório"
        );
        // O quadro transitório some (o buffer é removido, o
        // próximo só chega minutos depois — o Ciclo 5c).
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .unmap(x11_surface_id),
            "desmapa da superfície X11 falhou"
        );
        // DENTRO da tolerância: o reparo NÃO dispara — o
        // foco do modelo fica na janela X11 (viva, só lenta).
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o reparo disparou dentro da tolerância (quadro transitório perdido)"
        );
        // DEPOIS da tolerância (apresentação envelhecida
        // para 200 s): o reparo dispara e o foco volta ao
        // foot — é a morte silenciosa do Ciclo 4.
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented_at(x11_surface_id, Instant::now() - Duration::from_secs(200)),
            "envelhecimento da apresentação falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        let foot_window = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Foot"))
            .map(|(id, _, _)| id)
            .expect("janela foot");
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(foot_window),
            "o reparo não disparou depois da tolerância"
        );
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot))
                .unwrap_or(false),
            "o seat não voltou ao foot depois da tolerância"
        );
    }

    /// Fase 19 (Ciclo 5d, ADR 0037 — seat grudento): o
    /// Firefox apresentou quadros regulares, mas o foco de
    /// teclado (seat) oscilava entre o Firefox e o foot1 a
    /// cada poucos segundos — quando o buffer do Firefox era
    /// consumido entre quadros, o `focused_window_surface`
    /// caía para o foot1 (única janela viva) e as teclas
    /// digitadas no intervalo iam para lá. O modelo ficava
    /// no Firefox (o reparo não disparava), mas o seat ia e
    /// voltava. O seat tem de ser grudento: enquanto a
    /// janela focada do modelo existe e não está morta (X11:
    /// apresentou e está sem quadro há mais que a tolerância
    /// do reparo), o foco fica na última superfície viva
    /// dela — mesmo sem buffer neste instante — e as teclas
    /// continuam a chegar ao cliente certo. Só quando a
    /// janela morre de verdade o seat cai para outra janela
    /// viva (o mesmo "morto vs. lento" do reparo, agora no
    /// seat).
    #[test]
    fn seat_stays_on_x11_window_between_frames() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        let (standin, _) = focused_toplevel(&mut h, "org.example.Standin");
        let server_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &standin))
            .expect("stand-in sem registro")
            .clone();
        h.state.window_ids.remove(&server_surface);
        h.state.toplevels.remove(&server_surface);
        let standin_model = h
            .state
            .surface_ids
            .remove(&server_surface)
            .expect("registro do stand-in");
        h.state
            .compositor_handle()
            .borrow_mut()
            .surfaces_mut()
            .destroy(standin_model);
        let x11_model = h.state.compositor_handle().borrow_mut().open_window(
            Some("firefox-esr".to_string()),
            Some("Polvo test".to_string()),
            None,
        );
        let x11_window = X11Window::from(0x0042_0001u32);
        h.state.x11_windows.insert(x11_window, x11_model);
        h.state
            .register_x11_surface(server_surface.clone(), x11_model, "firefox-esr".to_string());
        let x11_surface_id = h
            .state
            .surface_ids
            .get(&server_surface)
            .copied()
            .expect("superfície X11 sem registro");
        assert!(
            h.state.compositor_handle().borrow_mut().surfaces_mut().map(
                x11_surface_id,
                1152,
                720,
                "HDMI-A-1"
            ),
            "mapa da superfície X11 falhou"
        );
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented(x11_surface_id),
            "marcação da apresentação da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s == &server_surface)
                .unwrap_or(false),
            "o seat não seguiu para a superfície X11 após o primeiro quadro"
        );
        // O buffer é consumido entre quadros (o que o
        // `buffer_destroyed` faz quando o buffer morre): a
        // superfície desmapa, mas a janela continua viva e
        // focada no modelo — é o intervalo do Ciclo 5d.
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .unmap(x11_surface_id),
            "desmapa da superfície X11 falhou"
        );
        let foot_enters_before = h
            .client
            .client()
            .keyboard_enters
            .iter()
            .filter(|(_, s)| *s == foot)
            .count();
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        // O seat GRUDA na superfície X11 (sem buffer neste
        // instante): não cai para o foot1.
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s == &server_surface)
                .unwrap_or(false),
            "o seat oscilou para o foot durante o intervalo sem buffer"
        );
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o foco do modelo saiu da janela X11 durante o intervalo sem buffer"
        );
        assert_eq!(
            h.client
                .client()
                .keyboard_enters
                .iter()
                .filter(|(_, s)| *s == foot)
                .count(),
            foot_enters_before,
            "o seat mandou enter para o foot durante o intervalo sem buffer"
        );
        // A tecla digitada no intervalo chega ao cliente da
        // superfície X11 (o que o Ciclo 5d não conseguiu —
        // as teclas iam para o foot1).
        let keys_before = h.client.client().keyboard_keys.len();
        h.state.send_key(30, PressState::Pressed);
        h.state.send_key(30, PressState::Released);
        h.state.flush_clients();
        h.client.read_events();
        assert!(
            h.client.client().keyboard_keys.len() > keys_before,
            "tecla não chegou ao cliente durante o intervalo sem buffer: {:?}",
            h.client.client().keyboard_keys
        );
        // O próximo quadro chega (remapa): o seat continua
        // na superfície X11, sem churn de enter/leave.
        assert!(
            h.state.compositor_handle().borrow_mut().surfaces_mut().map(
                x11_surface_id,
                1152,
                720,
                "HDMI-A-1"
            ),
            "remapa da superfície X11 falhou"
        );
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented(x11_surface_id),
            "remarcação da apresentação da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s == &server_surface)
                .unwrap_or(false),
            "o seat saiu da superfície X11 após o próximo quadro"
        );
        // Morte de verdade: desmapa + apresentação
        // envelhecida para além da tolerância — aí sim o
        // grude expira, o seat cai para o foot e o modelo é
        // reparado (o caso do Ciclo 4, não o do 5d).
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .unmap(x11_surface_id),
            "desmapa final da superfície X11 falhou"
        );
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented_at(x11_surface_id, Instant::now() - Duration::from_secs(200)),
            "envelhecimento da apresentação falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        let foot_window = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Foot"))
            .map(|(id, _, _)| id)
            .expect("janela foot");
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(foot_window),
            "o reparo não devolveu o foco ao foot após a morte da janela X11"
        );
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot))
                .unwrap_or(false),
            "o seat não voltou ao foot após a morte da janela X11"
        );
    }

    /// Fase 18 (ADR 0035): a superfície de um popup X11
    /// (override-redirect — ex.: o dropdown da barra de
    /// endereço do Firefox) entra no modelo como Popup: vai
    /// para o `render_plan` e recebe commits, mas NUNCA entra
    /// em `window_ids` — não vira foco de teclado nem rouba o
    /// foco ao abrir. O XWayland real não existe neste host:
    /// o teste usa a superfície de um toplevel retirada do
    /// modelo como stand-in da superfície do popup.
    #[test]
    fn x11_popup_surface_registers_as_popup_without_focus() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        // Superfície "órfã": tira o toplevel do modelo — é o
        // stand-in da superfície do popup, que o servidor
        // nunca viu antes.
        let server_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &foot))
            .expect("toplevel sem registro")
            .clone();
        h.state.window_ids.remove(&server_surface);
        h.state.toplevels.remove(&server_surface);
        let model_id = h
            .state
            .surface_ids
            .remove(&server_surface)
            .expect("registro do toplevel");
        h.state
            .compositor_handle()
            .borrow_mut()
            .surfaces_mut()
            .destroy(model_id);
        // Registra como popup OR.
        let x11_window = X11Window::from(0x00c0ffeeu32);
        h.state.register_x11_popup_surface(
            server_surface.clone(),
            x11_window,
            "firefox-esr".to_string(),
        );
        // Papel Popup, fora do `window_ids`.
        let popup_id = h
            .state
            .surface_ids
            .get(&server_surface)
            .copied()
            .expect("popup sem registro");
        {
            let borrowed = h.state.compositor_handle();
            let borrowed = borrowed.borrow();
            let record = borrowed
                .surfaces()
                .get(popup_id)
                .expect("registro do popup");
            assert!(
                matches!(record.role, SurfaceRole::Popup { .. }),
                "papel errado: {:?}",
                record.role
            );
            assert_eq!(record.app_id.as_deref(), Some("firefox-esr"));
        }
        assert!(
            !h.state.window_ids.contains_key(&server_surface),
            "popup em window_ids — roubaria o foco"
        );
        // Mapeia com a geometria X11 e entra no plano.
        assert!(
            h.state.map_x11_popup_surface(x11_window, 100, 50, 400, 200),
            "mapa do popup falhou"
        );
        let plan = h.state.render_plan("HDMI-A-1");
        assert!(
            plan.iter().any(|item| same_surface(&item.surface, &foot)),
            "popup fora do plano de render: {} item(ns)",
            plan.len()
        );
        // O foco de teclado nunca vai para o popup: outro
        // toplevel focado resolve para ele mesmo, não para o
        // popup.
        let (other, _) = focused_toplevel(&mut h, "org.example.Other");
        let resolved = h
            .state
            .focused_window_surface()
            .expect("foco devia existir");
        assert!(same_surface(&resolved, &other), "o foco foi para o popup");
        h.state.refresh_keyboard_focus();
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &other))
                .unwrap_or(false),
            "o seat focou o popup"
        );
        // Remoção: sai do modelo e do plano.
        h.state.remove_x11_popup_surface(x11_window);
        assert!(
            !h.state.surface_ids.contains_key(&server_surface),
            "popup não saiu do modelo"
        );
        let plan = h.state.render_plan("HDMI-A-1");
        assert!(
            !plan.iter().any(|item| same_surface(&item.surface, &foot)),
            "popup não saiu do plano"
        );
    }

    #[test]
    fn keyboard_focus_follows_model_focus() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (a, _) = focused_toplevel(&mut h, "org.example.A");
        let (b, _) = focused_toplevel(&mut h, "org.example.B");
        // O segundo toplevel é o focado: o teclado entrou nele.
        assert!(
            h.client
                .client()
                .keyboard_enters
                .iter()
                .any(|(_, s)| *s == b),
            "sem enter no segundo toplevel"
        );
        // Focar o primeiro no modelo move o teclado (leave +
        // enter no mesmo objeto wl_keyboard do cliente).
        let window_a = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.A"))
            .map(|(id, _, _)| id)
            .expect("janela A");
        h.state
            .compositor_handle()
            .borrow_mut()
            .focus_window(window_a);
        h.state.refresh_keyboard_focus();
        h.pump_n(3);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &a))
                .unwrap_or(false),
            "o teclado não voltou ao primeiro toplevel"
        );
        assert!(
            h.client.client().keyboard_leaves >= 1,
            "sem leave ao trocar o foco"
        );
        assert!(
            h.client
                .client()
                .keyboard_enters
                .iter()
                .filter(|(_, s)| *s == a)
                .count()
                >= 1,
            "sem enter de volta no primeiro toplevel"
        );
    }

    #[test]
    fn popup_grab_focuses_popup_and_outside_click_dismisses() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let _pointer = seat.get_pointer(&qh, ());
        let (toplevel_surface, toplevel_xdg) = focused_toplevel(&mut h, "org.example.Popup");
        // Segundo cliente com toplevel próprio (o clique fora
        // do popup precisa ser de OUTRO cliente — o grab só
        // dispensa quando o foco muda de cliente).
        let b_idx = h.add_client();
        h.pump_n_extra(b_idx, 3);
        let compositor_b =
            h.extra[b_idx].bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm_b = h.extra[b_idx].bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg_b = h.extra[b_idx].bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let qh_b = h.extra[b_idx].queue_handle();
        let surface_b = compositor_b.create_surface(&qh_b, ());
        let xdg_surface_b = xdg_b.get_xdg_surface(&surface_b, &qh_b, ());
        let toplevel_b = xdg_surface_b.get_toplevel(&qh_b, ());
        toplevel_b.set_app_id("org.example.Outside".to_string());
        let (buffer_b, _pool_b) = shm_buffer(&qh_b, &shm_b, 800, 600);
        surface_b.attach(Some(&buffer_b), 0, 0);
        surface_b.commit();
        h.pump_n_extra(b_idx, 5);
        // O toplevel B é o focado agora: o foco volta para A
        // antes do popup (o grab parte do toplevel A).
        let window_a = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Popup"))
            .map(|(id, _, _)| id)
            .expect("janela A");
        h.state
            .compositor_handle()
            .borrow_mut()
            .focus_window(window_a);
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        // Popup filho do toplevel A, com positioner.
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = h
            .client
            .bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let popup_surface = compositor.create_surface(&qh, ());
        let popup_xdg_surface = xdg.get_xdg_surface(&popup_surface, &qh, ());
        let positioner = xdg.create_positioner(&qh, ());
        positioner.set_size(200, 100);
        positioner.set_anchor_rect(0, 0, 100, 30);
        positioner.set_anchor(xdg_positioner::Anchor::Bottom);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        let popup = popup_xdg_surface.get_popup(Some(&toplevel_xdg), &positioner, &qh, ());
        h.pump_n(3);
        // Grab ANTES do primeiro commit do popup (o protocolo
        // exige: depois de mapeado, o grab é inválido).
        let serial = h.client.client().keyboard_enters[0].0;
        popup.grab(&seat, serial);
        h.pump_n(3);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &popup_surface))
                .unwrap_or(false),
            "o grab não focou o popup"
        );
        assert!(
            h.client
                .client()
                .keyboard_enters
                .iter()
                .any(|(_, s)| *s == popup_surface),
            "sem enter do teclado no popup"
        );
        // Mapeia o popup e manda uma tecla: ela chega ao popup.
        let (popup_buffer, _popup_pool) = shm_buffer(&qh, &shm, 200, 100);
        popup_surface.attach(Some(&popup_buffer), 0, 0);
        popup_surface.commit();
        h.pump_n(3);
        h.state.send_key(30, PressState::Pressed);
        h.pump_n(2);
        assert!(
            h.client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 1),
            "a tecla não chegou ao popup"
        );
        // Clique fora do popup, numa área só da janela do
        // cliente B (outro cliente; A foi trazida para a
        // frente ao focar, então o ponto precisa estar fora
        // de A): dispensa o popup.
        h.state.send_pointer_motion(1195.0, 855.0);
        h.state.send_pointer_button(BTN_LEFT, PressState::Pressed);
        h.state.send_pointer_button(BTN_LEFT, PressState::Released);
        h.pump_n(3);
        assert_eq!(
            h.client.client().popup_dones,
            1,
            "o clique fora não dispensou o popup"
        );
        // Destrói o popup e sincroniza o foco: o teclado volta
        // ao toplevel A.
        popup.destroy();
        popup_xdg_surface.destroy();
        popup_surface.destroy();
        h.pump_n(3);
        h.state.sync_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &toplevel_surface))
                .unwrap_or(false),
            "o foco não voltou ao toplevel após o grab"
        );
    }

    #[test]
    fn clipboard_selection_reaches_focused_client_and_reads_back() {
        let mut h = Harness::new();
        h.pump_n(3);
        // Cliente A: toplevel focado, teclado, data device e
        // uma fonte "text/plain".
        let seat_a = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard_a = seat_a.get_keyboard(&qh, ());
        let (_surface_a, _) = focused_toplevel(&mut h, "org.example.Source");
        let manager_a = h
            .client
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let device_a = manager_a.get_data_device(&seat_a, &qh, ());
        let source = manager_a.create_data_source(&qh, ());
        source.offer("text/plain".to_string());
        let serial = h.client.client().keyboard_enters[0].0;
        device_a.set_selection(Some(&source), serial);
        h.pump_n(3);
        let selection = h.state.selection_info().expect("sem seleção registrada");
        assert!(selection.has_source);
        assert_eq!(selection.mime_types, vec!["text/plain".to_string()]);
        // Cliente B: toplevel próprio, teclado e data device.
        let b_idx = h.add_client();
        h.pump_n_extra(b_idx, 3);
        let seat_b = h.extra[b_idx].bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh_b = h.extra[b_idx].queue_handle();
        let _keyboard_b = seat_b.get_keyboard(&qh_b, ());
        let manager_b = h.extra[b_idx]
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let _device_b = manager_b.get_data_device(&seat_b, &qh_b, ());
        let compositor_b =
            h.extra[b_idx].bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm_b = h.extra[b_idx].bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg_b = h.extra[b_idx].bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let surface_b = compositor_b.create_surface(&qh_b, ());
        let xdg_surface_b = xdg_b.get_xdg_surface(&surface_b, &qh_b, ());
        let toplevel_b = xdg_surface_b.get_toplevel(&qh_b, ());
        toplevel_b.set_app_id("org.example.Target".to_string());
        let (buffer_b, _pool_b) = shm_buffer(&qh_b, &shm_b, 800, 600);
        surface_b.attach(Some(&buffer_b), 0, 0);
        surface_b.commit();
        h.pump_n_extra(b_idx, 5);
        // Focar B move a seleção para ele (o foco do teclado
        // leva a oferta junto — ver `focus_changed`).
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        h.pump_n_extra(b_idx, 3);
        assert_eq!(
            h.extra[b_idx].client().data_offers,
            vec![vec!["text/plain".to_string()]],
            "a oferta não chegou ao cliente focado"
        );
        assert_eq!(
            h.extra[b_idx].client().selection_offers,
            vec![true],
            "o evento selection não chegou"
        );
        // Ler o conteúdo: o destino pede, a fonte escreve "ola".
        let offer = h.extra[b_idx].client().data_offer_proxies[0].clone();
        let mut pipe_fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
        let read_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[0]) };
        let write_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[1]) };
        // Leitura não-bloqueante (o teste não pode travar se a
        // fonte não responder).
        unsafe {
            libc::fcntl(
                std::os::fd::AsFd::as_fd(&read_fd).as_raw_fd(),
                libc::F_SETFL,
                libc::O_NONBLOCK,
            );
        }
        offer.receive("text/plain".to_string(), write_fd.as_fd());
        let mut content = Vec::new();
        let mut buf = [0u8; 16];
        for _ in 0..20 {
            h.pump_n(2);
            h.pump_n_extra(b_idx, 2);
            let n = unsafe {
                libc::read(
                    std::os::fd::AsFd::as_fd(&read_fd).as_raw_fd(),
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n > 0 {
                content.extend_from_slice(&buf[..n as usize]);
            }
            if content == b"ola" {
                break;
            }
        }
        assert_eq!(content, b"ola", "o conteúdo do clipboard não chegou");
    }

    /// Um `XwmId` para os testes da ponte de seleção: o
    /// Smithay 0.7.0 não dá construtor público para o id (só
    /// o `X11Wm` o devolve, e não há XWayland neste host) —
    /// o id é só comparado e guardado (nunca
    /// desreferenciado), por isso o zero é um valor válido
    /// aqui.
    fn fake_xwm_id() -> XwmId {
        unsafe { std::mem::zeroed() }
    }

    #[test]
    fn xwayland_allow_selection_access_clipboard_only() {
        // Fase 21 (ADR 0040): o Clipboard é ponteado, o
        // Primary não. Sem a ponte, o padrão do Smithay é
        // `false` para tudo — o teste falha.
        let mut h = Harness::new();
        let xwm = fake_xwm_id();
        assert!(
            XwmHandler::allow_selection_access(&mut h.state, xwm, SelectionTarget::Clipboard),
            "o Clipboard do X11 devia ter acesso"
        );
        assert!(
            !XwmHandler::allow_selection_access(&mut h.state, xwm, SelectionTarget::Primary),
            "o Primary do X11 não é ponteado"
        );
    }

    #[test]
    fn x11_selection_is_offered_to_wayland_clients() {
        // Fase 21 (ADR 0040): o Ctrl+C no Firefox (X11) vira
        // oferta de seleção para o cliente Wayland focado.
        // Sem a ponte, o `new_selection` do XWM é no-op e
        // nenhuma oferta chega. A leitura dos bytes precisa
        // do XWayland real (só na VM): sem XWM neste host, o
        // `receive` recebe EOF — sem pânico e sem conteúdo
        // fingido.
        let mut h = Harness::new();
        h.pump_n(3);
        let seat_a = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard_a = seat_a.get_keyboard(&qh, ());
        let (_surface_a, _) = focused_toplevel(&mut h, "org.example.Source");
        let manager_a = h
            .client
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let _device_a = manager_a.get_data_device(&seat_a, &qh, ());
        // O data device tem de chegar ao servidor ANTES da
        // seleção (o `set_data_device_selection` só oferece
        // aos devices já registados — sem este pump, a oferta
        // não tem destinatário).
        h.pump_n(3);
        let xwm = fake_xwm_id();
        XwmHandler::new_selection(
            &mut h.state,
            xwm,
            SelectionTarget::Clipboard,
            vec![
                "text/plain".to_string(),
                "text/plain;charset=utf-8".to_string(),
            ],
        );
        h.pump_n(3);
        let selection = h.state.selection_info().expect("sem seleção registrada");
        assert!(selection.has_source);
        assert_eq!(
            selection.mime_types,
            vec![
                "text/plain".to_string(),
                "text/plain;charset=utf-8".to_string()
            ]
        );
        assert_eq!(
            h.client.client().data_offers,
            vec![vec![
                "text/plain".to_string(),
                "text/plain;charset=utf-8".to_string()
            ]],
            "a oferta do X11 não chegou ao cliente focado"
        );
        assert_eq!(
            h.client.client().selection_offers,
            vec![true],
            "o evento selection não chegou"
        );
        // Ler: sem XWM neste host, o fd é solto e o leitor
        // recebe EOF (0 bytes) — o que prova o fio até ao
        // `send_selection` do `SelectionHandler`.
        let offer = h.client.client().data_offer_proxies[0].clone();
        let mut pipe_fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
        let read_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[0]) };
        let write_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[1]) };
        unsafe {
            libc::fcntl(
                std::os::fd::AsFd::as_fd(&read_fd).as_raw_fd(),
                libc::F_SETFL,
                libc::O_NONBLOCK,
            );
        }
        offer.receive("text/plain".to_string(), write_fd.as_fd());
        h.pump_n(3);
        drop(write_fd);
        let mut buf = [0u8; 16];
        let n = unsafe {
            libc::read(
                std::os::fd::AsFd::as_fd(&read_fd).as_raw_fd(),
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
            )
        };
        assert_eq!(n, 0, "a leitura da seleção X11 sem XWM devia dar EOF");
    }

    #[test]
    fn x11_selection_cleared_withdraws_offer() {
        // Fase 21 (ADR 0040): o cliente X11 limpa a seleção
        // — a oferta some do cliente Wayland focado. Sem a
        // ponte, o `cleared_selection` é no-op e a oferta
        // fica.
        let mut h = Harness::new();
        h.pump_n(3);
        let seat_a = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard_a = seat_a.get_keyboard(&qh, ());
        let (_surface_a, _) = focused_toplevel(&mut h, "org.example.Source");
        let manager_a = h
            .client
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let _device_a = manager_a.get_data_device(&seat_a, &qh, ());
        // Ver o teste anterior: o device tem de chegar ao
        // servidor antes da seleção.
        h.pump_n(3);
        let xwm = fake_xwm_id();
        XwmHandler::new_selection(
            &mut h.state,
            xwm,
            SelectionTarget::Clipboard,
            vec!["text/plain".to_string()],
        );
        h.pump_n(3);
        assert_eq!(h.client.client().selection_offers, vec![true]);
        XwmHandler::cleared_selection(&mut h.state, xwm, SelectionTarget::Clipboard);
        h.pump_n(3);
        assert_eq!(
            h.client.client().selection_offers,
            vec![true, false],
            "a limpeza do X11 não retirou a oferta"
        );
        let selection = h.state.selection_info().expect("sem seleção registrada");
        assert!(!selection.has_source, "a seleção limpa ficou registada");
    }

    #[test]
    fn x11_selection_clear_ignored_after_wayland_takes_over() {
        // Fase 21 (ADR 0040): a corrida entre o
        // `set_selection` de um cliente Wayland e o aviso de
        // limpeza do X — a limpeza do X NÃO pode apagar a
        // seleção Wayland que já a substituiu.
        let mut h = Harness::new();
        h.pump_n(3);
        let seat_a = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard_a = seat_a.get_keyboard(&qh, ());
        let (_surface_a, _) = focused_toplevel(&mut h, "org.example.Source");
        let manager_a = h
            .client
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let device_a = manager_a.get_data_device(&seat_a, &qh, ());
        // Ver o teste anterior: o device tem de chegar ao
        // servidor antes da seleção.
        h.pump_n(3);
        let xwm = fake_xwm_id();
        XwmHandler::new_selection(
            &mut h.state,
            xwm,
            SelectionTarget::Clipboard,
            vec!["text/plain;charset=utf-8".to_string()],
        );
        h.pump_n(3);
        // O cliente Wayland define a sua seleção (a ponte
        // encaminha-a ao XWayland — ver o teste seguinte).
        let source = manager_a.create_data_source(&qh, ());
        source.offer("text/plain".to_string());
        let serial = h.client.client().keyboard_enters[0].0;
        device_a.set_selection(Some(&source), serial);
        h.pump_n(3);
        assert_eq!(
            h.state.selection_info().expect("sem seleção").mime_types,
            vec!["text/plain".to_string()]
        );
        // O aviso de limpeza do X chega atrasado: ignorado.
        XwmHandler::cleared_selection(&mut h.state, xwm, SelectionTarget::Clipboard);
        h.pump_n(3);
        let selection = h.state.selection_info().expect("sem seleção registrada");
        assert!(
            selection.has_source,
            "a limpeza do X apagou a seleção Wayland"
        );
        assert_eq!(selection.mime_types, vec!["text/plain".to_string()]);
        assert_eq!(
            h.state.xwayland_forwarded_selection,
            Some(vec!["text/plain".to_string()]),
            "o encaminhamento ao XWayland foi perdido"
        );
    }

    #[test]
    fn wayland_selection_is_forwarded_to_xwayland() {
        // Fase 21 (ADR 0040): a seleção de um cliente
        // Wayland é encaminhada ao XWayland (o registo
        // `xwayland_forwarded_selection` é o observável no
        // host — sem XWM real, o `xwm.new_selection` não tem
        // onde correr; a chamada real ao X é provada na VM).
        // Sem a ponte, nada é registado.
        let mut h = Harness::new();
        h.pump_n(3);
        let seat_a = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard_a = seat_a.get_keyboard(&qh, ());
        let (_surface_a, _) = focused_toplevel(&mut h, "org.example.Source");
        let manager_a = h
            .client
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let device_a = manager_a.get_data_device(&seat_a, &qh, ());
        let source = manager_a.create_data_source(&qh, ());
        source.offer("text/plain".to_string());
        let serial = h.client.client().keyboard_enters[0].0;
        device_a.set_selection(Some(&source), serial);
        h.pump_n(3);
        assert_eq!(
            h.state.xwayland_forwarded_selection,
            Some(vec!["text/plain".to_string()]),
            "a seleção Wayland não foi encaminhada ao XWayland"
        );
        // Limpar a seleção limpa o encaminhamento.
        device_a.set_selection(None, serial);
        h.pump_n(3);
        assert_eq!(
            h.state.xwayland_forwarded_selection, None,
            "a limpeza não limpou o encaminhamento"
        );
        let selection = h.state.selection_info().expect("sem seleção registrada");
        assert!(!selection.has_source);
    }

    #[test]
    fn xwm_send_selection_serves_wayland_selection() {
        // Fase 21 (ADR 0040): um cliente X11 lê a seleção
        // que o XWayland detém (porque um cliente Wayland a
        // definiu) — os bytes vêm da fonte Wayland ("ola", o
        // conteúdo de teste do `TestClient`). Sem a ponte, o
        // `send_selection` do XWM é o padrão do Smithay, que
        // dá `panic!`.
        let mut h = Harness::new();
        h.pump_n(3);
        let seat_a = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard_a = seat_a.get_keyboard(&qh, ());
        let (_surface_a, _) = focused_toplevel(&mut h, "org.example.Source");
        let manager_a = h
            .client
            .bind::<wl_data_device_manager::WlDataDeviceManager, ()>("wl_data_device_manager", ());
        let device_a = manager_a.get_data_device(&seat_a, &qh, ());
        let source = manager_a.create_data_source(&qh, ());
        source.offer("text/plain".to_string());
        let serial = h.client.client().keyboard_enters[0].0;
        device_a.set_selection(Some(&source), serial);
        h.pump_n(3);
        let mut pipe_fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
        let read_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[0]) };
        let write_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(pipe_fds[1]) };
        unsafe {
            libc::fcntl(
                std::os::fd::AsFd::as_fd(&read_fd).as_raw_fd(),
                libc::F_SETFL,
                libc::O_NONBLOCK,
            );
        }
        XwmHandler::send_selection(
            &mut h.state,
            fake_xwm_id(),
            SelectionTarget::Clipboard,
            "text/plain".to_string(),
            write_fd,
        );
        let mut content = Vec::new();
        let mut buf = [0u8; 16];
        for _ in 0..20 {
            h.pump_n(2);
            let n = unsafe {
                libc::read(
                    std::os::fd::AsFd::as_fd(&read_fd).as_raw_fd(),
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n > 0 {
                content.extend_from_slice(&buf[..n as usize]);
            }
            if content == b"ola" {
                break;
            }
        }
        assert_eq!(
            content, b"ola",
            "a seleção Wayland não chegou ao leitor X11"
        );
    }

    #[test]
    fn new_wayland_toplevel_takes_focus_from_sticky_x11_window() {
        // Fase 21 (ADR 0040 — Tarefa 2): replay do Ciclo 7
        // (11:30:21–28): o Firefox (X11, com o seat grudento
        // da Fase 19) perde o foco quando um toplevel Wayland
        // novo aparece — primeiro para o foot1 (o novo ainda
        // não apresentou: o salto transitório), depois para o
        // foot3 quando ele mapeia. Decisão: "janela nova toma
        // o foco" É o comportamento desejado de um WM normal
        // (é o que o Ciclo 7 provou com o focus-test) e o
        // grude vale só contra a oscilação por buffer (ADR
        // 0037) — estendê-lo às janelas novas quebrava o
        // fluxo lançar→digitar, do qual todos os ciclos
        // dependem. Este teste fixa a decisão: com o grude
        // estendido, o seat ficava no Firefox e o teste
        // falhava.
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        // Janela X11 (Firefox) no lugar do segundo toplevel
        // — o padrão do teste do seat grudento (Fase 19).
        let (standin, _) = focused_toplevel(&mut h, "org.example.Standin");
        let server_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &standin))
            .expect("stand-in sem registro")
            .clone();
        h.state.window_ids.remove(&server_surface);
        h.state.toplevels.remove(&server_surface);
        let standin_model = h
            .state
            .surface_ids
            .remove(&server_surface)
            .expect("registro do stand-in");
        h.state
            .compositor_handle()
            .borrow_mut()
            .surfaces_mut()
            .destroy(standin_model);
        let x11_model = h.state.compositor_handle().borrow_mut().open_window(
            Some("firefox-esr".to_string()),
            Some("Polvo test".to_string()),
            None,
        );
        let x11_window = X11Window::from(0x0042_0001u32);
        h.state.x11_windows.insert(x11_window, x11_model);
        h.state
            .register_x11_surface(server_surface.clone(), x11_model, "firefox-esr".to_string());
        let x11_surface_id = h
            .state
            .surface_ids
            .get(&server_surface)
            .copied()
            .expect("superfície X11 sem registro");
        assert!(
            h.state.compositor_handle().borrow_mut().surfaces_mut().map(
                x11_surface_id,
                1152,
                720,
                "HDMI-A-1"
            ),
            "mapa da superfície X11 falhou"
        );
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented(x11_surface_id),
            "marcação da apresentação da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s == &server_surface)
                .unwrap_or(false),
            "o seat não seguiu para a superfície X11"
        );
        assert_eq!(
            h.state.sticky_focus,
            Some((x11_model, server_surface.clone())),
            "o grude não foi registado na janela X11"
        );
        // Toplevel Wayland novo SEM buffer ainda (o foot3 a
        // chegar): o modelo já foca nele, mas sem superfície
        // viva o seat cai para a janela viva (o foot1) — o
        // salto transitório do Ciclo 7 (11:30:21).
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = h
            .client
            .bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let surface3 = compositor.create_surface(&qh, ());
        let xdg_surface3 = xdg.get_xdg_surface(&surface3, &qh, ());
        let toplevel3 = xdg_surface3.get_toplevel(&qh, ());
        toplevel3.set_app_id("org.example.Foot3".to_string());
        h.pump_n(5);
        let foot3_window = h
            .windows()
            .into_iter()
            .find(|(_, app, _)| app.as_deref() == Some("org.example.Foot3"))
            .map(|(id, _, _)| id)
            .expect("janela foot3");
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(foot3_window),
            "o modelo não focou o toplevel novo"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot))
                .unwrap_or(false),
            "o salto transitório não caiu no foot (janela viva)"
        );
        // O foot3 mapeia (primeiro buffer): o seat segue
        // para ele — a janela nova toma o foco.
        let (buffer3, _pool3) = shm_buffer(&qh, &shm, 800, 600);
        surface3.attach(Some(&buffer3), 0, 0);
        surface3.commit();
        h.pump_n(5);
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &surface3))
                .unwrap_or(false),
            "o seat não seguiu para o toplevel novo mapeado (o grude segurou-o no Firefox?)"
        );
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(foot3_window),
            "o foco do modelo saiu do toplevel novo"
        );
    }

    #[test]
    fn x11_window_arrival_focus_passes_through_lowest_id_live_window() {
        // Fase 22 (ADR 0041): replay do Ciclo 8 (01:55:18–21,
        // `docs/evidence/fase21/c8/fat/f21-comp.log` linhas
        // 1709–1737): foot1 e foot2 vivos, seat no foot2; a
        // janela X11 do Firefox mapeia (`map_window_request` →
        // `open_window` — o modelo foca-a logo) mas a
        // superfície associada ainda não tem buffer (commit
        // `buffer=nada`); no refresh seguinte o seat cai no
        // foot1 (a janela viva de menor id) e só no primeiro
        // quadro (`buffer=novo 1152x720 mapeou=true`, 3 s
        // depois sob TCG) segue para o Firefox. Não é bug:
        // são duas decisões deliberadas a compor-se — o
        // modelo foca a janela nova no mapa (ADR 0040) e o
        // fallback do `focused_window_surface` é a próxima
        // janela viva (ADR 0035) — e o grude (ADR 0037) não
        // se aplica: o foot2 é Wayland e ainda não há grude
        // X11 registado. Este teste fixa o comportamento: o
        // salto intermédio é esperado, o estado final é o
        // certo, e nenhuma tecla se perde (nada foi digitado
        // no intervalo nos Ciclos 7 e 8).
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let (foot, _) = focused_toplevel(&mut h, "org.example.Foot");
        let (foot2, _) = focused_toplevel(&mut h, "org.example.Foot2");
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot2))
                .unwrap_or(false),
            "o seat não estava no foot2 antes da chegada do X11"
        );
        // Janela X11 (Firefox) no lugar do terceiro toplevel
        // — o padrão do teste do seat grudento (Fase 19) e do
        // teste da ADR 0040: um stand-in Wayland cuja
        // superfície vira a superfície X11. A diferença para
        // a ADR 0040: aqui a superfície chega SEM buffer (o
        // Firefox do Ciclo 8 só apresentou o primeiro quadro
        // 3 s depois do mapa).
        let (standin, _) = focused_toplevel(&mut h, "org.example.Standin");
        let server_surface = h
            .state
            .window_ids
            .keys()
            .find(|s| same_surface(s, &standin))
            .expect("stand-in sem registro")
            .clone();
        h.state.window_ids.remove(&server_surface);
        h.state.toplevels.remove(&server_surface);
        let standin_model = h
            .state
            .surface_ids
            .remove(&server_surface)
            .expect("registro do stand-in");
        h.state
            .compositor_handle()
            .borrow_mut()
            .surfaces_mut()
            .destroy(standin_model);
        let x11_model = h.state.compositor_handle().borrow_mut().open_window(
            Some("firefox-esr".to_string()),
            Some("Polvo test".to_string()),
            None,
        );
        let x11_window = X11Window::from(0x0042_0001u32);
        h.state.x11_windows.insert(x11_window, x11_model);
        h.state
            .register_x11_surface(server_surface.clone(), x11_model, "firefox-esr".to_string());
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o modelo não focou a janela X11 no mapa"
        );
        assert_eq!(
            h.state.sticky_focus, None,
            "não devia haver grude antes do primeiro quadro X11"
        );
        // O mapa sem buffer: o seat cai no foot1 (a janela
        // viva de menor id), não fica no foot2 — o salto
        // transitório do Ciclo 8 (01:55:18).
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| same_surface(s, &foot))
                .unwrap_or(false),
            "o salto transitório não caiu no foot1 (janela viva de menor id)"
        );
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o foco do modelo saiu da janela X11 durante o salto transitório"
        );
        // Primeiro quadro do Firefox: o seat segue para ele —
        // a janela nova toma o foco (01:55:21).
        let x11_surface_id = h
            .state
            .surface_ids
            .get(&server_surface)
            .copied()
            .expect("superfície X11 sem registro");
        assert!(
            h.state.compositor_handle().borrow_mut().surfaces_mut().map(
                x11_surface_id,
                1152,
                720,
                "HDMI-A-1"
            ),
            "mapa da superfície X11 falhou"
        );
        assert!(
            h.state
                .compositor_handle()
                .borrow_mut()
                .surfaces_mut()
                .mark_presented(x11_surface_id),
            "marcação da apresentação da superfície X11 falhou"
        );
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        assert!(
            h.state
                .keyboard_focus_surface()
                .as_ref()
                .map(|s| s.id().protocol_id() == server_surface.id().protocol_id())
                .unwrap_or(false),
            "o seat não seguiu para a janela X11 no primeiro quadro"
        );
        assert_eq!(
            h.state
                .compositor_handle()
                .borrow()
                .windows()
                .focused()
                .map(|w| w.id),
            Some(x11_model),
            "o foco do modelo saiu da janela X11 no primeiro quadro"
        );
    }

    /// Fase 28: o cursor software existe desde o primeiro
    /// quadro (sem cliente nenhum), segue o ponteiro e só
    /// aparece na saída primária. Antes nenhum cursor era
    /// renderizado ("nem o cursor do mouse aparece").
    #[test]
    fn cursor_elements_follow_pointer_on_primary_output() {
        use smithay::backend::renderer::element::Element;
        let mut h = Harness::new();
        // Sem movimento ainda, nenhum cursor: o ponteiro nasce
        // em (0,0) e desenhá-lo punha um pixel claro no canto
        // do painel (defeito da etapa visual 2).
        assert!(h.state.cursor_elements("HDMI-A-1").is_empty());
        assert!(h.state.cursor_elements("DP-1").is_empty());
        h.state
            .apply_input(CompositorInputEvent::PointerMotion { x: 100.0, y: 50.0 });
        let elements = h.state.cursor_elements("HDMI-A-1");
        assert_eq!(elements.len(), 2, "miolo + contorno");
        let geometries: Vec<_> = elements
            .iter()
            .map(|e| e.geometry(smithay::utils::Scale::from(1.0)))
            .collect();
        // Frente→fundo: miolo claro (deslocado) na frente do
        // contorno, ambos na posição do ponteiro.
        assert_eq!((geometries[0].loc.x, geometries[0].loc.y), (102, 52));
        assert_eq!((geometries[1].loc.x, geometries[1].loc.y), (100, 50));
        assert_eq!((geometries[1].size.w, geometries[1].size.h), CURSOR_SIZE);
    }

    #[test]
    fn render_plan_orders_surfaces_and_hit_test_respects_stacking() {
        let mut h = Harness::new();
        h.pump_n(3);
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = h
            .client
            .bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let output = h.client.bind::<wl_output::WlOutput, ()>("wl_output", ());
        let layer_shell = h
            .client
            .bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()>("zwlr_layer_shell_v1", ());
        let qh = h.client.queue_handle();
        // Toplevel 800x600 (geometria flutuante inicial
        // centralizada na área útil: (384, 242)).
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id("org.example.Plan".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        // Painel Top, 1920x32, ancorado no topo.
        let panel_surface = compositor.create_surface(&qh, ());
        let layer_surface = layer_shell.get_layer_surface(
            &panel_surface,
            Some(&output),
            zwlr_layer_shell_v1::Layer::Top,
            "panel".to_string(),
            &qh,
            (),
        );
        layer_surface.set_size(1920, 32);
        layer_surface.set_anchor(
            zwlr_layer_surface_v1::Anchor::Top
                | zwlr_layer_surface_v1::Anchor::Left
                | zwlr_layer_surface_v1::Anchor::Right,
        );
        layer_surface.set_exclusive_zone(32);
        let (panel_buffer, _panel_pool) = shm_buffer(&qh, &shm, 1920, 32);
        panel_surface.attach(Some(&panel_buffer), 0, 0);
        panel_surface.commit();
        h.pump_n(5);
        let plan = h.state.render_plan("HDMI-A-1");
        assert_eq!(plan.len(), 2, "plano: {plan:?}");
        // O toplevel fica abaixo do painel (Top).
        assert!(same_surface(&plan[0].surface, &surface));
        assert!(same_surface(&plan[1].surface, &panel_surface));
        assert_eq!((plan[0].location.x, plan[0].location.y), (384.0, 242.0));
        assert_eq!((plan[1].location.x, plan[1].location.y), (0.0, 0.0));
        // Hit-test: no painel (y < 32), a superfície é o painel;
        // abaixo dele, o toplevel.
        assert!(
            h.state
                .surface_at(100.0, 10.0)
                .map(|(s, _)| same_surface(&s, &panel_surface))
                .unwrap_or(false),
            "hit-test no painel falhou"
        );
        assert!(
            h.state
                .surface_at(400.0, 250.0)
                .map(|(s, _)| same_surface(&s, &surface))
                .unwrap_or(false),
            "hit-test no toplevel falhou"
        );
        assert_eq!(h.state.surface_at(1900.0, 1000.0), None);
    }

    #[test]
    fn frame_stats_start_zero_with_path_and_stay_zero_without_gpu() {
        let mut h = Harness::new();
        // O arquivo de estado tem caminho desde a criação (o
        // `$XDG_RUNTIME_DIR` do teste, ou o `/tmp` sem ele).
        assert!(h.state.frame_stats_path().is_some());
        let stats = h.state.frame_stats();
        assert_eq!(stats, FrameStats::default());
        assert_eq!(stats.queued, 0);
        assert_eq!(stats.presented, 0);
        assert_eq!(stats.vblanks, 0);
        // Sem GPU, nenhum quadro é apresentado e o contador
        // não se move (o `write_frame_stats` não é chamado
        // sem quadro — nada é escrito no disco pelo teste).
        assert_eq!(h.state.present_frames(), 0);
        assert_eq!(h.state.frame_stats(), FrameStats::default());
        // VBlank de CRTC desconhecido não conta nada.
        h.state.on_vblank(drm::control::crtc::Handle::from(
            std::num::NonZeroU32::new(999).expect("999 != 0"),
        ));
        assert_eq!(h.state.frame_stats(), FrameStats::default());
    }

    #[test]
    fn session_pause_suspends_frames_and_resume_forces_full_damage() {
        let mut h = Harness::new();
        assert!(h.state.session_active());
        assert_eq!(h.state.session_events(), 0);
        assert_eq!(h.state.present_frames(), 0);
        // Pausar de novo não conta evento novo (idempotente).
        h.state.set_session_active(false);
        assert!(!h.state.session_active());
        assert_eq!(h.state.session_events(), 1);
        h.state.set_session_active(false);
        assert_eq!(h.state.session_events(), 1);
        assert_eq!(h.state.present_frames(), 0);
        // Retomar conta o evento; sem GPU, nada é apresentado,
        // mas o estado volta a ativo.
        h.state.set_session_active(true);
        assert!(h.state.session_active());
        assert_eq!(h.state.session_events(), 2);
        // VBlank de CRTC desconhecido não faz nada (não pânico).
        h.state.on_vblank(drm::control::crtc::Handle::from(
            std::num::NonZeroU32::new(999).expect("999 != 0"),
        ));
    }
}
