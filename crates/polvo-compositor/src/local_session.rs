//! Sessão local: loop + display servidor + shell sobre o
//! `LocalWindowManager`.
//!
//! Fase 11 (ADR 0020): a `LocalSession` é a sessão local de
//! ponta a ponta do compositor próprio — o loop de eventos
//! (calloop) com o display Wayland dentro (fonte `Generic`),
//! o socket de escuta (quando há `XDG_RUNTIME_DIR`), a fonte
//! libinput, os sinais de término, o timer de tick do shell e
//! o XWayland (quando há binário).
//!
//! Fase 12 (ADRs 0022–0023): o loop ganha as fontes de vblank
//! (`DrmDeviceNotifier`, um por saída com GPU) e o notifier
//! da sessão libseat (pausa/retomada); o libinput alimenta o
//! modelo E os clientes focados (o servidor envia as teclas/
//! ponteiro); o timer de 16 ms, além do tick do shell,
//! sincroniza o foco e apresenta os quadros com dano; as
//! saídas do DRM entram no modelo na criação (a sonda da
//! Fase 10) e o backend gráfico é inicializado aqui.
//!
//! Fase 15 (ADR 0028): a sessão libseat é aberta ANTES dos
//! gráficos — o DRM passa a ser aberto pela sessão
//! (`TakeDevice`), o VT da sessão vai para modo gráfico
//! (`KD_GRAPHICS`, ver `vt.rs`) antes do `DrmCompositor`, e o
//! libinput usa a mesma sessão com `udev_assign_seat` (sem o
//! qual nenhum dispositivo chegava). A ordem é: sessão → VT →
//! gráficos via sessão → notifier/libinput da mesma sessão.
//!
//! O dado do loop é o `ServerState` (que detém o modelo, o
//! shell e o XWayland). O shell roda no mesmo processo, sobre
//! o `LocalWindowManager` do mesmo modelo que o servidor
//! alimenta — é o que a sessão local prova: um cliente abre
//! um toplevel no servidor e o shell o vê e age sobre ele.
//!
//! Saída (ADR 0055): `LocalSession::shutdown` é a sequência
//! explícita e logada (autostart → loop/XWayland/libseat →
//! gráficos/DRM master → `KD_TEXT`/VT anterior), chamada
//! pelo binário ao parar o loop e pelo `Drop` como rede de
//! segurança. Antes o encerramento era implícito por ordem
//! de campos e o VT em modo gráfico do greeter nunca era
//! restaurado — tela preta ao sair no hardware real.
//!
//! Sem GPU, a sessão sobe sem saídas e sem `DrmCompositor` —
//! o loop, o display e o shell rodam mesmo assim. É a sessão
//! local sem saída gráfica: nenhum quadro é apresentado (o
//! limite honesto está em `docs/STATUS.md`).

use std::cell::RefCell;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{Interest, Mode, PostAction};
use polvo_core::{Error, Result};
use smithay::backend::drm::DrmEvent;
use smithay::backend::session::Event as SessionEvent;
use smithay::backend::session::Session;
use smithay::reexports::wayland_server::Display;
use smithay::wayland::compositor::CompositorClientState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::xwayland::{X11Wm, XWaylandEvent};

use crate::autostart::{self, AutostartChild};
use crate::backend;
use crate::compositor::Compositor;
use crate::event_loop::CompositorLoop;
use crate::input::CompositorInputEvent;
use crate::input_loop::{insert_libinput_source, translate_input_event};
use crate::server::{ServerClientData, ServerState};

/// A sessão local do compositor próprio.
pub struct LocalSession {
    /// O loop (display Wayland, socket, libinput, notifier
    /// libseat, fonte do XWayland, timers/sinais). `Option`
    /// para a sequência de encerramento o soltar
    /// explicitamente, na ordem certa, antes do VT
    /// (ADR 0055) — em vez de depender da ordem dos campos
    /// no `Drop`.
    event_loop: Option<CompositorLoop<ServerState>>,
    state: ServerState,
    socket_name: Option<String>,
    libinput_available: bool,
    session_notifier_available: bool,
    xwayland_spawned: bool,
    dispatches: u64,
    /// O VT assumido em modo gráfico (Fase 15): vive enquanto
    /// a sessão vive; ao sair, o `Drop` restaura o modo texto.
    vt_handle: Option<crate::vt::VtHandle>,
    /// O VT foi assumido em modo gráfico?
    vt_acquired: bool,
    /// Filhos do autostart (Fase 28): `polvo-shell` + `foot`
    /// lançados pela sessão. Compartilhado com o timer do
    /// loop (que recolhe quem morreu) e morto no `Drop`.
    autostart_children: Rc<RefCell<Vec<AutostartChild>>>,
    /// A sequência de encerramento já rodou (idempotência).
    shutdown_done: bool,
}

impl Drop for LocalSession {
    fn drop(&mut self) {
        // Rede de segurança: a saída normal chama `shutdown`
        // explicitamente (main.rs); qualquer caminho que
        // esquecer (erro, retorno cedo) encerra na mesma
        // ordem aqui — nunca só por ordem de campos.
        self.shutdown();
    }
}

impl LocalSession {
    /// Sessão nova: display + servidor + loop, com as fontes
    /// ligadas (display, socket, libinput, sinais, tick do
    /// shell). O socket e o libinput são best-effort: sem
    /// `XDG_RUNTIME_DIR` ou sem sessão libseat, a sessão sobe
    /// sem eles (registrado, não escondido).
    pub fn new() -> Result<Self> {
        let display = Display::<ServerState>::new()
            .map_err(|e| Error::Compositor(format!("display wayland: {e}")))?;
        let display_handle = display.handle();
        let compositor = Rc::new(RefCell::new(Compositor::new()));
        let mut state = ServerState::new(&display_handle, Rc::clone(&compositor));
        // Config do usuário: atalhos + altura do painel (área
        // útil do layout). TOML inválido não derruba a sessão:
        // aviso no log e padrões (config quebrada aparece,
        // não trava o login).
        match polvo_config::Config::load_or_default() {
            Ok(config) => state.set_config(&config),
            Err(e) => {
                log::warn!("config inválida ({e}); usando padrões");
                state.set_config(&polvo_config::Config::default());
            }
        }
        // Saídas do DRM no modelo (a sonda da Fase 10): sem
        // GPU, o modelo fica sem saídas e a sessão roda sem
        // saída gráfica (o loop, o display e o shell rodam
        // mesmo assim).
        match backend::probe_drm() {
            Ok(outputs) => {
                for output in outputs {
                    state.compositor_handle().borrow_mut().add_output(output);
                }
            }
            Err(e) => {
                log::info!("sem saídas DRM ({e}); sessão sem saída gráfica");
            }
        }
        state.sync_outputs();
        // IPC externo (ADR 0050): o socket que o polvo-shell
        // (processo separado, autostart) usa para
        // overview/painel/dock reais. Best-effort com aviso:
        // sem XDG_RUNTIME_DIR ou sem bind, a sessão sobe sem
        // IPC externo (o shell embutido segue funcionando).
        match crate::ipc_server::socket_path_from_env() {
            Some(path) => {
                if let Err(e) = state.ipc.bind(path) {
                    log::warn!("IPC do compositor não escutou ({e}); shell externo sem overview");
                }
            }
            None => {
                log::warn!("sem XDG_RUNTIME_DIR; IPC do compositor desligado");
            }
        }
        let event_loop = CompositorLoop::new()?;
        let handle = event_loop.handle();
        // Fase 21 (ADR 0040): a ponte de seleção X11→Wayland
        // precisa do handle para pedir os bytes ao dono X
        // (`X11Wm::send_selection` regista lá a fonte).
        state.set_loop_handle(handle.clone());

        // Fonte do display: quando há dados de clientes, despacha
        // os pedidos e descarrega as respostas. O `Generic`
        // entrega o display embrulhado em `NoIoDrop` (sem
        // acesso mutável direto, para não soltá-lo enquanto
        // registrado); o `get_mut` é seguro aqui porque o
        // display pertence à fonte e o callback não o move nem
        // solta — é o padrão do próprio Smithay/anvil.
        handle
            .insert_source(
                Generic::new(display, Interest::READ, Mode::Level),
                |_, display, state: &mut ServerState| {
                    // SAFETY: o display pertence a esta fonte do
                    // loop; ele não é solto durante o callback.
                    let display = unsafe { display.get_mut() };
                    if let Err(e) = display.dispatch_clients(state) {
                        log::warn!("dispatch de clientes: {e}");
                    }
                    if let Err(e) = display.flush_clients() {
                        log::warn!("flush de clientes: {e}");
                    }
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| Error::Compositor(format!("fonte do display: {e}")))?;

        // Socket de escuta (best-effort: sem XDG_RUNTIME_DIR,
        // só clientes in-process via `insert_test_client`).
        let socket_name = match ListeningSocketSource::new_auto() {
            Ok(source) => {
                let name = source.socket_name().to_string_lossy().into_owned();
                let mut dh = display_handle.clone();
                handle
                    .insert_source(source, move |stream, _, _state: &mut ServerState| {
                        if let Err(e) = dh.insert_client(
                            stream,
                            Arc::new(ServerClientData {
                                compositor_state: CompositorClientState::default(),
                            }),
                        ) {
                            log::warn!("cliente novo recusado: {e}");
                        }
                    })
                    .map_err(|e| Error::Compositor(format!("fonte do socket: {e}")))?;
                Some(name)
            }
            Err(e) => {
                log::warn!("sem socket wayland ({e}); só clientes in-process");
                None
            }
        };

        // Sessão libseat (Fase 15, ADR 0028): ela é aberta
        // ANTES dos gráficos — o DRM passa a ser aberto pela
        // sessão (`TakeDevice`) e o libinput usa a mesma sessão.
        // A ordem é: sessão → VT (modo gráfico) → gráficos via
        // sessão → notifier/libinput da mesma sessão.
        let session_pair = match backend::open_session() {
            Ok(pair) => Some(pair),
            Err(e) => {
                log::warn!("sessão libseat indisponível ({e})");
                None
            }
        };

        // VT (Fase 15): o VT da sessão vai para modo gráfico
        // (`KD_GRAPHICS`) — é o que faz o fbcon soltar o DRM
        // master. Best-effort com aviso alto: sem VT, o
        // `DrmCompositor` pode falhar em master como na Fase 14.
        // O handle vive na sessão (campo `vt_handle`): ao sair,
        // o `Drop` restaura o modo texto.
        let vt_handle = match crate::vt::VtHandle::acquire() {
            Ok(handle) => {
                log::info!("VT assumido em modo gráfico (VT {:?})", handle.vt_number());
                Some(handle)
            }
            Err(direct_err) => {
                // Sessão do LightDM: sem tty de controle e
                // /dev/ttyN sem permissão para o usuário
                // (EACCES, provado na VM 2026-12-21) — abrir
                // o VT pela sessão libseat/logind
                // (TakeDevice), como o DRM. Sem isto, o
                // KD_TEXT da saída (ADR 0055) nunca rodava
                // na sessão real.
                match (&session_pair, crate::vt::vt_number_from_env()) {
                    (Some((session, _)), Some(n)) => {
                        let mut session = session.clone();
                        let path = format!("/dev/tty{n}");
                        match backend::open_device_via_session(&mut session, &path) {
                            Ok(fd) => match crate::vt::VtHandle::acquire_from_fd(fd) {
                                Ok(handle) => {
                                    log::info!(
                                        "VT assumido em modo gráfico via sessão (VT {n}; direto falhou: {direct_err})"
                                    );
                                    Some(handle)
                                }
                                Err(e) => {
                                    log::warn!(
                                        "VT não assumido via sessão ({e}; direto: {direct_err}); o DRM pode ficar sem master"
                                    );
                                    None
                                }
                            },
                            Err(e) => {
                                log::warn!(
                                    "VT não assumido ({e}; direto: {direct_err}); o DRM pode ficar sem master"
                                );
                                None
                            }
                        }
                    }
                    _ => {
                        log::warn!("VT não assumido ({direct_err}); o DRM pode ficar sem master");
                        None
                    }
                }
            }
        };
        let vt_acquired = vt_handle.is_some();

        // Gráficos + vblank (Fase 12, ADR 0022; Fase 15, ADR
        // 0028): o backend EGL e um `DrmCompositor` por saída
        // entram no servidor — via sessão quando ela existe
        // (`TakeDevice`), direto quando não existe; os
        // notificadores de vblank entram no loop e avançam a
        // máquina de quadros (`on_vblank`). Sem GPU, nada
        // disso existe e a sessão segue sem saída gráfica.
        let graphics_notifiers = match &session_pair {
            Some((session, _)) => {
                let mut session = session.clone();
                state.init_graphics_with_session(&mut session)
            }
            None => state.init_graphics(),
        };
        for notifier in graphics_notifiers {
            if let Err(e) =
                handle.insert_source(notifier, |event, _, state: &mut ServerState| match event {
                    DrmEvent::VBlank(crtc) => state.on_vblank(crtc),
                    DrmEvent::Error(e) => log::warn!("erro DRM no loop ({e})"),
                })
            {
                log::warn!("notifier DRM não entrou no loop ({e})");
            }
        }

        // libinput (best-effort: sem sessão, a sessão sobe sem
        // entrada real — os eventos chegam só por teste). O
        // notifier da sessão libseat ENTRA no loop nesta fase
        // (Fase 12, ADR 0023): pausa/retomada do seat param e
        // retomam os quadros. Cada evento libinput alimenta o
        // modelo E é enviado ao cliente focado (o servidor
        // distribui as teclas/ponteiro — ver `server.rs`).
        // Fase 15: o libinput usa a MESMA sessão dos gráficos
        // (e agora com `udev_assign_seat`, sem o qual nenhum
        // dispositivo chegava — ver `backend::open_libinput`).
        // Fase 28: o atalho de saída (Super+Q /
        // Ctrl+Alt+Backspace) para o loop — a sessão volta
        // ao greeter em vez de prender o usuário numa tela
        // sem cliente focado.
        let exit_signal = event_loop.loop_signal();
        let (libinput_available, session_notifier_available) = match session_pair {
            Some((session, notifier)) => {
                let seat_name = session.seat();
                let session_notifier_available =
                    match handle.insert_source(notifier, |event, _, state: &mut ServerState| {
                        match event {
                            SessionEvent::ActivateSession => state.set_session_active(true),
                            SessionEvent::PauseSession => state.set_session_active(false),
                        }
                    }) {
                        Ok(_) => true,
                        Err(e) => {
                            log::warn!("notifier libseat não entrou no loop ({e})");
                            false
                        }
                    };
                let libinput_available = match backend::open_libinput(session, &seat_name) {
                    Ok(libinput) => {
                        let result = insert_libinput_source(
                            &handle,
                            libinput,
                            move |event, state| {
                                let (pointer, output_size) = {
                                    let compositor = state.compositor_handle();
                                    let compositor = compositor.borrow();
                                    let output_size = compositor
                                        .outputs()
                                        .primary()
                                        .and_then(|o| o.current().map(|m| (m.width, m.height)))
                                        .unwrap_or((1920, 1080));
                                    (compositor.input().pointer(), output_size)
                                };
                                for translated in translate_input_event(event, pointer, output_size)
                                {
                                    match translated {
                                        CompositorInputEvent::Key {
                                            code,
                                            state: key_state,
                                        } => {
                                            // O `send_key` registra o
                                            // destino; aqui fica a origem
                                            // (o evento chegou do libinput).
                                            log::debug!(
                                                "libinput: tecla evdev={code} {key_state:?}"
                                            );
                                            // Atalhos do compositor
                                            // (configuráveis, incl. o de
                                            // saída Super+Q /
                                            // Ctrl+Alt+Backspace) são
                                            // consumidos aqui e não vão
                                            // para o cliente focado; o
                                            // resto é entregue. O
                                            // `handle_key_event` aplica
                                            // a tecla ao modelo.
                                            if state.handle_key_event(code, key_state) {
                                                log::info!(
                                                    "atalho de saída (evdev={code}); encerrando a sessão"
                                                );
                                                exit_signal.stop();
                                            }
                                        }
                                        CompositorInputEvent::PointerMotion { .. } => {
                                            state.apply_input(translated);
                                            let (x, y) = state
                                                .compositor_handle()
                                                .borrow()
                                                .input()
                                                .pointer();
                                            // Fase 23 (ADR 0042): o
                                            // ponteiro também loga (como
                                            // a tecla). Sem isto, "zero
                                            // eventos de ponteiro no
                                            // comp.log" não provava nada —
                                            // os eventos chegavam (o
                                            // foot3 do Ciclo 9 recebeu
                                            // wl_pointer.motion) e não
                                            // deixavam rasto nenhum.
                                            log::debug!(
                                                "libinput: ponteiro movimento para ({x:.0},{y:.0})"
                                            );
                                            state.send_pointer_motion(x, y);
                                        }
                                        CompositorInputEvent::PointerButton {
                                            button,
                                            state: button_state,
                                        } => {
                                            state.apply_input(translated);
                                            log::debug!(
                                            "libinput: ponteiro botão evdev={button} {button_state:?}"
                                        );
                                            state.send_pointer_button(button, button_state);
                                        }
                                        CompositorInputEvent::PointerAxis {
                                            horizontal,
                                            vertical,
                                        } => {
                                            state.apply_input(translated);
                                            log::debug!(
                                            "libinput: ponteiro eixo h={horizontal} v={vertical}"
                                        );
                                            state.send_pointer_axis(horizontal, vertical);
                                        }
                                    }
                                }
                                // Fase 17 (ADR 0032): o servidor
                                // entrega o que ele mesmo
                                // enfileirou (teclas, botões,
                                // callbacks) — sem este flush, um
                                // cliente quieto nunca receberia
                                // nada até outro cliente mandar
                                // dados.
                                state.flush_clients();
                            },
                        );
                        match result {
                            Ok(_) => true,
                            Err(e) => {
                                log::warn!("fonte libinput não entrou no loop ({e})");
                                false
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("libinput indisponível ({e})");
                        false
                    }
                };
                (libinput_available, session_notifier_available)
            }
            None => (false, false),
        };

        // Sinais de término: SIGINT/SIGTERM param o loop.
        event_loop.insert_signals()?;

        // Tick do shell a ~60 Hz, quando há shell anexado; a
        // cada tick, o foco é sincronizado com o modelo e os
        // quadros com dano são apresentados. Fase 17 (ADR
        // 0032): o flush fecha o tick — o servidor entrega o
        // que ele mesmo enfileirou (teclas do libinput,
        // `wl_callback.done`) sem depender de tráfego do
        // cliente.
        let autostart_children: Rc<RefCell<Vec<AutostartChild>>> =
            Rc::new(RefCell::new(Vec::new()));
        let autostart_reap = Rc::clone(&autostart_children);
        let tick_exit_signal = event_loop.loop_signal();
        event_loop.insert_periodic_timer(Duration::from_millis(16), move |state| {
            // IPC externo primeiro: ações do shell externo
            // (focar/trocar pelo overview) e eventos para ele
            // (incl. o toque em Super) sem esperar o quadro.
            state.service_ipc();
            if state.compositor_handle().borrow().shutdown_requested() {
                log::info!("encerramento pedido pelo IPC (Quit); parando a sessão");
                tick_exit_signal.stop();
            }
            if let Some(shell) = state.shell.as_mut() {
                shell.tick();
            }
            // Fase 28: recolhe filho do autostart que morreu
            // (log alto, sem relançar e sem derrubar a sessão).
            autostart::reap(&mut autostart_reap.borrow_mut());
            // Tela de bloqueio (ADR 0052): autenticação,
            // inatividade, relógio 1×/s, pedidos do shell e
            // do logind — antes do foco/quadro do tick.
            state.tick_lock();
            state.sync_focus();
            let _ = state.present_frames();
            state.flush_clients();
        })?;

        Ok(Self {
            event_loop: Some(event_loop),
            state,
            socket_name,
            libinput_available,
            session_notifier_available,
            xwayland_spawned: false,
            dispatches: 0,
            vt_handle,
            vt_acquired,
            autostart_children,
            shutdown_done: false,
        })
    }

    /// Nome do socket Wayland de escuta, se criado.
    pub fn socket_name(&self) -> Option<&str> {
        self.socket_name.as_deref()
    }

    /// Caminho do socket IPC do compositor, se escutando
    /// (ADR 0050 — vai para o ambiente dos filhos e é
    /// exportado pelo binário como
    /// `POLVO_COMPOSITOR_SOCKET`).
    pub fn ipc_socket_path(&self) -> Option<String> {
        self.state
            .ipc
            .path()
            .map(|p| p.to_string_lossy().into_owned())
    }

    /// A fonte libinput entrou no loop?
    pub fn libinput_available(&self) -> bool {
        self.libinput_available
    }

    /// O notifier da sessão libseat entrou no loop?
    pub fn session_notifier_available(&self) -> bool {
        self.session_notifier_available
    }

    /// O VT da sessão foi assumido em modo gráfico (Fase 15)?
    pub fn vt_acquired(&self) -> bool {
        self.vt_acquired
    }

    /// Número do VT assumido, quando conhecido (`XDG_VTNR`).
    pub fn vt_number(&self) -> Option<i32> {
        self.vt_handle.as_ref().and_then(|h| h.vt_number())
    }

    /// Quantos `DrmCompositor`s por saída existem na sessão.
    pub fn output_compositor_count(&self) -> usize {
        self.state.output_compositor_count()
    }

    /// Quantos `DrmCompositor`s estão ATIVOS (ver
    /// `ServerState::output_compositor_active_count`).
    pub fn output_compositor_active_count(&self) -> usize {
        self.state.output_compositor_active_count()
    }

    /// O XWayland foi lançado nesta sessão?
    pub fn xwayland_spawned(&self) -> bool {
        self.xwayland_spawned
    }

    /// Quantos `dispatch` o loop já fez.
    pub fn dispatches(&self) -> u64 {
        self.dispatches
    }

    /// O estado do servidor.
    pub fn state(&self) -> &ServerState {
        &self.state
    }

    /// O estado do servidor, mutável.
    pub fn state_mut(&mut self) -> &mut ServerState {
        &mut self.state
    }

    /// Insere um cliente in-process (par de sockets Unix, sem
    /// tocar o disco nem variáveis de ambiente): devolve a
    /// ponta do cliente, para os testes conectarem um
    /// `wayland-client` de verdade no servidor.
    pub fn insert_test_client(&mut self) -> Result<UnixStream> {
        let (server_stream, client_stream) =
            UnixStream::pair().map_err(|e| Error::Compositor(format!("socket de teste: {e}")))?;
        self.state
            .display_handle()
            .insert_client(
                server_stream,
                Arc::new(ServerClientData {
                    compositor_state: CompositorClientState::default(),
                }),
            )
            .map_err(|e| Error::Compositor(format!("cliente de teste: {e}")))?;
        Ok(client_stream)
    }

    /// Lança o autostart da sessão (Fase 28): `polvo-shell`
    /// (cliente layer-shell) + `foot`, com `WAYLAND_DISPLAY`
    /// do socket real no ambiente dos filhos. Chamado pelo
    /// binário no caminho real da sessão local, depois da
    /// checagem de saída ativa — NÃO no `new()`, para os
    /// testes/host sem GPU não lançarem clientes. Devolve
    /// quantos filhos lançaram; falha de filho é log, não
    /// erro da sessão. Desligável com
    /// `POLVO_COMPOSITOR_NO_AUTOSTART=1` (harness).
    pub fn spawn_autostart(&mut self) -> usize {
        if autostart::autostart_disabled_from(
            std::env::var(autostart::NO_AUTOSTART_ENV).ok().as_deref(),
        ) {
            log::info!("autostart desligado por {}", autostart::NO_AUTOSTART_ENV);
            return 0;
        }
        let Some(socket) = self.socket_name.clone() else {
            log::error!("autostart: sem socket wayland; nenhum cliente lançado");
            return 0;
        };
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()));
        let commands = autostart::default_commands(exe_dir.as_deref());
        let ipc_socket = self.ipc_socket_path();
        let children = autostart::spawn_commands(&commands, &socket, ipc_socket.as_deref());
        let spawned = children.len();
        self.autostart_children.borrow_mut().extend(children);
        spawned
    }

    /// Quantos filhos do autostart ainda estão vivos (não
    /// recolhidos).
    pub fn autostart_alive_count(&self) -> usize {
        self.autostart_children.borrow().len()
    }

    /// Anexa o shell à sessão (ele já deve ter o
    /// `LocalWindowManager` desta sessão instalado — ver
    /// `local_window_manager`). O tick do shell passa a rodar
    /// no timer do loop.
    pub fn attach_shell(&mut self, shell: polvo_shell::Shell) {
        self.state.shell = Some(shell);
    }

    /// Despacha os eventos prontos uma vez, esperando no máximo
    /// `timeout`. É o passo do `run`; os testes o usam direto.
    pub fn dispatch(&mut self, timeout: Duration) -> Result<()> {
        let event_loop = self
            .event_loop
            .as_mut()
            .ok_or_else(|| Error::Compositor("loop já encerrado".to_string()))?;
        event_loop.dispatch(timeout, &mut self.state)?;
        self.dispatches += 1;
        Ok(())
    }

    /// Roda o loop até o `LoopSignal` parar (SIGINT/SIGTERM).
    /// Com `timeout = None`, cada `dispatch` espera sem limite.
    pub fn run(&mut self, timeout: Option<Duration>) -> Result<()> {
        let event_loop = self
            .event_loop
            .as_mut()
            .ok_or_else(|| Error::Compositor("loop já encerrado".to_string()))?;
        event_loop.run(timeout, &mut self.state, |_| {})
    }

    /// Sequência de encerramento explícita e logada
    /// (ADR 0055 — sair deixava tela preta no hardware real).
    /// Chamada pelo binário quando o loop para (qualquer
    /// caminho de saída: Configurações rápidas → Sair via
    /// IPC Quit, Super+Q, Ctrl+Alt+Backspace, SIGINT/SIGTERM)
    /// e pelo `Drop` como rede de segurança. Ordem:
    ///
    /// 1. filhos do autostart mortos e recolhidos;
    /// 2. loop solto (display Wayland e clientes
    ///    desconectados, fonte do XWayland — o processo
    ///    XWayland morre com ela —, libinput e notifier
    ///    libseat, que devolve os dispositivos ao
    ///    logind/seatd);
    /// 3. gráficos do servidor soltos (`X11Wm`,
    ///    `DrmCompositor`/DRM master, EGL);
    /// 4. VT restaurado (`KD_TEXT` sempre + volta ao VT
    ///    anterior se fomos nós que trocamos).
    ///
    /// Idempotente: a segunda chamada não faz nada.
    pub fn shutdown(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        log::info!("encerramento: início da sequência de saída da sessão");
        let children = autostart::shutdown(&mut self.autostart_children.borrow_mut());
        log::info!("encerramento: filhos do autostart encerrados ({children})");
        if self.event_loop.take().is_some() {
            log::info!("encerramento: loop solto (display/clientes, XWayland, libinput, libseat)");
        }
        self.state.shutdown_graphics();
        match self.vt_handle.as_mut() {
            Some(vt) => vt.release(),
            None => log::info!("encerramento: sem VT assumido; nada a restaurar"),
        }
        self.vt_acquired = false;
        log::info!("encerramento: sequência de saída concluída");
    }

    /// Tenta lançar o XWayland sobre o display servidor e o
    /// insere no loop. Sem o binário no `PATH`, erro (o estado
    /// fica `Unavailable`). No `Ready`, o `X11Wm` é criado e
    /// guardado no servidor; no `Error`, o estado é `Failed`.
    pub fn try_spawn_xwayland(&mut self) -> Result<()> {
        let display_handle = self.state.display_handle();
        let (instance, client) = self
            .state
            .xwayland_state_mut()
            .spawn(&display_handle)
            .map_err(|e| Error::Compositor(format!("XWayland: {e}")))?;
        let handle = self
            .event_loop
            .as_ref()
            .ok_or_else(|| Error::Compositor("loop já encerrado".to_string()))?
            .handle();
        let handle_clone = handle.clone();
        handle
            .insert_source(
                instance,
                move |event, _, state: &mut ServerState| match event {
                    XWaylandEvent::Ready {
                        x11_socket,
                        display_number,
                    } => {
                        state.xwayland_state_mut().mark_ready(display_number);
                        match X11Wm::start_wm(handle_clone.clone(), x11_socket, client.clone()) {
                            Ok(wm) => {
                                let id = wm.id();
                                state.add_xwm(id, wm);
                            }
                            Err(e) => {
                                log::warn!("X11Wm não subiu ({e})");
                                state.xwayland_state_mut().mark_failed(&e.to_string());
                            }
                        }
                    }
                    XWaylandEvent::Error => {
                        state
                            .xwayland_state_mut()
                            .mark_failed("o servidor X saiu durante a inicialização");
                    }
                },
            )
            .map_err(|e| Error::Compositor(format!("fonte do XWayland: {e}")))?;
        self.xwayland_spawned = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::PressState;
    use crate::output::{OutputMode, OutputState};
    use crate::test_client::{shm_buffer, TestClient};
    use wayland_client::protocol::{wl_compositor, wl_seat, wl_shm};
    use wayland_protocols::xdg::shell::client::xdg_wm_base;

    /// Sessão local de ponta a ponta (sem GPU): um cliente
    /// abre um toplevel no servidor, o shell (sobre o
    /// `LocalWindowManager` do mesmo modelo) vê a janela
    /// após o tick do loop, e o `close_window` do shell
    /// reflete no modelo.
    #[test]
    fn shell_sees_toplevel_and_close_reflects_in_model() {
        let mut session = LocalSession::new().unwrap();
        // Saída de teste, para a superfície mapear.
        {
            let handle = session.state().compositor_handle();
            let mut borrowed = handle.borrow_mut();
            let mut output = OutputState::new("HDMI-A-1");
            output.modes = vec![OutputMode {
                width: 1920,
                height: 1080,
                refresh_millihz: 60000,
            }];
            output.current_mode = Some(0);
            borrowed.add_output(output);
        }
        session.state_mut().sync_outputs();
        // Shell sobre o LocalWindowManager desta sessão.
        let mut shell = polvo_shell::Shell::new().unwrap();
        shell.set_window_manager(Box::new(session.state().local_window_manager()));
        shell.connect_niri();
        session.attach_shell(shell);

        let stream = session.insert_test_client().unwrap();
        let mut client = TestClient::new(stream);
        for _ in 0..3 {
            client.exchange(&mut || {
                session.dispatch(Duration::from_millis(10)).unwrap();
            });
        }
        let compositor = client.bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = client.bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let qh = client.queue_handle();
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id("org.example.Session".to_string());
        toplevel.set_title("Sessão".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        // Despacha o loop várias vezes: o tick do shell (de
        // 16 ms) roda dentro do `dispatch` e drena o evento
        // do `LocalWindowManager`.
        for _ in 0..10 {
            client.exchange(&mut || {
                session.dispatch(Duration::from_millis(20)).unwrap();
            });
        }
        // O shell viu a janela.
        let window_id = {
            let shell = session.state().shell.as_ref().expect("shell anexado");
            shell
                .windows
                .iter()
                .find(|w| w.app_id.as_deref() == Some("org.example.Session"))
                .map(|w| w.id)
                .expect("o shell não viu a janela")
        };
        // A ação do shell pede o fecho ao cliente
        // (`xdg_toplevel.close` no tick); a janela só sai do
        // modelo quando o cliente a destrói em resposta —
        // fechar o modelo por conta própria deixaria o
        // cliente órfão.
        session
            .state_mut()
            .shell
            .as_mut()
            .expect("shell anexado")
            .close_window(window_id)
            .unwrap();
        for _ in 0..5 {
            client.exchange(&mut || {
                session.dispatch(Duration::from_millis(20)).unwrap();
            });
        }
        assert_eq!(
            client.client().toplevel_closes,
            1,
            "o pedido de fecho não chegou ao cliente"
        );
        toplevel.destroy();
        xdg_surface.destroy();
        surface.destroy();
        for _ in 0..5 {
            client.exchange(&mut || {
                session.dispatch(Duration::from_millis(20)).unwrap();
            });
        }
        let model_windows = {
            let handle = session.state().compositor_handle();
            let borrowed = handle.borrow();
            borrowed.windows().all().len()
        };
        assert_eq!(model_windows, 0, "a janela não saiu do modelo");
        assert!(
            session
                .state()
                .shell
                .as_ref()
                .expect("shell anexado")
                .windows
                .is_empty(),
            "a janela não saiu do shell"
        );
        // A fonte libinput (quando disponível) despachou sem
        // dispositivos e sem erro — o loop segue contando.
        assert!(session.dispatches() > 0);
        assert!(session.dispatch(Duration::from_millis(1)).is_ok());
    }

    /// Fase 17 (ADR 0032): a tecla enviada pelo servidor
    /// chega ao cliente pelo flush do TIMER do loop (16 ms),
    /// sem nenhum flush do cliente — o caminho de produção
    /// para um cliente quieto (a fonte do display só dá flush
    /// com tráfego do cliente). Sem o flush do timer, a tecla
    /// ficaria enfileirada até outro cliente mandar dados.
    #[test]
    fn timer_flush_delivers_server_key_without_client_flush() {
        let mut session = LocalSession::new().unwrap();
        {
            let handle = session.state().compositor_handle();
            let mut borrowed = handle.borrow_mut();
            let mut output = OutputState::new("HDMI-A-1");
            output.modes = vec![OutputMode {
                width: 1920,
                height: 1080,
                refresh_millihz: 60000,
            }];
            output.current_mode = Some(0);
            borrowed.add_output(output);
        }
        session.state_mut().sync_outputs();
        let stream = session.insert_test_client().unwrap();
        let mut client = TestClient::new(stream);
        for _ in 0..3 {
            client.exchange(&mut || {
                session.dispatch(Duration::from_millis(10)).unwrap();
            });
        }
        let seat = client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let compositor = client.bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = client.bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id("org.example.TimerFlush".to_string());
        toplevel.set_title("Timer".to_string());
        let (buffer, _pool_fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        // Despacha até o enter do teclado chegar (o timer de
        // 16 ms sincroniza o foco com o modelo).
        for _ in 0..10 {
            client.exchange(&mut || {
                session.dispatch(Duration::from_millis(20)).unwrap();
            });
            if client
                .client()
                .keyboard_enters
                .iter()
                .any(|(_, s)| *s == surface)
            {
                break;
            }
        }
        assert!(
            client
                .client()
                .keyboard_enters
                .iter()
                .any(|(_, s)| *s == surface),
            "sem enter do teclado no toplevel"
        );
        let before = client.client().keyboard_keys.len();
        // Tecla A (evdev 30) enviada pelo servidor. A partir
        // daqui o cliente NÃO descarrega nada: só o flush do
        // servidor (timer) pode entregá-la.
        session.state_mut().send_key(30, PressState::Pressed);
        session.state_mut().send_key(30, PressState::Released);
        client.read_events();
        assert_eq!(
            client.client().keyboard_keys.len(),
            before,
            "a tecla chegou sem flush do servidor — o teste não prova nada"
        );
        // O loop roda: o timer de 16 ms dá flush.
        for _ in 0..10 {
            session.dispatch(Duration::from_millis(20)).unwrap();
            client.read_events();
            if client.client().keyboard_keys.len() > before {
                break;
            }
        }
        assert!(
            client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 1),
            "tecla pressionada não chegou pelo flush do timer: {:?}",
            client.client().keyboard_keys
        );
        assert!(
            client
                .client()
                .keyboard_keys
                .iter()
                .any(|(_, key, state)| *key == 30 && *state == 0),
            "tecla solta não chegou pelo flush do timer"
        );
    }

    /// Sem tty de controle (o caso deste host), a sessão sobe
    /// sem VT assumido — e segue funcionando (o VT é
    /// best-effort, não pré-requisito). Com tty de controle,
    /// a sessão o assumiria em modo gráfico; este teste não
    /// afirma nada nesse caso (não toca o VT real).
    #[test]
    fn vt_not_acquired_without_controlling_tty() {
        if std::fs::File::open("/dev/tty").is_ok() {
            return;
        }
        let session = LocalSession::new().unwrap();
        assert!(!session.vt_acquired());
        assert_eq!(session.vt_number(), None);
    }

    /// ADR 0055: a sequência de encerramento é explícita e
    /// idempotente — depois dela o loop não despacha mais
    /// (erro limpo, sem pânico) e uma segunda chamada não
    /// faz nada. Sem GPU/VT neste host, o que se prova é a
    /// máquina da sequência, não o KD_TEXT real (VM/hardware).
    #[test]
    fn shutdown_is_explicit_and_idempotent() {
        let mut session = LocalSession::new().unwrap();
        assert!(session.dispatch(Duration::from_millis(1)).is_ok());
        session.shutdown();
        assert!(session.dispatch(Duration::from_millis(1)).is_err());
        assert!(session.run(Some(Duration::from_millis(1))).is_err());
        assert!(!session.vt_acquired());
        assert_eq!(session.output_compositor_count(), 0);
        assert!(!session.state().graphics_available());
        session.shutdown();
    }

    /// Sem XWayland neste host, o spawn falha limpo e a
    /// sessão segue (o estado fica `Unavailable`, não pânico).
    #[test]
    fn xwayland_spawn_fails_cleanly_without_binary() {
        let mut session = LocalSession::new().unwrap();
        assert!(session.try_spawn_xwayland().is_err());
        assert!(!session.xwayland_spawned());
        assert!(session.dispatch(Duration::from_millis(1)).is_ok());
    }

    /// O notificador libseat da sessão local é o mesmo que
    /// `open_session` consegue abrir: neste host, abrir a
    /// sessão libseat funciona (a sessão existe), então o
    /// notificador está disponível — sem GPU o valor é o
    /// mesmo nos dois lados, não um `true` inventado.
    #[test]
    fn session_notifier_available_matches_libseat() {
        let session = LocalSession::new().unwrap();
        assert_eq!(
            session.session_notifier_available(),
            crate::backend::open_session().is_ok(),
            "o notificador da sessão não bate com open_session"
        );
    }

    /// Sem GPU, nenhum quadro é apresentado (o `present_frames`
    /// é 0 e o total fica em 0) — a sessão segue sem erro e o
    /// timer do loop não tenta apresentar nada.
    #[test]
    fn present_frames_without_gpu_is_zero() {
        let mut session = LocalSession::new().unwrap();
        assert_eq!(session.output_compositor_count(), 0);
        assert_eq!(session.state_mut().present_frames(), 0);
        assert_eq!(session.state().frames_presented_total(), 0);
        assert_eq!(session.state().frames_queued_total(), 0);
        assert!(session.dispatch(Duration::from_millis(1)).is_ok());
    }

    /// A contagem de compositores ativos é 0 sem GPU — e ela
    /// é a que prova saída gráfica real, não a contagem total
    /// (a Fase 13 leu o total "1" como modeset provado, mas o
    /// total conta também os que falharam em `try_create`).
    #[test]
    fn active_output_compositor_count_is_zero_without_gpu() {
        let session = LocalSession::new().unwrap();
        assert_eq!(session.output_compositor_count(), 0);
        assert_eq!(session.output_compositor_active_count(), 0);
        assert!(!session.state().graphics_available());
    }

    /// Fase 20 (Ciclo 6): o `present_shm` do polvo-shell morria
    /// no guest com `wl_shm: error 2: Failed to mmap fd` — o
    /// compositor rejeitava o pool do painel e fechava a
    /// conexão. Este teste roda o cliente Wayland REAL
    /// (`polvo_wayland`) contra a sessão local, pelo socket de
    /// escuta: conecta, cria a layer-surface do painel,
    /// apresenta um quadro shm com `present_shm` e prova que a
    /// conexão sobrevive (sem erro de protocolo) e a superfície
    /// mapeia no servidor com o tamanho do buffer. O cliente
    /// roda noutra thread (o `roundtrip` dele bloqueia até o
    /// servidor despachar); o servidor roda aqui, no `dispatch`
    /// em loop.
    #[test]
    fn real_client_present_shm_maps_layer_surface() {
        // Serializa as variáveis de ambiente (os testes rodam
        // em paralelo no mesmo processo).
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap();

        let dir = std::env::temp_dir().join(format!("polvo-present-shm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("XDG_RUNTIME_DIR", &dir);
        let old_display = std::env::var("WAYLAND_DISPLAY").ok();

        let mut session = LocalSession::new().unwrap();
        let socket = session
            .socket_name()
            .expect("sessão local sem socket de escuta (XDG_RUNTIME_DIR?)")
            .to_string();
        {
            let handle = session.state().compositor_handle();
            let mut borrowed = handle.borrow_mut();
            let mut output = OutputState::new("HDMI-A-1");
            output.modes = vec![OutputMode {
                width: 1920,
                height: 1080,
                refresh_millihz: 60000,
            }];
            output.current_mode = Some(0);
            borrowed.add_output(output);
        }
        session.state_mut().sync_outputs();
        std::env::set_var("WAYLAND_DISPLAY", &socket);

        // O cliente roda noutra thread (o `roundtrip` dele
        // bloqueia até o servidor despachar); o servidor roda
        // aqui, no `dispatch` em loop. O cliente avisa quando
        // apresentou e fica vivo (sem dropar o `Client` — o
        // drop destruiria a superfície no servidor) até a
        // checagem terminar.
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_client = std::sync::Arc::clone(&done);
        let (tx, rx) = std::sync::mpsc::channel::<(u32, u32)>();
        let client_thread = std::thread::spawn(move || {
            let mut client = polvo_wayland::Client::connect()
                .expect("cliente real não conectou ao socket da sessão");
            let cfg = polvo_wayland::LayerConfig::panel("polvo-panel");
            client
                .create_layer_surface(&cfg)
                .expect("não criou a layer-surface do painel");
            let (w, h) = match client.layer_size() {
                // O configure inicial do servidor é 0x0 (ele só
                // configura na criação, antes do cliente pedir
                // tamanho/âncora) — o shell usa o mesmo fallback:
                // largura da saída + altura pedida (Fase 20).
                Some((w, h)) if w > 0 && h > 0 => (w, h),
                _ => {
                    let out_w = client.outputs().first().map(|o| o.width).unwrap_or(1920);
                    (out_w.max(1), 32)
                }
            };
            let pixels = vec![0xFF112233u32; (w * h) as usize];
            client
                .present_shm(w, h, &pixels)
                .expect("present_shm falhou");
            // Lê as respostas do servidor por ~200 ms: o erro de
            // protocolo (se o servidor rejeitar o pool) chega
            // aqui, no `read_events` — o `dispatch_pending`
            // sozinho não lê o socket.
            for _ in 0..20 {
                client
                    .dispatch_pending()
                    .expect("erro de protocolo após o present_shm");
                if let Some(guard) = client.prepare_read() {
                    polvo_wayland::Client::read_events(guard)
                        .expect("erro de protocolo após o present_shm");
                }
                client
                    .dispatch_pending()
                    .expect("erro de protocolo após o present_shm");
                std::thread::sleep(Duration::from_millis(10));
            }
            tx.send((w, h)).expect("canal do teste");
            // Fica vivo até a checagem no servidor terminar.
            while !done_client.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(10));
            }
        });

        // Roda o servidor até o cliente apresentar.
        let mut presented = None;
        for _ in 0..500 {
            session.dispatch(Duration::from_millis(10)).unwrap();
            if let Ok(wh) = rx.try_recv() {
                presented = Some(wh);
                break;
            }
        }
        let (w, h) = presented.expect("o cliente não apresentou em ~5 s");
        // A superfície mapeou no servidor com o tamanho do buffer
        // (procura pelo namespace — o `surface_ids` é privado
        // fora do `server.rs`, e o registro aloca ids em ordem).
        session.dispatch(Duration::from_millis(10)).unwrap();
        let borrowed = session.state().compositor_handle();
        let borrowed = borrowed.borrow();
        let registry = borrowed.surfaces();
        let found = (1..=registry.len() as u64 + 1).find_map(|id| {
            registry
                .get(id)
                .filter(|s| s.namespace.as_deref() == Some("polvo-panel"))
        });
        let s = found.expect("superfície da layer no servidor");
        assert!(s.mapped, "layer surface não mapeou");
        assert_eq!((s.width, s.height), (w, h));
        drop(borrowed);
        done.store(true, std::sync::atomic::Ordering::Release);
        client_thread.join().expect("thread do cliente");

        match old_display {
            Some(v) => std::env::set_var("WAYLAND_DISPLAY", v),
            None => std::env::remove_var("WAYLAND_DISPLAY"),
        }
        std::env::remove_var("XDG_RUNTIME_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
