//! Binário do compositor próprio — Fases 10–14.
//!
//! Sem GPU neste host, o comportamento esperado é falhar limpo:
//! `--probe` relata cada subsistema como disponível/indisponível
//! (exit 0, é um diagnóstico) e a tentativa de iniciar sem DRM
//! sai 1 com mensagem clara.
//!
//! `--local-session` sobe a sessão local (loop + display servidor
//! + shell sobre o `LocalWindowManager`) e roda até SIGINT/SIGTERM.
//!
//! Fase 28 (ADR 0046): a sessão nua não abre mais preta —
//! `WAYLAND_DISPLAY` é exportado com o nome real do socket,
//! o autostart lança `polvo-shell` + `foot`, o primeiro
//! quadro sai sem cliente (fundo do tema + cursor software)
//! e, sem nenhuma saída gráfica ativa, a sessão encerra com
//! erro e volta ao greeter (escape de dev:
//! `POLVO_COMPOSITOR_ALLOW_NO_OUTPUT=1`). Sair pelo teclado:
//! Super+Q ou Ctrl+Alt+Backspace.
//!
//! Fase 14 (ADR 0025): o binário inicializa o logger
//! (`polvo_core::init_logging`, filtro padrão `info`,
//! `RUST_LOG` para subir para `debug`) — até a Fase 13 os
//! `log::warn!`/`log::debug!` do servidor não iam a lugar
//! nenhum — e expõe o contador de quadros no arquivo de estado
//! (`$XDG_RUNTIME_DIR/polvo-compositor-frames.txt`, ou o
//! `/tmp`), legível de fora enquanto a sessão roda.

use std::process::ExitCode;

use polvo_compositor::{probe_all, seat_from_env, Compositor, LocalSession};

fn usage() -> ExitCode {
    eprintln!("uso: polvo-compositor [--probe] [--local-session] [--help] [--version]");
    eprintln!("  (sem argumento: tenta iniciar a base do compositor)");
    eprintln!("  --probe: sonda DRM/GBM/EGL/sessão/udev/libinput e sai 0");
    eprintln!("  --local-session: loop + display servidor + shell local, até SIGINT/SIGTERM");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    // Logger antes de tudo: os `log::*` do servidor, do
    // Smithay e do loop vão para o stderr (filtro padrão
    // `info`; `RUST_LOG=polvo_compositor=debug` para o detalhe
    // de tecla/vblank). Sem isto, nada é registrado.
    if let Err(e) = polvo_core::init_logging() {
        eprintln!("polvo-compositor: aviso: {e}");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help") | Some("-h") => {
            println!("polvo-compositor 0.1.0 — compositor próprio (Fases 10–12)");
            println!("uso: polvo-compositor [--probe] [--local-session] [--help] [--version]");
            println!("Sem GPU, só a sessão local roda (sem saída gráfica).");
            ExitCode::SUCCESS
        }
        Some("--version") | Some("-V") => {
            println!("polvo-compositor {}", polvo_core::VERSION);
            ExitCode::SUCCESS
        }
        Some("--probe") => {
            let report = probe_all(&seat_from_env());
            for line in report.lines() {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Some("--local-session") => run_local_session(),
        Some(other) => {
            eprintln!("polvo-compositor: argumento desconhecido: {other}");
            usage()
        }
        None => {
            // Iniciar a base: sonda o DRM e monta o estado. Sem GPU,
            // falha limpo (exit 1) — nunca finge que subiu.
            match Compositor::start() {
                Ok(compositor) => {
                    let outputs = compositor.outputs();
                    println!(
                        "polvo-compositor: base pronta ({} saída(s): {})",
                        outputs.len(),
                        outputs.names().join(", ")
                    );
                    println!(
                        "polvo-compositor: use --local-session para a sessão com loop e display."
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("polvo-compositor: não foi possível iniciar: {e}");
                    ExitCode::from(1)
                }
            }
        }
    }
}

/// Sessão local: loop + display + shell, até o sinal de término.
fn run_local_session() -> ExitCode {
    let mut session = match LocalSession::new() {
        Ok(session) => session,
        Err(e) => {
            eprintln!("polvo-compositor: não foi possível iniciar a sessão local: {e}");
            return ExitCode::from(1);
        }
    };
    println!("polvo-compositor: sessão local (loop + display servidor)");
    match session.socket_name() {
        Some(name) => {
            println!("polvo-compositor: socket wayland: {name}");
            // Fase 28: exportar o socket real. Sem isto,
            // nenhum filho da sessão (autostart, XWayland,
            // cliente lançado de um terminal) sabia onde
            // conectar — parte da causa da tela preta nua.
            std::env::set_var("WAYLAND_DISPLAY", name);
            println!("polvo-compositor: WAYLAND_DISPLAY={name} exportado");
        }
        None => println!("polvo-compositor: sem socket (sem XDG_RUNTIME_DIR)"),
    }
    // IPC do compositor (ADR 0050): exportado para os filhos
    // da sessão (o polvo-shell do autostart acha o overview
    // real por aqui; apps lançados do terminal também).
    match session.ipc_socket_path() {
        Some(path) => {
            std::env::set_var("POLVO_COMPOSITOR_SOCKET", &path);
            println!("polvo-compositor: POLVO_COMPOSITOR_SOCKET={path} exportado");
        }
        None => println!("polvo-compositor: sem socket IPC (shell externo sem overview)"),
    }
    println!(
        "polvo-compositor: libinput no loop: {}",
        session.libinput_available()
    );
    println!(
        "polvo-compositor: VT assumido em modo gráfico: {}",
        match session.vt_number() {
            Some(n) if session.vt_acquired() => format!("sim (VT {n})"),
            _ if session.vt_acquired() => "sim".to_string(),
            _ => "não (sem tty de sessão; o DRM pode ficar sem master — ver ADR 0028)".to_string(),
        }
    );
    println!(
        "polvo-compositor: notificador libseat no loop: {}",
        session.session_notifier_available()
    );
    println!(
        "polvo-compositor: compositores de saída (DRM): {} ativo(s) de {}",
        session.output_compositor_active_count(),
        session.output_compositor_count()
    );
    // Fase 28: sem nenhuma saída ativa, falhar ALTO e voltar
    // ao greeter — em vez de tela preta eterna sem cursor,
    // sem cliente e sem saída pelo teclado (o relato do
    // hardware real). Só aqui, no caminho real da sessão
    // local: `LocalSession::new` (testes, host sem GPU)
    // continua subindo sem saída. Escape consciente para
    // dev/harness sem GPU: POLVO_COMPOSITOR_ALLOW_NO_OUTPUT=1.
    if session.output_compositor_active_count() == 0
        && std::env::var("POLVO_COMPOSITOR_ALLOW_NO_OUTPUT")
            .ok()
            .as_deref()
            != Some("1")
    {
        eprintln!(
            "polvo-compositor: ERRO: nenhuma saída gráfica ativa ({} compositor(es), 0 ativo(s)); encerrando a sessão para voltar ao login em vez de mostrar tela preta. Veja o log acima (conector/modo/CRTC/EGL). Para forçar sem saída (dev): POLVO_COMPOSITOR_ALLOW_NO_OUTPUT=1",
            session.output_compositor_count()
        );
        log::error!("sessão encerrada: nenhuma saída gráfica ativa");
        // Mesmo sem saída ativa, o VT pode ter sido assumido:
        // restaurar KD_TEXT explicitamente antes de voltar
        // ao greeter (ADR 0055).
        session.shutdown();
        return ExitCode::from(1);
    }
    match session.state().frame_stats_path() {
        Some(path) => {
            println!("polvo-compositor: arquivo de quadros: {}", path.display());
            // Arquivo inicial (zeros) desde o início, para quem
            // lê de fora não confundir "sem arquivo" com "sem
            // quadros" — o conteúdo é o que conta.
            session.state().write_frame_stats();
        }
        None => println!("polvo-compositor: sem arquivo de quadros"),
    }
    match session.try_spawn_xwayland() {
        Ok(()) => println!("polvo-compositor: XWayland lançado"),
        Err(e) => println!("polvo-compositor: XWayland indisponível ({e})"),
    }
    // Shell sobre o LocalWindowManager do mesmo modelo que o
    // servidor alimenta (a sessão local de ponta a ponta).
    match polvo_shell::Shell::new() {
        Ok(mut shell) => {
            let wm = session.state().local_window_manager();
            shell.set_window_manager(Box::new(wm));
            shell.connect_niri();
            println!(
                "polvo-compositor: shell sobre {}",
                shell.window_manager_name()
            );
            session.attach_shell(shell);
        }
        Err(e) => {
            eprintln!("polvo-compositor: shell não subiu ({e})");
            session.shutdown();
            return ExitCode::from(1);
        }
    }
    // Fase 28: autostart — a sessão nua lança os próprios
    // clientes (polvo-shell layer-shell + foot), com
    // WAYLAND_DISPLAY no ambiente deles. Antes, nenhum
    // cliente era lançado e a tela abria preta sem cursor.
    let autostart_spawned = session.spawn_autostart();
    println!(
        "polvo-compositor: autostart: {autostart_spawned} cliente(s) lançado(s) (polvo-shell + foot; POLVO_COMPOSITOR_NO_AUTOSTART=1 desliga)"
    );
    // Tela de bloqueio ligada ao logind (ADR 0052): sinal
    // Lock trava, LockedHint avisa o sistema. Só aqui, no
    // caminho real da sessão.
    session.state_mut().enable_logind_lock();
    println!(
        "polvo-compositor: rodando (Super+Q ou Ctrl+Alt+Backspace para sair; SIGINT/SIGTERM também; Super+L trava a tela)..."
    );
    // Qualquer caminho de saída (Sair nas Configurações
    // rápidas, Super+Q, Ctrl+Alt+Backspace, SIGINT/SIGTERM)
    // para o loop e cai aqui: a sequência de encerramento
    // explícita (ADR 0055) solta filhos/XWayland, gráficos/
    // DRM master e restaura o VT (KD_TEXT sempre) ANTES de
    // o processo sair e o greeter retomar.
    let run_result = session.run(None);
    session.shutdown();
    match run_result {
        Ok(()) => {
            println!("polvo-compositor: sessão encerrada");
            println!(
                "polvo-compositor: {}",
                session.state().frame_stats().summary()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("polvo-compositor: loop falhou: {e}");
            eprintln!(
                "polvo-compositor: {}",
                session.state().frame_stats().summary()
            );
            ExitCode::from(1)
        }
    }
}
