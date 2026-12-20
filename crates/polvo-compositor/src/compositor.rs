//! O compositor próprio: estado + adaptador para o shell.
//!
//! Fase 10 (ADR 0018/0019): o `Compositor` junta os modelos puros
//! (outputs, janelas, workspaces, superfícies, entrada, sessão) e
//! o `LocalWindowManager` implementa o trait
//! `polvo_ipc::WindowManager` sobre esse estado — é a prova de que
//! o shell roda contra o compositor próprio sem mudar a lógica do
//! `Shell` (só o ponto de construção).
//!
//! Não há loop de eventos nem quadro desenhado aqui (Fase 11):
//! o `Compositor::start` só prova a base (sonda DRM + estado).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use polvo_core::{Error, Result};
use polvo_ipc::{Action, Event, WindowManager, WorkspaceReference};

use crate::backend;
use crate::input::{CompositorInputEvent, InputState};
use crate::layout;
use crate::output::{OutputSet, OutputState};
use crate::session::CompositorSession;
use crate::surface::SurfaceRegistry;
use crate::window::{CompositorWindow, Placement, WindowManagerState};
use crate::workspace::{Workspace, WorkspaceSet};

/// O compositor próprio (estado; sem loop de eventos nesta fase).
pub struct Compositor {
    outputs: OutputSet,
    windows: WindowManagerState,
    workspaces: WorkspaceSet,
    surfaces: SurfaceRegistry,
    input: InputState,
    session: Option<CompositorSession>,
    pending: VecDeque<Event>,
    previous_workspace: Option<u64>,
    shutdown_requested: bool,
    /// Altura do painel superior (config), para a área útil
    /// do layout flutuante (`layout::work_area`).
    panel_height: i32,
    /// Pedidos de fecho de janela (shell/Alt+F4) aguardando o
    /// servidor pedir o fecho ao cliente (`send_close`): o
    /// modelo não fecha a janela por conta própria — quem
    /// fecha é o cliente, ao destruir o toplevel.
    close_requests: VecDeque<u64>,
}

impl Compositor {
    /// Compositor vazio (sem saídas, sem janelas).
    pub fn new() -> Self {
        Self {
            outputs: OutputSet::new(),
            windows: WindowManagerState::new(),
            workspaces: WorkspaceSet::new(),
            surfaces: SurfaceRegistry::new(),
            input: InputState::default(),
            session: None,
            pending: VecDeque::new(),
            previous_workspace: None,
            shutdown_requested: false,
            panel_height: polvo_config::Config::default().panel_height as i32,
            close_requests: VecDeque::new(),
        }
    }

    /// Inicia a base: sonda o DRM e cria um workspace por saída.
    /// Sem GPU, erro `Compositor` (o binário falha limpo).
    pub fn start() -> Result<Self> {
        let mut compositor = Self::new();
        let outputs = backend::probe_drm()?;
        for output in outputs {
            compositor.add_output(output);
        }
        Ok(compositor)
    }

    /// Adiciona uma saída (sonda DRM ou teste) e garante o
    /// workspace dela; atualiza os limites do ponteiro com a
    /// saída primária.
    pub fn add_output(&mut self, output: OutputState) {
        let name = output.name.clone();
        self.outputs.upsert(output);
        self.workspaces.ensure_output(&name);
        if let Some(primary) = self.outputs.primary() {
            self.input.set_bounds(primary.logical_size());
        }
    }

    /// Remove uma saída. Os workspaces dela ficam (órfãos até a
    /// poda); as janelas não são fechadas. `false` se não existia.
    pub fn remove_output(&mut self, name: &str) -> bool {
        self.outputs.remove(name)
    }

    /// Saídas.
    pub fn outputs(&self) -> &OutputSet {
        &self.outputs
    }

    /// Workspaces.
    pub fn workspaces(&self) -> &WorkspaceSet {
        &self.workspaces
    }

    /// Janelas.
    pub fn windows(&self) -> &WindowManagerState {
        &self.windows
    }

    /// Superfícies.
    pub fn surfaces(&self) -> &SurfaceRegistry {
        &self.surfaces
    }

    /// Entrada.
    pub fn input(&self) -> &InputState {
        &self.input
    }

    /// Sessão do logind, se lida.
    pub fn session(&self) -> Option<&CompositorSession> {
        self.session.as_ref()
    }

    /// Lê a sessão corrente do logind (falha limpo sem barramento).
    pub fn load_session(&mut self) -> Result<()> {
        let session = CompositorSession::current()?;
        self.session = Some(session);
        Ok(())
    }

    /// Saída do workspace focado (ou da primária, sem foco).
    pub fn focused_output(&self) -> Option<String> {
        self.workspaces
            .focused()
            .map(|ws| ws.output.clone())
            .or_else(|| self.outputs.primary().map(|o| o.name.clone()))
    }

    /// Abre uma janela no workspace focado (ou no informado) e a
    /// foca. Workspace inexistente cai para o focado.
    pub fn open_window(
        &mut self,
        app_id: Option<String>,
        title: Option<String>,
        workspace_id: Option<u64>,
    ) -> u64 {
        let workspace = workspace_id
            .filter(|id| self.workspaces.get(*id).is_some())
            .or_else(|| self.workspaces.focused().map(|ws| ws.id))
            .unwrap_or_else(|| {
                let output = self
                    .focused_output()
                    .unwrap_or_else(|| "HDMI-A-1".to_string());
                self.workspaces.ensure_output(&output)
            });
        // Cascata: quantas janelas o workspace já tinha antes
        // desta (a nova nasce deslocada, não em cima da outra).
        let cascade = self.windows.windows_on(workspace).len();
        let id = self.windows.open(app_id, title, workspace);
        self.workspaces.set_active_window(workspace, Some(id));
        // Geometria inicial: flutuante centralizada na área
        // útil da saída do workspace (layout estilo GNOME —
        // não mais tela cheia). Sem saída/modo conhecido,
        // fica (0, 0, 0, 0) até o primeiro `set_geometry`.
        let geometry = self
            .workspaces
            .get(workspace)
            .and_then(|ws| self.outputs.get(&ws.output))
            .map(|o| {
                let logical = o.logical_size();
                let work =
                    layout::work_area((logical.0 as i32, logical.1 as i32), self.panel_height);
                layout::initial_geometry(work, cascade)
            })
            .unwrap_or((0, 0, 0, 0));
        self.windows.set_geometry(id, geometry);
        if let Some(window) = self.windows.get(id) {
            self.pending.push_back(Event::WindowOpenedOrChanged {
                window: ipc_window(window),
            });
        }
        self.emit_windows_changed();
        id
    }

    /// Fecha uma janela. `false` se não existia.
    pub fn close_window(&mut self, id: u64) -> bool {
        let workspace = self.windows.get(id).map(|w| w.workspace_id);
        if !self.windows.close(id) {
            return false;
        }
        if let Some(ws) = workspace {
            let next = self
                .windows
                .focused()
                .filter(|w| w.workspace_id == ws)
                .map(|w| w.id);
            self.workspaces.set_active_window(ws, next);
        }
        self.pending.push_back(Event::WindowClosed { id });
        self.emit_windows_changed();
        true
    }

    /// Foca uma janela. `false` se não existe. Focar uma
    /// minimizada restaura-a (clique no dock/overview,
    /// Alt+Tab) — é o comportamento do GNOME.
    pub fn focus_window(&mut self, id: u64) -> bool {
        if self.windows.get(id).is_none() {
            return false;
        }
        self.windows.set_minimized(id, false);
        if !self.windows.focus(id) {
            return false;
        }
        if let Some(window) = self.windows.get(id) {
            let ws = window.workspace_id;
            self.workspaces.set_active_window(ws, Some(id));
            self.pending
                .push_back(Event::WindowFocusChanged { id: Some(id) });
        }
        self.emit_windows_changed();
        true
    }

    /// Foca um workspace por índice 1-based na saída focada. Se o
    /// índice não existe, o workspace é criado (estilo Niri).
    pub fn focus_workspace_by_index(&mut self, index: u8) -> bool {
        let output = match self.focused_output() {
            Some(output) => output,
            None => return false,
        };
        let id = match self.workspaces.by_index(&output, index) {
            Some(ws) => ws.id,
            None => {
                // Criar até o índice pedido (Niri cria sob demanda).
                let mut id = 0;
                while self.workspaces.on_output(&output).len() < index as usize {
                    id = self.workspaces.create(&output, None);
                }
                id
            }
        };
        self.activate_workspace(id)
    }

    /// Foca um workspace por nome na saída focada (cria se não há).
    pub fn focus_workspace_by_name(&mut self, name: &str) -> bool {
        let output = match self.focused_output() {
            Some(output) => output,
            None => return false,
        };
        let id = self.workspaces.by_name_or_create(&output, name);
        self.activate_workspace(id)
    }

    /// Foca o workspace vizinho na mesma saída (`+1` abaixo, `-1`
    /// acima). Sem vizinho, não faz nada (devolve `false`).
    pub fn focus_workspace_neighbor(&mut self, delta: i32) -> bool {
        let Some(focused) = self.workspaces.focused() else {
            return false;
        };
        let Some(index) = self.workspaces.index_on_output(focused.id) else {
            return false;
        };
        let target = index as i32 + delta;
        if target < 1 {
            return false;
        }
        let Some(ws) = self.workspaces.by_index(&focused.output, target as u8) else {
            return false;
        };
        self.activate_workspace(ws.id)
    }

    /// Foca o workspace focado anteriormente. `false` sem histórico.
    pub fn focus_workspace_previous(&mut self) -> bool {
        match self.previous_workspace {
            Some(id) if self.workspaces.get(id).is_some() => self.activate_workspace(id),
            _ => false,
        }
    }

    /// Move uma janela para um workspace (por índice ou nome, na
    /// saída da janela). `false` se a janela não existe.
    pub fn move_window_to_workspace(
        &mut self,
        window_id: u64,
        reference: &WorkspaceReference,
    ) -> bool {
        let Some(window) = self.windows.get(window_id) else {
            return false;
        };
        let origin_workspace = window.workspace_id;
        let output = self
            .workspaces
            .get(origin_workspace)
            .map(|ws| ws.output.clone())
            .or_else(|| self.focused_output())
            .unwrap_or_else(|| "HDMI-A-1".to_string());
        let target = match reference {
            WorkspaceReference::Index(index) => match self.workspaces.by_index(&output, *index) {
                Some(ws) => ws.id,
                None => {
                    let mut id = 0;
                    while self.workspaces.on_output(&output).len() < *index as usize {
                        id = self.workspaces.create(&output, None);
                    }
                    id
                }
            },
            WorkspaceReference::Name(name) => self.workspaces.by_name_or_create(&output, name),
        };
        if !self.windows.move_to_workspace(window_id, target) {
            return false;
        }
        // A janela ativa do workspace de origem pode ter mudado.
        let origin = origin_workspace;
        let next = self
            .windows
            .focused()
            .filter(|w| w.workspace_id == origin)
            .map(|w| w.id)
            .or_else(|| self.windows.windows_on(origin).iter().map(|w| w.id).min());
        self.workspaces.set_active_window(origin, next);
        self.workspaces.set_active_window(target, Some(window_id));
        self.emit_windows_changed();
        self.emit_workspaces_changed();
        true
    }

    /// Superfícies, mutável (o servidor registra/mapa superfícies
    /// dos clientes; Fase 11).
    pub fn surfaces_mut(&mut self) -> &mut SurfaceRegistry {
        &mut self.surfaces
    }

    /// Define a geometria de uma janela (x, y, largura, altura,
    /// px lógicos). `false` se não existe. Fase 12: o XWayland
    /// (`configure_request`/`configure_notify`) e o grab de
    /// mover/redimensionar usam este método; a superfície do
    /// toplevel herda a posição no próximo `commit`.
    pub fn set_window_geometry(&mut self, id: u64, geometry: (i32, i32, i32, i32)) -> bool {
        self.windows.set_geometry(id, geometry)
    }

    /// Atualiza app_id e título de uma janela (o servidor, quando
    /// o cliente xdg define ambos depois de criar o toplevel).
    pub fn rename_window(
        &mut self,
        id: u64,
        app_id: Option<String>,
        title: Option<String>,
    ) -> bool {
        if !self.windows.rename(id, app_id, title) {
            return false;
        }
        // O shell só sabe da janela pelos eventos: o
        // app_id/título chegam DEPOIS da abertura no caso
        // normal do xdg-shell (o cliente os define após criar
        // o toplevel), então sem o evento o painel mostraria a
        // janela sem identidade até outro evento qualquer.
        if let Some(window) = self.windows.get(id) {
            self.pending.push_back(Event::WindowOpenedOrChanged {
                window: ipc_window(window),
            });
        }
        self.emit_windows_changed();
        true
    }

    /// Alterna o modo flutuante de uma janela (janelas X11
    /// override-redirect, vindas do XWayland).
    pub fn set_window_floating(&mut self, id: u64, floating: bool) -> bool {
        if !self.windows.set_floating(id, floating) {
            return false;
        }
        // Mesmo motivo do `rename_window`: o shell só sabe da
        // janela pelos eventos.
        if let Some(window) = self.windows.get(id) {
            self.pending.push_back(Event::WindowOpenedOrChanged {
                window: ipc_window(window),
            });
        }
        self.emit_windows_changed();
        true
    }

    /// Altura do painel superior (config) para a área útil.
    pub fn set_panel_height(&mut self, panel_height: i32) {
        self.panel_height = panel_height.max(0);
    }

    /// Altura do painel superior em uso.
    pub fn panel_height(&self) -> i32 {
        self.panel_height
    }

    /// Define o placement de uma janela (snap/maximizar/tela
    /// cheia/flutuante), avisando o shell. A geometria do
    /// placement é aplicada pelo servidor (`window_ops`).
    pub fn set_window_placement(&mut self, id: u64, placement: Placement) -> bool {
        if !self.windows.set_placement(id, placement) {
            return false;
        }
        if let Some(window) = self.windows.get(id) {
            self.pending.push_back(Event::WindowOpenedOrChanged {
                window: ipc_window(window),
            });
        }
        self.emit_windows_changed();
        true
    }

    /// Define a geometria guardada para restaurar.
    pub fn set_window_restore_geometry(
        &mut self,
        id: u64,
        geometry: Option<(i32, i32, i32, i32)>,
    ) -> bool {
        self.windows.set_restore_geometry(id, geometry)
    }

    /// Minimiza/restaura uma janela, avisando o shell.
    pub fn set_window_minimized(&mut self, id: u64, minimized: bool) -> bool {
        if !self.windows.set_minimized(id, minimized) {
            return false;
        }
        if let Some(window) = self.windows.get(id) {
            self.pending.push_back(Event::WindowOpenedOrChanged {
                window: ipc_window(window),
            });
        }
        self.emit_windows_changed();
        true
    }

    /// Pede o fecho de uma janela: o pedido entra na fila e
    /// o servidor o entrega ao cliente (`xdg_toplevel.close`
    /// / fechar a janela X11) no próximo tick. A janela só
    /// sai do modelo quando o cliente a destrói — fechar por
    /// conta própria deixaria o cliente órfão com a
    /// superfície viva. `false` se a janela não existe.
    pub fn request_close_window(&mut self, id: u64) -> bool {
        if self.windows.get(id).is_none() {
            return false;
        }
        if !self.close_requests.contains(&id) {
            self.close_requests.push_back(id);
        }
        true
    }

    /// Pedidos de fecho pendentes (drena a fila; o servidor
    /// chama no tick).
    pub fn take_close_requests(&mut self) -> Vec<u64> {
        self.close_requests.drain(..).collect()
    }

    /// Aplica um evento de entrada ao modelo.
    pub fn apply_input(&mut self, event: CompositorInputEvent) {
        self.input.apply(event);
    }

    /// Eventos pendentes para o shell (drena a fila).
    pub fn take_events(&mut self) -> Vec<Event> {
        self.pending.drain(..).collect()
    }

    /// Foi pedido o encerramento (`Quit`)?
    pub fn shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }

    fn activate_workspace(&mut self, id: u64) -> bool {
        let previous = self.workspaces.focused().map(|ws| ws.id);
        if previous == Some(id) {
            return true;
        }
        if !self.workspaces.activate(id) {
            return false;
        }
        if let Some(prev) = previous {
            self.previous_workspace = Some(prev);
        }
        // O foco de janela segue o workspace: foca a janela
        // ativa dele se ela estiver visível; minimizada (ou
        // sumida) cai para a próxima focável do workspace;
        // vazio desfoca. Trocar de workspace nunca restaura
        // uma minimizada por conta própria.
        let target = self
            .workspaces
            .get(id)
            .and_then(|ws| ws.active_window_id)
            .filter(|window_id| {
                self.windows
                    .get(*window_id)
                    .is_some_and(|w| !w.minimized && w.workspace_id == id)
            })
            .or_else(|| self.windows.next_focusable(id, None));
        match target {
            Some(window_id) => {
                self.windows.focus(window_id);
                self.workspaces.set_active_window(id, Some(window_id));
            }
            None => {
                self.windows.defocus();
                self.workspaces.set_active_window(id, None);
            }
        }
        self.pending
            .push_back(Event::WorkspaceActivated { id, focused: true });
        self.emit_workspaces_changed();
        true
    }

    fn emit_windows_changed(&mut self) {
        let windows: Vec<polvo_ipc::Window> =
            self.windows.all().iter().map(|w| ipc_window(w)).collect();
        self.pending.push_back(Event::WindowsChanged { windows });
    }

    fn emit_workspaces_changed(&mut self) {
        let workspaces: Vec<polvo_ipc::Workspace> = self
            .workspaces
            .all()
            .iter()
            .map(|w| ipc_workspace(self, w))
            .collect();
        self.pending
            .push_back(Event::WorkspacesChanged { workspaces });
    }
}

impl Default for Compositor {
    fn default() -> Self {
        Self::new()
    }
}

/// Conversão janela do compositor → tipo do `polvo-ipc` (o que o
/// shell entende). `pid` não existe no modelo próprio.
fn ipc_window(window: &CompositorWindow) -> polvo_ipc::Window {
    polvo_ipc::Window {
        id: window.id,
        title: window.title.clone(),
        app_id: window.app_id.clone(),
        pid: None,
        workspace_id: Some(window.workspace_id),
        is_focused: window.focused,
        is_floating: window.floating,
    }
}

/// Conversão workspace do compositor → tipo do `polvo-ipc`.
fn ipc_workspace(compositor: &Compositor, ws: &Workspace) -> polvo_ipc::Workspace {
    let idx = compositor.workspaces.index_on_output(ws.id).unwrap_or(1);
    let is_active = compositor
        .workspaces
        .active_on(&ws.output)
        .map(|a| a.id == ws.id)
        .unwrap_or(false);
    let is_focused = compositor
        .workspaces
        .focused()
        .map(|f| f.id == ws.id)
        .unwrap_or(false);
    polvo_ipc::Workspace {
        id: ws.id,
        idx,
        name: ws.name.clone(),
        output: Some(ws.output.clone()),
        is_active,
        is_focused,
        active_window_id: ws.active_window_id,
    }
}

/// Adaptador do compositor próprio para o shell: implementa o
/// trait `WindowManager` sobre o `Compositor` em memória (ADR 0019).
///
/// Fase 11: o compositor é compartilhado (`Rc<RefCell>`) com o
/// servidor Wayland — o servidor e o shell veem o mesmo modelo
/// de janelas (a sessão local constrói o adaptador com
/// `from_shared` sobre o compositor do servidor).
pub struct LocalWindowManager {
    compositor: Rc<RefCell<Compositor>>,
    connected: bool,
}

impl LocalWindowManager {
    /// Adaptador novo, sobre um compositor já criado.
    pub fn new(compositor: Compositor) -> Self {
        Self {
            compositor: Rc::new(RefCell::new(compositor)),
            connected: false,
        }
    }

    /// Adaptador sobre um compositor já compartilhado (o da
    /// sessão local, que o servidor também alimenta).
    pub fn from_shared(compositor: Rc<RefCell<Compositor>>) -> Self {
        Self {
            compositor,
            connected: false,
        }
    }

    /// O compositor compartilhado por trás do adaptador.
    pub fn shared(&self) -> Rc<RefCell<Compositor>> {
        Rc::clone(&self.compositor)
    }

    /// O compositor por trás do adaptador (empréstimo de leitura).
    pub fn compositor(&self) -> std::cell::Ref<'_, Compositor> {
        self.compositor.borrow()
    }
}

impl WindowManager for LocalWindowManager {
    fn backend_name(&self) -> &'static str {
        "polvo-compositor"
    }

    fn connect_event_stream(&mut self) -> Result<()> {
        self.connected = true;
        // Como o Niri: o estado completo vai logo ao conectar.
        let mut compositor = self.compositor.borrow_mut();
        compositor.emit_windows_changed();
        compositor.emit_workspaces_changed();
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn poll_events(&mut self) -> Result<Vec<Event>> {
        Ok(self.compositor.borrow_mut().take_events())
    }

    fn reconnect(&mut self) -> Result<()> {
        self.connect_event_stream()
    }

    fn send_action(&mut self, action: &Action) -> Result<()> {
        let mut compositor = self.compositor.borrow_mut();
        let ok = match action {
            Action::FocusWindow { id } => compositor.focus_window(*id),
            // Fechar pelo shell pede o fecho ao cliente (fila
            // drenada pelo servidor no tick) — não fecha o
            // modelo por conta própria, senão o cliente fica
            // órfão com a superfície viva.
            Action::CloseWindow { id: Some(id) } => compositor.request_close_window(*id),
            Action::CloseWindow { id: None } => {
                let id = compositor.windows.focused().map(|w| w.id);
                match id {
                    Some(id) => compositor.request_close_window(id),
                    None => false,
                }
            }
            Action::FocusWorkspace {
                reference: WorkspaceReference::Index(index),
            } => compositor.focus_workspace_by_index(*index),
            Action::FocusWorkspace {
                reference: WorkspaceReference::Name(name),
            } => compositor.focus_workspace_by_name(name),
            Action::FocusWorkspaceDown {} => compositor.focus_workspace_neighbor(1),
            Action::FocusWorkspaceUp {} => compositor.focus_workspace_neighbor(-1),
            Action::FocusWorkspacePrevious {} => compositor.focus_workspace_previous(),
            Action::MoveWindowToWorkspace {
                window_id,
                reference,
            } => {
                let id = match window_id {
                    Some(id) => *id,
                    None => match compositor.windows.focused() {
                        Some(window) => window.id,
                        None => return Err(Error::Ipc("nenhuma janela focada".to_string())),
                    },
                };
                compositor.move_window_to_workspace(id, reference)
            }
            Action::Quit { .. } => {
                compositor.shutdown_requested = true;
                true
            }
        };
        if ok {
            Ok(())
        } else {
            Err(Error::Ipc(format!(
                "ação sem alvo no compositor: {action:?}"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::OutputMode;

    fn compositor_with_output() -> Compositor {
        let mut compositor = Compositor::new();
        let mut output = OutputState::new("HDMI-A-1");
        output.modes = vec![OutputMode {
            width: 1920,
            height: 1080,
            refresh_millihz: 60000,
        }];
        output.current_mode = Some(0);
        compositor.add_output(output);
        compositor
    }

    #[test]
    fn start_fails_cleanly_without_gpu() {
        assert!(matches!(Compositor::start(), Err(Error::Compositor(_))));
    }

    #[test]
    fn rename_window_emits_event_with_new_identity() {
        // Regressão da Fase 11: o app_id/título chegam depois
        // da abertura (xdg-shell) e o shell só os aprende por
        // evento — sem o evento, o painel mostraria a janela
        // sem identidade.
        let mut compositor = compositor_with_output();
        let id = compositor.open_window(None, None, None);
        let _ = compositor.take_events();
        assert!(compositor.rename_window(
            id,
            Some("org.example.App".to_string()),
            Some("App".to_string()),
        ));
        let events = compositor.take_events();
        assert!(events.iter().any(|e| matches!(
            e,
            Event::WindowOpenedOrChanged { window }
                if window.id == id
                    && window.app_id.as_deref() == Some("org.example.App")
                    && window.title.as_deref() == Some("App")
        )));
    }

    #[test]
    fn open_focus_close_flows_through_events() {
        let mut compositor = compositor_with_output();
        let a =
            compositor.open_window(Some("foot".to_string()), Some("Terminal".to_string()), None);
        let b = compositor.open_window(Some("firefox".to_string()), None, None);
        assert_eq!(compositor.windows.focused().unwrap().id, b);
        assert!(compositor.focus_window(a));
        assert_eq!(compositor.windows.focused().unwrap().id, a);
        let events = compositor.take_events();
        assert!(events.iter().any(|e| matches!(
            e,
            Event::WindowOpenedOrChanged { window } if window.id == b
        )));
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::WindowsChanged { .. })));
        assert!(compositor.close_window(a));
        assert_eq!(compositor.windows.focused().unwrap().id, b);
        assert!(compositor.take_events().iter().any(|e| matches!(
            e,
            Event::WindowClosed { id } if *id == a
        )));
    }

    #[test]
    fn workspace_focus_moves_window_focus_with_it() {
        let mut compositor = compositor_with_output();
        let a = compositor.open_window(Some("foot".to_string()), None, None);
        compositor.focus_workspace_by_index(2);
        // Workspace 2 vazio: nenhuma janela focada.
        assert_eq!(compositor.windows.focused(), None);
        assert_eq!(compositor.workspaces.focused().unwrap().id, 2);
        compositor.focus_workspace_by_index(1);
        assert_eq!(compositor.windows.focused().unwrap().id, a);
        assert!(compositor.focus_workspace_previous());
        assert_eq!(compositor.workspaces.focused().unwrap().id, 2);
    }

    #[test]
    fn local_window_manager_implements_the_shell_trait() {
        let mut wm = LocalWindowManager::new(compositor_with_output());
        assert_eq!(wm.backend_name(), "polvo-compositor");
        assert!(!wm.is_connected());
        wm.connect_event_stream().unwrap();
        assert!(wm.is_connected());
        // O connect reenvia o estado completo (como o Niri).
        let initial = wm.poll_events().unwrap();
        assert!(initial
            .iter()
            .any(|e| matches!(e, Event::WindowsChanged { .. })));
        assert!(initial
            .iter()
            .any(|e| matches!(e, Event::WorkspacesChanged { .. })));
        wm.send_action(&Action::FocusWorkspace {
            reference: WorkspaceReference::Index(1),
        })
        .unwrap();
        // Ação sem alvo falha limpo (não inventa janela).
        assert!(wm.send_action(&Action::FocusWindow { id: 999 }).is_err());
        assert!(wm
            .send_action(&Action::CloseWindow { id: Some(999) })
            .is_err());
        wm.send_action(&Action::Quit {
            skip_confirmation: true,
        })
        .unwrap();
        assert!(wm.compositor().shutdown_requested());
    }

    #[test]
    fn move_window_through_adapter_updates_workspaces() {
        let mut compositor = compositor_with_output();
        let a = compositor.open_window(Some("foot".to_string()), None, None);
        let mut wm = LocalWindowManager::new(compositor);
        wm.connect_event_stream().unwrap();
        wm.send_action(&Action::MoveWindowToWorkspace {
            window_id: Some(a),
            reference: WorkspaceReference::Index(2),
        })
        .unwrap();
        assert_eq!(wm.compositor().windows.get(a).unwrap().workspace_id, 2);
        wm.send_action(&Action::FocusWorkspace {
            reference: WorkspaceReference::Name("web".to_string()),
        })
        .unwrap();
        assert_eq!(
            wm.compositor()
                .workspaces
                .focused()
                .unwrap()
                .name
                .as_deref(),
            Some("web")
        );
    }

    #[test]
    fn input_events_reach_the_model() {
        let mut compositor = compositor_with_output();
        compositor.apply_input(CompositorInputEvent::PointerMotion { x: 100.0, y: 50.0 });
        assert_eq!(compositor.input().pointer(), (100.0, 50.0));
    }
}
