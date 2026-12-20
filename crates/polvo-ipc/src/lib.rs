//! IPC do Niri — FASE 4 (protocolo real).
//!
//! O Niri expõe um socket Unix cujo caminho vem da variável de ambiente
//! `NIRI_SOCKET` (definida dentro da sessão Niri). O protocolo é o do
//! crate `niri-ipc` (conferido contra a fonte 25.2.0 em docs.rs em
//! 2026-12-08; ver `docs/decisions/0008-shell-fase4.md`):
//!
//! - Cada conexão trata **uma** requisição: o cliente escreve uma linha
//!   JSON e lê uma linha de resposta `{"Ok": ...}` / `{"Err": "..."}`.
//! - Requisições: `"EventStream"`, `"Windows"`, `"Workspaces"`,
//!   `"Outputs"`, `"FocusedWindow"`, `{"Action": {...}}`.
//! - O stream de eventos dá o estado completo logo ao conectar
//!   (`WorkspacesChanged` / `WindowsChanged` primeiro); não é preciso
//!   pedir o estado inicial separadamente.
//! - Eventos são enums serde com tagging externo: um objeto com uma
//!   única chave, o nome da variante
//!   (`{"WindowFocusChanged": {"id": 5}}`).
//! - Ações usam conexões one-shot novas (o mesmo padrão do
//!   `niri msg action ...`); a conexão do event stream é só de
//!   leitura depois do `EventStream`.
//!
//! Correção importante: a Fase 1 esperava `{"Event": "..."}` — esse
//! formato **não existe** no Niri e foi substituído aqui.
//!
//! Parse tolerante: campos desconhecidos são ignorados (o `niri-ipc`
//! não é API-estável entre versões; o Niri do Polvo OS é 26.x e esta
//! tipagem foi conferida contra a 25.2.0) e eventos desconhecidos
//! viram `Event::Unknown` com o JSON cru, nunca erro.
//!
//! O MESMO formato de fio serve ao IPC do compositor próprio
//! (ADR 0050): o `polvo-compositor` escuta um socket Unix
//! (`POLVO_COMPOSITOR_SOCKET`, exportado pela sessão para os
//! filhos) e fala requisições/respostas/eventos idênticos aos do
//! Niri, mais dois campos/eventos que o Niri não tem
//! (`Window::is_minimized` e `Event::OverviewToggle` — o toque
//! em Super pedindo o overview ao shell). Assim o shell usa um
//! cliente só (`IpcClient`) para os dois compositores e o
//! servidor do compositor reutiliza os tipos daqui, sem um
//! segundo protocolo para manter.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use polvo_core::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Variável com o socket IPC do Niri (sessão Niri).
pub const NIRI_SOCKET_ENV: &str = "NIRI_SOCKET";
/// Variável com o socket IPC do compositor próprio (a sessão
/// do `polvo-compositor` a exporta para os filhos — ADR 0050).
pub const POLVO_SOCKET_ENV: &str = "POLVO_COMPOSITOR_SOCKET";

fn socket_path_from(env: &str) -> Option<String> {
    std::env::var(env).ok().filter(|v| !v.trim().is_empty())
}

/// Caminho do socket IPC do Niri, se a sessão o exportou.
pub fn socket_path() -> Option<String> {
    socket_path_from(NIRI_SOCKET_ENV)
}

/// Caminho do socket IPC do compositor próprio, se a sessão o
/// exportou.
pub fn polvo_socket_path() -> Option<String> {
    socket_path_from(POLVO_SOCKET_ENV)
}

/// Há uma sessão Niri neste ambiente? (socket exportado).
pub fn niri_available() -> bool {
    socket_path().is_some()
}

/// Há uma sessão do compositor próprio neste ambiente?
pub fn polvo_available() -> bool {
    polvo_socket_path().is_some()
}

/// Janela toplevel, como o Niri a descreve (`niri-ipc` 25.2.0).
/// Campos com `default` toleram versões do protocolo que os omitam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    /// Id único enquanto a janela está aberta. Não presumir ordem.
    pub id: u64,
    /// Título, se definido.
    #[serde(default)]
    pub title: Option<String>,
    /// Application ID, se definido.
    #[serde(default)]
    pub app_id: Option<String>,
    /// PID que criou a conexão Wayland da janela, se conhecido.
    #[serde(default)]
    pub pid: Option<i32>,
    /// Id do workspace da janela, se houver.
    #[serde(default)]
    pub workspace_id: Option<u64>,
    /// Se a janela está focada (0 ou 1 janela focada por vez).
    #[serde(default)]
    pub is_focused: bool,
    /// Se a janela está flutuante (senão, está no tiling).
    #[serde(default)]
    pub is_floating: bool,
    /// Se a janela está minimizada. O Niri não expõe isto
    /// (fica `false` na 1ª geração); o compositor próprio
    /// expõe de verdade (ADR 0050) — o overview mostra o
    /// estado real em vez de fingir que a janela está visível.
    #[serde(default)]
    pub is_minimized: bool,
}

impl Window {
    /// Título para exibição: título, senão app_id, senão "Janela".
    pub fn display_title(&self) -> String {
        match self.title.as_deref().filter(|t| !t.trim().is_empty()) {
            Some(t) => t.to_string(),
            None => match self.app_id.as_deref().filter(|a| !a.is_empty()) {
                Some(a) => a.to_string(),
                None => format!("Janela {}", self.id),
            },
        }
    }
}

/// Um workspace (`niri-ipc` 25.2.0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// Id único, estável mesmo se o workspace mudar de monitor.
    pub id: u64,
    /// Índice no monitor (muda com reordenação; não é id).
    pub idx: u8,
    /// Nome opcional do workspace.
    #[serde(default)]
    pub name: Option<String>,
    /// Nome da saída onde está (`None` sem saídas conectadas).
    #[serde(default)]
    pub output: Option<String>,
    /// Se é o workspace ativo da sua saída.
    #[serde(default)]
    pub is_active: bool,
    /// Se é o workspace focado (só um em todas as saídas).
    #[serde(default)]
    pub is_focused: bool,
    /// Id da janela ativa do workspace, se houver.
    #[serde(default)]
    pub active_window_id: Option<u64>,
}

impl Workspace {
    /// Nome para exibição: nome, senão "Área N" (idx é 1-based no Niri).
    pub fn display_name(&self) -> String {
        match self.name.as_deref().filter(|n| !n.trim().is_empty()) {
            Some(n) => n.to_string(),
            None => format!("Área {}", self.idx),
        }
    }
}

/// Layouts de teclado configurados (`niri-ipc` 25.2.0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardLayouts {
    /// Nomes XKB dos layouts configurados.
    #[serde(default)]
    pub names: Vec<String>,
    /// Índice do layout ativo em `names`.
    #[serde(default)]
    pub current_idx: u8,
}

/// Evento do compositor (`niri-ipc` 25.2.0, tagging externo).
/// Variante desconhecida vira `Unknown` com o JSON cru.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A configuração de workspaces mudou (substitui a anterior).
    WorkspacesChanged { workspaces: Vec<Workspace> },
    /// Um workspace foi ativado numa saída.
    WorkspaceActivated { id: u64, focused: bool },
    /// A janela ativa de um workspace mudou.
    WorkspaceActiveWindowChanged {
        workspace_id: u64,
        active_window_id: Option<u64>,
    },
    /// A configuração de janelas mudou (substitui a anterior).
    WindowsChanged { windows: Vec<Window> },
    /// Uma janela abriu ou mudou.
    WindowOpenedOrChanged { window: Window },
    /// Uma janela fechou.
    WindowClosed { id: u64 },
    /// O foco de janela mudou (`None` = nenhuma janela focada).
    WindowFocusChanged { id: Option<u64> },
    /// Os layouts de teclado configurados mudaram.
    KeyboardLayoutsChanged { keyboard_layouts: KeyboardLayouts },
    /// O layout de teclado ativo trocou.
    KeyboardLayoutSwitched { idx: u8 },
    /// Pedido para alternar o overview (toque em Super no
    /// compositor próprio — ADR 0050). O Niri nunca envia
    /// isto; no shell, abre o overview se fechado e fecha
    /// se aberto.
    OverviewToggle,
    /// Qualquer outro evento, com o JSON original intacto.
    Unknown(Value),
}

/// Forma tipada interna para o parse/serialização serde; a
/// conversão para `Event` preserva variantes desconhecidas
/// como `Unknown`. A serialização é o lado servidor do IPC do
/// compositor próprio (ADR 0050) — mesmo fio do Niri.
#[derive(Debug, Serialize, Deserialize)]
enum EventWire {
    WorkspacesChanged {
        workspaces: Vec<Workspace>,
    },
    WorkspaceActivated {
        id: u64,
        focused: bool,
    },
    WorkspaceActiveWindowChanged {
        workspace_id: u64,
        active_window_id: Option<u64>,
    },
    WindowsChanged {
        windows: Vec<Window>,
    },
    WindowOpenedOrChanged {
        window: Window,
    },
    WindowClosed {
        id: u64,
    },
    WindowFocusChanged {
        id: Option<u64>,
    },
    KeyboardLayoutsChanged {
        keyboard_layouts: KeyboardLayouts,
    },
    KeyboardLayoutSwitched {
        idx: u8,
    },
    OverviewToggle,
}

impl Event {
    /// JSON do evento no fio (uma linha, tagging externo) —
    /// o lado servidor do IPC do compositor próprio.
    /// `Unknown` volta a ser o JSON original.
    pub fn to_json(&self) -> String {
        let wire = match self {
            Event::WorkspacesChanged { workspaces } => EventWire::WorkspacesChanged {
                workspaces: workspaces.clone(),
            },
            Event::WorkspaceActivated { id, focused } => EventWire::WorkspaceActivated {
                id: *id,
                focused: *focused,
            },
            Event::WorkspaceActiveWindowChanged {
                workspace_id,
                active_window_id,
            } => EventWire::WorkspaceActiveWindowChanged {
                workspace_id: *workspace_id,
                active_window_id: *active_window_id,
            },
            Event::WindowsChanged { windows } => EventWire::WindowsChanged {
                windows: windows.clone(),
            },
            Event::WindowOpenedOrChanged { window } => EventWire::WindowOpenedOrChanged {
                window: window.clone(),
            },
            Event::WindowClosed { id } => EventWire::WindowClosed { id: *id },
            Event::WindowFocusChanged { id } => EventWire::WindowFocusChanged { id: *id },
            Event::KeyboardLayoutsChanged { keyboard_layouts } => {
                EventWire::KeyboardLayoutsChanged {
                    keyboard_layouts: keyboard_layouts.clone(),
                }
            }
            Event::KeyboardLayoutSwitched { idx } => {
                EventWire::KeyboardLayoutSwitched { idx: *idx }
            }
            Event::OverviewToggle => EventWire::OverviewToggle,
            Event::Unknown(value) => return value.to_string(),
        };
        serde_json::to_string(&wire).unwrap_or_else(|_| "\"OverviewToggle\"".to_string())
    }
}

/// Valida e classifica um evento JSON do stream do Niri.
/// JSON inválido é erro; JSON válido com variante desconhecida é
/// `Unknown`, nunca erro.
pub fn parse_event(text: &str) -> Result<Event> {
    let value: Value = serde_json::from_str(text)?;
    match serde_json::from_value::<EventWire>(value.clone()) {
        Ok(wire) => Ok(match wire {
            EventWire::WorkspacesChanged { workspaces } => Event::WorkspacesChanged { workspaces },
            EventWire::WorkspaceActivated { id, focused } => {
                Event::WorkspaceActivated { id, focused }
            }
            EventWire::WorkspaceActiveWindowChanged {
                workspace_id,
                active_window_id,
            } => Event::WorkspaceActiveWindowChanged {
                workspace_id,
                active_window_id,
            },
            EventWire::WindowsChanged { windows } => Event::WindowsChanged { windows },
            EventWire::WindowOpenedOrChanged { window } => Event::WindowOpenedOrChanged { window },
            EventWire::WindowClosed { id } => Event::WindowClosed { id },
            EventWire::WindowFocusChanged { id } => Event::WindowFocusChanged { id },
            EventWire::KeyboardLayoutsChanged { keyboard_layouts } => {
                Event::KeyboardLayoutsChanged { keyboard_layouts }
            }
            EventWire::KeyboardLayoutSwitched { idx } => Event::KeyboardLayoutSwitched { idx },
            EventWire::OverviewToggle => Event::OverviewToggle,
        }),
        Err(_) => Ok(Event::Unknown(value)),
    }
}

/// Referência a workspace por índice (1-based no monitor) ou nome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceReference {
    Index(u8),
    Name(String),
}

/// Ação do Niri (subconjunto usado pelo shell; grafia igual à do
/// `niri-ipc` 25.2.0 / `niri msg action`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    /// Fecha uma janela (`None` = a focada).
    CloseWindow {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    /// Foca uma janela pelo id.
    FocusWindow { id: u64 },
    /// Foca um workspace por referência (índice ou nome).
    FocusWorkspace { reference: WorkspaceReference },
    /// Foca o workspace abaixo.
    FocusWorkspaceDown {},
    /// Foca o workspace acima.
    FocusWorkspaceUp {},
    /// Foca o workspace anterior.
    FocusWorkspacePrevious {},
    /// Move uma janela para um workspace (`None` = a focada).
    MoveWindowToWorkspace {
        #[serde(skip_serializing_if = "Option::is_none")]
        window_id: Option<u64>,
        reference: WorkspaceReference,
    },
    /// Sai do Niri (logout da sessão gráfica). `skip_confirmation`
    /// pula o "Enter para confirmar" do Niri — o shell usa
    /// `false` (o Niri pede confirmação); o `polvo-settings logout`
    /// também usa `false`. Variante conferida no `niri-ipc`
    /// 25.2.0/26.x (Fase 6).
    Quit { skip_confirmation: bool },
}

impl Action {
    /// JSON da requisição completa (`{"Action": {...}}`).
    pub fn request_json(&self) -> String {
        serde_json::to_string(&Request::Action(self.clone()))
            .unwrap_or_else(|_| "\"ReturnError\"".to_string())
    }
}

/// Requisição ao Niri (uma por conexão, uma linha JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Version,
    Outputs,
    Workspaces,
    Windows,
    FocusedWindow,
    Action(Action),
    EventStream,
}

impl Request {
    /// Serializa como o Niri espera (string JSON para unitários,
    /// objeto para variantes com dados).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "\"ReturnError\"".to_string())
    }
}

/// Parse de uma requisição no fio — o lado servidor do IPC do
/// compositor próprio (ADR 0050). JSON/requisição desconhecida
/// é erro (o servidor responde `{"Err": ...}` e fecha).
pub fn parse_request(text: &str) -> Result<Request> {
    serde_json::from_str(text).map_err(|e| Error::Ipc(format!("requisição irreconhecível: {e}")))
}

/// Resposta bem-sucedida do Niri.
#[derive(Debug, Clone, PartialEq)]
pub enum Response {
    Handled,
    Version(String),
    Outputs(Value),
    Workspaces(Vec<Workspace>),
    Windows(Vec<Window>),
    FocusedWindow(Option<Window>),
}

impl Response {
    /// Linha de resposta no fio (`{"Ok": ...}`) — o lado
    /// servidor do IPC do compositor próprio.
    pub fn to_json(&self) -> String {
        let wire = match self {
            Response::Handled => ResponseWire::Handled,
            Response::Version(v) => ResponseWire::Version(v.clone()),
            Response::Outputs(o) => ResponseWire::Outputs(o.clone()),
            Response::Workspaces(w) => ResponseWire::Workspaces(w.clone()),
            Response::Windows(w) => ResponseWire::Windows(w.clone()),
            Response::FocusedWindow(w) => ResponseWire::FocusedWindow(w.clone()),
        };
        serde_json::json!({ "Ok": wire }).to_string()
    }
}

/// Resposta `Outputs` a partir de (nome, largura lógica,
/// altura lógica, escala) — o servidor do compositor próprio
/// não precisa de `serde_json` direto para montar o JSON.
pub fn outputs_response(outputs: &[(String, u32, u32, f64)]) -> Response {
    let values: Vec<Value> = outputs
        .iter()
        .map(|(name, width, height, scale)| {
            serde_json::json!({
                "name": name,
                "logical": { "width": width, "height": height },
                "scale": scale,
            })
        })
        .collect();
    Response::Outputs(Value::Array(values))
}

/// Linha de resposta de erro no fio (`{"Err": "..."}`).
pub fn error_reply_json(message: &str) -> String {
    serde_json::json!({ "Err": message }).to_string()
}

/// Forma tipada interna para o parse/serialização da resposta.
#[derive(Debug, Serialize, Deserialize)]
enum ResponseWire {
    Handled,
    Version(String),
    Outputs(Value),
    Workspaces(Vec<Workspace>),
    Windows(Vec<Window>),
    FocusedWindow(Option<Window>),
}

/// Parse da linha de resposta: `{"Ok": ...}` ou `{"Err": "..."}`.
/// `Err` do Niri vira `Error::Ipc` com a mensagem dele.
pub fn parse_reply(text: &str) -> Result<Response> {
    let value: Value = serde_json::from_str(text)?;
    if let Some(err) = value.get("Err").and_then(|e| e.as_str()) {
        return Err(Error::Ipc(format!("niri: {err}")));
    }
    let ok = value
        .get("Ok")
        .ok_or_else(|| Error::Ipc(format!("resposta do niri sem Ok/Err: {text}")))?;
    let wire: ResponseWire = serde_json::from_value(ok.clone())
        .map_err(|e| Error::Ipc(format!("resposta do niri irreconhecível: {e}")))?;
    Ok(match wire {
        ResponseWire::Handled => Response::Handled,
        ResponseWire::Version(v) => Response::Version(v),
        ResponseWire::Outputs(o) => Response::Outputs(o),
        ResponseWire::Workspaces(w) => Response::Workspaces(w),
        ResponseWire::Windows(w) => Response::Windows(w),
        ResponseWire::FocusedWindow(w) => Response::FocusedWindow(w),
    })
}

/// Estado da conexão do cliente de eventos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// Nunca conectou ou desconectado (tentar conectar).
    Disconnected,
    /// Stream de eventos ativo.
    Connected,
    /// Última tentativa falhou (aguardar antes de retentar).
    Failed,
}

/// Cliente do stream de eventos de um compositor (Niri ou o
/// próprio — o fio é o mesmo, ADR 0050).
///
/// Uma conexão longa só de leitura (depois do `EventStream`), com
/// leitura não-bloqueante por `poll_events()`. Ações usam uma
/// conexão one-shot nova por ação (`send_action`). Reconexão é
/// explícita via `reconnect()`: o stream reenvia o estado completo
/// ao conectar, então o shell só precisa substituir o estado.
pub struct IpcClient {
    /// Nome do backend, para log (`"niri"`, `"polvo-compositor"`).
    backend: &'static str,
    /// Variável de ambiente com o caminho do socket (lida a
    /// cada conexão — a sessão pode exportá-la depois).
    socket_env: &'static str,
    /// Caminho fixo do socket (testes); vence a variável.
    fixed_path: Option<String>,
    stream: Option<UnixStream>,
    reader: Option<BufReader<UnixStream>>,
    /// Bytes lidos que ainda não formaram uma linha completa.
    pending: Vec<u8>,
    state: ConnectionState,
    /// Quantas vezes a conexão caiu (para log/backoff).
    pub reconnects: u32,
}

/// O cliente do Niri (1ª geração) — o mesmo `IpcClient`.
pub type NiriClient = IpcClient;
/// O cliente do compositor próprio — o mesmo `IpcClient`.
pub type PolvoClient = IpcClient;

impl IpcClient {
    /// Cliente do Niri (`NIRI_SOCKET`).
    pub fn new() -> Self {
        Self::for_backend("niri", NIRI_SOCKET_ENV)
    }

    /// Cliente do compositor próprio (`POLVO_COMPOSITOR_SOCKET`).
    pub fn polvo() -> Self {
        Self::for_backend("polvo-compositor", POLVO_SOCKET_ENV)
    }

    /// Cliente para um socket conhecido (testes e quem já
    /// resolveu o caminho).
    pub fn with_path(backend: &'static str, path: String) -> Self {
        Self {
            fixed_path: Some(path),
            ..Self::for_backend(backend, POLVO_SOCKET_ENV)
        }
    }

    fn for_backend(backend: &'static str, socket_env: &'static str) -> Self {
        Self {
            backend,
            socket_env,
            fixed_path: None,
            stream: None,
            reader: None,
            pending: Vec::new(),
            state: ConnectionState::Disconnected,
            reconnects: 0,
        }
    }

    /// Nome do backend (`"niri"` / `"polvo-compositor"`).
    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// Caminho do socket deste cliente, se conhecido.
    pub fn socket_path(&self) -> Option<String> {
        self.fixed_path
            .clone()
            .or_else(|| socket_path_from(self.socket_env))
    }

    /// Fd do stream de eventos, para o `poll()` do loop do
    /// shell acordar na hora em que um evento chega (sem
    /// isto, o toque em Super esperaria o timeout de 1 s do
    /// loop para abrir o overview). `None` sem conexão.
    pub fn poll_fd(&self) -> Option<std::os::fd::RawFd> {
        use std::os::fd::AsRawFd;
        self.stream.as_ref().map(|s| s.as_raw_fd())
    }

    /// Envia uma ação a este compositor (one-shot).
    pub fn send_action(&self, action: &Action) -> Result<()> {
        let path = self.socket_path().ok_or_else(|| {
            Error::Ipc(format!(
                "{} não definido: sem sessão {}",
                self.socket_env, self.backend
            ))
        })?;
        match request_once_to(&path, &Request::Action(action.clone()))? {
            Response::Handled => Ok(()),
            other => Err(Error::Ipc(format!(
                "ação recusada pelo {} (resposta inesperada: {other:?})",
                self.backend
            ))),
        }
    }

    pub fn state(&self) -> ConnectionState {
        self.state
    }

    pub fn is_connected(&self) -> bool {
        self.state == ConnectionState::Connected
    }

    /// Conecta e inicia o stream de eventos. A resposta inicial
    /// (`Ok(Handled)`) é consumida aqui; os eventos chegam via
    /// `poll_events()`. Sem socket, erro `Ipc` (o shell continua
    /// sem janelas/workspaces, não morre).
    pub fn connect_event_stream(&mut self) -> Result<()> {
        let path = self.socket_path().ok_or_else(|| {
            Error::Ipc(format!(
                "{} não definido: sem sessão {}",
                self.socket_env, self.backend
            ))
        })?;
        let mut stream = UnixStream::connect(&path)
            .map_err(|e| Error::Ipc(format!("não conectou ao socket {path}: {e}")))?;
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .map_err(|e| Error::Ipc(format!("não configurou timeout do socket: {e}")))?;
        stream
            .write_all(Request::EventStream.to_json().as_bytes())
            .map_err(|e| Error::Ipc(format!("não enviou EventStream: {e}")))?;
        stream
            .write_all(b"\n")
            .map_err(|e| Error::Ipc(format!("não enviou quebra de linha: {e}")))?;
        stream
            .flush()
            .map_err(|e| Error::Ipc(format!("não deu flush no socket: {e}")))?;
        // Resposta inicial: uma linha {"Ok":"Handled"}.
        let mut reader = BufReader::new(
            stream
                .try_clone()
                .map_err(|e| Error::Ipc(format!("não clonou o socket do niri: {e}")))?,
        );
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| Error::Ipc(format!("não leu a resposta do EventStream: {e}")))?;
        match parse_reply(line.trim()) {
            Ok(Response::Handled) => {}
            Ok(other) => {
                return Err(Error::Ipc(format!(
                    "EventStream respondeu algo inesperado: {other:?}"
                )));
            }
            Err(e) => return Err(e),
        }
        stream
            .set_nonblocking(true)
            .map_err(|e| Error::Ipc(format!("não pôs o socket em não-bloqueante: {e}")))?;
        self.stream = Some(stream);
        self.reader = Some(reader);
        self.pending.clear();
        self.state = ConnectionState::Connected;
        Ok(())
    }

    /// Reconecta o stream (após queda). O Niri reenvia o estado
    /// completo ao conectar; o chamador substitui o estado.
    pub fn reconnect(&mut self) -> Result<()> {
        self.disconnect();
        self.reconnects += 1;
        match self.connect_event_stream() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.state = ConnectionState::Failed;
                Err(e)
            }
        }
    }

    /// Fecha a conexão do stream.
    pub fn disconnect(&mut self) {
        self.mark_failed();
        self.pending.clear();
        self.state = ConnectionState::Disconnected;
    }

    /// Marca a conexão como caída (sem limpar `pending`: eventos já
    /// lidos ainda podem ser parseados por `poll_events`).
    fn mark_failed(&mut self) {
        self.stream = None;
        self.reader = None;
        self.state = ConnectionState::Failed;
    }

    /// Parseia as linhas completas de `pending` em eventos.
    /// Linha incompleta fica para a próxima chamada.
    fn parse_pending(&mut self) -> Result<Vec<Event>> {
        let mut events = Vec::new();
        let mut start = 0;
        while let Some(pos) = self.pending[start..].iter().position(|&b| b == b'\n') {
            let end = start + pos;
            let line = &self.pending[start..end];
            if !line.iter().all(|&b| b == b' ' || b == b'\r' || b == b'\t') {
                match std::str::from_utf8(line) {
                    Ok(text) => events.push(parse_event(text)?),
                    Err(_) => {
                        return Err(Error::Ipc("evento do niri não é UTF-8 válido".to_string()));
                    }
                }
            }
            start = end + 1;
        }
        self.pending.drain(..start);
        Ok(events)
    }

    /// Lê os eventos disponíveis sem bloquear. Linha incompleta
    /// fica em `pending` para a próxima chamada. Erro de leitura
    /// (exceto `WouldBlock`) marca a conexão como caída.
    ///
    /// Se o EOF (ou erro) chegar com eventos já lidos mas ainda não
    /// parseados, eles são devolvidos nesta chamada e a conexão é
    /// marcada como caída — o chamador **deve** verificar
    /// `is_connected()` após um `Ok`, porque `Ok` com eventos pode
    /// vir com a conexão já morta (o shell faz isso no `tick`).
    /// Sem eventos pendentes, o erro é devolvido. (Fase 8: antes, os
    /// eventos morriam junto com a conexão.)
    pub fn poll_events(&mut self) -> Result<Vec<Event>> {
        let Some(reader) = self.reader.as_mut() else {
            return Ok(Vec::new());
        };
        let mut buf = [0u8; 4096];
        let mut read_error: Option<Error> = None;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => {
                    // EOF: o compositor fechou a conexão. Não limpa
                    // `pending` aqui — os eventos já lidos ainda
                    // são parseados abaixo.
                    self.mark_failed();
                    read_error = Some(Error::Ipc(
                        "niri fechou a conexão do event stream".to_string(),
                    ));
                    break;
                }
                Ok(n) => {
                    self.pending.extend_from_slice(&buf[..n]);
                    // Continua lendo até WouldBlock (drena o que há).
                    continue;
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.mark_failed();
                    read_error = Some(Error::Ipc(format!("falha lendo eventos do niri: {e}")));
                    break;
                }
            }
        }
        let events = self.parse_pending()?;
        match read_error {
            Some(e) if events.is_empty() => Err(e),
            _ => Ok(events),
        }
    }
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Uma requisição one-shot ao Niri: conecta, envia, lê a
/// resposta e fecha. Usado para consultas e ações (o padrão
/// do `niri msg`).
pub fn request_once(request: &Request) -> Result<Response> {
    let path = socket_path()
        .ok_or_else(|| Error::Ipc("NIRI_SOCKET não definido: sem sessão Niri".to_string()))?;
    request_once_to(&path, request)
}

/// Uma requisição one-shot a um socket conhecido (o mesmo fio
/// nos dois compositores — ADR 0050).
pub fn request_once_to(path: &str, request: &Request) -> Result<Response> {
    let mut stream = UnixStream::connect(path)
        .map_err(|e| Error::Ipc(format!("não conectou ao socket {path}: {e}")))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| Error::Ipc(format!("não configurou timeout do socket: {e}")))?;
    stream
        .write_all(request.to_json().as_bytes())
        .map_err(|e| Error::Ipc(format!("não enviou requisição ao niri: {e}")))?;
    stream
        .write_all(b"\n")
        .map_err(|e| Error::Ipc(format!("não enviou quebra de linha: {e}")))?;
    stream
        .flush()
        .map_err(|e| Error::Ipc(format!("não deu flush no socket: {e}")))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| Error::Ipc(format!("não leu a resposta do niri: {e}")))?;
    parse_reply(line.trim())
}

/// Envia uma ação ao Niri (one-shot). Erro se o Niri recusar.
pub fn send_action(action: &Action) -> Result<()> {
    IpcClient::new().send_action(action)
}

/// Gerenciador de janelas — a abstração do compositor para o shell
/// (Fase 10, ADR 0019).
///
/// O `polvo-shell` só conhece o compositor por este trait: conectar
/// o stream de eventos, drenar eventos, reconectar e enviar ações.
/// O `NiriClient` é a implementação da 1ª geração (Niri via socket);
/// o `polvo-compositor` implementa o mesmo trait sobre o seu modelo
/// de estado puro (`LocalWindowManager`), para o shell rodar sobre
/// o compositor próprio sem reescrever a lógica do `Shell`.
///
/// `send_action` recebe `&mut self` (não `&self`): o adaptador
/// local precisa mutar o estado ao aplicar a ação; o Niri ignora
/// o `&mut` e usa a função livre one-shot.
pub trait WindowManager {
    /// Nome do backend, para log (`"niri"`, `"polvo-compositor"`).
    fn backend_name(&self) -> &'static str;
    /// Conecta o stream de eventos (o Niri reenvia o estado
    /// completo ao conectar; o adaptador local já está conectado).
    fn connect_event_stream(&mut self) -> Result<()>;
    /// O stream de eventos está ativo?
    fn is_connected(&self) -> bool;
    /// Lê os eventos disponíveis sem bloquear.
    fn poll_events(&mut self) -> Result<Vec<Event>>;
    /// Reconecta o stream após queda.
    fn reconnect(&mut self) -> Result<()>;
    /// Envia uma ação (foco/fechar/mover/sair) ao compositor.
    fn send_action(&mut self, action: &Action) -> Result<()>;
    /// Fd para o `poll()` do loop acordar quando um evento
    /// chega. `None` = sem fd (o loop usa o timeout dele).
    fn poll_fd(&self) -> Option<std::os::fd::RawFd> {
        None
    }
}

impl WindowManager for IpcClient {
    fn backend_name(&self) -> &'static str {
        self.backend()
    }

    fn connect_event_stream(&mut self) -> Result<()> {
        self.connect_event_stream()
    }

    fn is_connected(&self) -> bool {
        self.is_connected()
    }

    fn poll_events(&mut self) -> Result<Vec<Event>> {
        self.poll_events()
    }

    fn reconnect(&mut self) -> Result<()> {
        self.reconnect()
    }

    fn send_action(&mut self, action: &Action) -> Result<()> {
        // Método inerente do cliente (socket do backend dele —
        // Niri ou compositor próprio, conforme a construção).
        IpcClient::send_action(self, action)
    }

    fn poll_fd(&self) -> Option<std::os::fd::RawFd> {
        IpcClient::poll_fd(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_core::Error;

    // Ver polvo-wayland: testes com env precisam de lock.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn no_socket_when_env_missing() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("NIRI_SOCKET");
        assert_eq!(socket_path(), None);
        assert!(!niri_available());
    }

    #[test]
    fn socket_path_from_env() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("NIRI_SOCKET", "/run/user/1000/niri-1.sock");
        assert_eq!(socket_path().as_deref(), Some("/run/user/1000/niri-1.sock"));
        std::env::remove_var("NIRI_SOCKET");
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(matches!(parse_event("{não json"), Err(Error::Json(_))));
    }

    #[test]
    fn parses_real_window_opened_event() {
        // Formato real do niri-ipc 25.2.0 (tagging externo).
        let ev = parse_event(
            r#"{"WindowOpenedOrChanged":{"window":{"id":5,"title":"Terminal","app_id":"foot","pid":123,"workspace_id":1,"is_focused":true,"is_floating":false}}}"#,
        )
        .unwrap();
        match ev {
            Event::WindowOpenedOrChanged { window } => {
                assert_eq!(window.id, 5);
                assert_eq!(window.title.as_deref(), Some("Terminal"));
                assert_eq!(window.app_id.as_deref(), Some("foot"));
                assert_eq!(window.pid, Some(123));
                assert!(window.is_focused);
            }
            other => panic!("evento errado: {other:?}"),
        }
    }

    #[test]
    fn parses_real_workspaces_changed_event() {
        let ev = parse_event(
            r#"{"WorkspacesChanged":{"workspaces":[{"id":1,"idx":1,"name":null,"output":"HDMI-A-1","is_active":true,"is_focused":true,"active_window_id":5},{"id":2,"idx":2,"name":"web","output":"HDMI-A-1","is_active":false,"is_focused":false,"active_window_id":null}]}}"#,
        )
        .unwrap();
        match ev {
            Event::WorkspacesChanged { workspaces } => {
                assert_eq!(workspaces.len(), 2);
                assert_eq!(workspaces[0].display_name(), "Área 1");
                assert_eq!(workspaces[1].display_name(), "web");
                assert_eq!(workspaces[1].output.as_deref(), Some("HDMI-A-1"));
            }
            other => panic!("evento errado: {other:?}"),
        }
    }

    #[test]
    fn parses_focus_and_close_events() {
        let ev = parse_event(r#"{"WindowFocusChanged":{"id":null}}"#).unwrap();
        assert!(matches!(ev, Event::WindowFocusChanged { id: None }));
        let ev = parse_event(r#"{"WindowClosed":{"id":7}}"#).unwrap();
        assert!(matches!(ev, Event::WindowClosed { id: 7 }));
        let ev = parse_event(r#"{"WorkspaceActivated":{"id":2,"focused":true}}"#).unwrap();
        assert!(matches!(
            ev,
            Event::WorkspaceActivated {
                id: 2,
                focused: true
            }
        ));
    }

    #[test]
    fn unknown_event_is_preserved_not_rejected() {
        let ev = parse_event(r#"{"SomethingNew":{"x":1}}"#).unwrap();
        assert!(matches!(ev, Event::Unknown(_)));
    }

    #[test]
    fn old_fase1_format_is_not_a_valid_event() {
        // A Fase 1 esperava {"Event": "..."} — esse formato não
        // existe no Niri; vira Unknown, nunca um evento tipado.
        let ev = parse_event(r#"{"Event":"WindowOpenedOrChanged"}"#).unwrap();
        assert!(matches!(ev, Event::Unknown(_)));
    }

    #[test]
    fn request_json_shapes_match_niri_ipc() {
        assert_eq!(Request::EventStream.to_json(), "\"EventStream\"");
        assert_eq!(Request::Windows.to_json(), "\"Windows\"");
        assert_eq!(Request::Workspaces.to_json(), "\"Workspaces\"");
        assert_eq!(
            Action::FocusWindow { id: 5 }.request_json(),
            r#"{"Action":{"FocusWindow":{"id":5}}}"#
        );
        assert_eq!(
            Action::FocusWorkspace {
                reference: WorkspaceReference::Index(2)
            }
            .request_json(),
            r#"{"Action":{"FocusWorkspace":{"reference":{"Index":2}}}}"#
        );
        assert_eq!(
            Action::FocusWorkspace {
                reference: WorkspaceReference::Name("web".to_string())
            }
            .request_json(),
            r#"{"Action":{"FocusWorkspace":{"reference":{"Name":"web"}}}}"#
        );
        assert_eq!(
            Action::CloseWindow { id: None }.request_json(),
            r#"{"Action":{"CloseWindow":{}}}"#
        );
        assert_eq!(
            Action::Quit {
                skip_confirmation: false
            }
            .request_json(),
            r#"{"Action":{"Quit":{"skip_confirmation":false}}}"#
        );
        assert_eq!(
            Action::MoveWindowToWorkspace {
                window_id: Some(5),
                reference: WorkspaceReference::Index(1),
            }
            .request_json(),
            r#"{"Action":{"MoveWindowToWorkspace":{"window_id":5,"reference":{"Index":1}}}}"#
        );
    }

    #[test]
    fn reply_parsing_ok_and_err() {
        assert!(matches!(
            parse_reply(r#"{"Ok":"Handled"}"#).unwrap(),
            Response::Handled
        ));
        let r = parse_reply(r#"{"Ok":{"Windows":[]}}"#).unwrap();
        assert!(matches!(r, Response::Windows(w) if w.is_empty()));
        let r = parse_reply(r#"{"Ok":{"Version":"25.2.0"}}"#).unwrap();
        assert!(matches!(r, Response::Version(v) if v == "25.2.0"));
        let err = parse_reply(r#"{"Err":"no such window"}"#).unwrap_err();
        assert!(matches!(err, Error::Ipc(_)));
        assert!(err.to_string().contains("no such window"));
        assert!(parse_reply(r#"{"Nada":"aqui"}"#).is_err());
    }

    #[test]
    fn window_display_title_falls_back() {
        let w = Window {
            id: 9,
            title: None,
            app_id: Some("foot".to_string()),
            pid: None,
            workspace_id: None,
            is_focused: false,
            is_floating: false,
            is_minimized: false,
        };
        assert_eq!(w.display_title(), "foot");
        let w2 = Window {
            id: 10,
            title: Some("  ".to_string()),
            app_id: None,
            ..w.clone()
        };
        assert_eq!(w2.display_title(), "Janela 10");
    }

    #[test]
    fn request_once_fails_without_socket() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("NIRI_SOCKET");
        assert!(matches!(
            request_once(&Request::Windows),
            Err(Error::Ipc(_))
        ));
    }

    #[test]
    fn client_starts_disconnected() {
        let c = NiriClient::new();
        assert_eq!(c.state(), ConnectionState::Disconnected);
        assert!(!c.is_connected());
        assert_eq!(c.reconnects, 0);
    }

    #[test]
    fn event_stream_survives_server_drop_and_reconnects() {
        // Fase 8: reconexão contra um servidor Niri falso num socket
        // Unix real (não mock de parse): conecta, recebe um evento,
        // o servidor fecha (queda do compositor), o cliente vê o EOF,
        // reconecta e volta a receber eventos. Sem Niri real aqui.
        use std::io::Write as _;
        use std::os::unix::net::UnixListener;

        let _guard = ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("polvo-ipc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("niri.sock");
        let listener = UnixListener::bind(&path).unwrap();
        std::env::set_var("NIRI_SOCKET", &path);

        // Servidor falso: 2 conexões; em cada uma lê o pedido
        // EventStream, responde Handled, envia um evento e — só na
        // primeira — espera o cliente ler e depois fecha.
        let server = std::thread::spawn(move || {
            for round in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line.trim(), "\"EventStream\"");
                stream.write_all(b"{\"Ok\":\"Handled\"}\n").unwrap();
                stream
                    .write_all(b"{\"WindowClosed\":{\"id\":7}}\n")
                    .unwrap();
                stream.flush().unwrap();
                if round == 0 {
                    // Dá tempo do cliente drenar o evento antes do
                    // EOF (senão o evento morre junto com a conexão
                    // — ver o comentário em `poll_events`).
                    std::thread::sleep(Duration::from_millis(300));
                }
                drop(stream);
            }
        });

        let mut client = NiriClient::new();
        client.connect_event_stream().unwrap();
        assert!(client.is_connected());
        let mut got = Vec::new();
        for _ in 0..50 {
            if let Ok(events) = client.poll_events() {
                got.extend(events);
            }
            if got
                .iter()
                .any(|e| matches!(e, Event::WindowClosed { id: 7 }))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            got.iter()
                .any(|e| matches!(e, Event::WindowClosed { id: 7 })),
            "evento antes da queda: {got:?}"
        );
        // O servidor fechou: o poll vê EOF e falha.
        let mut failed = false;
        for _ in 0..50 {
            match client.poll_events() {
                Err(_) => {
                    failed = true;
                    break;
                }
                Ok(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        assert!(failed, "EOF devia derrubar a conexão");
        assert!(!client.is_connected());
        assert_eq!(client.state(), ConnectionState::Failed);
        // Reconexão: o servidor aceita de novo e reenvia o evento.
        client.reconnect().unwrap();
        assert!(client.is_connected());
        assert_eq!(client.reconnects, 1);
        let mut got2 = Vec::new();
        for _ in 0..50 {
            if let Ok(events) = client.poll_events() {
                got2.extend(events);
            }
            if got2
                .iter()
                .any(|e| matches!(e, Event::WindowClosed { id: 7 }))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            got2.iter()
                .any(|e| matches!(e, Event::WindowClosed { id: 7 })),
            "evento pós-reconexão: {got2:?}"
        );
        server.join().unwrap();
        std::env::remove_var("NIRI_SOCKET");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_manager_trait_dispatches_to_niri() {
        // Fase 10 (ADR 0019): o shell usa o trait, não o tipo
        // concreto — o dispatch dinâmico tem que chegar ao Niri.
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("NIRI_SOCKET");
        let mut wm: Box<dyn WindowManager> = Box::new(NiriClient::new());
        assert_eq!(wm.backend_name(), "niri");
        assert!(!wm.is_connected());
        assert!(wm.connect_event_stream().is_err());
        assert!(wm.poll_events().unwrap().is_empty());
        assert!(wm.send_action(&Action::FocusWindow { id: 1 }).is_err());
    }
    #[test]
    fn polvo_wire_roundtrips_events_requests_and_replies() {
        // ADR 0050: o fio do compositor próprio é o mesmo do
        // Niri — evento serializado pelo servidor parseia de
        // volta igual no cliente, inclusive os extras que o
        // Niri não tem (minimizada, OverviewToggle).
        let window = Window {
            id: 7,
            title: Some("Terminal".to_string()),
            app_id: Some("foot".to_string()),
            pid: None,
            workspace_id: Some(2),
            is_focused: true,
            is_floating: true,
            is_minimized: true,
        };
        let event = Event::WindowsChanged {
            windows: vec![window.clone()],
        };
        assert_eq!(parse_event(&event.to_json()).unwrap(), event);
        assert_eq!(
            parse_event(&Event::OverviewToggle.to_json()).unwrap(),
            Event::OverviewToggle
        );
        assert_eq!(Event::OverviewToggle.to_json(), "\"OverviewToggle\"");
        // Requisição do cliente parseia no servidor.
        let request = Request::Action(Action::MoveWindowToWorkspace {
            window_id: Some(7),
            reference: WorkspaceReference::Index(3),
        });
        assert_eq!(parse_request(&request.to_json()).unwrap(), request);
        assert_eq!(
            parse_request("\"EventStream\"").unwrap(),
            Request::EventStream
        );
        assert!(parse_request("{\"Banana\":1}").is_err());
        // Resposta do servidor parseia no cliente.
        let reply = Response::Windows(vec![window]);
        assert_eq!(parse_reply(&reply.to_json()).unwrap(), reply);
        assert!(matches!(
            parse_reply(&error_reply_json("sem janela")),
            Err(Error::Ipc(_))
        ));
    }

    #[test]
    fn polvo_client_talks_to_a_fake_compositor_socket() {
        // Cliente do compositor próprio contra um servidor
        // falso num socket Unix real: stream de eventos (com
        // OverviewToggle) + ação one-shot no mesmo socket.
        use std::io::Write as _;
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join(format!("polvo-ipc-polvo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("polvo.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            // Conexão 1: EventStream.
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "\"EventStream\"");
            stream.write_all(b"{\"Ok\":\"Handled\"}\n").unwrap();
            stream
                .write_all(b"{\"WorkspacesChanged\":{\"workspaces\":[]}}\n")
                .unwrap();
            stream.write_all(b"\"OverviewToggle\"\n").unwrap();
            stream.flush().unwrap();
            // Conexão 2: ação one-shot (o stream continua aberto).
            let (mut action_stream, _) = listener.accept().unwrap();
            action_stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut action_reader = BufReader::new(action_stream.try_clone().unwrap());
            let mut action_line = String::new();
            action_reader.read_line(&mut action_line).unwrap();
            assert_eq!(action_line.trim(), r#"{"Action":{"FocusWindow":{"id":7}}}"#);
            action_stream.write_all(b"{\"Ok\":\"Handled\"}\n").unwrap();
            action_stream.flush().unwrap();
            drop(action_stream);
            drop(stream);
        });

        let mut client =
            IpcClient::with_path("polvo-compositor", path.to_string_lossy().into_owned());
        assert_eq!(client.backend(), "polvo-compositor");
        client.connect_event_stream().unwrap();
        assert!(client.is_connected());
        assert!(client.poll_fd().is_some());
        let mut got = Vec::new();
        for _ in 0..100 {
            if let Ok(events) = client.poll_events() {
                got.extend(events);
            }
            if got.iter().any(|e| matches!(e, Event::OverviewToggle)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            got.iter().any(|e| matches!(e, Event::OverviewToggle)),
            "OverviewToggle não chegou: {got:?}"
        );
        client.send_action(&Action::FocusWindow { id: 7 }).unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
