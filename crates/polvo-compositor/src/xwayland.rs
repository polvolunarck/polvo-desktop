//! XWayland — plano de integração documentado + o que falta.
//!
//! Fase 10 (ADR 0018): o XWayland NÃO é integrado nesta fase —
//! não há display Wayland servidor rodando, e o `XWayland::spawn`
//! do Smithay 0.7.0 exige um `DisplayHandle`. O que existe aqui é
//! a máquina de estado do ciclo de vida, a detecção do binário e
//! o comando base, montado exatamente como o Smithay monta.
//!
//! Fase 11 (ADR 0021): o display servidor existe (`server.rs`)
//! e a feature `xwayland` do Smithay está habilitada — o
//! `XWaylandIntegration::spawn` lança o servidor X de verdade
//! (com o `XWayland::spawn` do Smithay + `XwmHandler` no
//! `ServerState`) e o insere no loop. Sem o binário `Xwayland`
//! no alvo, o spawn falha limpo (`Unavailable`) — neste host
//! não há binário, então o estado fica `Unavailable`.
//!
//! Conferido na fonte do Smithay 0.7.0 (`xwayland/xserver.rs`,
//! `XWayland::spawn`): o processo é
//!
//! ```text
//! Xwayland :N -verbose -rootless -terminate -wm <fd>
//!   -displayfd <fd> -listenfd <fd>...
//! ```
//!
//! com `env_clear()` preservando só `PATH` e `XDG_RUNTIME_DIR`.
//! Os fds (`-wm`, `-displayfd`, `-listenfd`) só existem com o
//! servidor rodando — por isso `build_command` monta só o prefixo
//! estático e documenta o resto; montar um comando completo sem
//! os fds seria fingir um spawn.
//!
//! O que falta para a integração real (fase futura):
//!
//! 1. Um display Wayland servidor rodando (`wayland-server`),
//!    para o `DisplayHandle` que o `spawn` exige. [FEITO na
//!    Fase 11 — `server.rs`.]
//! 2. O pacote `xwayland` no alvo (a confirmar no índice do
//!    Debian 13 trixie) e o binário `Xwayland` no `PATH`.
//! 3. O `XwmHandler` do Smithay (gerenciador de janelas X11):
//!    mapear cada janela X11 para um toplevel Wayland, com
//!    foco, título, ícone e geometria. [ESQUELETO na Fase 11 —
//!    `ServerState` implementa o trait; a geometria não é
//!    modelada e o mover/redimensionar é no-op.]
//! 4. A ponte de seleção/clipboard X11↔Wayland (o `xwayland`
//!    do Smithay cobre parte; o resto é `wl_data_device` do
//!    lado Wayland — também pendente, ver Fase 7).
//! 5. A feature `xwayland` do Smithay (hoje fora, ver ADR 0017).
//!    [FEITO na Fase 11 — ver ADR 0021; exige o pin
//!    `encoding_rs =0.8.35` no `Cargo.lock`, pois a 0.8.44
//!    exige Rust 1.88 > 1.85.1 do Debian 13.]

use std::process::Stdio;

use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::xwayland::XWayland;

/// Integração do XWayland com o display servidor e o loop.
///
/// Guarda a máquina de estado do ciclo de vida e os displays X
/// já usados (para não reutilizar um `:N` em dois spawns). A
/// instância lançada (`XWayland`) NÃO vive aqui: o chamador
/// (`LocalSession`) a insere no loop como fonte de eventos e,
/// no `Ready`, chama `X11Wm::start_wm` — é o loop que detém a
/// instância enquanto ela roda.
#[derive(Debug)]
pub struct XWaylandIntegration {
    state: XWaylandState,
    used_displays: Vec<u32>,
}

impl XWaylandIntegration {
    /// Integração nova: `Unavailable` (com o motivo certo para
    /// o host — sem binário, ou ainda não iniciado).
    pub fn new() -> Self {
        let state = if find_xwayland_binary().is_some() {
            XWaylandState::Unavailable("ainda não iniciado".to_string())
        } else {
            XWaylandState::Unavailable("binário Xwayland não encontrado no PATH".to_string())
        };
        Self {
            state,
            used_displays: Vec::new(),
        }
    }

    /// O estado do ciclo de vida.
    pub fn state(&self) -> &XWaylandState {
        &self.state
    }

    /// Está pronto para servir clientes X11?
    pub fn is_ready(&self) -> bool {
        self.state.is_ready()
    }

    /// Lança o XWayland sobre o display servidor e devolve a
    /// instância + o cliente Wayland dele. O chamador insere a
    /// instância no loop (`LoopHandle::insert_source`) e, no
    /// evento `Ready`, chama `X11Wm::start_wm` e depois
    /// `mark_ready`.
    ///
    /// Sem o binário no `PATH`, erro `NotFound` e o estado fica
    /// `Unavailable` — falha limpa, nunca spawn fingido.
    pub fn spawn(&mut self, display_handle: &DisplayHandle) -> std::io::Result<(XWayland, Client)> {
        if find_xwayland_binary().is_none() {
            self.state =
                XWaylandState::Unavailable("binário Xwayland não encontrado no PATH".to_string());
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Xwayland não encontrado no PATH",
            ));
        }
        let display = pick_display(&self.used_displays);
        // Fase 18 (ADR 0035): o XWayland roda com `-verbose`,
        // mas o stderr ia para o nulo — as mudanças de foco X
        // (o que decide para qual janela X vão as teclas) se
        // perdiam. Com `POLVO_XWAYLAND_LOG=/caminho/arquivo`,
        // o stderr vai para o arquivo (criado/truncado aqui);
        // sem a variável, o comportamento antigo (nulo). O
        // Ciclo 5 usa isto para distinguir "foco X no popup"
        // de "buffer não apresentado" no Firefox.
        let stderr = match std::env::var("POLVO_XWAYLAND_LOG") {
            Ok(path) if !path.is_empty() => match std::fs::File::create(&path) {
                Ok(file) => {
                    log::info!("XWayland: stderr em {path}");
                    Stdio::from(file)
                }
                Err(e) => {
                    log::warn!("POLVO_XWAYLAND_LOG={path} não abriu ({e}); stderr descartado");
                    Stdio::null()
                }
            },
            _ => Stdio::null(),
        };
        match XWayland::spawn(
            display_handle,
            Some(display),
            std::iter::empty::<(String, String)>(),
            true,
            Stdio::null(),
            stderr,
            |_| (),
        ) {
            Ok((instance, client)) => {
                self.used_displays.push(display);
                self.state = XWaylandState::Starting { display };
                Ok((instance, client))
            }
            Err(e) => {
                if !matches!(self.state, XWaylandState::Disabled) {
                    self.state = XWaylandState::Failed(e.to_string());
                }
                Err(e)
            }
        }
    }

    /// Marca pronto — só vale a partir de `Starting` com o
    /// mesmo display (o `Ready` do loop). Qualquer outro estado
    /// não muda.
    pub fn mark_ready(&mut self, display: u32) {
        if let XWaylandState::Starting { display: d } = &self.state {
            if *d == display {
                self.state = XWaylandState::Ready { display };
            }
        }
    }

    /// Marca falha, de qualquer estado que não seja `Disabled`.
    pub fn mark_failed(&mut self, reason: &str) {
        if !matches!(self.state, XWaylandState::Disabled) {
            self.state = XWaylandState::Failed(reason.to_string());
        }
    }
}

impl Default for XWaylandIntegration {
    fn default() -> Self {
        Self::new()
    }
}

/// Estado do ciclo de vida do XWayland.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XWaylandState {
    /// Desativado por configuração (o compositor não usa X11).
    Disabled,
    /// Binário `Xwayland` não encontrado no `PATH`.
    Unavailable(String),
    /// Processo lançado, aguardando o sinal de pronto no
    /// `-displayfd`.
    Starting {
        /// Número do display X (`:N`).
        display: u32,
    },
    /// Pronto: o servidor X responde no display.
    Ready {
        /// Número do display X (`:N`).
        display: u32,
    },
    /// Falhou (motivo).
    Failed(String),
}

/// Procura o binário `Xwayland` no `PATH`. Devolve o caminho
/// completo se for um arquivo executável; `None` caso contrário.
/// (Neste host não há XWayland — o resultado esperado é `None`.)
pub fn find_xwayland_binary() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("Xwayland");
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

/// Menor número de display X livre (`:N`), dado os já em uso.
/// O Smithay trava o display com sockets abstratos
/// (`prepare_x11_sockets`); aqui a escolha é só numérica e o
/// travamento real é do spawn.
pub fn pick_display(used: &[u32]) -> u32 {
    let mut n = 0;
    while used.contains(&n) {
        n += 1;
    }
    n
}

/// Monta o comando base do XWayland, com os argumentos estáticos
/// que o Smithay 0.7.0 passa no `XWayland::spawn` (`:N -verbose
/// -rootless -terminate`). Os argumentos com fds (`-wm`,
/// `-displayfd`, `-listenfd`) são acrescentados pelo spawn real,
/// com o display rodando — ver o cabeçalho do módulo.
pub fn build_command(display: u32) -> std::process::Command {
    let mut command = std::process::Command::new("Xwayland");
    command
        .arg(format!(":{display}"))
        .arg("-verbose")
        .arg("-rootless")
        .arg("-terminate");
    command
}

impl XWaylandState {
    /// Começa a subir: só vale a partir de `Unavailable` quando o
    /// binário existe, ou de `Disabled` nunca. Qualquer outro
    /// estado devolve o estado atual, sem mudar nada.
    pub fn start(self, display: u32) -> Self {
        match self {
            Self::Unavailable(_) => Self::Starting { display },
            other => other,
        }
    }

    /// Marca como pronto — só vale a partir de `Starting` com o
    /// mesmo display. Qualquer outro estado não muda.
    pub fn mark_ready(self, display: u32) -> Self {
        match self {
            Self::Starting { display: d } if d == display => Self::Ready { display },
            other => other,
        }
    }

    /// Marca falha, de qualquer estado que não seja `Disabled`.
    pub fn mark_failed(self, reason: &str) -> Self {
        match self {
            Self::Disabled => Self::Disabled,
            _ => Self::Failed(reason.to_string()),
        }
    }

    /// Está pronto para servir clientes X11?
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_binary_only_returns_real_executable() {
        // Robusto em qualquer host: se achar, é arquivo executável.
        if let Some(path) = find_xwayland_binary() {
            assert!(path.is_file());
            assert!(path.ends_with("Xwayland"));
        }
    }

    #[test]
    fn pick_display_skips_used() {
        assert_eq!(pick_display(&[]), 0);
        assert_eq!(pick_display(&[0, 1, 2]), 3);
        assert_eq!(pick_display(&[1, 3]), 0);
    }

    #[test]
    fn build_command_matches_smithay_spawn_args() {
        // Argumentos estáticos conferidos na fonte do Smithay 0.7.0
        // (`xwayland/xserver.rs`, `XWayland::spawn`).
        let command = build_command(2);
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec![":2", "-verbose", "-rootless", "-terminate"]);
        assert_eq!(command.get_program(), "Xwayland");
    }

    #[test]
    fn integration_spawn_fails_cleanly_without_binary() {
        // Neste host não há binário Xwayland: o spawn falha
        // limpo (NotFound) e o estado fica `Unavailable`.
        let mut integration = XWaylandIntegration::new();
        assert!(matches!(integration.state(), XWaylandState::Unavailable(_)));
        if find_xwayland_binary().is_none() {
            let display = smithay::reexports::wayland_server::Display::<()>::new().unwrap();
            let result = integration.spawn(&display.handle());
            assert!(result.is_err());
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
            assert!(matches!(integration.state(), XWaylandState::Unavailable(_)));
        }
    }

    #[test]
    fn integration_ready_only_from_starting_with_same_display() {
        let mut integration = XWaylandIntegration::new();
        integration.mark_ready(0);
        assert!(!integration.is_ready());
        integration.state = XWaylandState::Starting { display: 1 };
        integration.mark_ready(2);
        assert!(!integration.is_ready());
        integration.mark_ready(1);
        assert!(integration.is_ready());
        integration.mark_failed("caiu");
        assert!(matches!(integration.state(), XWaylandState::Failed(_)));
    }

    #[test]
    fn spawn_with_log_env_fails_cleanly_without_binary() {
        // Fase 18 (ADR 0035): `POLVO_XWAYLAND_LOG` não pode
        // quebrar o spawn sem binário nem criar o arquivo à toa.
        if find_xwayland_binary().is_none() {
            let path = std::env::temp_dir().join("polvo-xwayland-log-test.txt");
            let _ = std::fs::remove_file(&path);
            std::env::set_var("POLVO_XWAYLAND_LOG", &path);
            let display = smithay::reexports::wayland_server::Display::<()>::new().unwrap();
            let mut integration = XWaylandIntegration::new();
            let result = integration.spawn(&display.handle());
            std::env::remove_var("POLVO_XWAYLAND_LOG");
            assert!(result.is_err());
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
            assert!(
                !path.exists(),
                "o arquivo de log não devia ser criado sem binário"
            );
        }
    }

    #[test]
    fn state_machine_only_moves_forward() {
        let state = XWaylandState::Unavailable("sem binário".to_string());
        let state = state.start(1);
        assert_eq!(state, XWaylandState::Starting { display: 1 });
        // `mark_ready` com display errado não muda.
        assert_eq!(
            state.clone().mark_ready(2),
            XWaylandState::Starting { display: 1 }
        );
        let state = state.mark_ready(1);
        assert!(state.is_ready());
        // `start` num estado pronto não volta atrás.
        assert_eq!(state.clone().start(5), XWaylandState::Ready { display: 1 });
        // `Disabled` nunca sai de `Disabled`.
        let disabled = XWaylandState::Disabled.mark_failed("x");
        assert_eq!(disabled, XWaylandState::Disabled);
        assert_eq!(XWaylandState::Disabled.start(0), XWaylandState::Disabled);
    }
}
