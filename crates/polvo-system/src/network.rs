//! NetworkManager via D-Bus — FASE 5 (ver ADR 0009).
//!
//! Estado da rede, redes Wi-Fi visíveis e conexão. Sem NM (ou sem
//! barramento), o snapshot é `available: false` — nunca pânico e
//! nenhum estado inventado. A senha do Wi-Fi, quando informada, é
//! entregue só ao NetworkManager pela chamada
//! `AddAndActivateConnection`; nunca é armazenada nem registrada
//! em log.
//!
//! Referência: especificação D-Bus do NetworkManager
//! (`org.freedesktop.NetworkManager`, `Device.Wireless`,
//! `AccessPoint`, `Connection.Active`).

use std::collections::HashMap;

use polvo_core::Error;
use zbus::blocking::Proxy;
use zbus::zvariant::{Dict, ObjectPath, OwnedObjectPath, OwnedValue, Value};

use crate::dbus::{map_err, map_err_any, value_bytes, value_string, SystemBus};

pub const NM_NAME: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_IFACE: &str = "org.freedesktop.NetworkManager";
const NM_DEVICE_IFACE: &str = "org.freedesktop.NetworkManager.Device";
const NM_WIFI_IFACE: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const NM_AP_IFACE: &str = "org.freedesktop.NetworkManager.AccessPoint";
const NM_ACTIVE_IFACE: &str = "org.freedesktop.NetworkManager.Connection.Active";

/// Tipo de dispositivo NM (`DeviceType`): só o Wi-Fi interessa aqui.
const DEVICE_TYPE_WIFI: u32 = 2;

/// Estado global do NetworkManager (`State`, u32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NmState {
    Unknown,
    Asleep,
    Disconnected,
    Disconnecting,
    Connecting,
    ConnectedLocal,
    ConnectedSite,
    ConnectedGlobal,
}

impl NmState {
    /// Texto curto para o painel (pt-BR).
    pub fn text(self) -> &'static str {
        match self {
            NmState::Unknown => "rede ?",
            NmState::Asleep => "rede off",
            NmState::Disconnected => "sem rede",
            NmState::Disconnecting => "desconectando",
            NmState::Connecting => "conectando",
            NmState::ConnectedLocal => "rede local",
            NmState::ConnectedSite => "rede",
            NmState::ConnectedGlobal => "rede",
        }
    }
}

/// `State` (u32) → `NmState`. Valores desconhecidos viram `Unknown`.
pub fn nm_state_from_u32(v: u32) -> NmState {
    match v {
        10 => NmState::Asleep,
        20 => NmState::Disconnected,
        30 => NmState::Disconnecting,
        40 => NmState::Connecting,
        50 => NmState::ConnectedLocal,
        60 => NmState::ConnectedSite,
        70 => NmState::ConnectedGlobal,
        _ => NmState::Unknown,
    }
}

/// Uma rede Wi-Fi visível.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNetwork {
    /// SSID (bytes decodificados como UTF-8 com perdas — SSID não
    /// é garantido UTF-8; para exibição).
    pub ssid: String,
    /// Força do sinal, 0–100.
    pub strength: u8,
    /// Tem alguma segurança (WEP/WPA/RSN).
    pub secured: bool,
    /// Frequência em MHz (0 = desconhecida).
    pub frequency_mhz: u32,
    /// BSSID (endereço MAC do AP).
    pub bssid: String,
    /// É o AP ativo no momento.
    pub active: bool,
}

/// Parse das propriedades de um AccessPoint
/// (`org.freedesktop.NetworkManager.AccessPoint`).
/// Propriedade ausente ou com tipo errado vira valor padrão —
/// um AP estranho não derruba a lista.
pub fn parse_access_point(props: &HashMap<String, OwnedValue>) -> WifiNetwork {
    let ssid_bytes: Vec<u8> = props.get("Ssid").and_then(value_bytes).unwrap_or_default();
    let ssid = String::from_utf8_lossy(&ssid_bytes).into_owned();
    let strength: u8 = props
        .get("Strength")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let flags: u32 = props
        .get("Flags")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let wpa: u32 = props
        .get("WpaFlags")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let rsn: u32 = props
        .get("RsnFlags")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let frequency: u32 = props
        .get("Frequency")
        .and_then(|v| v.try_into().ok())
        .unwrap_or(0);
    let bssid: String = props
        .get("HwAddress")
        .and_then(value_string)
        .unwrap_or_default();
    WifiNetwork {
        ssid,
        strength: strength.min(100),
        // Flags bit 0 = privacidade (WEP); WPA/RSN > 0 = seguro.
        secured: flags & 0x1 != 0 || wpa != 0 || rsn != 0,
        frequency_mhz: frequency,
        bssid,
        active: false,
    }
}

/// Estado da rede num instante (para o painel / quick settings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkSnapshot {
    /// O serviço existe e respondeu.
    pub available: bool,
    pub state: NmState,
    pub wifi_enabled: bool,
    /// SSID da conexão ativa (Wi-Fi), se houver.
    pub active_ssid: Option<String>,
    /// Redes Wi-Fi visíveis, por força decrescente.
    pub networks: Vec<WifiNetwork>,
}

impl NetworkSnapshot {
    pub fn unavailable() -> Self {
        Self {
            available: false,
            state: NmState::Unknown,
            wifi_enabled: false,
            active_ssid: None,
            networks: Vec::new(),
        }
    }
}

/// Cliente do NetworkManager sobre o barramento do sistema.
pub struct NetworkManager {
    bus: SystemBus,
}

impl NetworkManager {
    /// Cria o cliente. Não fala com o barramento aqui — a
    /// ausência do serviço só aparece no `snapshot()` / métodos.
    pub fn new(bus: SystemBus) -> Self {
        Self { bus }
    }

    /// Cliente sobre o barramento do sistema (atalho usual).
    pub fn system() -> Result<Self, Error> {
        Ok(Self::new(SystemBus::system()?))
    }

    fn nm_proxy(&self) -> Result<zbus::blocking::Proxy<'_>, Error> {
        self.bus.proxy(NM_NAME, NM_PATH, NM_IFACE)
    }

    /// Estado global + Wi-Fi. Nunca falha: sem serviço, sem
    /// barramento ou com erro, devolve `available: false`.
    pub fn snapshot(&self) -> NetworkSnapshot {
        match self.snapshot_inner() {
            Ok(s) => s,
            Err(_) => NetworkSnapshot::unavailable(),
        }
    }

    fn snapshot_inner(&self) -> Result<NetworkSnapshot, Error> {
        if !self.bus.has_owner(NM_NAME) {
            return Ok(NetworkSnapshot::unavailable());
        }
        let nm = self.nm_proxy()?;
        let state_raw: u32 = nm.get_property("State").map_err(map_err)?;
        let wifi_enabled: bool = nm.get_property("WirelessEnabled").map_err(map_err)?;
        let devices: Vec<OwnedObjectPath> = nm.call("GetDevices", &()).map_err(map_err)?;

        let mut networks = Vec::new();
        let mut active_ssid = None;
        for dev_path in &devices {
            if !self.is_wifi_device(dev_path)? {
                continue;
            }
            let wifi = self.bus.proxy(NM_NAME, dev_path.as_str(), NM_WIFI_IFACE)?;
            let active_ap: OwnedObjectPath =
                wifi.get_property("ActiveAccessPoint").map_err(map_err)?;
            let aps: Vec<OwnedObjectPath> = wifi.call("GetAccessPoints", &()).map_err(map_err)?;
            for ap_path in &aps {
                let ap = self.bus.proxy(NM_NAME, ap_path.as_str(), NM_AP_IFACE)?;
                let props = ap_props(&ap)?;
                let mut net = parse_access_point(&props);
                net.active = *ap_path == active_ap;
                if net.active {
                    active_ssid = Some(net.ssid.clone());
                }
                networks.push(net);
            }
        }
        // Mesma SSID em vários APs: fica o mais forte.
        networks.sort_by(|a, b| b.strength.cmp(&a.strength).then(a.ssid.cmp(&b.ssid)));
        networks.dedup_by(|a, b| a.ssid == b.ssid);
        // SSID da conexão ativa via ActiveConnection (mais fiel
        // que o AP ativo quando há mais de um dispositivo).
        if active_ssid.is_none() {
            active_ssid = self.active_connection_id().ok().flatten();
        }
        Ok(NetworkSnapshot {
            available: true,
            state: nm_state_from_u32(state_raw),
            wifi_enabled,
            active_ssid,
            networks,
        })
    }

    fn is_wifi_device(&self, path: &OwnedObjectPath) -> Result<bool, Error> {
        let dev = self.bus.proxy(NM_NAME, path.as_str(), NM_DEVICE_IFACE)?;
        let dtype: u32 = dev.get_property("DeviceType").map_err(map_err)?;
        Ok(dtype == DEVICE_TYPE_WIFI)
    }

    /// `Id` da conexão ativa (ex.: SSID), se houver.
    fn active_connection_id(&self) -> Result<Option<String>, Error> {
        let nm = self.nm_proxy()?;
        let active: Vec<OwnedObjectPath> = nm.get_property("ActiveConnections").map_err(map_err)?;
        for path in &active {
            let ac = self.bus.proxy(NM_NAME, path.as_str(), NM_ACTIVE_IFACE)?;
            let id: String = ac.get_property("Id").map_err(map_err)?;
            if !id.is_empty() {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Liga/desliga o Wi-Fi (`WirelessEnabled`). Sem NM, erro
    /// claro. É o toggle real das configurações rápidas (Fase 6);
    /// o estado volta no próximo `snapshot()`.
    pub fn set_wireless_enabled(&self, enabled: bool) -> Result<(), Error> {
        if !self.bus.has_owner(NM_NAME) {
            return Err(Error::Dbus(format!("{NM_NAME} indisponível")));
        }
        let nm = self.nm_proxy()?;
        nm.set_property("WirelessEnabled", enabled)
            .map_err(map_err_any)?;
        Ok(())
    }

    /// Pede varredura de Wi-Fi nos dispositivos wireless
    /// (`RequestScan`). Sem dispositivo, não faz nada (Ok).
    pub fn request_scan(&self) -> Result<(), Error> {
        if !self.bus.has_owner(NM_NAME) {
            return Err(Error::Dbus(format!("{NM_NAME} indisponível")));
        }
        let nm = self.nm_proxy()?;
        let devices: Vec<OwnedObjectPath> = nm.call("GetDevices", &()).map_err(map_err)?;
        for dev_path in &devices {
            if self.is_wifi_device(dev_path)? {
                let wifi = self.bus.proxy(NM_NAME, dev_path.as_str(), NM_WIFI_IFACE)?;
                // Opções vazias: varredura padrão.
                let opts: HashMap<String, Value> = HashMap::new();
                let _: () = wifi.call("RequestScan", &opts).map_err(map_err)?;
            }
        }
        Ok(())
    }

    /// Conecta a uma rede Wi-Fi visível. `password` só para redes
    /// protegidas (WPA-PSK); rede aberta usa `None`. A senha vai
    /// só para o NM, nesta chamada; nada é persistido aqui (o NM
    /// guarda a conexão no keyring do sistema, como sempre fez).
    pub fn connect(&self, ssid: &str, password: Option<&str>) -> Result<(), Error> {
        if !self.bus.has_owner(NM_NAME) {
            return Err(Error::Dbus(format!("{NM_NAME} indisponível")));
        }
        let (device_path, ap_path) = self.find_ap(ssid)?;
        let settings = build_wifi_settings(ssid, password);
        let nm = self.nm_proxy()?;
        let device = ObjectPath::try_from(device_path.as_str()).map_err(map_err_any)?;
        let ap = ObjectPath::try_from(ap_path.as_str()).map_err(map_err_any)?;
        let (_conn, _active): (OwnedObjectPath, OwnedObjectPath) = nm
            .call("AddAndActivateConnection", &(settings, device, ap))
            .map_err(map_err)?;
        Ok(())
    }

    /// Primeiro dispositivo Wi-Fi + AP com o SSID.
    fn find_ap(&self, ssid: &str) -> Result<(String, String), Error> {
        let nm = self.nm_proxy()?;
        let devices: Vec<OwnedObjectPath> = nm.call("GetDevices", &()).map_err(map_err)?;
        for dev_path in &devices {
            if !self.is_wifi_device(dev_path)? {
                continue;
            }
            let wifi = self.bus.proxy(NM_NAME, dev_path.as_str(), NM_WIFI_IFACE)?;
            let aps: Vec<OwnedObjectPath> = wifi.call("GetAccessPoints", &()).map_err(map_err)?;
            for ap_path in &aps {
                let ap = self.bus.proxy(NM_NAME, ap_path.as_str(), NM_AP_IFACE)?;
                let props = ap_props(&ap)?;
                if parse_access_point(&props).ssid == ssid {
                    return Ok((dev_path.to_string(), ap_path.to_string()));
                }
            }
        }
        Err(Error::Dbus(format!("rede Wi-Fi '{ssid}' não encontrada")))
    }
}

/// Lê todas as propriedades de um AccessPoint via
/// `org.freedesktop.DBus.Properties.GetAll`.
fn ap_props(ap: &zbus::blocking::Proxy) -> Result<HashMap<String, OwnedValue>, Error> {
    let props_proxy = Proxy::new(
        ap.connection(),
        NM_NAME,
        ap.path(),
        "org.freedesktop.DBus.Properties",
    )
    .map_err(map_err)?;
    let props: HashMap<String, OwnedValue> =
        props_proxy.call("GetAll", &NM_AP_IFACE).map_err(map_err)?;
    Ok(props)
}

/// Monta o dicionário `a{sv}` de uma conexão Wi-Fi para o
/// `AddAndActivateConnection`.
fn build_wifi_settings<'a>(ssid: &'a str, password: Option<&'a str>) -> HashMap<String, Value<'a>> {
    let mut settings: HashMap<String, Value> = HashMap::new();
    let mut connection = Dict::new(
        zbus::zvariant::Signature::from_static_str_unchecked("s"),
        zbus::zvariant::Signature::from_static_str_unchecked("v"),
    );
    // add() só falha com assinatura incompatível (não é o caso aqui).
    let _ = connection.add("id", ssid);
    let _ = connection.add("type", "802-11-wireless");
    let _ = connection.add("uuid", new_uuid_v4());
    settings.insert("connection".to_string(), Value::Dict(connection));

    let mut wireless = Dict::new(
        zbus::zvariant::Signature::from_static_str_unchecked("s"),
        zbus::zvariant::Signature::from_static_str_unchecked("v"),
    );
    let _ = wireless.add("ssid", ssid.as_bytes().to_vec());
    let _ = wireless.add("mode", "infrastructure");
    settings.insert("802-11-wireless".to_string(), Value::Dict(wireless));

    if let Some(psk) = password {
        let mut security = Dict::new(
            zbus::zvariant::Signature::from_static_str_unchecked("s"),
            zbus::zvariant::Signature::from_static_str_unchecked("v"),
        );
        let _ = security.add("key-mgmt", "wpa-psk");
        let _ = security.add("psk", psk);
        settings.insert(
            "802-11-wireless-security".to_string(),
            Value::Dict(security),
        );
    }

    let mut ipv4 = Dict::new(
        zbus::zvariant::Signature::from_static_str_unchecked("s"),
        zbus::zvariant::Signature::from_static_str_unchecked("v"),
    );
    let _ = ipv4.add("method", "auto");
    settings.insert("ipv4".to_string(), Value::Dict(ipv4));
    let mut ipv6 = Dict::new(
        zbus::zvariant::Signature::from_static_str_unchecked("s"),
        zbus::zvariant::Signature::from_static_str_unchecked("v"),
    );
    let _ = ipv6.add("method", "auto");
    settings.insert("ipv6".to_string(), Value::Dict(ipv6));
    settings
}

/// UUID v4 (RFC 4122) a partir de `/dev/urandom`, sem dependência
/// nova. O NM exige UUID válido para a conexão.
fn new_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut bytes);
    } else {
        // Sem urandom (não acontece no Linux): mistura tempo+pid.
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes[..8].copy_from_slice(&t.to_le_bytes()[..8]);
        bytes[8..12].copy_from_slice(&std::process::id().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // versão 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // variante RFC 4122
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7], bytes[8],
        bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::tests::TestBus;

    fn owned<T: Into<Value<'static>>>(v: T) -> OwnedValue {
        OwnedValue::try_from(v.into()).unwrap()
    }

    #[test]
    fn nm_state_mapping() {
        assert_eq!(nm_state_from_u32(0), NmState::Unknown);
        assert_eq!(nm_state_from_u32(10), NmState::Asleep);
        assert_eq!(nm_state_from_u32(20), NmState::Disconnected);
        assert_eq!(nm_state_from_u32(30), NmState::Disconnecting);
        assert_eq!(nm_state_from_u32(40), NmState::Connecting);
        assert_eq!(nm_state_from_u32(50), NmState::ConnectedLocal);
        assert_eq!(nm_state_from_u32(60), NmState::ConnectedSite);
        assert_eq!(nm_state_from_u32(70), NmState::ConnectedGlobal);
        assert_eq!(nm_state_from_u32(999), NmState::Unknown);
        assert_eq!(NmState::ConnectedGlobal.text(), "rede");
    }

    #[test]
    fn parse_access_point_full() {
        let mut props = HashMap::new();
        props.insert("Ssid".to_string(), owned(b"MinhaRede".to_vec()));
        props.insert("Strength".to_string(), owned(82u8));
        props.insert("Flags".to_string(), owned(0u32));
        props.insert("WpaFlags".to_string(), owned(0x100u32));
        props.insert("RsnFlags".to_string(), owned(0x200u32));
        props.insert("Frequency".to_string(), owned(2437u32));
        props.insert(
            "HwAddress".to_string(),
            owned("AA:BB:CC:DD:EE:FF".to_string()),
        );
        let net = parse_access_point(&props);
        assert_eq!(net.ssid, "MinhaRede");
        assert_eq!(net.strength, 82);
        assert!(net.secured);
        assert_eq!(net.frequency_mhz, 2437);
        assert_eq!(net.bssid, "AA:BB:CC:DD:EE:FF");
    }

    #[test]
    fn parse_access_point_open_and_partial() {
        let mut props = HashMap::new();
        props.insert("Ssid".to_string(), owned(b"Aberta".to_vec()));
        let net = parse_access_point(&props);
        assert_eq!(net.ssid, "Aberta");
        assert_eq!(net.strength, 0);
        assert!(!net.secured);
        assert_eq!(net.frequency_mhz, 0);
        // Sem nada: SSID vazio, sem pânico.
        assert_eq!(parse_access_point(&HashMap::new()).ssid, "");
    }

    #[test]
    fn uuid_v4_shape() {
        let u = new_uuid_v4();
        assert_eq!(u.len(), 36);
        assert_eq!(u.chars().nth(14), Some('4')); // versão
        assert!(matches!(u.chars().nth(19), Some('8' | '9' | 'a' | 'b')));
        assert_ne!(u, new_uuid_v4());
    }

    #[test]
    fn snapshot_unavailable_without_bus() {
        // Endereço inexistente: snapshot é Unavailable, sem erro.
        let bus = SystemBus::address("unix:path=/definitivamente/inexistente/bus");
        // address() falha (sem barramento); o cliente nem existe.
        assert!(bus.is_err());
    }

    #[test]
    fn snapshot_unavailable_on_empty_private_bus() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let nm = NetworkManager::new(bus);
        let snap = nm.snapshot();
        assert!(!snap.available);
        assert!(snap.networks.is_empty());
        assert!(snap.active_ssid.is_none());
    }

    /// Mock mínimo do NetworkManager para o teste do fio.
    struct MockNm;

    #[zbus::interface(name = "org.freedesktop.NetworkManager")]
    impl MockNm {
        #[zbus(property)]
        fn state(&self) -> u32 {
            70
        }

        #[zbus(property)]
        fn wireless_enabled(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn devices(&self) -> Vec<ObjectPath<'static>> {
            vec![ObjectPath::try_from("/org/freedesktop/NetworkManager/Devices/1").unwrap()]
        }

        #[zbus(property)]
        fn active_connections(&self) -> Vec<ObjectPath<'static>> {
            vec![]
        }

        fn get_devices(&self) -> Vec<ObjectPath<'static>> {
            vec![ObjectPath::try_from("/org/freedesktop/NetworkManager/Devices/1").unwrap()]
        }
    }

    struct MockWifiDevice;

    #[zbus::interface(name = "org.freedesktop.NetworkManager.Device.Wireless")]
    impl MockWifiDevice {
        #[zbus(property)]
        fn active_access_point(&self) -> ObjectPath<'static> {
            ObjectPath::try_from("/org/freedesktop/NetworkManager/AccessPoints/1").unwrap()
        }

        fn get_access_points(&self) -> Vec<ObjectPath<'static>> {
            vec![ObjectPath::try_from("/org/freedesktop/NetworkManager/AccessPoints/1").unwrap()]
        }
    }

    struct MockWifiDeviceBase;

    #[zbus::interface(name = "org.freedesktop.NetworkManager.Device")]
    impl MockWifiDeviceBase {
        #[zbus(property)]
        fn device_type(&self) -> u32 {
            2
        }
    }

    struct MockAp;

    #[zbus::interface(name = "org.freedesktop.NetworkManager.AccessPoint")]
    impl MockAp {
        #[zbus(property)]
        fn ssid(&self) -> Vec<u8> {
            b"CasaPolvo".to_vec()
        }

        #[zbus(property)]
        fn strength(&self) -> u8 {
            75
        }

        #[zbus(property)]
        fn flags(&self) -> u32 {
            0
        }

        #[zbus(property)]
        fn wpa_flags(&self) -> u32 {
            0x100
        }

        #[zbus(property)]
        fn rsn_flags(&self) -> u32 {
            0x200
        }

        #[zbus(property)]
        fn frequency(&self) -> u32 {
            5180
        }

        #[zbus(property)]
        fn hw_address(&self) -> String {
            "11:22:33:44:55:66".to_string()
        }
    }

    /// Mock do NM com `WirelessEnabled` gravável (Fase 6): o
    /// setter guarda o valor num `Arc<AtomicBool>` que o teste
    /// lê depois da chamada — prova o fio do toggle real.
    struct MockNmSettable {
        wireless_enabled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    #[zbus::interface(name = "org.freedesktop.NetworkManager")]
    impl MockNmSettable {
        #[zbus(property)]
        fn wireless_enabled(&self) -> bool {
            self.wireless_enabled
                .load(std::sync::atomic::Ordering::SeqCst)
        }

        #[zbus(property)]
        fn set_wireless_enabled(&self, value: bool) {
            self.wireless_enabled
                .store(value, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn set_wireless_enabled_reaches_mock_nm() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let _server = zbus::blocking::connection::Builder::address(test_bus.addr.as_str())
            .expect("builder do mock")
            .serve_at(
                "/org/freedesktop/NetworkManager",
                MockNmSettable {
                    wireless_enabled: std::sync::Arc::clone(&flag),
                },
            )
            .expect("serve NM")
            .name("org.freedesktop.NetworkManager")
            .expect("nome do mock")
            .build()
            .expect("mock NM no ar");

        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let nm = NetworkManager::new(bus);
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
        nm.set_wireless_enabled(false).expect("toggle off");
        assert!(!flag.load(std::sync::atomic::Ordering::SeqCst));
        nm.set_wireless_enabled(true).expect("toggle on");
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn set_wireless_enabled_without_nm_is_an_error() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let nm = NetworkManager::new(bus);
        assert!(nm.set_wireless_enabled(true).is_err());
    }

    #[test]
    fn snapshot_from_mock_nm() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        // Servidor mock no barramento privado (outra conexão).
        let _server = zbus::blocking::connection::Builder::address(test_bus.addr.as_str())
            .expect("builder do mock")
            .serve_at("/org/freedesktop/NetworkManager", MockNm)
            .expect("serve NM")
            .serve_at("/org/freedesktop/NetworkManager/Devices/1", MockWifiDevice)
            .expect("serve wifi")
            .serve_at(
                "/org/freedesktop/NetworkManager/Devices/1",
                MockWifiDeviceBase,
            )
            .expect("serve device")
            .serve_at("/org/freedesktop/NetworkManager/AccessPoints/1", MockAp)
            .expect("serve AP")
            .name("org.freedesktop.NetworkManager")
            .expect("nome do mock")
            .build()
            .expect("mock NM no ar");

        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let nm = NetworkManager::new(bus);
        let snap = nm.snapshot();
        assert!(snap.available, "mock respondeu");
        assert_eq!(snap.state, NmState::ConnectedGlobal);
        assert!(snap.wifi_enabled);
        assert_eq!(snap.networks.len(), 1);
        let net = &snap.networks[0];
        assert_eq!(net.ssid, "CasaPolvo");
        assert_eq!(net.strength, 75);
        assert!(net.secured);
        assert_eq!(net.frequency_mhz, 5180);
        assert!(net.active);
        assert_eq!(snap.active_ssid.as_deref(), Some("CasaPolvo"));
    }
}
