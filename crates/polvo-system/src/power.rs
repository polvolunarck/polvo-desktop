//! UPower e perfis de energia via D-Bus — FASE 5 (ver ADR 0009).
//!
//! Bateria (dispositivo de exibição do UPower) e modo de energia
//! (`net.hadess.PowerProfiles`, quando o daemon existe). Sem
//! UPower, o snapshot é `available: false`. O `power-profiles-daemon`
//! é opcional: sem ele, `profile` é `None` e `set_profile` falha
//! com erro claro.
//!
//! Referência: especificação D-Bus do UPower
//! (`org.freedesktop.UPower`, `UPower.Device`) e do
//! power-profiles-daemon (`net.hadess.PowerProfiles`).

use std::collections::HashMap;

use polvo_core::Error;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::dbus::{map_err, SystemBus};

pub const UPOWER_NAME: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const UPOWER_IFACE: &str = "org.freedesktop.UPower";
const UPOWER_DEVICE_IFACE: &str = "org.freedesktop.UPower.Device";
pub const POWER_PROFILES_NAME: &str = "net.hadess.PowerProfiles";
const POWER_PROFILES_PATH: &str = "/net/hadess/PowerProfiles";
const POWER_PROFILES_IFACE: &str = "net.hadess.PowerProfiles";

/// Tipo de dispositivo UPower (`Type`): só bateria (2) interessa.
const DEVICE_TYPE_BATTERY: u32 = 2;

/// Estado da bateria (`State`, u32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryPowerState {
    Unknown,
    Charging,
    Discharging,
    Empty,
    FullyCharged,
    PendingCharge,
    PendingDischarge,
}

impl BatteryPowerState {
    pub fn text(self) -> &'static str {
        match self {
            BatteryPowerState::Unknown => "?",
            BatteryPowerState::Charging => "carregando",
            BatteryPowerState::Discharging => "descarregando",
            BatteryPowerState::Empty => "vazia",
            BatteryPowerState::FullyCharged => "cheia",
            BatteryPowerState::PendingCharge => "aguardando carga",
            BatteryPowerState::PendingDischarge => "aguardando descarga",
        }
    }
}

/// `State` (u32) → `BatteryPowerState`.
pub fn battery_state_from_u32(v: u32) -> BatteryPowerState {
    match v {
        1 => BatteryPowerState::Charging,
        2 => BatteryPowerState::Discharging,
        3 => BatteryPowerState::Empty,
        4 => BatteryPowerState::FullyCharged,
        5 => BatteryPowerState::PendingCharge,
        6 => BatteryPowerState::PendingDischarge,
        _ => BatteryPowerState::Unknown,
    }
}

/// Bateria (dispositivo de exibição do UPower).
#[derive(Debug, Clone, PartialEq)]
pub struct BatteryInfo {
    /// Carga, 0–100.
    pub percentage: f64,
    pub state: BatteryPowerState,
    /// Segundos até esvaziar (None quando desconhecido).
    pub time_to_empty_secs: Option<i64>,
    /// Segundos até carregar (None quando desconhecido).
    pub time_to_full_secs: Option<i64>,
}

/// Parse das propriedades de um `org.freedesktop.UPower.Device`.
/// `None` quando não é bateria presente.
pub fn parse_battery(props: &HashMap<String, OwnedValue>) -> Option<BatteryInfo> {
    let dtype: u32 = props
        .get("Type")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    if dtype != DEVICE_TYPE_BATTERY {
        return None;
    }
    let present: bool = props
        .get("IsPresent")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(false);
    if !present {
        return None;
    }
    let percentage: f64 = props
        .get("Percentage")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0.0);
    let state_raw: u32 = props
        .get("State")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let time_to_empty: i64 = props
        .get("TimeToEmpty")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let time_to_full: i64 = props
        .get("TimeToFull")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    Some(BatteryInfo {
        percentage: percentage.clamp(0.0, 100.0),
        state: battery_state_from_u32(state_raw),
        time_to_empty_secs: if time_to_empty > 0 {
            Some(time_to_empty)
        } else {
            None
        },
        time_to_full_secs: if time_to_full > 0 {
            Some(time_to_full)
        } else {
            None
        },
    })
}

/// Estado de energia num instante.
#[derive(Debug, Clone, PartialEq)]
pub struct PowerSnapshot {
    pub available: bool,
    /// O sistema está na bateria (desconectado da tomada).
    pub on_battery: bool,
    pub battery: Option<BatteryInfo>,
    /// Perfil ativo do power-profiles-daemon
    /// ("performance" / "balanced" / "power-saver"), se existir.
    pub profile: Option<String>,
}

impl PowerSnapshot {
    pub fn unavailable() -> Self {
        Self {
            available: false,
            on_battery: false,
            battery: None,
            profile: None,
        }
    }
}

/// Cliente de energia (UPower + perfis) sobre o barramento.
pub struct Power {
    bus: SystemBus,
}

impl Power {
    pub fn new(bus: SystemBus) -> Self {
        Self { bus }
    }

    pub fn system() -> Result<Self, Error> {
        Ok(Self::new(SystemBus::system()?))
    }

    /// Bateria + na-bateria + perfil. Nunca falha: sem UPower,
    /// devolve `available: false` (o perfil também some).
    pub fn snapshot(&self) -> PowerSnapshot {
        match self.snapshot_inner() {
            Ok(s) => s,
            Err(_) => PowerSnapshot::unavailable(),
        }
    }

    fn snapshot_inner(&self) -> Result<PowerSnapshot, Error> {
        if !self.bus.has_owner(UPOWER_NAME) {
            return Ok(PowerSnapshot::unavailable());
        }
        let up = self.bus.proxy(UPOWER_NAME, UPOWER_PATH, UPOWER_IFACE)?;
        let on_battery: bool = up.get_property("OnBattery").map_err(map_err)?;
        let display: OwnedObjectPath = up.call("GetDisplayDevice", &()).map_err(map_err)?;
        let battery = self.device_battery(&display).ok().flatten();
        let profile = self.active_profile().ok().flatten();
        Ok(PowerSnapshot {
            available: true,
            on_battery,
            battery,
            profile,
        })
    }

    fn device_battery(&self, path: &OwnedObjectPath) -> Result<Option<BatteryInfo>, Error> {
        let props_proxy = self.bus.proxy(
            UPOWER_NAME,
            path.as_str(),
            "org.freedesktop.DBus.Properties",
        )?;
        let props: HashMap<String, OwnedValue> = props_proxy
            .call("GetAll", &UPOWER_DEVICE_IFACE)
            .map_err(map_err)?;
        Ok(parse_battery(&props))
    }

    /// Perfil ativo do power-profiles-daemon, se o daemon existir.
    pub fn active_profile(&self) -> Result<Option<String>, Error> {
        if !self.bus.has_owner(POWER_PROFILES_NAME) {
            return Ok(None);
        }
        let pp = self.bus.proxy(
            POWER_PROFILES_NAME,
            POWER_PROFILES_PATH,
            POWER_PROFILES_IFACE,
        )?;
        let profile: String = pp.get_property("ActiveProfile").map_err(map_err)?;
        Ok(Some(profile))
    }

    /// Muda o perfil de energia ("performance" / "balanced" /
    /// "power-saver"). Sem o daemon, erro claro.
    pub fn set_profile(&self, profile: &str) -> Result<(), Error> {
        if !self.bus.has_owner(POWER_PROFILES_NAME) {
            return Err(Error::Dbus(format!("{POWER_PROFILES_NAME} indisponível")));
        }
        let pp = self.bus.proxy(
            POWER_PROFILES_NAME,
            POWER_PROFILES_PATH,
            POWER_PROFILES_IFACE,
        )?;
        let _: () = pp.call("SetProfile", &profile).map_err(map_err)?;
        Ok(())
    }

    /// Desliga a máquina via logind (`PowerOff(false)`, sem
    /// interação — a confirmação é da interface, que pede
    /// dois cliques). Erro real volta para quem chamou;
    /// nada é fingido.
    pub fn power_off(&self) -> Result<(), Error> {
        const LOGIND_NAME: &str = "org.freedesktop.login1";
        if !self.bus.has_owner(LOGIND_NAME) {
            return Err(Error::Dbus(format!("{LOGIND_NAME} indisponível")));
        }
        let manager = self.bus.proxy(
            LOGIND_NAME,
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )?;
        let _: () = manager.call("PowerOff", &false).map_err(map_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::tests::TestBus;

    fn owned<T: Into<zbus::zvariant::Value<'static>>>(v: T) -> OwnedValue {
        OwnedValue::try_from(v.into()).unwrap()
    }

    #[test]
    fn battery_state_mapping() {
        assert_eq!(battery_state_from_u32(0), BatteryPowerState::Unknown);
        assert_eq!(battery_state_from_u32(1), BatteryPowerState::Charging);
        assert_eq!(battery_state_from_u32(2), BatteryPowerState::Discharging);
        assert_eq!(battery_state_from_u32(3), BatteryPowerState::Empty);
        assert_eq!(battery_state_from_u32(4), BatteryPowerState::FullyCharged);
        assert_eq!(battery_state_from_u32(5), BatteryPowerState::PendingCharge);
        assert_eq!(
            battery_state_from_u32(6),
            BatteryPowerState::PendingDischarge
        );
        assert_eq!(battery_state_from_u32(99), BatteryPowerState::Unknown);
        assert_eq!(BatteryPowerState::Charging.text(), "carregando");
    }

    #[test]
    fn parse_battery_full() {
        let mut props = HashMap::new();
        props.insert("Type".to_string(), owned(2u32));
        props.insert("IsPresent".to_string(), owned(true));
        props.insert("Percentage".to_string(), owned(87.5f64));
        props.insert("State".to_string(), owned(2u32));
        props.insert("TimeToEmpty".to_string(), owned(5400i64));
        props.insert("TimeToFull".to_string(), owned(0i64));
        let bat = parse_battery(&props).expect("bateria");
        assert_eq!(bat.percentage, 87.5);
        assert_eq!(bat.state, BatteryPowerState::Discharging);
        assert_eq!(bat.time_to_empty_secs, Some(5400));
        assert_eq!(bat.time_to_full_secs, None);
    }

    #[test]
    fn parse_battery_rejects_non_battery_and_absent() {
        let mut props = HashMap::new();
        props.insert("Type".to_string(), owned(1u32)); // line power
        props.insert("IsPresent".to_string(), owned(true));
        assert!(parse_battery(&props).is_none());
        let mut props = HashMap::new();
        props.insert("Type".to_string(), owned(2u32));
        props.insert("IsPresent".to_string(), owned(false));
        assert!(parse_battery(&props).is_none());
        // Percentual acima de 100 é clampado.
        let mut props = HashMap::new();
        props.insert("Type".to_string(), owned(2u32));
        props.insert("IsPresent".to_string(), owned(true));
        props.insert("Percentage".to_string(), owned(150.0f64));
        props.insert("State".to_string(), owned(1u32));
        assert_eq!(parse_battery(&props).unwrap().percentage, 100.0);
    }

    #[test]
    fn snapshot_unavailable_on_empty_private_bus() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let power = Power::new(bus);
        let snap = power.snapshot();
        assert!(!snap.available);
        assert!(snap.battery.is_none());
        assert!(snap.profile.is_none());
    }

    /// Mock mínimo do UPower (root + display device).
    struct MockUpower;

    #[zbus::interface(name = "org.freedesktop.UPower")]
    impl MockUpower {
        #[zbus(property)]
        fn on_battery(&self) -> bool {
            true
        }

        fn get_display_device(&self) -> OwnedObjectPath {
            OwnedObjectPath::try_from("/org/freedesktop/UPower/devices/DisplayDevice").unwrap()
        }

        fn enumerate_devices(&self) -> Vec<OwnedObjectPath> {
            vec![
                OwnedObjectPath::try_from("/org/freedesktop/UPower/devices/DisplayDevice").unwrap(),
            ]
        }
    }

    struct MockDisplayDevice;

    #[zbus::interface(name = "org.freedesktop.UPower.Device")]
    impl MockDisplayDevice {
        #[zbus(property)]
        fn type_(&self) -> u32 {
            2
        }

        #[zbus(property)]
        fn is_present(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn percentage(&self) -> f64 {
            63.0
        }

        #[zbus(property)]
        fn state(&self) -> u32 {
            2
        }

        #[zbus(property)]
        fn time_to_empty(&self) -> i64 {
            7200
        }

        #[zbus(property)]
        fn time_to_full(&self) -> i64 {
            0
        }
    }

    #[test]
    fn snapshot_from_mock_upower() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let _server = zbus::blocking::connection::Builder::address(test_bus.addr.as_str())
            .expect("builder do mock")
            .serve_at("/org/freedesktop/UPower", MockUpower)
            .expect("serve UPower")
            .serve_at(
                "/org/freedesktop/UPower/devices/DisplayDevice",
                MockDisplayDevice,
            )
            .expect("serve device")
            .name("org.freedesktop.UPower")
            .expect("nome do mock")
            .build()
            .expect("mock UPower no ar");

        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let power = Power::new(bus);
        let snap = power.snapshot();
        assert!(snap.available);
        assert!(snap.on_battery);
        let bat = snap.battery.expect("bateria no mock");
        assert_eq!(bat.percentage, 63.0);
        assert_eq!(bat.state, BatteryPowerState::Discharging);
        assert_eq!(bat.time_to_empty_secs, Some(7200));
        assert!(snap.profile.is_none()); // sem power-profiles-daemon
    }
}
