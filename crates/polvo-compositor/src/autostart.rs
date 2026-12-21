//! Autostart da sessão local (Fase 28, ADR 0046).
//!
//! Causa raiz da tela preta no hardware real: a sessão
//! `polvo-compositor` lançava só o compositor — nenhum
//! cliente era lançado, o shell embutido (mesmo processo)
//! não desenha nada e `WAYLAND_DISPLAY` nunca era exportado.
//! Na VM o harness sempre lançava o `foot` de fora, por isso
//! a sessão "nua" nunca foi provada.
//!
//! Agora a sessão local lança, depois de o socket existir:
//! o `polvo-shell` (cliente layer-shell — painel + dock já
//! provados contra este compositor na Fase 20) e o `foot`
//! (terminal, para a sessão nunca abrir vazia). Os filhos
//! recebem `WAYLAND_DISPLAY` com o nome real do socket no
//! ambiente. Falha de um filho é registrada e NÃO derruba o
//! compositor; filho que morre é recolhido (`reap`) e
//! registrado, sem reinício automático nesta fase.
//!
//! Desligar (harness/dev): `POLVO_COMPOSITOR_NO_AUTOSTART=1`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Variável que desliga o autostart (harness da VM que
/// lança os próprios clientes, desenvolvimento).
pub const NO_AUTOSTART_ENV: &str = "POLVO_COMPOSITOR_NO_AUTOSTART";

/// Um comando do autostart: nome para o log + programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutostartCommand {
    /// Nome curto para o log (`polvo-shell`, `foot`).
    pub name: String,
    /// Programa (caminho absoluto ou nome no `PATH`).
    pub program: PathBuf,
    /// Argumentos (ex.: `--config=…` do foot).
    pub args: Vec<String>,
}

/// Config do foot instalada (respiro interno de 16px +
/// cores da janela escura). O padding é do cliente foot,
/// não do compositor — sem a config, o texto encosta na
/// borda. `None` sem o arquivo: foot abre com o padrão dele.
pub fn foot_config_arg(exe_dir: Option<&Path>) -> Option<String> {
    let mut candidates = vec![PathBuf::from("/usr/share/polvo-desktop/foot.ini")];
    if let Some(dir) = exe_dir {
        candidates.push(dir.join("../share/polvo-desktop/foot.ini"));
        candidates.push(dir.join("foot.ini"));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .map(|path| format!("--config={}", path.display()))
}

/// Um filho do autostart vivo (ou ainda não recolhido).
pub struct AutostartChild {
    /// Nome curto para o log.
    pub name: String,
    /// O processo filho.
    pub child: Child,
}

/// Os comandos padrão do autostart. O `polvo-shell` é
/// procurado ao lado do binário do compositor (no `.deb`
/// os dois vivem em `/usr/bin`) e cai para o `PATH`; o
/// `foot` vem do `PATH` (pacote da ISO, não do `.deb`).
pub fn default_commands(exe_dir: Option<&Path>) -> Vec<AutostartCommand> {
    let shell = exe_dir
        .map(|dir| dir.join("polvo-shell"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("polvo-shell"));
    vec![
        AutostartCommand {
            name: "polvo-shell".to_string(),
            program: shell,
            args: Vec::new(),
        },
        AutostartCommand {
            name: "foot".to_string(),
            program: PathBuf::from("foot"),
            args: foot_config_arg(exe_dir).into_iter().collect(),
        },
    ]
}

/// O autostart está desligado por esta variável?
/// (`1`/`true`/`sim`, sem caixa; qualquer outra coisa, não.)
pub fn autostart_disabled_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "sim")
    )
}

/// Ambiente dos filhos: o socket real desta sessão. É o que
/// faltava — sem `WAYLAND_DISPLAY`, um cliente lançado pela
/// sessão não sabe onde conectar. `POLVO_COMPOSITOR_SOCKET`
/// (ADR 0050) é como o `polvo-shell` acha o IPC do
/// compositor para o overview/painel/dock reais.
pub fn child_env(socket_name: &str, ipc_socket: Option<&str>) -> Vec<(String, String)> {
    let mut env = vec![
        ("WAYLAND_DISPLAY".to_string(), socket_name.to_string()),
        ("XDG_SESSION_TYPE".to_string(), "wayland".to_string()),
        (
            "XDG_CURRENT_DESKTOP".to_string(),
            "PolvoCompositor".to_string(),
        ),
    ];
    if let Some(ipc) = ipc_socket {
        env.push(("POLVO_COMPOSITOR_SOCKET".to_string(), ipc.to_string()));
    }
    env
}

/// Lança os comandos com o ambiente do socket. Cada sucesso
/// e cada falha vão para o log; uma falha não impede os
/// outros nem derruba o compositor. Devolve os filhos
/// lançados (quem chama recolhe com `reap` e mata no fim
/// da sessão).
pub fn spawn_commands(
    commands: &[AutostartCommand],
    socket_name: &str,
    ipc_socket: Option<&str>,
) -> Vec<AutostartChild> {
    let mut children = Vec::new();
    for command in commands {
        let mut cmd = Command::new(&command.program);
        cmd.args(&command.args);
        cmd.stdin(Stdio::null());
        for (key, value) in child_env(socket_name, ipc_socket) {
            cmd.env(key, value);
        }
        match cmd.spawn() {
            Ok(child) => {
                log::info!(
                    "autostart: {} lançado (pid {}, WAYLAND_DISPLAY={socket_name})",
                    command.name,
                    child.id()
                );
                children.push(AutostartChild {
                    name: command.name.clone(),
                    child,
                });
            }
            Err(e) => {
                log::error!(
                    "autostart: {} NÃO lançou ({}: {e}); a sessão segue sem ele",
                    command.name,
                    command.program.display()
                );
            }
        }
    }
    children
}

/// Recolhe os filhos que já saíram (sem bloquear) e
/// registra a saída. Filho morto NÃO é relançado nesta
/// fase — o log diz o que aconteceu em vez de fingir.
pub fn reap(children: &mut Vec<AutostartChild>) {
    children.retain_mut(|child| match child.child.try_wait() {
        Ok(Some(status)) => {
            log::warn!(
                "autostart: {} saiu ({status}); o compositor segue sem ele",
                child.name
            );
            false
        }
        Ok(None) => true,
        Err(e) => {
            log::warn!("autostart: {} sem estado ({e}); esquecido", child.name);
            false
        }
    });
}

/// Mata e recolhe os filhos restantes (fim da sessão: sem
/// órfãos segurando o socket). Devolve quantos eram, para o
/// log da sequência de encerramento (ADR 0055).
pub fn shutdown(children: &mut Vec<AutostartChild>) -> usize {
    let count = children.len();
    for child in children.iter_mut() {
        log::info!(
            "encerramento: autostart {} (pid {}) morto",
            child.name,
            child.child.id()
        );
        let _ = child.child.kill();
        let _ = child.child.wait();
    }
    children.clear();
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_commands_shell_then_foot() {
        let commands = default_commands(None);
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].name, "polvo-shell");
        assert_eq!(commands[0].program, PathBuf::from("polvo-shell"));
        assert_eq!(commands[1].name, "foot");
        assert_eq!(commands[1].program, PathBuf::from("foot"));
    }

    #[test]
    fn shell_resolved_next_to_compositor_binary() {
        let dir = std::env::temp_dir().join(format!("polvo-autostart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("polvo-shell"), b"").unwrap();
        let commands = default_commands(Some(&dir));
        assert_eq!(commands[0].program, dir.join("polvo-shell"));
        // Diretório sem o binário: cai para o PATH.
        let empty = dir.join("vazio");
        std::fs::create_dir_all(&empty).unwrap();
        let commands = default_commands(Some(&empty));
        assert_eq!(commands[0].program, PathBuf::from("polvo-shell"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn child_env_carries_real_socket_name() {
        let env = child_env("wayland-3", Some("/run/user/1000/polvo-compositor.sock"));
        assert!(env.contains(&("WAYLAND_DISPLAY".to_string(), "wayland-3".to_string())));
        assert!(env.contains(&(
            "POLVO_COMPOSITOR_SOCKET".to_string(),
            "/run/user/1000/polvo-compositor.sock".to_string()
        )));
        // Sem IPC, a variável não é inventada.
        let env = child_env("wayland-3", None);
        assert!(!env.iter().any(|(k, _)| k == "POLVO_COMPOSITOR_SOCKET"));
    }

    #[test]
    fn disabled_env_parsing() {
        assert!(autostart_disabled_from(Some("1")));
        assert!(autostart_disabled_from(Some(" TRUE ")));
        assert!(autostart_disabled_from(Some("sim")));
        assert!(!autostart_disabled_from(Some("0")));
        assert!(!autostart_disabled_from(Some("")));
        assert!(!autostart_disabled_from(None));
    }

    #[test]
    fn spawn_failure_does_not_block_others_and_reap_collects() {
        let commands = vec![
            AutostartCommand {
                name: "inexistente".to_string(),
                program: PathBuf::from("/nonexistent/polvo-autostart-test"),
                args: Vec::new(),
            },
            AutostartCommand {
                name: "true".to_string(),
                program: PathBuf::from("true"),
                args: Vec::new(),
            },
        ];
        let mut children = spawn_commands(&commands, "wayland-9", None);
        assert_eq!(children.len(), 1, "só o `true` lançou");
        assert_eq!(children[0].name, "true");
        // O `true` sai na hora; o reap recolhe sem bloquear.
        for _ in 0..100 {
            reap(&mut children);
            if children.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(children.is_empty(), "o filho morto foi recolhido");
    }
}
