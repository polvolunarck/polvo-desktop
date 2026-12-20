//! Polkit via D-Bus — FASE 5 (ver ADR 0009).
//!
//! Autorização para ações privilegiadas (`CheckAuthorization`).
//! A autenticação (senha/biometria) acontece no agente do sistema,
//! fora deste processo: o Polvo nunca recebe, armazena ou simula
//! senha. Sem autoridade, sem barramento ou com qualquer erro, a
//! resposta é **negar** (fail closed) — nunca autorizar por padrão.
//!
//! Referência: especificação D-Bus do Polkit
//! (`org.freedesktop.PolicyKit1.Authority.CheckAuthorization`).

use std::collections::HashMap;

use zbus::zvariant::Value;

use crate::dbus::{map_err, SystemBus};

pub const POLKIT_NAME: &str = "org.freedesktop.PolicyKit1";
const POLKIT_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const POLKIT_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";

/// Flag `AllowUserInteraction` do Polkit (bit 0): permite que o
/// agente do sistema peça autenticação ao usuário.
pub const FLAG_ALLOW_USER_INTERACTION: u32 = 0x1;

/// Resultado de `CheckAuthorization`: (autorizado, desafio?).
/// `desafio == true` significa que o usuário pode se autenticar
/// (ex.: com senha) para obter a autorização.
pub fn parse_check_authorization(reply: (bool, bool, HashMap<String, String>)) -> (bool, bool) {
    (reply.0, reply.1)
}

/// Verifica se esta conexão está autorizada para a ação
/// (`action_id`, ex.: `org.freedesktop.NetworkManager.wifi.share.protected`).
/// `allow_user_interaction = true` deixa o agente do sistema pedir
/// autenticação ao usuário; `false` só responde o que já está
/// autorizado. Qualquer erro (sem barramento, sem autoridade,
/// ação desconhecida) devolve `false` — negar por padrão.
pub fn check_authorization(bus: &SystemBus, action_id: &str, allow_user_interaction: bool) -> bool {
    match check_authorization_inner(bus, action_id, allow_user_interaction) {
        Ok((authorized, _challenge)) => authorized,
        Err(_) => false,
    }
}

fn check_authorization_inner(
    bus: &SystemBus,
    action_id: &str,
    allow_user_interaction: bool,
) -> Result<(bool, bool), String> {
    if !bus.has_owner(POLKIT_NAME) {
        return Err(format!("{POLKIT_NAME} indisponível"));
    }
    let Some(unique_name) = bus.unique_name() else {
        return Err("conexão D-Bus sem nome único".to_string());
    };
    let mut subject_details: HashMap<String, Value> = HashMap::new();
    subject_details.insert("name".to_string(), Value::from(unique_name));
    let subject = ("system-bus-name".to_string(), subject_details);
    let details: HashMap<String, String> = HashMap::new();
    let flags = if allow_user_interaction {
        FLAG_ALLOW_USER_INTERACTION
    } else {
        0
    };
    let proxy = bus
        .proxy(POLKIT_NAME, POLKIT_PATH, POLKIT_IFACE)
        .map_err(|e| e.to_string())?;
    let reply: (bool, bool, HashMap<String, String>) = proxy
        .call(
            "CheckAuthorization",
            &(subject, action_id, details, flags, ""),
        )
        .map_err(map_err)
        .map_err(|e| e.to_string())?;
    Ok(parse_check_authorization(reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::tests::TestBus;

    #[test]
    fn parse_check_authorization_tuple() {
        assert_eq!(
            parse_check_authorization((true, false, HashMap::new())),
            (true, false)
        );
        assert_eq!(
            parse_check_authorization((false, true, HashMap::new())),
            (false, true)
        );
    }

    #[test]
    fn denies_without_bus() {
        // Sem barramento do sistema aqui: negar, sem pânico.
        let bus = SystemBus::address("unix:path=/definitivamente/inexistente/bus");
        assert!(bus.is_err());
    }

    #[test]
    fn denies_on_empty_private_bus() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        assert!(!check_authorization(
            &bus,
            "org.freedesktop.policykit.exec",
            true
        ));
        assert!(!check_authorization(
            &bus,
            "org.freedesktop.policykit.exec",
            false
        ));
    }

    /// Mock mínimo da autoridade Polkit: autoriza só a ação
    /// `org.polvo.test.allow`, desafia a `org.polvo.test.challenge`.
    struct MockAuthority;

    #[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
    impl MockAuthority {
        fn check_authorization(
            &self,
            subject: (String, HashMap<String, Value>),
            action_id: String,
            _details: HashMap<String, String>,
            _flags: u32,
            _cancellation_id: String,
        ) -> (bool, bool, HashMap<String, String>) {
            // O subject precisa ser system-bus-name (prova que o
            // cliente mandou o formato certo).
            assert_eq!(subject.0, "system-bus-name");
            assert!(subject.1.contains_key("name"));
            match action_id.as_str() {
                "org.polvo.test.allow" => (true, false, HashMap::new()),
                "org.polvo.test.challenge" => (false, true, HashMap::new()),
                _ => (false, false, HashMap::new()),
            }
        }
    }

    #[test]
    fn check_authorization_against_mock() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let _server = zbus::blocking::connection::Builder::address(test_bus.addr.as_str())
            .expect("builder do mock")
            .serve_at("/org/freedesktop/PolicyKit1/Authority", MockAuthority)
            .expect("serve Polkit")
            .name("org.freedesktop.PolicyKit1")
            .expect("nome do mock")
            .build()
            .expect("mock Polkit no ar");

        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        assert!(check_authorization(&bus, "org.polvo.test.allow", false));
        assert!(!check_authorization(
            &bus,
            "org.polvo.test.challenge",
            false
        ));
        assert!(!check_authorization(&bus, "org.polvo.test.unknown", false));
    }
}
