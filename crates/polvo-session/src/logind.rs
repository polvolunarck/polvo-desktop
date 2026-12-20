//! Sessão via systemd-logind — FASE 6 (ver
//! `docs/decisions/0012-lock-sessao-fase6.md`).
//!
//! Bloqueio, desbloqueio e encerramento da sessão pelo mecanismo
//! real do sistema (`org.freedesktop.login1` over D-Bus). A
//! autenticação da tela de bloqueio é PAM no compositor próprio
//! (ADR 0052); aqui ficam os sinais e o `LockedHint` do logind
//! (`wait_lock_signal`/`set_locked_hint`) e os métodos
//! `Lock()`/`Unlock()` para quem pede ao sistema. Sem logind
//! (ou sem barramento do sistema), tudo falha com erro claro.
//!
//! O logout principal do shell é o `Action::Quit` do Niri
//! (`polvo-ipc`); o `terminate()` do logind é o fallback quando
//! não há Niri.

use polvo_core::{Error, Result};
use zbus::zvariant::OwnedObjectPath;

pub const LOGIN1_NAME: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER_IFACE: &str = "org.freedesktop.login1.Manager";
const SESSION_IFACE: &str = "org.freedesktop.login1.Session";

/// Estado da sessão (`State` do logind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Sessão ativa (em primeiro plano).
    Active,
    /// Sessão online (em segundo plano).
    Online,
    /// Sessão encerrando.
    Closing,
    Unknown,
}

impl SessionState {
    pub fn from_logind(s: &str) -> Self {
        match s {
            "active" => SessionState::Active,
            "online" => SessionState::Online,
            "closing" => SessionState::Closing,
            _ => SessionState::Unknown,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            SessionState::Active => "ativa",
            SessionState::Online => "online",
            SessionState::Closing => "encerrando",
            SessionState::Unknown => "?",
        }
    }
}

/// Informações da sessão atual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    pub state: SessionState,
    /// É a sessão em primeiro plano.
    pub active: bool,
    /// `LockedHint` do logind.
    pub locked: bool,
    /// Tipo (`wayland`, `x11`, `tty`, ...).
    pub session_type: String,
    /// Classe (`user`, `greeter`, `lock-screen`, ...).
    pub class: String,
}

/// A sessão atual no logind.
pub struct LogindSession {
    conn: zbus::blocking::Connection,
    path: String,
}

fn dbus_err(e: zbus::Error) -> Error {
    Error::Dbus(e.to_string())
}

impl LogindSession {
    /// Conecta ao barramento do sistema e resolve a sessão do
    /// processo atual (`GetSessionByPID(0)`).
    pub fn current() -> Result<Self> {
        let conn = zbus::blocking::Connection::system().map_err(dbus_err)?;
        Self::from_connection(conn)
    }

    /// Resolve a sessão num barramento por endereço (testes com
    /// barramento privado).
    pub fn from_address(addr: &str) -> Result<Self> {
        let conn = zbus::blocking::connection::Builder::address(addr)
            .map_err(dbus_err)?
            .build()
            .map_err(dbus_err)?;
        Self::from_connection(conn)
    }

    fn from_connection(conn: zbus::blocking::Connection) -> Result<Self> {
        let manager = zbus::blocking::Proxy::new(&conn, LOGIN1_NAME, MANAGER_PATH, MANAGER_IFACE)
            .map_err(dbus_err)?;
        let path: OwnedObjectPath = manager.call("GetSessionByPID", &0u32).map_err(dbus_err)?;
        Ok(Self {
            conn,
            path: path.to_string(),
        })
    }

    fn session_proxy(&self) -> std::result::Result<zbus::blocking::Proxy<'_>, Error> {
        zbus::blocking::Proxy::new(&self.conn, LOGIN1_NAME, self.path.as_str(), SESSION_IFACE)
            .map_err(dbus_err)
    }

    /// Bloqueia a sessão (`Lock()` do logind). O logind emite o
    /// sinal `Lock` e marca `LockedHint`; quem trava de verdade
    /// é o compositor (relógio + PAM, ADR 0052) ao ouvir o
    /// sinal.
    pub fn lock(&self) -> Result<()> {
        let proxy = self.session_proxy()?;
        let _: () = proxy.call("Lock", &()).map_err(dbus_err)?;
        Ok(())
    }

    /// Desbloqueia a sessão (`Unlock()` do logind). A autorização
    /// é do sistema (o chamador precisa estar autorizado pelo
    /// logind/PAM); sem ela, o logind recusa e o erro real é
    /// devolvido — nunca sucesso simulado.
    pub fn unlock(&self) -> Result<()> {
        let proxy = self.session_proxy()?;
        let _: () = proxy.call("Unlock", &()).map_err(dbus_err)?;
        Ok(())
    }

    /// Encerra a sessão (`Terminate()` do logind). Fallback de
    /// logout quando não há Niri (o caminho principal é o
    /// `Action::Quit` do IPC).
    pub fn terminate(&self) -> Result<()> {
        let proxy = self.session_proxy()?;
        let _: () = proxy.call("Terminate", &()).map_err(dbus_err)?;
        Ok(())
    }

    /// Marca/desmarca o `LockedHint` da sessão
    /// (`SetLockedHint`): quem trava de verdade (o compositor
    /// próprio, ADR 0052) avisa o logind, para o resto do
    /// sistema (greeter, `loginctl`) saber que a sessão está
    /// bloqueada. É só o aviso — a trava é de quem chama.
    pub fn set_locked_hint(&self, locked: bool) -> Result<()> {
        let proxy = self.session_proxy()?;
        let _: () = proxy.call("SetLockedHint", &locked).map_err(dbus_err)?;
        Ok(())
    }

    /// Bloqueia esperando o sinal `Lock` da sessão (o logind
    /// pede o bloqueio: `loginctl lock-session`, suspender,
    /// troca de usuário). Devolve `Ok(())` a cada sinal; quem
    /// chama decide travar. Pensado para rodar numa thread
    /// própria do compositor — o sinal `Unlock` NÃO é
    /// escutado de propósito: desbloquear exige a senha na
    /// tela de bloqueio, nunca um sinal (ADR 0052).
    pub fn wait_lock_signal(&self) -> Result<()> {
        let proxy = self.session_proxy()?;
        let mut signals = proxy.receive_signal("Lock").map_err(dbus_err)?;
        match signals.next() {
            Some(_) => Ok(()),
            None => Err(Error::Dbus(
                "barramento fechou esperando o sinal Lock".to_string(),
            )),
        }
    }

    /// A sessão está bloqueada (`LockedHint`)?
    pub fn is_locked(&self) -> Result<bool> {
        let proxy = self.session_proxy()?;
        proxy.get_property("LockedHint").map_err(dbus_err)
    }

    /// Informações da sessão (propriedades do logind).
    pub fn info(&self) -> Result<SessionInfo> {
        let proxy = self.session_proxy()?;
        let id: String = proxy.get_property("Id").map_err(dbus_err)?;
        let state: String = proxy.get_property("State").map_err(dbus_err)?;
        let active: bool = proxy.get_property("Active").map_err(dbus_err)?;
        let locked: bool = proxy.get_property("LockedHint").map_err(dbus_err)?;
        let session_type: String = proxy.get_property("Type").map_err(dbus_err)?;
        let class: String = proxy.get_property("Class").map_err(dbus_err)?;
        Ok(SessionInfo {
            id,
            state: SessionState::from_logind(&state),
            active,
            locked,
            session_type,
            class,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Barramento privado para testes (mesmo padrão da Fase 5).
    struct TestBus {
        addr: String,
        pid: u32,
    }

    impl TestBus {
        fn spawn() -> Option<Self> {
            let out = std::process::Command::new("dbus-daemon")
                .args(["--session", "--fork", "--print-address", "--print-pid"])
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&out.stdout);
            let mut lines = text.lines();
            let addr = lines.next()?.trim().to_string();
            let pid: u32 = lines.next()?.trim().parse().ok()?;
            if addr.is_empty() || !addr.starts_with("unix:") {
                return None;
            }
            Some(Self { addr, pid })
        }
    }

    impl Drop for TestBus {
        fn drop(&mut self) {
            let _ = std::process::Command::new("kill")
                .arg(self.pid.to_string())
                .output();
        }
    }

    /// Mock do logind: Manager e Session são dois structs (o zbus
    /// não aceita duas interfaces no mesmo tipo), com o bloqueio
    /// guardado num `Mutex<bool>` compartilhado que o teste lê
    /// depois das chamadas.
    struct MockManager;

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl MockManager {
        fn get_session_by_pid(&self, _pid: u32) -> OwnedObjectPath {
            OwnedObjectPath::try_from("/org/freedesktop/login1/session/_31").unwrap()
        }
    }

    struct MockSession {
        locked: Arc<Mutex<bool>>,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl MockSession {
        #[zbus(property)]
        fn id(&self) -> String {
            "3".to_string()
        }

        #[zbus(property)]
        fn state(&self) -> String {
            "active".to_string()
        }

        #[zbus(property)]
        fn active(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn locked_hint(&self) -> bool {
            *self.locked.lock().unwrap()
        }

        #[zbus(property)]
        fn type_(&self) -> String {
            "wayland".to_string()
        }

        #[zbus(property)]
        fn class(&self) -> String {
            "user".to_string()
        }

        fn lock(&self) {
            *self.locked.lock().unwrap() = true;
        }

        fn unlock(&self) {
            *self.locked.lock().unwrap() = false;
        }

        fn terminate(&self) {
            // O mock só registra que foi chamado.
        }
    }

    /// Sobe o mock do logind no barramento privado e devolve a
    /// conexão do servidor (o teste a mantém viva).
    fn serve_mock(test_bus: &TestBus, locked: Arc<Mutex<bool>>) -> zbus::blocking::Connection {
        zbus::blocking::connection::Builder::address(test_bus.addr.as_str())
            .expect("builder do mock")
            .serve_at("/org/freedesktop/login1", MockManager)
            .expect("serve Manager")
            .serve_at(
                "/org/freedesktop/login1/session/_31",
                MockSession {
                    locked: Arc::clone(&locked),
                },
            )
            .expect("serve Session")
            .name("org.freedesktop.login1")
            .expect("nome do mock")
            .build()
            .expect("mock logind no ar")
    }

    #[test]
    fn session_state_mapping() {
        assert_eq!(SessionState::from_logind("active"), SessionState::Active);
        assert_eq!(SessionState::from_logind("online"), SessionState::Online);
        assert_eq!(SessionState::from_logind("closing"), SessionState::Closing);
        assert_eq!(SessionState::from_logind("x"), SessionState::Unknown);
        assert_eq!(SessionState::Active.text(), "ativa");
    }

    #[test]
    fn lock_unlock_roundtrip_on_mock() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let locked = Arc::new(Mutex::new(false));
        let _server = serve_mock(&test_bus, Arc::clone(&locked));

        let session = LogindSession::from_address(&test_bus.addr).expect("sessão no mock");
        let info = session.info().expect("info");
        assert_eq!(info.id, "3");
        assert_eq!(info.state, SessionState::Active);
        assert!(info.active);
        assert!(!info.locked);
        assert_eq!(info.session_type, "wayland");
        assert_eq!(info.class, "user");
        assert!(!session.is_locked().unwrap());

        session.lock().expect("lock");
        assert!(*locked.lock().unwrap());
        assert!(session.is_locked().unwrap());
        session.unlock().expect("unlock");
        assert!(!*locked.lock().unwrap());
        assert!(!session.is_locked().unwrap());
        session.terminate().expect("terminate");
    }

    #[test]
    fn current_fails_without_system_bus() {
        // Neste host não há barramento do sistema rodando: o
        // `current()` falha limpo (não inventa uma sessão).
        match LogindSession::current() {
            Ok(_) => {
                // Se um dia houver logind aqui, o teste só exige
                // que `info()` responda.
                let s = LogindSession::current().unwrap();
                let _ = s.info();
            }
            Err(Error::Dbus(_)) => {}
            Err(e) => panic!("erro inesperado: {e}"),
        }
    }

    #[test]
    fn from_bogus_address_fails_cleanly() {
        let r = LogindSession::from_address("unix:path=/definitivamente/inexistente/bus");
        assert!(matches!(r, Err(Error::Dbus(_))));
    }
}
