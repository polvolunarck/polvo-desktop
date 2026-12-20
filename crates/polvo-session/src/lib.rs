//! Sessão do Polvo Desktop.
//!
//! Fase 1: só detecção honesta do tipo de sessão a partir do ambiente
//! (`XDG_SESSION_TYPE`, `WAYLAND_DISPLAY`, `DISPLAY`). Fase 6:
//! integração com systemd-logind (`logind.rs`): bloqueio,
//! desbloqueio e encerramento da sessão pelo mecanismo real do
//! sistema. Nunca implementar autenticação própria: a autenticação
//! é do sistema (logind / greeter).

use polvo_core::Result;

pub mod logind;

pub use logind::{LogindSession, SessionInfo, SessionState};

/// Tipo de sessão em que o processo está rodando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionType {
    Wayland,
    X11,
    Tty,
    Unknown,
}

/// Detecta o tipo de sessão pelo ambiente. Sem variáveis, é `Unknown`
/// (não se presume nada).
pub fn detect() -> SessionType {
    if std::env::var("WAYLAND_DISPLAY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
    {
        return SessionType::Wayland;
    }
    match std::env::var("XDG_SESSION_TYPE").ok().as_deref() {
        Some("wayland") => SessionType::Wayland,
        Some("x11") => SessionType::X11,
        Some("tty") => SessionType::Tty,
        _ => {
            if std::env::var("DISPLAY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
            {
                SessionType::X11
            } else {
                SessionType::Unknown
            }
        }
    }
}

/// O shell só deve tentar subir numa sessão Wayland.
pub fn is_wayland() -> bool {
    detect() == SessionType::Wayland
}

/// Guarda de entrada do shell: erro claro se não for Wayland.
pub fn require_wayland() -> Result<()> {
    if is_wayland() {
        Ok(())
    } else {
        Err(polvo_core::Error::Wayland(format!(
            "Polvo Desktop exige sessão Wayland; sessão atual: {:?}",
            detect()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ver polvo-wayland: testes com env precisam de lock.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn clear_session_env() {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("XDG_SESSION_TYPE");
        std::env::remove_var("DISPLAY");
    }

    #[test]
    fn no_env_means_unknown() {
        let _guard = ENV_LOCK.lock().unwrap();
        clear_session_env();
        assert_eq!(detect(), SessionType::Unknown);
        assert!(!is_wayland());
        assert!(require_wayland().is_err());
    }

    #[test]
    fn wayland_display_wins() {
        let _guard = ENV_LOCK.lock().unwrap();
        clear_session_env();
        std::env::set_var("WAYLAND_DISPLAY", "wayland-1");
        assert_eq!(detect(), SessionType::Wayland);
        assert!(is_wayland());
        assert!(require_wayland().is_ok());
        clear_session_env();
    }

    #[test]
    fn xdg_session_type_x11() {
        let _guard = ENV_LOCK.lock().unwrap();
        clear_session_env();
        std::env::set_var("XDG_SESSION_TYPE", "x11");
        assert_eq!(detect(), SessionType::X11);
        clear_session_env();
    }
}
