//! Operações de janela do servidor: layout flutuante, snap,
//! maximizar/tela cheia/minimizar, fechar, atalhos e o
//! início do grab de mover/redimensionar.
//!
//! É a cola entre o modelo puro (`window.rs`/`layout.rs`/
//! `shortcuts.rs`) e o protocolo: aplicar geometria no
//! modelo, mover a superfície, mandar `configure` ao
//! cliente xdg (tamanho + estados Activated/Maximized/
//! Fullscreen/Tiled/Suspended) ou `configure` à janela X11,
//! marcar dano e manter o foco coerente. Vive fora do
//! `server.rs` para ele não crescer — lá fica só o wiring
//! dos handlers.
//!
//! Foco (ADRs 0033–0042, sem regressão): este módulo nunca
//! mexe direto no seat de teclado — ele muda o foco do
//! MODELO (`Compositor::focus_window`) e o
//! `refresh_keyboard_focus`/`sync_focus` do servidor faz o
//! seat seguir, com o seat grudento X11 intacto. Minimizar
//! ou fechar a focada passa o foco do modelo à próxima
//! focável (MRU, sem minimizadas) já no modelo; o seat
//! acompanha no tick seguinte (ou de imediato, quando a
//! ação vem de atalho — `handle_key` sincroniza no fim).

use smithay::input::pointer::Focus;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationProtocolMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::{wl_output, wl_seat, wl_surface};
use smithay::utils::{Point, Rectangle, Serial, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{SurfaceCachedState, ToplevelSurface};
use smithay::xwayland::xwm::{X11Surface, X11Window};

use crate::decoration::DecorationMode;
use crate::grab::WaylandMoveResizeGrab;
use crate::input::{
    CompositorInputEvent, PressState, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHTALT, KEY_RIGHTMETA,
};
use crate::layout::{self, Edges, Rect};
use crate::server::ServerState;
use crate::shortcuts::{ShortcutAction, ShortcutMap};
use crate::window::Placement;

/// Resultado de uma tecla tratada pelo compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOutcome {
    /// Não é atalho: entregar ao cliente focado.
    Forward,
    /// Atalho do compositor: consumida, não entregar.
    Consumed,
    /// Atalho de saída: encerrar a sessão.
    Exit,
}

/// Estado de uma troca de janela em curso (Alt+Tab com o Alt
/// ainda pressionado): a ordem é fotografada no primeiro
/// Tab e cada Tab seguinte anda nela, sem reordenar a MRU
/// no meio — soltar o Alt encerra e a janela escolhida vira
/// a mais recente. É o comportamento do GNOME.
#[derive(Debug, Clone)]
pub(crate) struct AltTabState {
    /// Janelas candidatas (MRU no início, só workspace
    /// focado), na ordem de visita.
    order: Vec<u64>,
    /// Índice da janela atualmente escolhida em `order`.
    index: usize,
}

impl ServerState {
    /// Aplica a config do usuário: atalhos resolvidos (com
    /// aviso no log para inválido/duplicado), altura do
    /// painel para a área útil do layout e animações
    /// ligadas/desligadas (ADR 0051).
    pub fn set_config(&mut self, config: &polvo_config::Config) {
        let (map, warnings) = ShortcutMap::from_config(&config.shortcuts);
        for warning in warnings {
            log::warn!("config: {warning}");
        }
        log::info!("atalhos: {} ligados", map.len());
        self.shortcuts = map;
        self.compositor
            .borrow_mut()
            .set_panel_height(config.panel_height as i32);
        self.set_animations_enabled(config.animations);
        self.set_lock_config(&config.lock);
        self.visual_light = config.theme == "light";
    }

    /// Tamanho lógico da saída da janela (ou da primária, ou
    /// 1920×1080 sem saída conhecida — o mesmo fallback do
    /// resto do servidor).
    pub(crate) fn output_size_for_window(&self, window_id: u64) -> (i32, i32) {
        let borrowed = self.compositor.borrow();
        let output_name = borrowed
            .windows()
            .get(window_id)
            .and_then(|w| borrowed.workspaces().get(w.workspace_id))
            .map(|ws| ws.output.clone())
            .or_else(|| borrowed.outputs().primary().map(|o| o.name.clone()));
        output_name
            .and_then(|name| borrowed.outputs().get(&name).map(|o| o.logical_size()))
            .map(|(w, h)| (w as i32, h as i32))
            .unwrap_or((1920, 1080))
    }

    /// Área útil (saída menos painel) da janela.
    fn work_area_for_window(&self, window_id: u64) -> Rect {
        let panel = self.compositor.borrow().panel_height();
        layout::work_area(self.output_size_for_window(window_id), panel)
    }

    /// A janela está visível? (workspace ativo da saída dela
    /// e não minimizada). É o filtro do plano de render e do
    /// hit-test: janela de outro workspace ou minimizada não
    /// desenha nem recebe clique.
    pub(crate) fn window_visible(&self, window_id: u64) -> bool {
        let borrowed = self.compositor.borrow();
        let Some(window) = borrowed.windows().get(window_id) else {
            return false;
        };
        if window.minimized {
            return false;
        }
        match borrowed.workspaces().get(window.workspace_id) {
            Some(ws) => borrowed
                .workspaces()
                .active_on(&ws.output)
                .is_some_and(|active| active.id == ws.id),
            None => true,
        }
    }

    /// `wl_surface` da janela do modelo, se houver.
    fn wl_surface_for_window(&self, window_id: u64) -> Option<wl_surface::WlSurface> {
        self.window_ids
            .iter()
            .find(|(_, wid)| **wid == window_id)
            .map(|(s, _)| s.clone())
    }

    /// Manda o `configure` xdg da janela com o tamanho da
    /// geometria do modelo e os estados do placement/foco.
    /// Só envia se algo mudou (`send_pending_configure`) —
    /// mover sem redimensionar não gera configure.
    pub(crate) fn configure_toplevel(&self, window_id: u64) {
        let Some(wl_surface) = self.wl_surface_for_window(window_id) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get(&wl_surface) else {
            return;
        };
        let (geometry, placement, minimized, focused) = {
            let borrowed = self.compositor.borrow();
            let Some(window) = borrowed.windows().get(window_id) else {
                return;
            };
            (
                window.geometry,
                window.placement,
                window.minimized,
                window.focused,
            )
        };
        let work = self.work_area_for_window(window_id);
        let visible = self.window_visible(window_id);
        // Com SSD a geometria do modelo é o quadro externo:
        // o cliente recebe o tamanho do CONTEÚDO (quadro
        // menos a barra) e o modo negociado vai no mesmo
        // configure. Sem objeto de decoração, modo `None`.
        let bar = self.titlebar_height(window_id);
        let decoration_mode = self.decoration_mode(&wl_surface).map(|mode| match mode {
            DecorationMode::ServerSide => DecorationProtocolMode::ServerSide,
            DecorationMode::ClientSide => DecorationProtocolMode::ClientSide,
        });
        toplevel.with_pending_state(|state| {
            state.size = Some(Size::from((geometry.2.max(0), (geometry.3 - bar).max(0))));
            state.bounds = Some(Size::from((work.2.max(0), (work.3 - bar).max(0))));
            state.decoration_mode = decoration_mode;
            // Capacidades que o compositor de fato honra
            // (botões da decoração do cliente dependem disto).
            state
                .capabilities
                .set(xdg_toplevel::WmCapabilities::Maximize);
            state
                .capabilities
                .set(xdg_toplevel::WmCapabilities::Fullscreen);
            state
                .capabilities
                .set(xdg_toplevel::WmCapabilities::Minimize);
            let set = |state: &mut smithay::wayland::shell::xdg::ToplevelState,
                       flag: xdg_toplevel::State,
                       on: bool| {
                if on {
                    state.states.set(flag);
                } else {
                    state.states.unset(flag);
                }
            };
            set(state, xdg_toplevel::State::Activated, focused && visible);
            set(
                state,
                xdg_toplevel::State::Maximized,
                placement == Placement::Maximized,
            );
            set(
                state,
                xdg_toplevel::State::Fullscreen,
                placement == Placement::Fullscreen,
            );
            set(
                state,
                xdg_toplevel::State::TiledLeft,
                placement == Placement::SnappedLeft,
            );
            set(
                state,
                xdg_toplevel::State::TiledRight,
                placement == Placement::SnappedRight,
            );
            set(state, xdg_toplevel::State::Suspended, minimized || !visible);
        });
        toplevel.send_pending_configure();
    }

    /// Reconfigura todos os toplevels (estados Activated/
    /// Suspended mudaram com foco/workspace). Só envia
    /// configure a quem mudou.
    pub(crate) fn sync_toplevel_states(&self) {
        let window_ids: Vec<u64> = self.window_ids.values().copied().collect();
        for window_id in window_ids {
            self.configure_toplevel(window_id);
        }
    }

    /// Aplica uma geometria à janela: modelo, posição da
    /// superfície (com dano na área antiga e na nova) e
    /// `configure` ao cliente (xdg ou X11).
    pub(crate) fn apply_window_geometry(&mut self, window_id: u64, rect: Rect) {
        let surface_id = self
            .wl_surface_for_window(window_id)
            .and_then(|s| self.surface_ids.get(&s).copied());
        if let Some(id) = surface_id {
            self.damage_surface(id);
        }
        self.damage_window_frame(window_id);
        self.compositor
            .borrow_mut()
            .set_window_geometry(window_id, rect);
        if let Some(id) = surface_id {
            // SSD: abaixo da barra. CSD: margem de sombra
            // para fora do quadro.
            let (ox, oy) = self.surface_offset(window_id);
            self.compositor
                .borrow_mut()
                .surfaces_mut()
                .set_position(id, rect.0 + ox, rect.1 + oy);
            self.damage_surface(id);
        }
        self.damage_window_frame(window_id);
        // Cliente X11: o X reposiciona de verdade.
        if let Some(x11) = self.x11_surface_for_window(window_id) {
            let xrect = Rectangle::new(Point::from((rect.0, rect.1)), Size::from((rect.2, rect.3)));
            if let Err(e) = x11.configure(Some(xrect)) {
                log::warn!("xwayland: configure da geometria recusado ({e})");
            }
        }
        self.configure_toplevel(window_id);
    }

    /// A `X11Surface` mapeada da janela do modelo, se for X11.
    fn x11_surface_for_window(&self, window_id: u64) -> Option<X11Surface> {
        let x11_window = self
            .x11_windows
            .iter()
            .find(|(_, wid)| **wid == window_id)
            .map(|(x, _)| *x)?;
        self.x11_surfaces.get(&x11_window).cloned()
    }

    /// Define o placement da janela e aplica a geometria
    /// dele. Flutuante volta à geometria guardada (ou à
    /// atual presa à área útil, sem guardada). Restaurar
    /// também desminimiza. `false` sem janela.
    pub fn set_window_placement(&mut self, window_id: u64, placement: Placement) -> bool {
        let Some(window) = self.compositor.borrow().windows().get(window_id).cloned() else {
            return false;
        };
        let work = self.work_area_for_window(window_id);
        let output = self.output_size_for_window(window_id);
        let rect = match layout::placement_geometry(placement, work, output) {
            Some(rect) => rect,
            None => {
                layout::clamp_position(window.restore_geometry.unwrap_or(window.geometry), work)
            }
        };
        // Animação de geometria (ADR 0051): parte do quadro
        // visual corrente (incl. o meio de outra animação)
        // para o quadro final. Tela cheia é imediata (a
        // barra SSD some nela; animar mostraria a barra
        // sumindo no meio) e placement igual ao atual não
        // anima. O modelo e o `configure` mudam já; só o
        // desenho interpola.
        let now = std::time::Instant::now();
        let from_visual = self.window_visual_at(window_id, now);
        if window.minimized {
            self.compositor
                .borrow_mut()
                .set_window_minimized(window_id, false);
        }
        self.compositor
            .borrow_mut()
            .set_window_placement(window_id, placement);
        self.apply_window_geometry(window_id, rect);
        if placement == Placement::Fullscreen {
            self.animations.cancel_window(window_id);
        } else if rect != window.geometry || window.minimized {
            if let Some(from) = from_visual {
                self.animations.start_geometry(window_id, from, now);
            }
        }
        // Estados X11 acompanham (maximizado/tela cheia no
        // _NET_WM_STATE que o cliente lê).
        if let Some(x11) = self.x11_surface_for_window(window_id) {
            let _ = x11.set_maximized(placement == Placement::Maximized);
            let _ = x11.set_fullscreen(placement == Placement::Fullscreen);
        }
        log::debug!("janela {window_id}: placement {placement:?} geometria {rect:?}");
        true
    }

    /// Maximiza ou restaura (o botão maximizar do cliente e
    /// o Super+Up quando já maximizada não faz nada — quem
    /// restaura é o Super+Down; aqui o toggle serve ao
    /// pedido explícito do cliente).
    pub fn toggle_maximize(&mut self, window_id: u64) -> bool {
        let placement = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.placement);
        match placement {
            Some(Placement::Maximized) => self.set_window_placement(window_id, Placement::Floating),
            Some(_) => self.set_window_placement(window_id, Placement::Maximized),
            None => false,
        }
    }

    /// Minimiza a janela: some da tela, o foco do modelo vai
    /// para a próxima focável e o cliente recebe o estado
    /// Suspended. `false` sem janela.
    pub fn minimize_window(&mut self, window_id: u64) -> bool {
        match self.compositor.borrow().windows().get(window_id) {
            None => return false,
            // Já minimizada: nada a fazer (nem reanimar).
            Some(window) if window.minimized => return true,
            Some(_) => {}
        }
        if let Some(id) = self
            .wl_surface_for_window(window_id)
            .and_then(|s| self.surface_ids.get(&s).copied())
        {
            self.damage_surface(id);
        }
        self.damage_window_frame(window_id);
        self.compositor
            .borrow_mut()
            .set_window_minimized(window_id, true);
        // O modelo minimiza já (foco/estados imediatos); o
        // desenho encolhe e some (ADR 0051) — o plano mantém
        // a janela enquanto a animação dura.
        if let Some(frame) = self.window_frame(window_id) {
            self.animations
                .start_minimize(window_id, frame, std::time::Instant::now());
        }
        self.configure_toplevel(window_id);
        self.sync_toplevel_states();
        log::debug!("janela {window_id}: minimizada");
        true
    }

    /// Restaura uma minimizada e foca-a (Alt+Tab, dock).
    pub fn restore_window(&mut self, window_id: u64) -> bool {
        let Some(was_minimized) = self
            .compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.minimized)
        else {
            return false;
        };
        // focus_window desminimiza e traz para a frente.
        self.compositor.borrow_mut().focus_window(window_id);
        if was_minimized {
            if let Some(frame) = self.window_frame(window_id) {
                self.animations
                    .start_restore(window_id, frame, std::time::Instant::now());
            }
        }
        self.damage_window_frame(window_id);
        if let Some(id) = self
            .wl_surface_for_window(window_id)
            .and_then(|s| self.surface_ids.get(&s).copied())
        {
            self.damage_surface(id);
        }
        self.configure_toplevel(window_id);
        true
    }

    /// Pede o fecho da janela ao cliente (Alt+F4, shell):
    /// `xdg_toplevel.close` ou fechar a janela X11. A janela
    /// só sai do modelo quando o cliente a destrói; sem
    /// cliente conhecido (janela só do modelo), fecha o
    /// modelo direto. `false` sem janela.
    pub fn close_window(&mut self, window_id: u64) -> bool {
        if self.compositor.borrow().windows().get(window_id).is_none() {
            return false;
        }
        if let Some(wl_surface) = self.wl_surface_for_window(window_id) {
            if let Some(toplevel) = self.toplevels.get(&wl_surface) {
                toplevel.send_close();
                log::debug!("janela {window_id}: close pedido ao cliente xdg");
                return true;
            }
        }
        if let Some(x11) = self.x11_surface_for_window(window_id) {
            match x11.close() {
                Ok(()) => {
                    log::debug!("janela {window_id}: close pedido ao cliente X11");
                    return true;
                }
                Err(e) => log::warn!("xwayland: close recusado ({e})"),
            }
        }
        // Sem cliente conhecido: fecha o modelo direto, com
        // o fantasma de fecho como nos outros caminhos.
        self.capture_close_ghost(window_id);
        self.compositor.borrow_mut().close_window(window_id)
    }

    /// Entrega os pedidos de fecho enfileirados (shell via
    /// `LocalWindowManager`) aos clientes. Chamado no tick
    /// (`sync_focus`).
    pub(crate) fn drain_close_requests(&mut self) {
        let requests = self.compositor.borrow_mut().take_close_requests();
        for window_id in requests {
            self.close_window(window_id);
        }
    }

    /// Foca a janela do modelo (desminimiza, traz para a
    /// frente) e sincroniza o seat de imediato.
    fn focus_window_now(&mut self, window_id: u64) {
        self.restore_window(window_id);
        self.refresh_keyboard_focus();
        self.sync_toplevel_states();
    }

    /// Troca de janela estilo Alt+Tab: primeira chamada
    /// fotografa a ordem MRU do workspace focado e escolhe a
    /// anterior; chamadas seguintes com o Alt ainda
    /// pressionado andam na foto. Soltar o Alt encerra
    /// (`handle_key` limpa o estado).
    fn switch_window(&mut self, backward: bool) {
        let workspace_id = self
            .compositor
            .borrow()
            .workspaces()
            .focused()
            .map(|ws| ws.id);
        let Some(workspace_id) = workspace_id else {
            return;
        };
        if self.alt_tab.is_none() {
            let order: Vec<u64> = {
                let borrowed = self.compositor.borrow();
                borrowed
                    .windows()
                    .mru()
                    .into_iter()
                    .filter(|id| {
                        borrowed
                            .windows()
                            .get(*id)
                            .is_some_and(|w| w.workspace_id == workspace_id)
                    })
                    .collect()
            };
            if order.len() < 2 {
                // Uma só janela e minimizada: o Alt+Tab a
                // restaura (senão ela ficaria sem caminho de
                // volta pelo teclado).
                if let Some(&only) = order.first() {
                    let minimized = self
                        .compositor
                        .borrow()
                        .windows()
                        .get(only)
                        .is_some_and(|w| w.minimized);
                    if minimized {
                        self.focus_window_now(only);
                    }
                }
                return;
            }
            // Começa na focada (índice dela na foto, em geral
            // 0) e anda um passo.
            let focused = self.compositor.borrow().windows().focused().map(|w| w.id);
            let index = focused
                .and_then(|id| order.iter().position(|w| *w == id))
                .unwrap_or(0);
            self.alt_tab = Some(AltTabState { order, index });
        }
        let Some(state) = self.alt_tab.as_mut() else {
            return;
        };
        let len = state.order.len();
        state.index = if backward {
            (state.index + len - 1) % len
        } else {
            (state.index + 1) % len
        };
        let target = state.order[state.index];
        // Focar reordena a MRU, mas a foto do Alt+Tab não
        // muda até o Alt soltar — é o que permite andar pela
        // lista inteira segurando o Alt.
        self.focus_window_now(target);
    }

    /// Executa a ação de um atalho. Devolve `true` se a ação
    /// é encerrar a sessão.
    fn run_shortcut(&mut self, action: ShortcutAction) -> bool {
        let focused = self
            .compositor
            .borrow()
            .windows()
            .focused()
            .map(|w| (w.id, w.placement));
        match action {
            ShortcutAction::Exit => return true,
            ShortcutAction::Lock => {
                self.lock_internal();
            }
            ShortcutAction::SwitchWindow { backward } => self.switch_window(backward),
            ShortcutAction::CloseWindow => {
                if let Some((id, _)) = focused {
                    self.close_window(id);
                }
            }
            ShortcutAction::SnapLeft => {
                if let Some((id, _)) = focused {
                    self.set_window_placement(id, Placement::SnappedLeft);
                }
            }
            ShortcutAction::SnapRight => {
                if let Some((id, _)) = focused {
                    self.set_window_placement(id, Placement::SnappedRight);
                }
            }
            ShortcutAction::Maximize => {
                if let Some((id, _)) = focused {
                    self.set_window_placement(id, Placement::Maximized);
                }
            }
            ShortcutAction::RestoreOrMinimize => {
                if let Some((id, placement)) = focused {
                    if placement.is_fixed() {
                        self.set_window_placement(id, Placement::Floating);
                    } else {
                        self.minimize_window(id);
                        self.refresh_keyboard_focus();
                    }
                }
            }
            ShortcutAction::Workspace(index) => {
                self.compositor.borrow_mut().focus_workspace_by_index(index);
                self.after_workspace_switch();
            }
            ShortcutAction::WorkspacePrevious => {
                self.compositor.borrow_mut().focus_workspace_neighbor(-1);
                self.after_workspace_switch();
            }
            ShortcutAction::WorkspaceNext => {
                // O destino novo é o vazio do fim, que já
                // existe na lista (ADR 0050): no vazio do fim,
                // Ctrl+Alt+Right não cria outro atrás dele.
                self.compositor.borrow_mut().focus_workspace_neighbor(1);
                self.after_workspace_switch();
            }
            ShortcutAction::MoveWindowToWorkspace(index) => {
                self.move_focused_window_to_index(index);
            }
            ShortcutAction::MoveWindowPrevious => {
                if let Some(index) = self.focused_workspace_index() {
                    if index > 1 {
                        self.move_focused_window_to_index(index - 1);
                    }
                }
            }
            ShortcutAction::MoveWindowNext => {
                if let Some(index) = self.focused_workspace_index() {
                    // No último com janelas, o destino é o
                    // vazio do fim (índice seguinte, que já
                    // existe); mover para lá faz nascer o
                    // próximo vazio.
                    self.move_focused_window_to_index(index + 1);
                }
            }
        }
        false
    }

    /// Índice 1-based do workspace focado na saída dele.
    fn focused_workspace_index(&self) -> Option<u8> {
        let borrowed = self.compositor.borrow();
        borrowed
            .workspaces()
            .focused()
            .and_then(|ws| borrowed.workspaces().index_on_output(ws.id))
    }

    /// Move a janela focada ao workspace de índice dado,
    /// seguindo-a (Super+Shift+N — ADR 0050). Índice que
    /// não existe não faz nada.
    fn move_focused_window_to_index(&mut self, index: u8) {
        let Some(window_id) = self.compositor.borrow().windows().focused().map(|w| w.id) else {
            return;
        };
        let moved = self.compositor.borrow_mut().move_window_to_workspace(
            window_id,
            &polvo_ipc::WorkspaceReference::Index(index),
            true,
        );
        if moved {
            log::debug!("janela {window_id} movida ao workspace {index} (seguindo)");
            self.after_workspace_switch();
        }
    }

    /// Depois de trocar de workspace: dano total (o conteúdo
    /// da saída muda inteiro), foco do seat e estados dos
    /// toplevels (Suspended de quem saiu, Activated de quem
    /// entrou) sincronizados.
    fn after_workspace_switch(&mut self) {
        // Começa o deslize já (consome o registo do modelo)
        // — o foco e os estados abaixo são imediatos, a
        // entrada não espera o deslize.
        self.tick_animations();
        if let Some(output) = self.primary_output_name() {
            let size = self.output_size_for_window(0);
            self.damage_output(&output, (0, 0, size.0, size.1));
        }
        self.refresh_keyboard_focus();
        self.sync_toplevel_states();
    }

    /// Trata uma tecla (keycode evdev puro, já aplicada ao
    /// modelo de entrada pelo chamador — os modificadores
    /// lidos daqui já incluem esta tecla). Atalho do
    /// compositor é consumido; o resto vai para o cliente
    /// focado por quem chama (`Forward`).
    pub fn handle_key(&mut self, code: u32, state: PressState) -> KeyOutcome {
        // Soltar o Alt encerra a troca de janela em curso.
        if state == PressState::Released && (code == KEY_LEFTALT || code == KEY_RIGHTALT) {
            self.alt_tab = None;
            return KeyOutcome::Forward;
        }
        // Toque em Super (ADR 0050): pressionar e soltar sem
        // outra tecla/clique no meio alterna o overview do
        // shell. A tecla continua indo ao cliente focado
        // (Super sozinho não faz nada nos apps) — quem abre
        // o overview é o shell, pelo evento IPC.
        let is_super = code == KEY_LEFTMETA || code == KEY_RIGHTMETA;
        match state {
            PressState::Pressed => {
                let other_keys_down = self
                    .compositor
                    .borrow()
                    .input()
                    .pressed_keys()
                    .iter()
                    .any(|k| *k != KEY_LEFTMETA && *k != KEY_RIGHTMETA);
                self.super_tap.key_pressed(is_super, other_keys_down);
            }
            PressState::Released if is_super => {
                if self.super_tap.super_released() && self.shortcuts.overview_tap() {
                    log::debug!("toque em Super: alternar overview");
                    self.compositor.borrow_mut().request_overview_toggle();
                }
                return KeyOutcome::Forward;
            }
            PressState::Released => return KeyOutcome::Forward,
        }
        let modifiers = self.compositor.borrow().input().modifiers();
        match self.shortcuts.action_for(code, modifiers) {
            Some(action) => {
                log::debug!("atalho: evdev={code} ação={action:?}");
                if self.run_shortcut(action) {
                    KeyOutcome::Exit
                } else {
                    KeyOutcome::Consumed
                }
            }
            None => KeyOutcome::Forward,
        }
    }

    /// Inicia o grab de mover/redimensionar pedido pelo
    /// cliente xdg (`xdg_toplevel.move`/`resize`). O serial
    /// tem de ser o do clique que iniciou o grab implícito
    /// do ponteiro sobre esta superfície — pedido sem clique
    /// válido é recusado (registrado), como manda o
    /// protocolo.
    pub(crate) fn start_wayland_grab(
        &mut self,
        surface: ToplevelSurface,
        seat: wl_seat::WlSeat,
        serial: Serial,
        edges: Option<Edges>,
    ) {
        let wl_surface = surface.wl_surface().clone();
        let Some(window_id) = self.window_ids.get(&wl_surface).copied() else {
            log::warn!("move/resize de toplevel sem janela no modelo; ignorado");
            return;
        };
        let Some(seat) = smithay::input::Seat::<Self>::from_resource(&seat) else {
            log::warn!("move/resize com seat desconhecido; ignorado");
            return;
        };
        let Some(pointer) = seat.get_pointer() else {
            log::warn!("move/resize sem ponteiro no seat; ignorado");
            return;
        };
        if !pointer.has_grab(serial) {
            log::warn!("move/resize sem grab de ponteiro válido (serial); ignorado");
            return;
        }
        let Some(start_data) = pointer.grab_start_data() else {
            log::warn!("move/resize sem dados do grab; ignorado");
            return;
        };
        let focus_matches = start_data
            .focus
            .as_ref()
            .is_some_and(|(focus, _)| *focus == wl_surface);
        if !focus_matches {
            log::warn!("move/resize de superfície que não é a do clique; ignorado");
            return;
        }
        self.begin_move_resize_grab(window_id, edges, start_data, serial);
    }

    /// Núcleo do grab de mover/redimensionar, compartilhado
    /// entre o pedido do cliente (`xdg_toplevel.move`/
    /// `resize`, já validado) e o arrasto pela decoração
    /// SSD (barra/bordas, ver `decoration.rs`).
    pub(crate) fn begin_move_resize_grab(
        &mut self,
        window_id: u64,
        edges: Option<Edges>,
        start_data: smithay::input::pointer::GrabStartData<Self>,
        serial: Serial,
    ) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let wl_surface = self.wl_surface_for_window(window_id);
        let Some(window) = self.compositor.borrow().windows().get(window_id).cloned() else {
            return;
        };
        // Tela cheia não se move nem redimensiona arrastando.
        if window.placement == Placement::Fullscreen {
            log::debug!("move/resize em tela cheia ignorado (janela {window_id})");
            return;
        }
        // Arrastar maximizada/encaixada pelo título restaura
        // o tamanho flutuante debaixo do cursor (GNOME).
        // Redimensionar maximizada não faz nada; encaixada
        // redimensiona e vira flutuante.
        let mut start_rect = window.geometry;
        if window.placement.is_fixed() {
            match edges {
                None => {
                    let restore_size = window
                        .restore_geometry
                        .map(|g| (g.2, g.3))
                        .unwrap_or((start_rect.2 / 2, start_rect.3 / 2));
                    let work = self.work_area_for_window(window_id);
                    start_rect = layout::unmaximize_under_pointer(
                        start_rect,
                        restore_size,
                        (start_data.location.x, start_data.location.y),
                        work,
                    );
                    self.compositor
                        .borrow_mut()
                        .set_window_placement(window_id, Placement::Floating);
                    self.apply_window_geometry(window_id, start_rect);
                }
                Some(_) if window.placement == Placement::Maximized => {
                    log::debug!("resize de maximizada ignorado (janela {window_id})");
                    return;
                }
                Some(_) => {
                    self.compositor
                        .borrow_mut()
                        .set_window_placement(window_id, Placement::Floating);
                }
            }
        }
        // Mínimo/máximo declarados pelo cliente (o mínimo
        // soma a barra SSD: o grab mexe no quadro externo).
        let (mut min_size, max_size) = match &wl_surface {
            Some(wl_surface) => with_states(wl_surface, |states| {
                let mut guard = states.cached_state.get::<SurfaceCachedState>();
                let cached = guard.current();
                (
                    (cached.min_size.w, cached.min_size.h),
                    (cached.max_size.w, cached.max_size.h),
                )
            }),
            None => ((0, 0), (0, 0)),
        };
        if min_size.1 > 0 {
            min_size.1 += self.titlebar_height(window_id);
        }
        // Arrastar cancela a animação da janela: o desenho
        // segue o ponteiro, não a interpolação.
        self.animations.cancel_window(window_id);
        // A janela arrastada é a focada e fica na frente.
        self.compositor.borrow_mut().focus_window(window_id);
        let grab = WaylandMoveResizeGrab::new(
            window_id, start_rect, edges, min_size, max_size, start_data,
        );
        pointer.set_grab(self, grab, serial, Focus::Keep);
        log::debug!(
            "grab de {} iniciado na janela {window_id}",
            if edges.is_some() {
                "redimensionar"
            } else {
                "mover"
            }
        );
    }

    /// Geometria durante o grab (cada movimento do ponteiro):
    /// modelo + superfície + configure do tamanho novo.
    pub(crate) fn apply_grab_geometry(&mut self, window_id: u64, rect: Rect) {
        self.apply_window_geometry(window_id, rect);
    }

    /// Fim de um arrasto de mover: snap se o ponteiro soltou
    /// numa borda; senão, a posição final fica presa à área
    /// útil alcançável (barra de título visível).
    pub(crate) fn finish_move_grab(
        &mut self,
        window_id: u64,
        pointer: (f64, f64),
        drag_start: Rect,
    ) {
        let output = self.output_size_for_window(window_id);
        if let Some(zone) = layout::snap_zone(pointer, output) {
            self.set_window_placement(window_id, zone.placement());
            // Restaurar volta para onde o arrasto começou,
            // não para a posição encostada na borda.
            self.compositor
                .borrow_mut()
                .set_window_restore_geometry(window_id, Some(drag_start));
            return;
        }
        let Some(window) = self.compositor.borrow().windows().get(window_id).cloned() else {
            return;
        };
        let work = self.work_area_for_window(window_id);
        let clamped = layout::clamp_position(window.geometry, work);
        if clamped != window.geometry {
            self.apply_window_geometry(window_id, clamped);
        }
    }

    /// Pedidos do xdg-shell de placement (maximize/
    /// fullscreen/minimize e os inversos), delegados pelos
    /// handlers do `server.rs`.
    pub(crate) fn toplevel_placement_request(
        &mut self,
        surface: ToplevelSurface,
        placement: Option<Placement>,
        output: Option<wl_output::WlOutput>,
    ) {
        let _ = output; // saída pedida: o modelo tem uma saída
                        // de layout (primária); multi-monitor é fase futura.
        let wl_surface = surface.wl_surface().clone();
        let Some(window_id) = self.window_ids.get(&wl_surface).copied() else {
            // Sem janela no modelo ainda (pedido antes do
            // mapa): responde o configure para o cliente não
            // travar, sem inventar placement.
            surface.send_configure();
            return;
        };
        match placement {
            Some(placement) => {
                self.set_window_placement(window_id, placement);
            }
            None => {
                // Minimize é `None` aqui (não é placement).
                self.minimize_window(window_id);
                self.refresh_keyboard_focus();
            }
        }
    }

    /// Janela X11 mapeada: guarda a superfície para
    /// close/maximize/geometria futuros e adota a geometria
    /// que o X deu (flutuante, não a inicial do modelo).
    pub(crate) fn register_mapped_x11(&mut self, window: X11Window, surface: X11Surface) {
        self.x11_surfaces.insert(window, surface);
    }

    /// Janela X11 saiu (desmapa/destruída): esquece a
    /// superfície guardada.
    pub(crate) fn forget_x11(&mut self, window: X11Window) {
        self.x11_surfaces.remove(&window);
    }

    /// Pedido de placement vindo do XWM (maximize/
    /// fullscreen/minimize de janela X11).
    pub(crate) fn x11_placement_request(
        &mut self,
        window: X11Surface,
        placement: Option<Placement>,
    ) {
        let Some(window_id) = self.x11_windows.get(&window.window_id()).copied() else {
            return;
        };
        match placement {
            Some(placement) => {
                self.set_window_placement(window_id, placement);
            }
            None => {
                self.minimize_window(window_id);
                self.refresh_keyboard_focus();
            }
        }
    }

    /// Fim de arrasto de mover janela X11: mesmo snap do
    /// Wayland (o grab X11 chama ao soltar o botão).
    pub(crate) fn finish_x11_move(
        &mut self,
        window: X11Window,
        pointer: (f64, f64),
        drag_start: Rect,
    ) {
        if let Some(window_id) = self.x11_windows.get(&window).copied() {
            self.finish_move_grab(window_id, pointer, drag_start);
        }
    }

    /// O cliente commitou um buffer de tamanho novo: numa
    /// janela flutuante, a geometria do modelo acompanha o
    /// tamanho real (o cliente pode escolher menor que o
    /// sugerido, ou arredondar para células de terminal).
    /// Em placement fixo, a geometria é a do placement — o
    /// buffer fora do tamanho é problema do cliente, não
    /// motivo para desfazer o snap/maximizar. Sem
    /// `configure` de volta: seria eco do tamanho que o
    /// próprio cliente escolheu.
    /// Geometria xdg declarada pelo cliente
    /// (`set_window_geometry`): o retângulo visível dentro
    /// da superfície. Cliente CSD (GTK) inclui a margem da
    /// sombra no buffer e declara a janela aqui dentro —
    /// usar o buffer como geometria fazia a janela crescer
    /// a cada configure (defeito da prova VM).
    pub(crate) fn xdg_window_geometry(&self, wl_surface: &wl_surface::WlSurface) -> Option<Rect> {
        with_states(wl_surface, |states| {
            states
                .cached_state
                .get::<SurfaceCachedState>()
                .current()
                .geometry
                .map(|g| (g.loc.x, g.loc.y, g.size.w, g.size.h))
        })
    }

    /// Deslocamento da superfície em relação ao quadro
    /// externo: barra SSD para baixo, margem CSD para
    /// fora (a geometria visível começa dentro do buffer).
    pub(crate) fn surface_offset(&self, window_id: u64) -> (i32, i32) {
        let bar = self.titlebar_height(window_id);
        let loc = self
            .wl_surface_for_window(window_id)
            .and_then(|surface| self.xdg_window_geometry(&surface))
            .map(|g| (g.0, g.1))
            .unwrap_or((0, 0));
        (-loc.0, bar - loc.1)
    }

    pub(crate) fn note_toplevel_buffer_size(
        &mut self,
        wl_surface: &wl_surface::WlSurface,
        width: u32,
        height: u32,
    ) {
        let Some(window_id) = self.window_ids.get(wl_surface).copied() else {
            return;
        };
        let Some(window) = self.compositor.borrow().windows().get(window_id).cloned() else {
            return;
        };
        if window.placement != Placement::Floating {
            return;
        }
        // O quadro é a geometria declarada (CSD: sem a
        // margem de sombra do buffer); sem declaração, o
        // buffer é o conteúdo e com SSD soma a barra.
        let (w, h) = match self.xdg_window_geometry(wl_surface) {
            Some((_, _, gw, gh)) if gw > 0 && gh > 0 => (gw, gh),
            _ => (width as i32, height as i32),
        };
        let rect = (
            window.geometry.0,
            window.geometry.1,
            w,
            h + self.titlebar_height(window_id),
        );
        if rect != window.geometry && width > 0 && height > 0 {
            self.compositor
                .borrow_mut()
                .set_window_geometry(window_id, rect);
        }
    }

    /// Entrada de teclado completa (o que a fonte libinput
    /// chama): aplica ao modelo, trata atalho e, se não for
    /// atalho, entrega ao cliente focado. Devolve `true` se
    /// é para encerrar a sessão.
    pub fn handle_key_event(&mut self, code: u32, state: PressState) -> bool {
        self.apply_input(CompositorInputEvent::Key { code, state });
        // Travado: atalho nenhum funciona (nem o de sair).
        // Na trava interna a tecla é da senha; na de
        // protocolo, vai para a superfície de trava pelo
        // foco do seat (ADR 0052).
        if self.is_locked() {
            match self.lock_source() {
                Some(crate::lock::LockSource::Internal) => self.lock_key(code, state),
                Some(crate::lock::LockSource::Protocol) => self.send_key(code, state),
                None => {}
            }
            return false;
        }
        match self.handle_key(code, state) {
            KeyOutcome::Exit => true,
            KeyOutcome::Consumed => false,
            KeyOutcome::Forward => {
                self.send_key(code, state);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::BTN_LEFT;
    use crate::server::{same_surface, Harness};
    use crate::test_client::shm_buffer;
    use std::time::{Duration, Instant};
    use wayland_client::protocol::{wl_compositor, wl_seat, wl_shm, wl_surface as client_surface};
    use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

    // Keycodes evdev usados nos atalhos.
    const CTRL: u32 = 29;
    const ALT: u32 = 56;
    const SHIFT: u32 = 42;
    const SUPER: u32 = 125;
    const TAB: u32 = 15;
    const F4: u32 = 62;
    const Q: u32 = 16;
    const BACKSPACE: u32 = 14;
    const LEFT: u32 = 105;
    const RIGHT: u32 = 106;
    const UP: u32 = 103;
    const DOWN: u32 = 108;
    const DIGIT_1: u32 = 2;
    const DIGIT_2: u32 = 3;

    struct Window {
        surface: client_surface::WlSurface,
        xdg_surface: xdg_surface::XdgSurface,
        toplevel: xdg_toplevel::XdgToplevel,
        id: u64,
    }

    /// Seat com teclado+ponteiro ligados no cliente principal.
    fn bind_seat(h: &mut Harness) -> wl_seat::WlSeat {
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let _pointer = seat.get_pointer(&qh, ());
        seat
    }

    /// Janela Wayland mapeada (buffer 800×600) no cliente
    /// principal, focada no modelo e no seat.
    fn make_window(h: &mut Harness, app_id: &str) -> Window {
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

    /// Ponteiro até (x, y) e botão esquerdo pressionado;
    /// devolve o serial do clique (para move/resize).
    fn press_at(h: &mut Harness, x: f64, y: f64) -> u32 {
        h.state
            .apply_input(CompositorInputEvent::PointerMotion { x, y });
        h.state.send_pointer_motion(x, y);
        h.pump_n(2);
        h.state.apply_input(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Pressed,
        });
        h.state.send_pointer_button(BTN_LEFT, PressState::Pressed);
        h.pump_n(2);
        *h.client
            .client()
            .pointer_button_serials
            .last()
            .expect("serial do clique")
    }

    fn drag_to(h: &mut Harness, x: f64, y: f64) {
        h.state
            .apply_input(CompositorInputEvent::PointerMotion { x, y });
        h.state.send_pointer_motion(x, y);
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

    fn key(h: &mut Harness, code: u32, pressed: bool) -> bool {
        let state = if pressed {
            PressState::Pressed
        } else {
            PressState::Released
        };
        let exit = h.state.handle_key_event(code, state);
        h.pump_n(2);
        exit
    }

    fn tap(h: &mut Harness, modifiers: &[u32], code: u32) -> bool {
        for m in modifiers {
            key(h, *m, true);
        }
        let exit = key(h, code, true);
        key(h, code, false);
        for m in modifiers.iter().rev() {
            key(h, *m, false);
        }
        exit
    }

    #[test]
    fn new_window_opens_floating_centered_with_cascade() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.A");
        // Flutuante centralizada na área útil (1920×1080,
        // painel 32); o tamanho acompanha o buffer do cliente.
        assert_eq!(geometry(&h, a.id), (384, 242, 800, 600));
        assert_eq!(placement(&h, a.id), Placement::Floating);
        // O configure inicial sugeriu o tamanho do layout.
        assert_eq!(h.client.client().toplevel_configures[0], (1152, 628));
        let b = make_window(&mut h, "org.example.B");
        // Cascata: a segunda nasce deslocada 24 px.
        assert_eq!(geometry(&h, b.id), (408, 266, 800, 600));
        assert_eq!(focused_id(&h), Some(b.id));
    }

    #[test]
    fn csd_window_geometry_does_not_grow_with_shadow_margin() {
        // Regressão da prova VM: cliente CSD (GTK) com
        // margem de sombra no buffer declarava a janela em
        // set_window_geometry, mas o modelo usava o buffer
        // e a janela crescia a cada configure.
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Csd");
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let qh = h.client.queue_handle();
        for (bw, bh) in [(840, 640), (880, 680)] {
            a.xdg_surface.set_window_geometry(20, 20, 800, 600);
            let (buffer, _pool) = shm_buffer(&qh, &shm, bw, bh);
            a.surface.attach(Some(&buffer), 0, 0);
            a.surface.commit();
            h.pump_n(4);
            assert_eq!(geometry(&h, a.id), (384, 242, 800, 600));
        }
        // Clique na margem de sombra não é do cliente;
        // dentro do quadro, é.
        assert!(h.state.surface_at(370.0, 300.0).is_none());
        assert!(h.state.surface_at(500.0, 300.0).is_some());
    }

    #[test]
    fn xdg_move_drag_moves_window_and_snaps_left_on_release() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Move");
        let serial = press_at(&mut h, 460.0, 257.0);
        a.toplevel._move(&seat, serial);
        h.pump_n(3);
        drag_to(&mut h, 560.0, 357.0);
        assert_eq!(geometry(&h, a.id), (484, 342, 800, 600));
        // Arrasta até a borda esquerda e solta: snap meia tela.
        drag_to(&mut h, 0.0, 400.0);
        release(&mut h);
        assert_eq!(placement(&h, a.id), Placement::SnappedLeft);
        assert_eq!(geometry(&h, a.id), (0, 32, 960, 1048));
        // O cliente recebeu configure do tamanho encaixado
        // com o estado TiledLeft (5).
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(960, 1048))
        );
        assert!(h
            .client
            .client()
            .toplevel_states
            .last()
            .is_some_and(|states| states.contains(&5)));
    }

    #[test]
    fn xdg_move_drag_to_top_maximizes_and_right_snaps() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.SnapTop");
        let serial = press_at(&mut h, 460.0, 257.0);
        a.toplevel._move(&seat, serial);
        h.pump_n(3);
        drag_to(&mut h, 960.0, 0.0);
        release(&mut h);
        assert_eq!(placement(&h, a.id), Placement::Maximized);
        assert_eq!(geometry(&h, a.id), (0, 32, 1920, 1048));
        // Restaurar pelo atalho volta à geometria flutuante.
        tap(&mut h, &[SUPER], DOWN);
        assert_eq!(placement(&h, a.id), Placement::Floating);
        assert_eq!(geometry(&h, a.id), (384, 242, 800, 600));
        // Snap direito pelo atalho.
        tap(&mut h, &[SUPER], RIGHT);
        assert_eq!(placement(&h, a.id), Placement::SnappedRight);
        assert_eq!(geometry(&h, a.id), (960, 32, 960, 1048));
        tap(&mut h, &[SUPER], LEFT);
        assert_eq!(placement(&h, a.id), Placement::SnappedLeft);
        assert_eq!(geometry(&h, a.id), (0, 32, 960, 1048));
    }

    #[test]
    fn xdg_resize_drag_resizes_and_configures_client() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Resize");
        // Canto inferior direito da janela (384+800, 242+600).
        let serial = press_at(&mut h, 1100.0, 750.0);
        a.toplevel
            .resize(&seat, serial, xdg_toplevel::ResizeEdge::BottomRight);
        h.pump_n(3);
        drag_to(&mut h, 1200.0, 800.0);
        release(&mut h);
        assert_eq!(geometry(&h, a.id), (384, 242, 900, 650));
        assert_eq!(
            h.client.client().toplevel_configures.last(),
            Some(&(900, 650))
        );
        // Redimensionar pela esquerda além do mínimo para no
        // mínimo padrão, com o lado direito fixo.
        let serial = press_at(&mut h, 400.0, 400.0);
        a.toplevel
            .resize(&seat, serial, xdg_toplevel::ResizeEdge::Left);
        h.pump_n(3);
        drag_to(&mut h, 1400.0, 400.0);
        release(&mut h);
        assert_eq!(geometry(&h, a.id), (1084, 242, 200, 650));
    }

    #[test]
    fn maximize_fullscreen_minimize_requests_roundtrip() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.States");
        let b = make_window(&mut h, "org.example.Other");
        // Maximizar a pedido do cliente.
        a.toplevel.set_maximized();
        h.pump_n(3);
        assert_eq!(placement(&h, a.id), Placement::Maximized);
        assert_eq!(geometry(&h, a.id), (0, 32, 1920, 1048));
        assert!(h
            .client
            .client()
            .toplevel_states
            .last()
            .is_some_and(|states| states.contains(&1))); // Maximized
        a.toplevel.unset_maximized();
        h.pump_n(3);
        assert_eq!(placement(&h, a.id), Placement::Floating);
        assert_eq!(geometry(&h, a.id), (384, 242, 800, 600));
        // Tela cheia ignora o painel.
        a.toplevel.set_fullscreen(None);
        h.pump_n(3);
        assert_eq!(placement(&h, a.id), Placement::Fullscreen);
        assert_eq!(geometry(&h, a.id), (0, 0, 1920, 1080));
        a.toplevel.unset_fullscreen();
        h.pump_n(3);
        assert_eq!(geometry(&h, a.id), (384, 242, 800, 600));
        // Minimizar a focada (b): foco vai para a outra, ela
        // some do plano de render.
        assert_eq!(focused_id(&h), Some(b.id));
        b.toplevel.set_minimized();
        h.pump_n(3);
        h.state.sync_focus();
        h.pump_n(2);
        assert_eq!(focused_id(&h), Some(a.id));
        assert!(h
            .state
            .keyboard_focus_surface()
            .as_ref()
            .is_some_and(|s| same_surface(s, &a.surface)));
        let plan = h.state.render_plan("HDMI-A-1");
        assert_eq!(plan.len(), 1, "minimizada fora do plano: {plan:?}");
        assert!(same_surface(&plan[0].surface, &a.surface));
    }

    #[test]
    fn dragging_maximized_window_restores_under_cursor() {
        let mut h = Harness::new();
        h.pump_n(3);
        let seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.DragMax");
        tap(&mut h, &[SUPER], UP);
        assert_eq!(placement(&h, a.id), Placement::Maximized);
        // O cliente de teste não redimensiona o buffer ao
        // maximizar (continua 800×600 em (0,32)); o clique é
        // dentro do buffer, a 700/1920 da largura maximizada.
        let serial = press_at(&mut h, 700.0, 48.0);
        a.toplevel._move(&seat, serial);
        h.pump_n(3);
        // Restaurada no tamanho flutuante, mantendo a
        // proporção horizontal do ponto agarrado.
        assert_eq!(placement(&h, a.id), Placement::Floating);
        assert_eq!(geometry(&h, a.id), (408, 36, 800, 600));
        drag_to(&mut h, 1000.0, 200.0);
        release(&mut h);
        assert_eq!(geometry(&h, a.id), (708, 188, 800, 600));
    }

    #[test]
    fn alt_tab_cycles_mru_and_restores_minimized() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.A");
        let b = make_window(&mut h, "org.example.B");
        let c = make_window(&mut h, "org.example.C");
        assert_eq!(focused_id(&h), Some(c.id));
        // Alt+Tab: anterior (b); de novo com Alt segurado: a;
        // de novo: volta a c (foto da ordem, sem reordenar).
        key(&mut h, ALT, true);
        key(&mut h, TAB, true);
        key(&mut h, TAB, false);
        assert_eq!(focused_id(&h), Some(b.id));
        key(&mut h, TAB, true);
        key(&mut h, TAB, false);
        assert_eq!(focused_id(&h), Some(a.id));
        key(&mut h, TAB, true);
        key(&mut h, TAB, false);
        assert_eq!(focused_id(&h), Some(c.id));
        key(&mut h, ALT, false);
        // O seat acompanhou.
        assert!(h
            .state
            .keyboard_focus_surface()
            .as_ref()
            .is_some_and(|s| same_surface(s, &c.surface)));
        // Alt+Shift+Tab anda para trás.
        key(&mut h, ALT, true);
        key(&mut h, SHIFT, true);
        key(&mut h, TAB, true);
        key(&mut h, TAB, false);
        key(&mut h, SHIFT, false);
        key(&mut h, ALT, false);
        // Para trás a partir da mais recente (c) cai na menos
        // recente da foto (b).
        assert_eq!(focused_id(&h), Some(b.id));
        // Minimizar a focada e voltar a ela pelo Alt+Tab
        // (andando na foto até ela, que restaura).
        tap(&mut h, &[SUPER], DOWN);
        assert_ne!(focused_id(&h), Some(b.id));
        key(&mut h, ALT, true);
        key(&mut h, TAB, true);
        key(&mut h, TAB, false);
        key(&mut h, TAB, true);
        key(&mut h, TAB, false);
        key(&mut h, ALT, false);
        assert_eq!(focused_id(&h), Some(b.id));
        assert!(
            !h.state
                .compositor_handle()
                .borrow()
                .windows()
                .get(b.id)
                .unwrap()
                .minimized
        );
    }

    #[test]
    fn alt_f4_asks_client_to_close_and_focus_falls_to_mru() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.A");
        let b = make_window(&mut h, "org.example.B");
        let c = make_window(&mut h, "org.example.C");
        // Foca a (MRU: a, c, b) e fecha pelo Alt+F4.
        h.state.compositor_handle().borrow_mut().focus_window(a.id);
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
        tap(&mut h, &[ALT], F4);
        // O pedido chegou ao cliente; a janela continua no
        // modelo até o cliente destruí-la.
        assert_eq!(h.client.client().toplevel_closes, 1);
        assert_eq!(focused_id(&h), Some(a.id));
        a.toplevel.destroy();
        a.xdg_surface.destroy();
        a.surface.destroy();
        h.pump_n(3);
        h.state.sync_focus();
        h.pump_n(2);
        // Foco após fechar: a mais recente restante (c), no
        // modelo e no seat.
        assert_eq!(focused_id(&h), Some(c.id));
        assert!(h
            .state
            .keyboard_focus_surface()
            .as_ref()
            .is_some_and(|s| same_surface(s, &c.surface)));
        let _ = b;
    }

    #[test]
    fn workspace_shortcuts_switch_and_hide_windows() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.Ws");
        assert_eq!(h.state.render_plan("HDMI-A-1").len(), 1);
        // Super+2: workspace vazio, janela some do plano e do
        // foco.
        tap(&mut h, &[SUPER], DIGIT_2);
        assert_eq!(focused_id(&h), None);
        assert!(h.state.render_plan("HDMI-A-1").is_empty());
        assert!(h.state.keyboard_focus_surface().is_none());
        // Ctrl+Alt+Left volta; a janela reaparece focada.
        tap(&mut h, &[CTRL, ALT], LEFT);
        assert_eq!(focused_id(&h), Some(a.id));
        assert_eq!(h.state.render_plan("HDMI-A-1").len(), 1);
        // Ctrl+Alt+Right avança (cria o seguinte se preciso).
        tap(&mut h, &[CTRL, ALT], RIGHT);
        assert_eq!(focused_id(&h), None);
        tap(&mut h, &[SUPER], DIGIT_1);
        assert_eq!(focused_id(&h), Some(a.id));
    }

    #[test]
    fn click_focuses_and_raises_window() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.A");
        let b = make_window(&mut h, "org.example.B");
        assert_eq!(focused_id(&h), Some(b.id));
        // Clique numa área só de A (B nasceu deslocada).
        press_at(&mut h, 394.0, 252.0);
        release(&mut h);
        assert_eq!(focused_id(&h), Some(a.id));
        // A veio para a frente no plano (fundo → topo).
        let plan = h.state.render_plan("HDMI-A-1");
        assert_eq!(plan.len(), 2);
        assert!(same_surface(&plan[0].surface, &b.surface));
        assert!(same_surface(&plan[1].surface, &a.surface));
    }

    #[test]
    fn exit_shortcuts_and_config_rebind() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.A");
        let b = make_window(&mut h, "org.example.B");
        // Padrões de saída mantidos.
        assert!(tap(&mut h, &[SUPER], Q));
        assert!(tap(&mut h, &[CTRL, ALT], BACKSPACE));
        // Config nova: trocar janela no Super+Tab, fechar
        // desligado.
        let mut config = polvo_config::Config::default();
        config.shortcuts.switch_window = "Super+Tab".to_string();
        config.shortcuts.close_window = String::new();
        h.state.set_config(&config);
        tap(&mut h, &[SUPER], TAB);
        assert_eq!(focused_id(&h), Some(a.id));
        // Alt+F4 desligado: a tecla vai para o cliente.
        let before = h.client.client().keyboard_keys.len();
        tap(&mut h, &[ALT], F4);
        assert_eq!(h.client.client().toplevel_closes, 0);
        assert!(h.client.client().keyboard_keys.len() > before);
        let _ = b;
    }
    #[test]
    fn move_window_shortcuts_follow_and_super_tap_toggles_overview() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let a = make_window(&mut h, "org.example.MoveWs");
        // Um workspace com janela + o vazio do fim.
        let count = |h: &Harness| {
            h.state
                .compositor_handle()
                .borrow()
                .workspaces()
                .on_output("HDMI-A-1")
                .len()
        };
        assert_eq!(count(&h), 2);
        // Super+Shift+2: move seguindo — janela visível e
        // focada no workspace 2, nasce o vazio do fim (3 no
        // total; o 1 vazio do meio some ao sair dele... o
        // ativo passa a ser o 2, então o 1 é removido e
        // restam 2: o da janela e o vazio).
        tap(&mut h, &[SUPER, SHIFT], DIGIT_2);
        assert_eq!(focused_id(&h), Some(a.id));
        assert_eq!(h.state.render_plan("HDMI-A-1").len(), 1);
        assert_eq!(count(&h), 2);
        // Ctrl+Alt+Shift+Right: move ao vazio do fim seguindo.
        tap(&mut h, &[CTRL, ALT, SHIFT], RIGHT);
        assert_eq!(focused_id(&h), Some(a.id));
        assert_eq!(h.state.render_plan("HDMI-A-1").len(), 1);
        assert_eq!(count(&h), 2);
        // Super+9 (inexistente): nada muda.
        tap(&mut h, &[SUPER], 10);
        assert_eq!(focused_id(&h), Some(a.id));
        assert_eq!(count(&h), 2);
        // Toque em Super sozinho: evento de overview nos
        // dois canais (embutido e IPC externo).
        let _ = h.state.compositor_handle().borrow_mut().take_events();
        let _ = h
            .state
            .compositor_handle()
            .borrow_mut()
            .take_broadcast_events();
        key(&mut h, SUPER, true);
        key(&mut h, SUPER, false);
        let events = h.state.compositor_handle().borrow_mut().take_events();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, polvo_ipc::Event::OverviewToggle)),
            "toque em Super não pediu overview: {events:?}"
        );
        let broadcast = h
            .state
            .compositor_handle()
            .borrow_mut()
            .take_broadcast_events();
        assert!(broadcast
            .iter()
            .any(|e| matches!(e, polvo_ipc::Event::OverviewToggle)));
        // Super+tecla não é toque: nenhum overview novo.
        tap(&mut h, &[SUPER], DIGIT_1);
        let events = h.state.compositor_handle().borrow_mut().take_events();
        assert!(!events
            .iter()
            .any(|e| matches!(e, polvo_ipc::Event::OverviewToggle)));
    }

    /// Assenta as animações em curso (relógio futuro no
    /// tick poda tudo) para o próximo passo do teste partir
    /// do estado final.
    fn settle_animations(h: &mut Harness) {
        h.state
            .tick_animations_at(Instant::now() + Duration::from_secs(2));
    }

    /// Item do plano da janela, num instante (animações).
    fn plan_item(h: &Harness, window_id: u64, at: Instant) -> Option<crate::server::RenderItem> {
        h.state
            .render_plan_at("HDMI-A-1", at)
            .items
            .into_iter()
            .find(|item| item.window_id == Some(window_id))
    }

    #[test]
    fn open_animation_scales_and_fades_in() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        h.state.set_animations_enabled(true);
        let t0 = Instant::now();
        let a = make_window(&mut h, "org.example.OpenAnim");
        // No meio da abertura: alfa e escala a caminho,
        // encolhida em direção ao centro do quadro.
        let middle = plan_item(&h, a.id, t0 + Duration::from_millis(90)).expect("janela no plano");
        assert!(middle.alpha < 1.0, "alfa da abertura: {}", middle.alpha);
        assert!(middle.scale.0 < 1.0 && middle.scale.0 > 0.9);
        assert!(
            middle.location.x > 360.0,
            "encolhida: {:?}",
            middle.location
        );
        // No fim: desenho idêntico ao modelo, sem resíduo.
        let end = plan_item(&h, a.id, t0 + Duration::from_secs(2)).expect("janela no plano");
        assert_eq!(end.alpha, 1.0);
        assert_eq!(end.scale, (1.0, 1.0));
        assert_eq!((end.location.x, end.location.y), (384.0, 242.0));
    }

    #[test]
    fn workspace_slide_draws_both_and_retargets_mid_slide() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        h.state.set_animations_enabled(true);
        let a = make_window(&mut h, "org.example.SlideA");
        tap(&mut h, &[SUPER], DIGIT_2);
        let b = make_window(&mut h, "org.example.SlideB");
        settle_animations(&mut h);
        // Volta ao 1: deslize para a esquerda — os dois
        // workspaces no plano, foco já no destino (a
        // entrada não espera o deslize).
        tap(&mut h, &[SUPER], DIGIT_1);
        assert_eq!(focused_id(&h), Some(a.id));
        let middle_at = Instant::now() + Duration::from_millis(60);
        let plan = h.state.render_plan_at("HDMI-A-1", middle_at);
        let item_a = plan
            .items
            .iter()
            .find(|i| i.window_id == Some(a.id))
            .expect("destino no plano durante o deslize");
        let item_b = plan
            .items
            .iter()
            .find(|i| i.window_id == Some(b.id))
            .expect("origem no plano durante o deslize");
        // Destino entra da esquerda, origem sai à direita.
        assert!(item_a.visual.unwrap().rect.0 < geometry(&h, a.id).0 as f32);
        assert!(item_b.visual.unwrap().rect.0 > geometry(&h, b.id).0 as f32);
        // Trocar de novo no meio do deslize redireciona:
        // foco imediato no 2; a janela do 1, que mal tinha
        // entrado, volta para fora da tela (cortada do
        // plano) e a do 2 continua desenhando.
        tap(&mut h, &[SUPER], DIGIT_2);
        assert_eq!(focused_id(&h), Some(b.id));
        let plan = h
            .state
            .render_plan_at("HDMI-A-1", Instant::now() + Duration::from_millis(60));
        assert!(plan.items.iter().any(|i| i.window_id == Some(b.id)));
        // No fim, só o workspace ativo desenha.
        let end = h
            .state
            .render_plan_at("HDMI-A-1", Instant::now() + Duration::from_secs(2));
        assert!(end.items.iter().any(|i| i.window_id == Some(b.id)));
        assert!(!end.items.iter().any(|i| i.window_id == Some(a.id)));
        // Janela saindo não recebe clique (hit-test do modelo).
        tap(&mut h, &[SUPER], DIGIT_1);
        assert!(h
            .state
            .surface_at(500.0, 400.0)
            .is_some_and(|(s, _)| { same_surface(&s, &a.surface) }));
    }

    #[test]
    fn maximize_geometry_animation_and_restore_retarget() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        h.state.set_animations_enabled(true);
        let a = make_window(&mut h, "org.example.MaxAnim");
        settle_animations(&mut h);
        tap(&mut h, &[SUPER], UP);
        // Modelo já maximizado; o desenho interpola a escala.
        assert_eq!(placement(&h, a.id), Placement::Maximized);
        assert_eq!(geometry(&h, a.id), (0, 32, 1920, 1048));
        let middle = plan_item(&h, a.id, Instant::now() + Duration::from_millis(60))
            .expect("janela no plano");
        assert!(
            middle.scale.0 > 1.0 && middle.scale.0 < 2.4,
            "escala {}",
            middle.scale.0
        );
        assert_eq!(middle.alpha, 1.0);
        // Restaurar no meio redireciona sem quebrar: modelo
        // flutuante já, desenho pousa idêntico no fim.
        tap(&mut h, &[SUPER], DOWN);
        assert_eq!(placement(&h, a.id), Placement::Floating);
        assert_eq!(geometry(&h, a.id), (384, 242, 800, 600));
        let end =
            plan_item(&h, a.id, Instant::now() + Duration::from_secs(2)).expect("janela no plano");
        assert_eq!(end.scale, (1.0, 1.0));
        assert_eq!(end.alpha, 1.0);
        // Snap também anima a geometria.
        tap(&mut h, &[SUPER], LEFT);
        assert_eq!(placement(&h, a.id), Placement::SnappedLeft);
        let middle = plan_item(&h, a.id, Instant::now() + Duration::from_millis(60))
            .expect("janela no plano");
        assert!(middle.scale.0 != 1.0, "snap sem animação de geometria");
    }

    #[test]
    fn minimize_and_restore_animation_keeps_window_drawable() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        h.state.set_animations_enabled(true);
        let a = make_window(&mut h, "org.example.MinA");
        let b = make_window(&mut h, "org.example.MinB");
        settle_animations(&mut h);
        // Minimizar a focada (Super+Down flutuante): foco
        // imediato na outra, desenho desvanecendo no plano.
        tap(&mut h, &[SUPER], DOWN);
        assert_eq!(focused_id(&h), Some(a.id));
        let middle = plan_item(&h, b.id, Instant::now() + Duration::from_millis(60))
            .expect("minimizando ainda no plano");
        assert!(middle.alpha < 1.0);
        // No fim da animação, minimizada sai do plano.
        assert!(plan_item(&h, b.id, Instant::now() + Duration::from_secs(2)).is_none());
        // Alt+Tab restaura animando e foca já.
        tap(&mut h, &[ALT], TAB);
        assert_eq!(focused_id(&h), Some(b.id));
        let middle = plan_item(&h, b.id, Instant::now() + Duration::from_millis(60))
            .expect("restaurando no plano");
        assert!(middle.alpha < 1.0, "alfa do restaurar: {}", middle.alpha);
        let end = plan_item(&h, b.id, Instant::now() + Duration::from_secs(2))
            .expect("restaurada no plano");
        assert_eq!(end.alpha, 1.0);
        assert_eq!(end.scale, (1.0, 1.0));
    }

    #[test]
    fn close_ghost_fades_after_window_is_gone() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        h.state.set_animations_enabled(true);
        let a = make_window(&mut h, "org.example.GhostA");
        let b = make_window(&mut h, "org.example.GhostB");
        settle_animations(&mut h);
        // Cliente destrói a janela: modelo e foco mudam já;
        // a silhueta fica desvanecendo no plano.
        b.toplevel.destroy();
        b.xdg_surface.destroy();
        b.surface.destroy();
        h.pump_n(3);
        assert_eq!(focused_id(&h), Some(a.id));
        assert!(h
            .state
            .compositor_handle()
            .borrow()
            .windows()
            .get(b.id)
            .is_none());
        let plan = h.state.render_plan("HDMI-A-1");
        assert_eq!(plan.ghosts.len(), 1, "fantasma de fecho: {:?}", plan.ghosts);
        assert!(plan.ghosts[0].visual.alpha <= 1.0);
        let middle = h
            .state
            .render_plan_at("HDMI-A-1", Instant::now() + Duration::from_millis(60));
        assert_eq!(middle.ghosts.len(), 1);
        assert!(middle.ghosts[0].visual.alpha < plan.ghosts[0].visual.alpha);
        // No fim, nenhum fantasma — sem resíduo no plano.
        let end = h
            .state
            .render_plan_at("HDMI-A-1", Instant::now() + Duration::from_secs(2));
        assert!(end.ghosts.is_empty());
    }

    #[test]
    fn animations_disabled_in_config_is_immediate() {
        let mut h = Harness::new();
        h.pump_n(3);
        let _seat = bind_seat(&mut h);
        let config = polvo_config::Config {
            animations: false,
            ..Default::default()
        };
        h.state.set_config(&config);
        assert!(!h.state.animations_enabled());
        let a = make_window(&mut h, "org.example.NoAnim");
        // Abrir, maximizar e trocar: tudo imediato, sem
        // alfa/escala/fantasma em instante nenhum.
        let item = plan_item(&h, a.id, Instant::now()).expect("janela no plano");
        assert_eq!((item.alpha, item.scale), (1.0, (1.0, 1.0)));
        tap(&mut h, &[SUPER], UP);
        let item = plan_item(&h, a.id, Instant::now()).expect("janela no plano");
        assert_eq!((item.alpha, item.scale), (1.0, (1.0, 1.0)));
        tap(&mut h, &[SUPER], DIGIT_2);
        assert!(h.state.render_plan("HDMI-A-1").is_empty());
        tap(&mut h, &[SUPER], DIGIT_1);
        a.toplevel.destroy();
        a.xdg_surface.destroy();
        a.surface.destroy();
        h.pump_n(3);
        assert!(h.state.render_plan("HDMI-A-1").ghosts.is_empty());
    }
}
