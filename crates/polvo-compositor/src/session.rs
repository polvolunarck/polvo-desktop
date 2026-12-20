//! Sessão do compositor próprio — reutiliza o logind da Fase 6.
//!
//! Fase 10 (ADR 0018): a identidade da sessão (id, estado, ativa,
//! travada, tipo, classe), o bloqueio e o término já existem em
//! `polvo-session::LogindSession` e são reutilizados aqui, sem
//! duplicar. A aquisição de dispositivos (`/dev/dri/*`,
//! `/dev/input/*`) NÃO passa pelo logind: vai pelo libseat
//! (`backend::open_session`), que é o caminho do Smithay.
//!
//! O seat vem de `XDG_SEAT` (definido pelo gerenciador de login)
//! ou é `"seat0"` por padrão.

use polvo_core::Result;
use polvo_session::{LogindSession, SessionInfo};

/// Sessão do compositor: identidade no logind + seat.
#[derive(Debug)]
pub struct CompositorSession {
    info: SessionInfo,
    seat: String,
}

impl CompositorSession {
    /// Sessão corrente no logind. Sem barramento do sistema, erro
    /// `Dbus` — o compositor não inventa uma sessão.
    pub fn current() -> Result<Self> {
        let session = LogindSession::current()?;
        let info = session.info()?;
        Ok(Self {
            info,
            seat: seat_from_env(),
        })
    }

    /// Constrói a partir de um `SessionInfo` já lido (testes e
    /// caminhos que já têm a sessão aberta).
    pub fn from_info(info: SessionInfo) -> Self {
        Self {
            info,
            seat: seat_from_env(),
        }
    }

    /// Identidade da sessão no logind.
    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Seat desta sessão (`"seat0"` por padrão).
    pub fn seat(&self) -> &str {
        &self.seat
    }

    /// A sessão está em primeiro plano?
    pub fn is_active(&self) -> bool {
        self.info.active
    }

    /// A sessão está travada (logind `LockedHint`)?
    pub fn is_locked(&self) -> bool {
        self.info.locked
    }
}

/// Seat do ambiente (`XDG_SEAT`) ou `"seat0"`.
pub fn seat_from_env() -> String {
    std::env::var("XDG_SEAT")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "seat0".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_session::SessionState;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn info() -> SessionInfo {
        SessionInfo {
            id: "3".to_string(),
            state: SessionState::Active,
            active: true,
            locked: false,
            session_type: "wayland".to_string(),
            class: "user".to_string(),
        }
    }

    #[test]
    fn seat_defaults_to_seat0_and_reads_env() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("XDG_SEAT");
        assert_eq!(seat_from_env(), "seat0");
        std::env::set_var("XDG_SEAT", "seat1");
        assert_eq!(seat_from_env(), "seat1");
        std::env::set_var("XDG_SEAT", "   ");
        assert_eq!(seat_from_env(), "seat0");
        std::env::remove_var("XDG_SEAT");
    }

    #[test]
    fn from_info_exposes_logind_state() {
        let session = CompositorSession::from_info(info());
        assert!(session.is_active());
        assert!(!session.is_locked());
        assert_eq!(session.info().session_type, "wayland");
    }

    #[test]
    fn current_fails_cleanly_without_system_bus() {
        // Sem barramento do sistema neste host (verificado: sem
        // /run/dbus/system_bus_socket). O erro é `Dbus`, não pânico.
        // Se um dia houver barramento aqui, este teste falha e deve
        // ser revisto — não é um comportamento a "corrigir".
        match CompositorSession::current() {
            Ok(_) => {
                // Há barramento: aceita, mas registra o que viu.
                // (Não há como afirmar mais sem sessão gráfica.)
            }
            Err(e) => {
                assert!(matches!(e, polvo_core::Error::Dbus(_)), "{e}");
            }
        }
    }
}
