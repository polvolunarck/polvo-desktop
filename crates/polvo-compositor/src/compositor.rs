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

/// Troca de workspace registada pelo modelo para o
/// servidor animar o deslize (ADR 0051): origem e destino
/// com os índices de ANTES da normalização dinâmica (o
/// workspace vazio de origem pode sumir ao sair dele, e a
/// direção do deslize vem destes índices). O servidor
/// consome o registo no tick (`take_workspace_switch`);
/// trocar de novo antes do tick substitui o registo — o
/// deslize parte do estado corrente, sem fila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSwitch {
    /// Workspace de origem.
    pub from_id: u64,
    /// Índice 1-based da origem antes da troca.
    pub from_index: u8,
    /// Workspace de destino.
    pub to_id: u64,
    /// Índice 1-based do destino antes da troca.
    pub to_index: u8,
    /// Saída da troca.
    pub output: String,
}

/// O compositor próprio (estado; sem loop de eventos nesta fase).
pub struct Compositor {
    outputs: OutputSet,
    windows: WindowManagerState,
    workspaces: WorkspaceSet,
    surfaces: SurfaceRegistry,
    input: InputState,
    session: Option<CompositorSession>,
    pending: VecDeque<Event>,
    /// Espelho dos eventos para os clientes IPC externos
    /// (o shell como processo separado — ADR 0050). O
    /// `pending` é do shell embutido (`LocalWindowManager`);
    /// sem o espelho, um drenaria os eventos do outro. O
    /// servidor IPC drena isto a cada tick (descarta se não
    /// há cliente de eventos — nunca cresce sem limite).
    broadcast: VecDeque<Event>,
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
    /// Última troca de workspace aguardando o servidor
    /// animar o deslize (ADR 0051; ver `WorkspaceSwitch`).
    workspace_switch: Option<WorkspaceSwitch>,
    /// Janela desminimizada por `focus_window` aguardando o
    /// servidor animar o restaurar (ADR 0051). Só a última:
    /// o tick consome a cada 16 ms.
    unminimized_window: Option<u64>,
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
            broadcast: VecDeque::new(),
            previous_workspace: None,
            shutdown_requested: false,
            panel_height: polvo_config::Config::default().panel_height as i32,
            close_requests: VecDeque::new(),
            workspace_switch: None,
            unminimized_window: None,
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
        // Janela nova no vazio do fim faz nascer o próximo
        // vazio (política dinâmica — ADR 0050).
        self.normalize_workspaces_of(workspace);
        if let Some(window) = self.windows.get(id) {
            self.push_event(Event::WindowOpenedOrChanged {
                window: ipc_window(window),
            });
        }
        self.emit_windows_changed();
        self.emit_workspaces_changed();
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
            // Fechar a última janela de um workspace do meio
            // (não ativo) remove-o; o ativo vazio fica até o
            // usuário sair dele (ADR 0050).
            self.normalize_workspaces_of(ws);
        }
        self.push_event(Event::WindowClosed { id });
        self.emit_windows_changed();
        self.emit_workspaces_changed();
        true
    }

    /// Foca uma janela. `false` se não existe. Focar uma
    /// minimizada restaura-a (clique no dock/overview,
    /// Alt+Tab) e focar uma de outro workspace troca para o
    /// workspace dela — é o comportamento do GNOME, e é o
    /// que o clique num cartão do overview espera.
    pub fn focus_window(&mut self, id: u64) -> bool {
        let Some((workspace_id, was_minimized)) =
            self.windows.get(id).map(|w| (w.workspace_id, w.minimized))
        else {
            return false;
        };
        if self.workspaces.focused().map(|ws| ws.id) != Some(workspace_id) {
            self.activate_workspace(workspace_id);
        }
        self.windows.set_minimized(id, false);
        if was_minimized {
            // O servidor anima o restaurar no tick (ADR 0051).
            self.unminimized_window = Some(id);
        }
        if !self.windows.focus(id) {
            return false;
        }
        if let Some(window) = self.windows.get(id) {
            let ws = window.workspace_id;
            self.workspaces.set_active_window(ws, Some(id));
            self.push_event(Event::WindowFocusChanged { id: Some(id) });
        }
        self.emit_windows_changed();
        true
    }

    /// Foca um workspace por índice 1-based na saída focada.
    /// Índice que não existe NÃO cria nada (ADR 0050, estilo
    /// GNOME): o destino novo é só o vazio do fim, que já
    /// existe na lista.
    pub fn focus_workspace_by_index(&mut self, index: u8) -> bool {
        let output = match self.focused_output() {
            Some(output) => output,
            None => return false,
        };
        match self.workspaces.by_index(&output, index) {
            Some(ws) => {
                let id = ws.id;
                self.activate_workspace(id)
            }
            None => false,
        }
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
    /// saída da janela). Índice que não existe não cria nada
    /// (ADR 0050); nome cria o workspace nomeado. Com
    /// `follow`, troca para o workspace destino e foca a
    /// janela (o atalho Super+Shift+N do GNOME); sem, a
    /// janela sai de vista e o foco fica no workspace atual
    /// (ação do shell). `false` se a janela/destino não existe.
    pub fn move_window_to_workspace(
        &mut self,
        window_id: u64,
        reference: &WorkspaceReference,
        follow: bool,
    ) -> bool {
        let Some(window) = self.windows.get(window_id) else {
            return false;
        };
        let origin_workspace = window.workspace_id;
        let was_focused = window.focused;
        let output = self
            .workspaces
            .get(origin_workspace)
            .map(|ws| ws.output.clone())
            .or_else(|| self.focused_output())
            .unwrap_or_else(|| "HDMI-A-1".to_string());
        let target = match reference {
            WorkspaceReference::Index(index) => match self.workspaces.by_index(&output, *index) {
                Some(ws) => ws.id,
                None => return false,
            },
            WorkspaceReference::Name(name) => self.workspaces.by_name_or_create(&output, name),
        };
        if target == origin_workspace {
            return true;
        }
        if !self.windows.move_to_workspace(window_id, target) {
            return false;
        }
        self.workspaces.set_active_window(target, Some(window_id));
        if follow {
            // A origem não pode ficar apontando para a janela
            // que saiu (active_window_id velho no IPC): a
            // ativa dela passa a ser a próxima focável que
            // ficou, ou nenhuma.
            let next_origin = self
                .windows
                .next_focusable(origin_workspace, Some(window_id));
            self.workspaces
                .set_active_window(origin_workspace, next_origin);
            // Segue a janela: troca de workspace e foca-a
            // (desminimizando, como o foco normal).
            self.activate_workspace(target);
            self.focus_window(window_id);
        } else {
            // A janela ativa/foco da origem podem ter mudado:
            // se a que saiu era a focada, o foco vai para a
            // mais recente que ficou (ou some, se não há).
            if was_focused {
                match self
                    .windows
                    .next_focusable(origin_workspace, Some(window_id))
                {
                    Some(next) => {
                        self.windows.focus(next);
                    }
                    None => self.windows.defocus(),
                }
            }
            let next = self
                .windows
                .focused()
                .filter(|w| w.workspace_id == origin_workspace)
                .map(|w| w.id)
                .or_else(|| self.windows.next_focusable(origin_workspace, None));
            self.workspaces.set_active_window(origin_workspace, next);
        }
        // Mover para o vazio do fim faz nascer o próximo
        // vazio; a origem vazia do meio some (se não ativa).
        self.normalize_workspaces_on(&output);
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
            self.push_event(Event::WindowOpenedOrChanged {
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
            self.push_event(Event::WindowOpenedOrChanged {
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
            self.push_event(Event::WindowOpenedOrChanged {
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
            self.push_event(Event::WindowOpenedOrChanged {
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

    /// Eventos pendentes para o shell embutido (drena a fila).
    pub fn take_events(&mut self) -> Vec<Event> {
        self.pending.drain(..).collect()
    }

    /// Eventos para os clientes IPC externos (drena o
    /// espelho — ver o campo `broadcast`).
    pub fn take_broadcast_events(&mut self) -> Vec<Event> {
        self.broadcast.drain(..).collect()
    }

    /// Enfileira um evento para o shell embutido E para os
    /// clientes IPC externos.
    fn push_event(&mut self, event: Event) {
        self.broadcast.push_back(event.clone());
        self.pending.push_back(event);
    }

    /// Pede ao shell para alternar o overview (toque em
    /// Super — ADR 0050). Quem abre/fecha é o shell; o
    /// compositor só avisa pelos dois canais de evento.
    pub fn request_overview_toggle(&mut self) {
        self.push_event(Event::OverviewToggle);
    }

    /// Aplica a política dinâmica de workspaces (ADR 0050)
    /// na saída do workspace dado: um vazio no fim, vazios
    /// do meio removidos (menos o ativo/nomeados).
    fn normalize_workspaces_of(&mut self, workspace_id: u64) {
        let Some(output) = self
            .workspaces
            .get(workspace_id)
            .map(|ws| ws.output.clone())
        else {
            return;
        };
        self.normalize_workspaces_on(&output);
    }

    fn normalize_workspaces_on(&mut self, output: &str) {
        // `has_windows` empresta `self.windows` enquanto
        // `normalize_dynamic` muta `self.workspaces`: a
        // contagem vai fotografada antes.
        let occupied: std::collections::HashSet<u64> =
            self.windows.all().iter().map(|w| w.workspace_id).collect();
        let removed = self
            .workspaces
            .normalize_dynamic(output, |id| occupied.contains(&id));
        if let Some(previous) = self.previous_workspace {
            if removed.contains(&previous) {
                self.previous_workspace = None;
            }
        }
    }

    /// Janelas no formato do IPC (snapshot para o servidor
    /// IPC responder `Windows`/`FocusedWindow`).
    pub fn ipc_windows(&self) -> Vec<polvo_ipc::Window> {
        self.windows.all().iter().map(|w| ipc_window(w)).collect()
    }

    /// Workspaces no formato do IPC (snapshot idem).
    pub fn ipc_workspaces(&self) -> Vec<polvo_ipc::Workspace> {
        self.workspaces
            .all()
            .iter()
            .map(|w| ipc_workspace(self, w))
            .collect()
    }

    /// Aplica uma ação do IPC (shell embutido ou externo —
    /// o mesmo caminho). `false` = ação sem alvo.
    pub fn apply_action(&mut self, action: &Action) -> bool {
        match action {
            Action::FocusWindow { id } => self.focus_window(*id),
            // Fechar pelo shell pede o fecho ao cliente (fila
            // drenada pelo servidor no tick) — não fecha o
            // modelo por conta própria, senão o cliente fica
            // órfão com a superfície viva.
            Action::CloseWindow { id: Some(id) } => self.request_close_window(*id),
            Action::CloseWindow { id: None } => match self.windows.focused().map(|w| w.id) {
                Some(id) => self.request_close_window(id),
                None => false,
            },
            Action::FocusWorkspace {
                reference: WorkspaceReference::Index(index),
            } => self.focus_workspace_by_index(*index),
            Action::FocusWorkspace {
                reference: WorkspaceReference::Name(name),
            } => self.focus_workspace_by_name(name),
            Action::FocusWorkspaceDown {} => self.focus_workspace_neighbor(1),
            Action::FocusWorkspaceUp {} => self.focus_workspace_neighbor(-1),
            Action::FocusWorkspacePrevious {} => self.focus_workspace_previous(),
            Action::MoveWindowToWorkspace {
                window_id,
                reference,
            } => {
                let id = match window_id {
                    Some(id) => *id,
                    None => match self.windows.focused() {
                        Some(window) => window.id,
                        None => return false,
                    },
                };
                self.move_window_to_workspace(id, reference, false)
            }
            Action::Quit { .. } => {
                self.shutdown_requested = true;
                true
            }
        }
    }

    /// Foi pedido o encerramento (`Quit`)?
    pub fn shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }

    /// Troca de workspace pendente para o servidor animar
    /// o deslize (drena o registo; ADR 0051).
    pub fn take_workspace_switch(&mut self) -> Option<WorkspaceSwitch> {
        self.workspace_switch.take()
    }

    /// Janela desminimizada por foco pendente para o
    /// servidor animar o restaurar (drena; ADR 0051).
    pub fn take_unminimized_window(&mut self) -> Option<u64> {
        self.unminimized_window.take()
    }

    fn activate_workspace(&mut self, id: u64) -> bool {
        let previous = self.workspaces.focused().map(|ws| ws.id);
        if previous == Some(id) {
            return true;
        }
        // Índices ANTES da ativação/normalização: a origem
        // vazia pode sumir ao sair dela e a direção do
        // deslize (ADR 0051) vem daqui.
        let switch = previous.and_then(|from_id| {
            let from_index = self.workspaces.index_on_output(from_id)?;
            let to_index = self.workspaces.index_on_output(id)?;
            let output = self.workspaces.get(id)?.output.clone();
            Some(WorkspaceSwitch {
                from_id,
                from_index,
                to_id: id,
                to_index,
                output,
            })
        });
        if !self.workspaces.activate(id) {
            return false;
        }
        if let Some(prev) = previous {
            self.previous_workspace = Some(prev);
        }
        if switch.is_some() {
            self.workspace_switch = switch;
        }
        // O foco de janela segue o workspace: vai para a
        // janela mais recentemente usada dele que não esteja
        // minimizada (a MRU filtrada pelo workspace — ADR
        // 0050); sem nenhuma, desfoca (sem foco preso na
        // janela do workspace anterior). Trocar de workspace
        // nunca restaura uma minimizada por conta própria.
        let target = self.windows.next_focusable(id, None).or_else(|| {
            self.workspaces
                .get(id)
                .and_then(|ws| ws.active_window_id)
                .filter(|window_id| {
                    self.windows
                        .get(*window_id)
                        .is_some_and(|w| !w.minimized && w.workspace_id == id)
                })
        });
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
        // Sair de um workspace vazio do meio remove-o (o
        // ativo vazio só fica enquanto você está nele).
        self.normalize_workspaces_of(id);
        self.push_event(Event::WorkspaceActivated { id, focused: true });
        self.emit_windows_changed();
        self.emit_workspaces_changed();
        true
    }

    fn emit_windows_changed(&mut self) {
        let windows: Vec<polvo_ipc::Window> =
            self.windows.all().iter().map(|w| ipc_window(w)).collect();
        self.push_event(Event::WindowsChanged { windows });
    }

    fn emit_workspaces_changed(&mut self) {
        let workspaces: Vec<polvo_ipc::Workspace> = self
            .workspaces
            .all()
            .iter()
            .map(|w| ipc_workspace(self, w))
            .collect();
        self.push_event(Event::WorkspacesChanged { workspaces });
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
        is_minimized: window.minimized,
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
        // O mesmo caminho das ações do shell externo (IPC):
        // `Compositor::apply_action`.
        if self.compositor.borrow_mut().apply_action(action) {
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
    #[test]
    fn dynamic_workspaces_gnome_lifecycle() {
        let mut compositor = compositor_with_output();
        // Início: um workspace vazio (o do fim).
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 1);
        // Janela nova abre no atual e nasce o vazio do fim.
        let a = compositor.open_window(Some("foot".to_string()), None, None);
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 2);
        assert_eq!(compositor.windows.get(a).unwrap().workspace_id, 1);
        // Super+9 sem workspace 9: nada acontece (não cria).
        assert!(!compositor.focus_workspace_by_index(9));
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 2);
        assert_eq!(compositor.workspaces.focused().unwrap().id, 1);
        // Ir ao vazio do fim e abrir janela lá: nasce outro.
        assert!(compositor.focus_workspace_by_index(2));
        assert_eq!(compositor.windows.focused(), None);
        let b = compositor.open_window(Some("foot".to_string()), None, None);
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 3);
        // Regressão (prova VM): a origem não aponta mais
        // para a janela que saiu seguindo.
        assert_eq!(
            compositor.workspaces.get(1).unwrap().active_window_id,
            Some(a)
        );
        assert_eq!(
            compositor
                .workspaces
                .index_on_output(compositor.windows.get(b).unwrap().workspace_id),
            Some(2)
        );
        // Fechar a janela do workspace 1 (não ativo): ele
        // some e os índices compactam.
        assert!(compositor.close_window(a));
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 2);
        assert_eq!(
            compositor
                .workspaces
                .index_on_output(compositor.windows.get(b).unwrap().workspace_id),
            Some(1)
        );
        // Fechar a última do ativo: o ativo vazio FICA (não
        // joga o usuário para outro workspace)...
        assert!(compositor.close_window(b));
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 2);
        assert_eq!(compositor.windows.focused(), None);
        // ...e some quando o usuário sai dele.
        assert!(compositor.focus_workspace_neighbor(1));
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 1);
        // No vazio do fim, "seguinte" não cria outro.
        assert!(!compositor.focus_workspace_neighbor(1));
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 1);
    }

    #[test]
    fn switch_focuses_most_recent_and_focus_window_switches_workspace() {
        let mut compositor = compositor_with_output();
        let a = compositor.open_window(Some("a".to_string()), None, None);
        let b = compositor.open_window(Some("b".to_string()), None, None);
        // MRU do workspace 1: b, a. Focar `a` inverte.
        assert!(compositor.focus_window(a));
        assert!(compositor.focus_workspace_by_index(2));
        let c = compositor.open_window(Some("c".to_string()), None, None);
        // Voltar: foco na mais recente do workspace 1 (`a`).
        assert!(compositor.focus_workspace_by_index(1));
        assert_eq!(compositor.windows.focused().unwrap().id, a);
        // Focar janela de outro workspace troca para ele
        // (clique no cartão do overview).
        assert!(compositor.focus_window(c));
        assert_eq!(compositor.windows.focused().unwrap().id, c);
        assert_eq!(
            compositor.workspaces.focused().unwrap().id,
            compositor.windows.get(c).unwrap().workspace_id
        );
        let _ = b;
    }

    #[test]
    fn move_window_follow_and_stay() {
        let mut compositor = compositor_with_output();
        let a = compositor.open_window(Some("a".to_string()), None, None);
        let b = compositor.open_window(Some("b".to_string()), None, None);
        // Mover a focada (b) ao vazio do fim seguindo: troca
        // de workspace, foco nela, nasce o próximo vazio e
        // o workspace 1 fica com `a`.
        assert!(compositor.move_window_to_workspace(b, &WorkspaceReference::Index(2), true));
        assert_eq!(compositor.windows.focused().unwrap().id, b);
        assert_eq!(
            compositor.workspaces.focused().unwrap().id,
            compositor.windows.get(b).unwrap().workspace_id
        );
        assert_eq!(compositor.workspaces.on_output("HDMI-A-1").len(), 3);
        // Regressão (prova VM): a origem não aponta mais
        // para a janela que saiu seguindo.
        assert_eq!(
            compositor.workspaces.get(1).unwrap().active_window_id,
            Some(a)
        );
        // Mover sem seguir (ação do shell): volta `b` ao 1
        // sem trocar de workspace; o foco fica onde está
        // (workspace 2, agora vazio -> sem foco preso).
        assert!(compositor.move_window_to_workspace(b, &WorkspaceReference::Index(1), false));
        assert_eq!(compositor.windows.focused(), None);
        assert_eq!(compositor.windows.get(a).unwrap().workspace_id, 1);
        assert_eq!(compositor.windows.get(b).unwrap().workspace_id, 1);
        // Destino inexistente: não cria, não move.
        assert!(!compositor.move_window_to_workspace(b, &WorkspaceReference::Index(9), true));
        assert_eq!(compositor.windows.get(b).unwrap().workspace_id, 1);
    }

    #[test]
    fn workspace_switch_and_unminimize_are_recorded_for_animation() {
        let mut compositor = compositor_with_output();
        let a = compositor.open_window(Some("a".to_string()), None, None);
        // Abrir não é troca nem desminimizar.
        assert_eq!(compositor.take_workspace_switch(), None);
        assert_eq!(compositor.take_unminimized_window(), None);
        // Trocar regista origem/destino com índices de antes
        // da normalização; consumir drena.
        assert!(compositor.focus_workspace_by_index(2));
        let switch = compositor.take_workspace_switch().expect("troca registada");
        assert_eq!(switch.from_index, 1);
        assert_eq!(switch.to_index, 2);
        assert_eq!(switch.output, "HDMI-A-1");
        assert_eq!(compositor.take_workspace_switch(), None);
        // Trocar para o mesmo workspace não regista nada.
        assert!(compositor.focus_workspace_by_index(2));
        assert_eq!(compositor.take_workspace_switch(), None);
        // Focar minimizada regista o desminimizar; focar de
        // novo (já restaurada) não.
        assert!(compositor.focus_workspace_by_index(1));
        let _ = compositor.take_workspace_switch();
        assert!(compositor.set_window_minimized(a, true));
        assert!(compositor.focus_window(a));
        assert_eq!(compositor.take_unminimized_window(), Some(a));
        assert!(compositor.focus_window(a));
        assert_eq!(compositor.take_unminimized_window(), None);
    }
}
