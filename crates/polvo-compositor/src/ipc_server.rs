//! Servidor IPC do compositor próprio (ADR 0050).
//!
//! É a ligação real entre o compositor e o `polvo-shell`
//! como processo separado (cliente layer-shell do autostart):
//! um socket Unix em `$XDG_RUNTIME_DIR/polvo-compositor.sock`
//! falando o MESMO fio do IPC do Niri (ver `polvo-ipc`) —
//! requisições de uma linha JSON, respostas `{"Ok": ...}` /
//! `{"Err": "..."}`, stream de eventos com o estado completo
//! ao conectar. Assim o shell usa o mesmo cliente e a mesma
//! lógica nos dois compositores, e o overview mostra o estado
//! REAL (janelas/workspaces do modelo, com minimizada),
//! focando/trocando de workspace pelas ações do IPC.
//!
//! Desenho para hardware antigo e sessão que não pode travar:
//! - tudo não-bloqueante, servido no tick de 16 ms do loop
//!   (sem thread nova, sem alocação por quadro de render —
//!   IPC só aloca quando há tráfego);
//! - cliente lento/morto é descartado, nunca bloqueia o
//!   compositor (escrita parcial fica em buffer por cliente,
//!   com teto — passou do teto, a conexão cai);
//! - o socket vive no `XDG_RUNTIME_DIR` (diretório 0700 do
//!   usuário) e o arquivo é 0600: só o próprio usuário fala
//!   com o compositor, como no socket do Niri/Wayland.
//!
//! O estado mostrado é o do modelo no instante da resposta/
//! evento — nada é inventado: sem janela, lista vazia.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use polvo_ipc::{error_reply_json, parse_request, Request, Response};

use crate::compositor::Compositor;
use crate::server::ServerState;

/// Nome do socket dentro do `XDG_RUNTIME_DIR`.
pub const SOCKET_NAME: &str = "polvo-compositor.sock";

/// Teto do buffer de saída por cliente: um shell que parou
/// de ler não pode fazer o compositor acumular eventos sem
/// limite. Passou, a conexão cai (o shell reconecta e recebe
/// o estado completo de novo).
const MAX_OUT_BUFFER: usize = 1 << 20;

/// Teto de uma linha de requisição (ações são curtas).
const MAX_LINE: usize = 64 << 10;

/// Caminho do socket IPC a partir do ambiente
/// (`$XDG_RUNTIME_DIR/polvo-compositor.sock`). Sem
/// `XDG_RUNTIME_DIR`, `None` — a sessão sobe sem IPC externo
/// (o shell embutido continua funcionando), com aviso.
pub fn socket_path_from_env() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(|dir| PathBuf::from(dir).join(SOCKET_NAME))
}

/// Uma conexão IPC.
struct Conn {
    stream: UnixStream,
    /// Bytes lidos que ainda não formaram uma linha.
    input: Vec<u8>,
    /// Bytes por escrever (escrita parcial de cliente lento).
    output: Vec<u8>,
    /// Já pediu o stream de eventos (recebe os broadcasts).
    event_stream: bool,
    /// Fechar depois de descarregar a saída (one-shot).
    close_after_flush: bool,
}

/// Servidor IPC: listener + conexões, servido por tick.
#[derive(Default)]
pub struct IpcServer {
    listener: Option<UnixListener>,
    path: Option<PathBuf>,
    conns: Vec<Conn>,
}

impl IpcServer {
    /// Servidor sem socket (testes, sessão sem runtime dir).
    pub fn new() -> Self {
        Self::default()
    }

    /// Escuta no caminho dado. Arquivo velho de uma sessão
    /// anterior é removido antes (o caminho é nosso, dentro
    /// do runtime dir do usuário). Erro sobe para quem chama
    /// registrar — IPC externo é best-effort, não derruba a
    /// sessão.
    pub fn bind(&mut self, path: PathBuf) -> std::io::Result<()> {
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        log::info!("IPC do compositor escutando em {}", path.display());
        self.listener = Some(listener);
        self.path = Some(path);
        Ok(())
    }

    /// Caminho do socket, se escutando.
    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// Quantos clientes de eventos conectados (log/teste).
    pub fn event_clients(&self) -> usize {
        self.conns.iter().filter(|c| c.event_stream).count()
    }

    /// Serve o IPC uma vez (tick do loop): aceita conexões,
    /// lê requisições, aplica ações ao modelo, responde e
    /// entrega os eventos pendentes aos clientes de stream.
    /// Devolve `true` se alguma ação mudou o estado (quem
    /// chama sincroniza foco/dano/estados dos toplevels).
    pub fn service(&mut self, compositor: &mut Compositor) -> bool {
        let mut changed = false;
        self.accept_new();
        // Ler e tratar requisições.
        let mut i = 0;
        while i < self.conns.len() {
            let mut drop_conn = false;
            let mut buf = [0u8; 4096];
            loop {
                match self.conns[i].stream.read(&mut buf) {
                    Ok(0) => {
                        drop_conn = true;
                        break;
                    }
                    Ok(n) => {
                        self.conns[i].input.extend_from_slice(&buf[..n]);
                        if self.conns[i].input.len() > MAX_LINE {
                            log::warn!("IPC: requisição grande demais; conexão fechada");
                            drop_conn = true;
                            break;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        drop_conn = true;
                        break;
                    }
                }
            }
            // Linhas completas viram requisições (uma por
            // conexão, como no Niri: a primeira decide se é
            // stream de eventos ou one-shot).
            loop {
                if drop_conn {
                    break;
                }
                let Some(pos) = self.conns[i].input.iter().position(|&b| b == b'\n') else {
                    break;
                };
                let line: Vec<u8> = self.conns[i].input.drain(..=pos).collect();
                let text = String::from_utf8_lossy(&line);
                let text = text.trim();
                if text.is_empty() {
                    continue;
                }
                if self.conns[i].event_stream {
                    // Stream é só de leitura depois do pedido.
                    continue;
                }
                match parse_request(text) {
                    Ok(Request::EventStream) => {
                        self.conns[i].event_stream = true;
                        queue_line(&mut self.conns[i], &Response::Handled.to_json());
                        // Estado completo ao conectar, como o
                        // Niri: o shell substitui o que tinha.
                        let windows = polvo_ipc::Event::WindowsChanged {
                            windows: compositor.ipc_windows(),
                        };
                        let workspaces = polvo_ipc::Event::WorkspacesChanged {
                            workspaces: compositor.ipc_workspaces(),
                        };
                        queue_line(&mut self.conns[i], &windows.to_json());
                        queue_line(&mut self.conns[i], &workspaces.to_json());
                    }
                    Ok(request) => {
                        let response = handle_request(compositor, &request, &mut changed);
                        queue_line(&mut self.conns[i], &response);
                        self.conns[i].close_after_flush = true;
                    }
                    Err(e) => {
                        queue_line(&mut self.conns[i], &error_reply_json(&e.to_string()));
                        self.conns[i].close_after_flush = true;
                    }
                }
            }
            if drop_conn {
                self.conns.remove(i);
            } else {
                i += 1;
            }
        }
        // Eventos do modelo para os clientes de stream. Sem
        // cliente, drena e descarta (o espelho não acumula).
        let events = compositor.take_broadcast_events();
        if !events.is_empty() && self.event_clients() > 0 {
            for event in &events {
                let line = event.to_json();
                for conn in self.conns.iter_mut().filter(|c| c.event_stream) {
                    queue_line(conn, &line);
                }
            }
        }
        // Descarregar saídas; cliente lento demais cai.
        let mut i = 0;
        while i < self.conns.len() {
            let conn = &mut self.conns[i];
            let mut drop_conn = conn.output.len() > MAX_OUT_BUFFER;
            while !conn.output.is_empty() && !drop_conn {
                match conn.stream.write(&conn.output) {
                    Ok(0) => drop_conn = true,
                    Ok(n) => {
                        conn.output.drain(..n);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => drop_conn = true,
                }
            }
            if drop_conn || (conn.close_after_flush && conn.output.is_empty()) {
                self.conns.remove(i);
            } else {
                i += 1;
            }
        }
        changed
    }

    fn accept_new(&mut self) {
        let Some(listener) = self.listener.as_ref() else {
            return;
        };
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    if stream.set_nonblocking(true).is_err() {
                        continue;
                    }
                    self.conns.push(Conn {
                        stream,
                        input: Vec::new(),
                        output: Vec::new(),
                        event_stream: false,
                        close_after_flush: false,
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    log::warn!("IPC: accept falhou ({e})");
                    break;
                }
            }
        }
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        // Não deixar socket órfão para a próxima sessão.
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn queue_line(conn: &mut Conn, line: &str) {
    conn.output.extend_from_slice(line.as_bytes());
    conn.output.push(b'\n');
}

/// Uma requisição one-shot contra o modelo. Devolve a linha
/// de resposta; `changed` marca ação que mudou o estado.
fn handle_request(compositor: &mut Compositor, request: &Request, changed: &mut bool) -> String {
    match request {
        Request::Version => {
            Response::Version(format!("polvo-compositor {}", polvo_core::VERSION)).to_json()
        }
        Request::Windows => Response::Windows(compositor.ipc_windows()).to_json(),
        Request::Workspaces => Response::Workspaces(compositor.ipc_workspaces()).to_json(),
        Request::FocusedWindow => {
            let focused = compositor.ipc_windows().into_iter().find(|w| w.is_focused);
            Response::FocusedWindow(focused).to_json()
        }
        Request::Outputs => {
            let outputs: Vec<(String, u32, u32, f64)> = compositor
                .outputs()
                .all()
                .iter()
                .map(|o| {
                    let (width, height) = o.logical_size();
                    (o.name.clone(), width, height, o.scale())
                })
                .collect();
            polvo_ipc::outputs_response(&outputs).to_json()
        }
        Request::Action(action) => {
            if compositor.apply_action(action) {
                *changed = true;
                Response::Handled.to_json()
            } else {
                error_reply_json(&format!("ação sem alvo no compositor: {action:?}"))
            }
        }
        // EventStream é tratado na conexão, nunca aqui.
        Request::EventStream => error_reply_json("EventStream fora de hora"),
    }
}

impl ServerState {
    /// Serve o IPC externo uma vez (tick do loop e depois de
    /// ações que geram eventos, ex.: toque em Super). Ação
    /// do shell que mudou o estado sincroniza foco do seat,
    /// estados dos toplevels e dano total — o mesmo que uma
    /// troca de workspace por atalho faz.
    pub fn service_ipc(&mut self) {
        let changed = {
            let mut compositor = self.compositor.borrow_mut();
            // O servidor IPC vive fora do empréstimo do
            // modelo: troca temporária para os dois coexistirem.
            let mut ipc = std::mem::take(&mut self.ipc);
            let changed = ipc.service(&mut compositor);
            self.ipc = ipc;
            changed
        };
        if changed {
            // Troca de workspace/restaurar pelo shell anima
            // como pelo atalho (consome os registos do
            // modelo — ADR 0051).
            self.tick_animations();
            if let Some(output) = self.primary_output_name() {
                let size = self.output_size_for_window(0);
                self.damage_output(&output, (0, 0, size.0, size.1));
            }
            self.refresh_keyboard_focus();
            self.sync_toplevel_states();
            // Os eventos gerados pela ação vão já nesta
            // rodada para o shell ver o estado novo sem
            // esperar o próximo tick.
            let mut compositor = self.compositor.borrow_mut();
            let mut ipc = std::mem::take(&mut self.ipc);
            ipc.service(&mut compositor);
            self.ipc = ipc;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::{OutputMode, OutputState};
    use polvo_ipc::{Action, Event, IpcClient, WorkspaceReference};
    use std::io::{BufRead, BufReader};

    fn compositor_with_window() -> (Compositor, u64) {
        let mut compositor = Compositor::new();
        let mut output = OutputState::new("HDMI-A-1");
        output.modes = vec![OutputMode {
            width: 1920,
            height: 1080,
            refresh_millihz: 60000,
        }];
        output.current_mode = Some(0);
        compositor.add_output(output);
        let id =
            compositor.open_window(Some("foot".to_string()), Some("Terminal".to_string()), None);
        (compositor, id)
    }

    fn temp_socket(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("polvo-ipc-server-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("polvo.sock")
    }

    #[test]
    fn overview_flow_over_real_socket() {
        // O fluxo do overview de ponta a ponta no fio: o
        // shell (cliente IPC real) conecta, recebe o estado
        // real, o toque em Super chega como evento, clicar
        // numa janela de outro workspace foca e troca, e
        // clicar num workspace troca — tudo pelo socket.
        let (mut compositor, window_a) = compositor_with_window();
        // Segunda janela no workspace 2 (o vazio do fim).
        assert!(compositor.focus_workspace_by_index(2));
        let window_b = compositor.open_window(Some("foot".to_string()), None, None);
        assert!(compositor.focus_workspace_by_index(1));
        compositor.set_window_minimized(window_a, true);
        let _ = compositor.take_events();
        let _ = compositor.take_broadcast_events();

        let path = temp_socket("overview");
        let mut server = IpcServer::new();
        server.bind(path.clone()).unwrap();
        let mut shell =
            IpcClient::with_path("polvo-compositor", path.to_string_lossy().into_owned());
        // O connect lê a resposta inicial; o servidor precisa
        // servir em paralelo (thread de teste servindo o
        // modelo por referência compartilhada seria o loop
        // real — aqui, serve-se entre os passos e o cliente
        // espera com timeout).
        let server_thread = {
            // Move servidor+modelo para a thread que serve
            // até o fim do teste, devolvendo o modelo.
            std::thread::spawn(move || {
                for _ in 0..200 {
                    server.service(&mut compositor);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                (server, compositor)
            })
        };
        shell.connect_event_stream().unwrap();
        let mut events = Vec::new();
        for _ in 0..100 {
            events.extend(shell.poll_events().unwrap());
            if events
                .iter()
                .any(|e| matches!(e, Event::WorkspacesChanged { .. }))
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // Estado real: 2 janelas, `a` minimizada no ws 1,
        // `b` no ws 2, 3 workspaces (2 + vazio do fim).
        let windows = events.iter().find_map(|e| match e {
            Event::WindowsChanged { windows } => Some(windows.clone()),
            _ => None,
        });
        let windows = windows.expect("WindowsChanged inicial");
        assert_eq!(windows.len(), 2);
        let a = windows.iter().find(|w| w.id == window_a).unwrap();
        assert!(a.is_minimized);
        assert_eq!(a.title.as_deref(), Some("Terminal"));
        let workspaces = events.iter().find_map(|e| match e {
            Event::WorkspacesChanged { workspaces } => Some(workspaces.clone()),
            _ => None,
        });
        assert_eq!(workspaces.expect("WorkspacesChanged").len(), 3);
        // Clicar na janela do outro workspace: foca e troca.
        shell
            .send_action(&Action::FocusWindow { id: window_b })
            .unwrap();
        // Clicar num workspace: troca para o 1 (foco na
        // janela dele — minimizada não é restaurada pela
        // troca, então sem foco).
        shell
            .send_action(&Action::FocusWorkspace {
                reference: WorkspaceReference::Index(1),
            })
            .unwrap();
        let (server, compositor) = server_thread.join().unwrap();
        let focused = compositor.workspaces().focused().unwrap().id;
        assert_eq!(compositor.workspaces().index_on_output(focused), Some(1));
        drop(server);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn one_shot_queries_and_bad_request() {
        let (mut compositor, _id) = compositor_with_window();
        let path = temp_socket("oneshot");
        let mut server = IpcServer::new();
        server.bind(path.clone()).unwrap();
        // Consulta Windows por conexão crua.
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.write_all(b"\"Windows\"\n").unwrap();
        server.service(&mut compositor);
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        match polvo_ipc::parse_reply(line.trim()).unwrap() {
            Response::Windows(windows) => {
                assert_eq!(windows.len(), 1);
                assert_eq!(windows[0].app_id.as_deref(), Some("foot"));
            }
            other => panic!("resposta errada: {other:?}"),
        }
        // Requisição lixo: Err honesto, sem derrubar o servidor.
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.write_all(b"banana\n").unwrap();
        server.service(&mut compositor);
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.contains("\"Err\""), "resposta: {line}");
        drop(server);
        // Socket removido no Drop.
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
