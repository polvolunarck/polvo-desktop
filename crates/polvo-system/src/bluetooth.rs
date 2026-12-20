//! BlueZ via D-Bus — FASE 5 (ver ADR 0009).
//!
//! Adaptadores e dispositivos Bluetooth, pareamento quando
//! suportado. Sem adaptador (ou sem BlueZ), o snapshot é
//! `available: false` — nada aqui presume que o hardware tem
//! Bluetooth. Parear (`Pair`) pode exigir um agente de pareamento
//! (PIN/passkey) — isso é Fase 6; aqui a chamada é feita e o erro
//! real do BlueZ é devolvido, sem simular sucesso.
//!
//! Referência: especificação D-Bus do BlueZ (`org.bluez`,
//! `Adapter1`, `Device1`, `org.freedesktop.DBus.ObjectManager`).

use std::collections::HashMap;

use polvo_core::Error;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::dbus::{map_err, map_err_any, value_string, SystemBus};

pub const BLUEZ_NAME: &str = "org.bluez";
const BLUEZ_ROOT: &str = "/";
const OBJECT_MANAGER_IFACE: &str = "org.freedesktop.DBus.ObjectManager";
const ADAPTER_IFACE: &str = "org.bluez.Adapter1";
const DEVICE_IFACE: &str = "org.bluez.Device1";

/// Um dispositivo Bluetooth conhecido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtDevice {
    pub address: String,
    pub name: Option<String>,
    pub paired: bool,
    pub connected: bool,
    /// RSSI em dBm (None quando desconhecido).
    pub rssi: Option<i16>,
    /// Ícone (ex.: "phone", "audio-headphones").
    pub icon: Option<String>,
}

/// Estado do Bluetooth num instante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothSnapshot {
    pub available: bool,
    /// Algum adaptador ligado.
    pub powered: bool,
    /// Em descoberta no momento.
    pub discovering: bool,
    pub devices: Vec<BtDevice>,
}

impl BluetoothSnapshot {
    pub fn unavailable() -> Self {
        Self {
            available: false,
            powered: false,
            discovering: false,
            devices: Vec::new(),
        }
    }
}

/// Parse das propriedades de um `org.bluez.Device1` vindas do
/// `GetManagedObjects`. Propriedade ausente vira padrão.
pub fn parse_device(props: &HashMap<String, OwnedValue>) -> BtDevice {
    let address: String = props
        .get("Address")
        .and_then(value_string)
        .unwrap_or_default();
    let name: Option<String> = props.get("Name").and_then(value_string);
    let alias: Option<String> = props.get("Alias").and_then(value_string);
    let paired: bool = props
        .get("Paired")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(false);
    let connected: bool = props
        .get("Connected")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(false);
    let rssi: Option<i16> = props.get("RSSI").and_then(|v| v.try_into().ok());
    let icon: Option<String> = props.get("Icon").and_then(value_string);
    BtDevice {
        address,
        name: name.or(alias),
        paired,
        connected,
        rssi,
        icon,
    }
}

/// Parse de um adaptador `org.bluez.Adapter1`: (ligado, descobrindo).
pub fn parse_adapter(props: &HashMap<String, OwnedValue>) -> (bool, bool) {
    let powered: bool = props
        .get("Powered")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(false);
    let discovering: bool = props
        .get("Discovering")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(false);
    (powered, discovering)
}

/// Tipo de `GetManagedObjects`: caminho → interface → propriedades.
pub type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

/// Cliente do BlueZ sobre o barramento do sistema.
pub struct BlueZ {
    bus: SystemBus,
}

impl BlueZ {
    pub fn new(bus: SystemBus) -> Self {
        Self { bus }
    }

    pub fn system() -> Result<Self, Error> {
        Ok(Self::new(SystemBus::system()?))
    }

    fn managed_objects(&self) -> Result<ManagedObjects, Error> {
        let om = self
            .bus
            .proxy(BLUEZ_NAME, BLUEZ_ROOT, OBJECT_MANAGER_IFACE)?;
        let objects: ManagedObjects = om.call("GetManagedObjects", &()).map_err(map_err)?;
        Ok(objects)
    }

    /// Adaptadores e dispositivos. Nunca falha: sem BlueZ ou sem
    /// adaptador, devolve `available: false`.
    pub fn snapshot(&self) -> BluetoothSnapshot {
        match self.snapshot_inner() {
            Ok(s) => s,
            Err(_) => BluetoothSnapshot::unavailable(),
        }
    }

    fn snapshot_inner(&self) -> Result<BluetoothSnapshot, Error> {
        if !self.bus.has_owner(BLUEZ_NAME) {
            return Ok(BluetoothSnapshot::unavailable());
        }
        let objects = self.managed_objects()?;
        let mut powered = false;
        let mut discovering = false;
        let mut devices = Vec::new();
        for ifaces in objects.values() {
            if let Some(adapter) = ifaces.get(ADAPTER_IFACE) {
                let (p, d) = parse_adapter(adapter);
                powered |= p;
                discovering |= d;
            }
            if let Some(device) = ifaces.get(DEVICE_IFACE) {
                devices.push(parse_device(device));
            }
        }
        devices.sort_by(|a, b| a.address.cmp(&b.address));
        Ok(BluetoothSnapshot {
            available: true,
            powered,
            discovering,
            devices,
        })
    }

    /// Caminho do primeiro adaptador, se houver.
    fn first_adapter(&self) -> Result<Option<String>, Error> {
        let objects = self.managed_objects()?;
        for (path, ifaces) in &objects {
            if ifaces.contains_key(ADAPTER_IFACE) {
                return Ok(Some(path.to_string()));
            }
        }
        Ok(None)
    }

    /// Caminho do dispositivo com o endereço (maiúsculas, como o
    /// BlueZ anuncia), se houver.
    fn device_path(&self, address: &str) -> Result<Option<String>, Error> {
        let objects = self.managed_objects()?;
        for (path, ifaces) in &objects {
            if let Some(device) = ifaces.get(DEVICE_IFACE) {
                let parsed = parse_device(device);
                if parsed.address.eq_ignore_ascii_case(address) {
                    return Ok(Some(path.to_string()));
                }
            }
        }
        Ok(None)
    }

    /// Liga/desliga o primeiro adaptador.
    pub fn set_powered(&self, powered: bool) -> Result<(), Error> {
        let Some(adapter) = self.first_adapter()? else {
            return Err(Error::Dbus("sem adaptador Bluetooth".to_string()));
        };
        let proxy = self.bus.proxy(BLUEZ_NAME, &adapter, ADAPTER_IFACE)?;
        proxy
            .set_property("Powered", powered)
            .map_err(map_err_any)?;
        Ok(())
    }

    /// Inicia a descoberta no primeiro adaptador.
    pub fn start_discovery(&self) -> Result<(), Error> {
        let Some(adapter) = self.first_adapter()? else {
            return Err(Error::Dbus("sem adaptador Bluetooth".to_string()));
        };
        let proxy = self.bus.proxy(BLUEZ_NAME, &adapter, ADAPTER_IFACE)?;
        let _: () = proxy.call("StartDiscovery", &()).map_err(map_err)?;
        Ok(())
    }

    /// Para a descoberta no primeiro adaptador.
    pub fn stop_discovery(&self) -> Result<(), Error> {
        let Some(adapter) = self.first_adapter()? else {
            return Err(Error::Dbus("sem adaptador Bluetooth".to_string()));
        };
        let proxy = self.bus.proxy(BLUEZ_NAME, &adapter, ADAPTER_IFACE)?;
        let _: () = proxy.call("StopDiscovery", &()).map_err(map_err)?;
        Ok(())
    }

    /// Parea com o dispositivo. Sem agente de pareamento, o
    /// BlueZ pode recusar (dispositivos com PIN/passkey) — o erro
    /// real é devolvido; agente interativo é Fase 6.
    pub fn pair(&self, address: &str) -> Result<(), Error> {
        let Some(path) = self.device_path(address)? else {
            return Err(Error::Dbus(format!("dispositivo {address} não encontrado")));
        };
        let proxy = self.bus.proxy(BLUEZ_NAME, &path, DEVICE_IFACE)?;
        let _: () = proxy.call("Pair", &()).map_err(map_err)?;
        Ok(())
    }

    /// Conecta ao dispositivo (já pareado).
    pub fn connect(&self, address: &str) -> Result<(), Error> {
        let Some(path) = self.device_path(address)? else {
            return Err(Error::Dbus(format!("dispositivo {address} não encontrado")));
        };
        let proxy = self.bus.proxy(BLUEZ_NAME, &path, DEVICE_IFACE)?;
        let _: () = proxy.call("Connect", &()).map_err(map_err)?;
        Ok(())
    }

    /// Desconecta do dispositivo.
    pub fn disconnect(&self, address: &str) -> Result<(), Error> {
        let Some(path) = self.device_path(address)? else {
            return Err(Error::Dbus(format!("dispositivo {address} não encontrado")));
        };
        let proxy = self.bus.proxy(BLUEZ_NAME, &path, DEVICE_IFACE)?;
        let _: () = proxy.call("Disconnect", &()).map_err(map_err)?;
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
    fn parse_device_full() {
        let mut props = HashMap::new();
        props.insert(
            "Address".to_string(),
            owned("AA:BB:CC:DD:EE:FF".to_string()),
        );
        props.insert("Name".to_string(), owned("Fone X".to_string()));
        props.insert("Paired".to_string(), owned(true));
        props.insert("Connected".to_string(), owned(true));
        props.insert("RSSI".to_string(), owned(-55i16));
        props.insert("Icon".to_string(), owned("audio-headphones".to_string()));
        let dev = parse_device(&props);
        assert_eq!(dev.address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(dev.name.as_deref(), Some("Fone X"));
        assert!(dev.paired);
        assert!(dev.connected);
        assert_eq!(dev.rssi, Some(-55));
        assert_eq!(dev.icon.as_deref(), Some("audio-headphones"));
    }

    #[test]
    fn parse_device_alias_fallback_and_partial() {
        let mut props = HashMap::new();
        props.insert(
            "Address".to_string(),
            owned("11:22:33:44:55:66".to_string()),
        );
        props.insert("Alias".to_string(), owned("Teclado".to_string()));
        let dev = parse_device(&props);
        assert_eq!(dev.name.as_deref(), Some("Teclado"));
        assert!(!dev.paired);
        assert!(!dev.connected);
        assert_eq!(dev.rssi, None);
        assert_eq!(parse_device(&HashMap::new()).address, "");
    }

    #[test]
    fn parse_adapter_powered() {
        let mut props = HashMap::new();
        props.insert("Powered".to_string(), owned(true));
        props.insert("Discovering".to_string(), owned(false));
        assert_eq!(parse_adapter(&props), (true, false));
        assert_eq!(parse_adapter(&HashMap::new()), (false, false));
    }

    #[test]
    fn snapshot_unavailable_on_empty_private_bus() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let bt = BlueZ::new(bus);
        let snap = bt.snapshot();
        assert!(!snap.available);
        assert!(snap.devices.is_empty());
    }

    /// Mock mínimo do BlueZ (ObjectManager + 1 adaptador + 1 dispositivo).
    struct MockBlueZ;

    #[zbus::interface(name = "org.freedesktop.DBus.ObjectManager")]
    impl MockBlueZ {
        fn get_managed_objects(
            &self,
        ) -> HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>> {
            let mut objects = HashMap::new();
            let mut adapter_props = HashMap::new();
            adapter_props.insert("Powered".to_string(), owned(true));
            adapter_props.insert("Discovering".to_string(), owned(false));
            adapter_props.insert(
                "Address".to_string(),
                owned("00:11:22:33:44:55".to_string()),
            );
            let mut adapter_ifaces = HashMap::new();
            adapter_ifaces.insert(ADAPTER_IFACE.to_string(), adapter_props);
            objects.insert(
                OwnedObjectPath::try_from("/org/bluez/hci0").unwrap(),
                adapter_ifaces,
            );
            let mut dev_props = HashMap::new();
            dev_props.insert(
                "Address".to_string(),
                owned("AA:BB:CC:DD:EE:FF".to_string()),
            );
            dev_props.insert("Name".to_string(), owned("Fone X".to_string()));
            dev_props.insert("Paired".to_string(), owned(true));
            dev_props.insert("Connected".to_string(), owned(false));
            dev_props.insert("RSSI".to_string(), owned(-60i16));
            let mut dev_ifaces = HashMap::new();
            dev_ifaces.insert(DEVICE_IFACE.to_string(), dev_props);
            objects.insert(
                OwnedObjectPath::try_from("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF").unwrap(),
                dev_ifaces,
            );
            objects
        }
    }

    #[test]
    fn snapshot_from_mock_bluez() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let _server = zbus::blocking::connection::Builder::address(test_bus.addr.as_str())
            .expect("builder do mock")
            .serve_at("/", MockBlueZ)
            .expect("serve OM")
            .name("org.bluez")
            .expect("nome do mock")
            .build()
            .expect("mock BlueZ no ar");

        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let bt = BlueZ::new(bus);
        let snap = bt.snapshot();
        assert!(snap.available);
        assert!(snap.powered);
        assert!(!snap.discovering);
        assert_eq!(snap.devices.len(), 1);
        assert_eq!(snap.devices[0].address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(snap.devices[0].name.as_deref(), Some("Fone X"));
        assert!(snap.devices[0].paired);
        assert_eq!(snap.devices[0].rssi, Some(-60));
    }
}
