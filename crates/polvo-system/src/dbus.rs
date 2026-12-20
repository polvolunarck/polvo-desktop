//! Barramento D-Bus — FASE 5 (ver ADR 0009).
//!
//! Envoltório fino sobre o `zbus` 4.4.0 (API blocking): conectar ao
//! barramento do sistema/sessão (ou a um endereço explícito, para
//! testes), verificar se um serviço tem dono e criar proxies.
//! Erros do zbus viram `Error::Dbus(String)` — o `polvo-core`
//! continua sem depender de D-Bus. Nenhum método aqui presume que
//! o barramento ou o serviço existe: a ausência é um resultado
//! normal (`false` / `Err`), nunca pânico.

use polvo_core::Error;
use zbus::blocking::{fdo::DBusProxy, Connection, Proxy};
use zbus::names::BusName;
use zbus::zvariant::OwnedValue;

/// Um barramento D-Bus conectado.
#[derive(Clone)]
pub struct SystemBus {
    conn: Connection,
}

impl SystemBus {
    /// Conecta ao barramento do sistema (`/run/dbus/system_bus_socket`).
    /// Falha limpo sem barramento (ex.: container sem D-Bus).
    pub fn system() -> Result<Self, Error> {
        Ok(Self {
            conn: Connection::system().map_err(dbus_err)?,
        })
    }

    /// Conecta ao barramento da sessão (`$DBUS_SESSION_BUS_ADDRESS`).
    pub fn session() -> Result<Self, Error> {
        Ok(Self {
            conn: Connection::session().map_err(dbus_err)?,
        })
    }

    /// Conecta a um endereço D-Bus explícito (ex.:
    /// `unix:abstract=/tmp/dbus-XXX,guid=...`). Usado pelos testes
    /// com um barramento privado (`dbus-daemon --session`).
    pub fn address(addr: &str) -> Result<Self, Error> {
        Ok(Self {
            conn: zbus::blocking::connection::Builder::address(addr)
                .map_err(dbus_err)?
                .build()
                .map_err(dbus_err)?,
        })
    }

    /// O nome bem conhecido tem dono neste barramento?
    /// (`org.freedesktop.DBus.NameHasOwner`). `false` sem
    /// barramento, sem dono ou com erro — nunca pânico.
    pub fn has_owner(&self, name: &str) -> bool {
        let Ok(bus_name) = BusName::try_from(name) else {
            return false;
        };
        let Ok(proxy) = DBusProxy::new(&self.conn) else {
            return false;
        };
        proxy.name_has_owner(bus_name).unwrap_or(false)
    }

    /// Proxy para um objeto de um serviço.
    pub fn proxy<'a>(
        &self,
        destination: &'a str,
        path: &'a str,
        interface: &'a str,
    ) -> Result<Proxy<'a>, Error> {
        Proxy::new(&self.conn, destination, path, interface).map_err(dbus_err)
    }

    /// Nome único desta conexão no barramento (ex.: `:1.42`),
    /// para usar como subject do Polkit.
    pub fn unique_name(&self) -> Option<String> {
        self.conn.unique_name().map(|n| n.to_string())
    }

    /// Acesso à conexão zbus (para streams de sinais etc.).
    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

fn dbus_err(e: zbus::Error) -> Error {
    Error::Dbus(e.to_string())
}

/// Converte um erro do zbus para `Error::Dbus` (atalho para os
/// módulos de serviço).
pub fn map_err(e: zbus::Error) -> Error {
    dbus_err(e)
}

/// Converte qualquer erro `Display` para `Error::Dbus` (para
/// chamadas cujo erro não é `zbus::Error`, ex.:
/// `ObjectPath::try_from`, `set_property` do fdo).
pub fn map_err_any(e: impl std::fmt::Display) -> Error {
    Error::Dbus(e.to_string())
}

/// Extrai uma string de um `OwnedValue` (variante `s`).
///
/// O zvariant 4.2 tem `TryFrom<OwnedValue> for String` (por
/// valor, não por referência) — o `try_clone` aqui copia o
/// valor. Tipo errado ou ausente vira `None` — nunca pânico.
pub fn value_string(v: &OwnedValue) -> Option<String> {
    v.try_clone().ok().and_then(|ov| String::try_from(ov).ok())
}

/// Extrai bytes de um `OwnedValue` (variante `ay`, ex.: SSID do
/// NetworkManager). Elemento com tipo errado invalida o valor.
pub fn value_bytes(v: &OwnedValue) -> Option<Vec<u8>> {
    v.try_clone()
        .ok()
        .and_then(|ov| Vec::<u8>::try_from(ov).ok())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Barramento privado para testes: `dbus-daemon --session`
    /// (binário presente neste host e no Debian). `None` quando
    /// não dá para subir o daemon — o teste pula e avisa.
    pub struct TestBus {
        pub addr: String,
        pid: u32,
    }

    impl TestBus {
        pub fn spawn() -> Option<Self> {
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
            // Mata o daemon de teste; sem libc aqui, usa o `kill`.
            let _ = std::process::Command::new("kill")
                .arg(self.pid.to_string())
                .output();
        }
    }

    #[test]
    fn system_bus_absent_fails_cleanly_here() {
        // Neste host não há barramento do sistema rodando.
        // Se um dia houver, o teste só verifica que a conexão
        // responde (o comportamento de "ausente" é coberto pelo
        // teste com endereço inexistente abaixo).
        match SystemBus::system() {
            Ok(bus) => {
                assert!(!bus.has_owner("org.freedesktop.DefinitivamenteInexistente"));
            }
            Err(Error::Dbus(_)) => {}
            Err(e) => panic!("erro inesperado: {e}"),
        }
    }

    #[test]
    fn bogus_address_fails_cleanly() {
        let r = SystemBus::address("unix:path=/definitivamente/inexistente/bus");
        assert!(matches!(r, Err(Error::Dbus(_))));
    }

    #[test]
    fn private_bus_has_no_services() {
        let Some(bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let sys = SystemBus::address(&bus.addr).expect("barramento privado conecta");
        assert!(!sys.has_owner("org.freedesktop.NetworkManager"));
        assert!(!sys.has_owner("org.bluez"));
        assert!(!sys.has_owner("org.freedesktop.UPower"));
        assert!(sys.unique_name().is_some());
    }
}
