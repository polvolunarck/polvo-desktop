//! Observador de eventos dos serviços — FASE 5 (ver ADR 0009).
//!
//! Uma thread por serviço (NetworkManager, UPower, BlueZ) bloqueada
//! no stream de sinais do zbus; cada sinal vira um `SystemEvent`
//! num `mpsc` + um byte num self-pipe, para o loop principal
//! acordar por `poll()` sem consultar os serviços. Sem barramento
//! ou sem serviço, a thread sai (com retentativa de 5 s, como o
//! IPC do Niri); nada aqui faz polling dos serviços.
//!
//! Sinais observados:
//! - NM e UPower: `PropertiesChanged` no objeto raiz
//!   (`org.freedesktop.DBus.Properties`);
//! - BlueZ: `InterfacesAdded`/`InterfacesRemoved` no
//!   `ObjectManager` (aparece/some dispositivo). Mudança de
//!   propriedade de um dispositivo conhecido (ex.: conectou) é
//!   refletida no próximo snapshot, pedido por qualquer evento
//!   ou pela abertura das configurações rápidas.

use std::os::fd::{AsFd, BorrowedFd, RawFd};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use polvo_core::Error;
use zbus::zvariant::OwnedValue;

use crate::bluetooth::BLUEZ_NAME;
use crate::dbus::SystemBus;
use crate::network::NM_NAME;
use crate::power::UPOWER_NAME;

/// Evento de serviço (o shell re-consulta o snapshot ao receber).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    NetworkChanged,
    BluetoothChanged,
    PowerChanged,
}

/// Serviço observado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchedService {
    NetworkManager,
    UPower,
    BlueZ,
}

/// Parse do corpo de `PropertiesChanged` (interface, alteradas,
/// invalidadas) — função pura, testável sem barramento.
pub fn parse_properties_changed(
    body: (
        String,
        std::collections::HashMap<String, OwnedValue>,
        Vec<String>,
    ),
) -> (String, Vec<String>) {
    let changed: Vec<String> = body.1.keys().cloned().collect();
    (body.0, changed)
}

/// Observador: threads de sinais + canal + self-pipe.
pub struct SystemWatcher {
    receiver: Receiver<SystemEvent>,
    /// Ponta de leitura do self-pipe (para o `poll()` do loop).
    wake_read: RawFd,
    /// Ponta de escrita (posse das threads).
    wake_write: RawFd,
}

impl SystemWatcher {
    /// Inicia as threads. Sem barramento do sistema, não inicia
    /// nenhuma thread e o watcher fica vazio (nunca falha).
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel::<SystemEvent>();
        let (read_fd, write_fd) = make_pipe();
        let bus = SystemBus::system().ok();
        if let Some(bus) = bus {
            spawn_watcher_thread(
                bus.clone(),
                WatchedService::NetworkManager,
                tx.clone(),
                write_fd,
            );
            spawn_watcher_thread(bus.clone(), WatchedService::UPower, tx.clone(), write_fd);
            spawn_watcher_thread(bus, WatchedService::BlueZ, tx, write_fd);
        } else {
            log::debug!("sem barramento do sistema; watcher D-Bus inativo");
        }
        Self {
            receiver: rx,
            wake_read: read_fd,
            wake_write: write_fd,
        }
    }

    /// Drena os eventos pendentes (não bloqueia).
    pub fn try_recv(&self) -> Option<SystemEvent> {
        self.receiver.try_recv().ok()
    }

    /// Fd do self-pipe para o `poll()` do loop principal.
    pub fn wake_fd(&self) -> BorrowedFd<'_> {
        // SAFETY: o fd é válido enquanto o watcher viver.
        unsafe { BorrowedFd::borrow_raw(self.wake_read) }
    }

    /// Drena o self-pipe (após o poll acordar).
    pub fn drain_wake(&self) {
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe { libc::read(self.wake_read, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }
}

impl Drop for SystemWatcher {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.wake_read);
            libc::close(self.wake_write);
        }
    }
}

/// Cria um pipe não-bloqueante (self-pipe). Em caso de erro
/// (praticamente impossível), usa fds inválidos — o watcher
/// continua funcionando via canal, só sem acordar o poll.
fn make_pipe() -> (RawFd, RawFd) {
    let mut fds = [-1; 2];
    let ok = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } == 0;
    if ok {
        (fds[0], fds[1])
    } else {
        (-1, -1)
    }
}

fn spawn_watcher_thread(
    bus: SystemBus,
    service: WatchedService,
    tx: Sender<SystemEvent>,
    wake_write: RawFd,
) {
    std::thread::Builder::new()
        .name(format!("polvo-dbus-{service:?}"))
        .spawn(move || watch_loop(bus, service, tx, wake_write))
        .ok();
}

/// Loop da thread: assina os sinais, bloqueia neles e reenvia.
/// Sem serviço, espera 5 s e retenta (o serviço pode subir
/// depois do shell, como o NM no boot).
fn watch_loop(bus: SystemBus, service: WatchedService, tx: Sender<SystemEvent>, wake_write: RawFd) {
    loop {
        match watch_once(&bus, service, &tx, wake_write) {
            Ok(()) => {}
            Err(e) => {
                log::debug!("watcher {service:?} saiu ({e}); retentando em 5 s");
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

fn watch_once(
    bus: &SystemBus,
    service: WatchedService,
    tx: &Sender<SystemEvent>,
    wake_write: RawFd,
) -> Result<(), Error> {
    let (dest, path, iface, all_signals): (&str, &str, &str, bool) = match service {
        WatchedService::NetworkManager => (
            NM_NAME,
            "/org/freedesktop/NetworkManager",
            "org.freedesktop.DBus.Properties",
            false,
        ),
        WatchedService::UPower => (
            UPOWER_NAME,
            "/org/freedesktop/UPower",
            "org.freedesktop.DBus.Properties",
            false,
        ),
        // BlueZ: InterfacesAdded E InterfacesRemoved no
        // ObjectManager — `receive_all_signals` no caminho "/"
        // cobre os dois (sinais de dispositivos vêm de outros
        // caminhos e não entram).
        WatchedService::BlueZ => (BLUEZ_NAME, "/", "org.freedesktop.DBus.ObjectManager", true),
    };
    if !bus.has_owner(dest) {
        return Err(Error::Dbus(format!("{dest} indisponível")));
    }
    let proxy = bus.proxy(dest, path, iface)?;
    let event = match service {
        WatchedService::NetworkManager => SystemEvent::NetworkChanged,
        WatchedService::UPower => SystemEvent::PowerChanged,
        WatchedService::BlueZ => SystemEvent::BluetoothChanged,
    };
    let mut stream = if all_signals {
        proxy.receive_all_signals().map_err(crate::dbus::map_err)?
    } else {
        proxy
            .receive_signal("PropertiesChanged")
            .map_err(crate::dbus::map_err)?
    };
    log::info!("watcher {service:?} ouvindo sinais de {dest}");
    // Bloqueia até o primeiro sinal (ou o fim do stream).
    match stream.next() {
        Some(_msg) => {
            let _ = tx.send(event);
            poke(wake_write);
            Ok(())
        }
        None => Err(Error::Dbus(format!("stream de {dest} terminou"))),
    }
}

/// Escreve um byte no self-pipe (acorda o poll do loop).
fn poke(fd: RawFd) {
    if fd < 0 {
        return;
    }
    let byte = [1u8; 1];
    unsafe {
        libc::write(fd, byte.as_ptr().cast(), 1);
    }
}

impl AsFd for SystemWatcher {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_properties_changed_names() {
        let mut changed = std::collections::HashMap::new();
        changed.insert(
            "State".to_string(),
            OwnedValue::try_from(zbus::zvariant::Value::U32(70)).unwrap(),
        );
        changed.insert(
            "OnBattery".to_string(),
            OwnedValue::try_from(zbus::zvariant::Value::Bool(true)).unwrap(),
        );
        let (iface, names) = parse_properties_changed((
            "org.freedesktop.UPower".to_string(),
            changed,
            vec!["DaemonVersion".to_string()],
        ));
        assert_eq!(iface, "org.freedesktop.UPower");
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"State".to_string()));
    }

    #[test]
    fn watcher_without_bus_is_empty() {
        // Sem barramento do sistema aqui: nenhuma thread, nenhum
        // evento, sem pânico.
        let watcher = SystemWatcher::start();
        assert!(watcher.try_recv().is_none());
    }

    #[test]
    fn watcher_drain_wake_does_not_block() {
        let watcher = SystemWatcher::start();
        watcher.drain_wake();
    }
}
