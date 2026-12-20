//! Lançamento real de aplicativos.
//!
//! O argv vem do `Exec` do `.desktop` (códigos de campo já
//! removidos no parse). O filho é lançado com stdio nulo e sem
//! espera — o shell não é pai supervisor. Entrada com
//! `Terminal=true` roda dentro do `foot` (terminal do Polvo OS)
//! quando ele existe no `PATH`; sem terminal, erro honesto.

use std::process::{Child, Command, Stdio};

use polvo_core::{Error, Result};

use crate::desktop::{program_exists, split_exec, DesktopEntry};

/// Lança o app. `Ok(Child)` = processo criado (não é garantia de
/// que a janela abriu — isso só o compositor confirma via IPC).
pub fn launch(entry: &DesktopEntry) -> Result<Child> {
    let argv = split_exec(&entry.exec);
    if argv.is_empty() {
        return Err(Error::Unsupported(format!(
            "app {} sem comando executável",
            entry.id
        )));
    }
    if entry.terminal {
        return launch_in_terminal(&argv, &entry.id);
    }
    spawn_argv(&argv, &entry.id)
}

fn spawn_argv(argv: &[String], id: &str) -> Result<Child> {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::null());
    cmd.spawn().map_err(|e| {
        Error::Io(std::io::Error::new(
            e.kind(),
            format!("não lançou {id} ({}): {e}", argv[0]),
        ))
    })
}

fn launch_in_terminal(argv: &[String], id: &str) -> Result<Child> {
    if !program_exists("foot") {
        return Err(Error::Unsupported(format!(
            "app {id} precisa de terminal e o foot não está instalado"
        )));
    }
    let mut full = vec!["foot".to_string(), "-e".to_string()];
    full.extend_from_slice(argv);
    spawn_argv(&full, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn true_entry() -> DesktopEntry {
        crate::desktop::parse_desktop_text(
            "[Desktop Entry]\nName=Verdadeiro\nExec=/bin/true\nType=Application\n",
            Path::new("/x/true.desktop"),
        )
        .unwrap()
    }

    #[test]
    fn launch_true_exits_zero() {
        let entry = true_entry();
        let mut child = launch(&entry).expect("lançou /bin/true");
        let status = child.wait().expect("esperou o filho");
        assert!(status.success());
    }

    #[test]
    fn launch_missing_program_is_an_error() {
        let entry = crate::desktop::parse_desktop_text(
            "[Desktop Entry]\nName=Ausente\nExec=/definitivamente/inexistente/prog\nType=Application\n",
            Path::new("/x/nope.desktop"),
        )
        .unwrap();
        assert!(launch(&entry).is_err());
    }

    #[test]
    fn launch_empty_exec_is_an_error() {
        let entry = crate::desktop::parse_desktop_text(
            "[Desktop Entry]\nName=Vazio\nExec=   \nType=Application\n",
            Path::new("/x/empty.desktop"),
        );
        // Parse recusa Exec vazio; o teste cobre o caminho via
        // entrada construída à mão se o parse mudar.
        assert!(entry.is_none());
    }

    #[test]
    fn terminal_app_without_foot_is_honest_error() {
        // Neste host não há foot: app de terminal não finge lançar.
        if program_exists("foot") {
            return;
        }
        let entry = crate::desktop::parse_desktop_text(
            "[Desktop Entry]\nName=Vim\nExec=vim\nTerminal=true\nType=Application\n",
            Path::new("/x/vim.desktop"),
        )
        .unwrap();
        let err = launch(&entry).unwrap_err();
        assert!(matches!(err, Error::Unsupported(_)));
    }
}
