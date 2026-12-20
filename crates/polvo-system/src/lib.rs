//! Integração com serviços Linux — FASE 5.
//!
//! NetworkManager, BlueZ, UPower e Polkit via D-Bus (zbus);
//! PipeWire via protocolo nativo (volume/mudo); watcher de
//! eventos por sinais (sem polling). Nenhum serviço é presumido:
//! sem barramento ou sem serviço, os snapshots são `Unavailable`
//! e nada entra em pânico. Ver ADR 0009 e 0010.

use std::path::Path;

pub mod audio;
pub mod bluetooth;
pub mod brightness;
pub mod dbus;
pub mod indicators;
pub mod network;
pub mod notifications;
pub mod polkit;
pub mod power;
pub mod watcher;

/// Serviços do sistema que o shell integra (Fase 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    NetworkManager,
    BlueZ,
    PipeWire,
    UPower,
    Polkit,
}

/// Nome D-Bus bem conhecido de cada serviço, quando existe.
/// O PipeWire **não** tem nome D-Bus (protocolo nativo; o valor
/// da Fase 1, `org.freedesktop.portal.Desktop`, era o portal de
/// captura de tela, não o áudio — corrigido na Fase 5).
pub fn bus_name(service: Service) -> Option<&'static str> {
    match service {
        Service::NetworkManager => Some("org.freedesktop.NetworkManager"),
        Service::BlueZ => Some("org.bluez"),
        Service::PipeWire => None,
        Service::UPower => Some("org.freedesktop.UPower"),
        Service::Polkit => Some("org.freedesktop.PolicyKit1"),
    }
}

/// O sistema está rodando sob systemd? Checagem grosseira e honesta:
/// só diz se `/run/systemd/system/` existe. Não prova que um serviço
/// específico está ativo — isso é trabalho da Fase 5.
pub fn systemd_running() -> bool {
    Path::new("/run/systemd/system").is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_names_are_stable() {
        assert_eq!(
            bus_name(Service::NetworkManager),
            Some("org.freedesktop.NetworkManager")
        );
        assert_eq!(bus_name(Service::BlueZ), Some("org.bluez"));
        assert_eq!(bus_name(Service::UPower), Some("org.freedesktop.UPower"));
        assert_eq!(
            bus_name(Service::Polkit),
            Some("org.freedesktop.PolicyKit1")
        );
        // PipeWire não tem nome D-Bus (protocolo nativo) — a Fase 1
        // apontava o portal de desktop por engano; corrigido aqui.
        assert_eq!(bus_name(Service::PipeWire), None);
    }

    #[test]
    fn systemd_check_does_not_panic() {
        // Resultado depende da máquina; o teste só garante que a
        // função responde um booleano sem pânico.
        let _ = systemd_running();
    }
}
