//! Indicadores do painel lidos do sysfs — FASE 4.
//!
//! Leitura real do estado quando o hardware/serviço existe; quando
//! não existe, o resultado é `Unavailable` (o painel mostra
//! "indisponível", nunca um valor inventado). Sem D-Bus aqui — a
//! integração completa (NetworkManager, UPower, PipeWire) é a Fase 5.
//! Os leitores recebem o diretório-base para poderem ser testados
//! com um sysfs falso.

use std::path::{Path, PathBuf};

/// Estado da bateria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatteryState {
    /// Há bateria, com nível (0-100) e se está carregando.
    Present { level_pct: u8, charging: bool },
    /// Sem bateria neste sistema (ex.: desktop) ou sem leitura.
    Unavailable,
}

/// Estado da rede (interfaces com fio/wireless do kernel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkState {
    /// Alguma interface (exceto `lo`) está `up`.
    Connected { interface: String },
    /// Nenhuma interface `up` (cabo/Wi-Fi desligado ou ausente).
    Disconnected,
    /// Sem `/sys/class/net` legível.
    Unavailable,
}

/// Estado do servidor de áudio (PipeWire/PulseAudio).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioState {
    /// O socket do servidor existe no runtime dir.
    ServerPresent,
    /// Nenhum socket de áudio encontrado (sem servidor rodando).
    Unavailable,
}

/// Todos os indicadores lidos de uma vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indicators {
    pub battery: BatteryState,
    pub network: NetworkState,
    pub audio: AudioState,
}

impl Indicators {
    /// Lê o estado real do sistema (sysfs + runtime dir).
    pub fn read() -> Self {
        Self {
            battery: read_battery(),
            network: read_network(),
            audio: read_audio(),
        }
    }

    /// Texto curto para o painel, por indicador.
    pub fn battery_text(&self) -> &'static str {
        match &self.battery {
            BatteryState::Present { charging, .. } => {
                if *charging {
                    "bat+"
                } else {
                    "bat"
                }
            }
            BatteryState::Unavailable => "sem bat",
        }
    }

    pub fn network_text(&self) -> &'static str {
        match &self.network {
            NetworkState::Connected { .. } => "rede",
            NetworkState::Disconnected => "sem rede",
            NetworkState::Unavailable => "rede ?",
        }
    }

    pub fn audio_text(&self) -> &'static str {
        match &self.audio {
            AudioState::ServerPresent => "som",
            AudioState::Unavailable => "sem som",
        }
    }
}

fn read_file_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Bateria: primeira `BAT*` em `/sys/class/power_supply` com
/// `capacity` legível. `status` "Charging"/"Full" = carregando.
pub fn read_battery_from(power_supply: &Path) -> BatteryState {
    let Ok(entries) = std::fs::read_dir(power_supply) else {
        return BatteryState::Unavailable;
    };
    let mut names: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with("BAT"))
                .unwrap_or(false)
        })
        .collect();
    names.sort();
    for bat in names {
        if let Some(cap) = read_file_trim(&bat.join("capacity")).and_then(|s| s.parse::<u8>().ok())
        {
            let charging = matches!(
                read_file_trim(&bat.join("status")).as_deref(),
                Some("Charging") | Some("Full")
            );
            return BatteryState::Present {
                level_pct: cap.min(100),
                charging,
            };
        }
    }
    BatteryState::Unavailable
}

pub fn read_battery() -> BatteryState {
    read_battery_from(Path::new("/sys/class/power_supply"))
}

/// Rede: primeira interface (exceto `lo`) com `operstate` "up".
/// `operstate` "unknown" (ex.: algumas virtuais) não conta como up.
pub fn read_network_from(net_dir: &Path) -> NetworkState {
    let Ok(entries) = std::fs::read_dir(net_dir) else {
        return NetworkState::Unavailable;
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "lo")
        .collect();
    names.sort();
    for name in names {
        let state = read_file_trim(&net_dir.join(&name).join("operstate"));
        if state.as_deref() == Some("up") {
            return NetworkState::Connected { interface: name };
        }
    }
    NetworkState::Disconnected
}

pub fn read_network() -> NetworkState {
    read_network_from(Path::new("/sys/class/net"))
}

/// Áudio: socket do PipeWire (`pipewire-0`) ou do PulseAudio
/// (`pulse/native`) em `$XDG_RUNTIME_DIR` (ou `/run/user/<uid>`).
/// Só diz se o servidor existe; volume/mudo é Fase 5.
pub fn read_audio_from(runtime_dir: &Path) -> AudioState {
    if runtime_dir.join("pipewire-0").exists() || runtime_dir.join("pulse").join("native").exists()
    {
        AudioState::ServerPresent
    } else {
        AudioState::Unavailable
    }
}

pub fn read_audio() -> AudioState {
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| users_uid().map(|uid| PathBuf::from(format!("/run/user/{uid}"))));
    match runtime {
        Some(dir) => read_audio_from(&dir),
        None => AudioState::Unavailable,
    }
}

fn users_uid() -> Option<u32> {
    // Sem dependência de `libc` aqui: o uid vem de /proc/self/loginuid
    // quando legível; sem ele, não há fallback (áudio fica indisponível).
    std::fs::read_to_string("/proc/self/loginuid")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&uid| uid != u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_sysfs() -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("polvo-indicators-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn battery_present_and_charging() {
        let dir = fake_sysfs();
        let bat = dir.join("BAT0");
        std::fs::create_dir_all(&bat).unwrap();
        std::fs::write(bat.join("capacity"), "87\n").unwrap();
        std::fs::write(bat.join("status"), "Charging\n").unwrap();
        assert_eq!(
            read_battery_from(&dir),
            BatteryState::Present {
                level_pct: 87,
                charging: true
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn battery_missing_is_unavailable() {
        let dir = fake_sysfs();
        assert_eq!(read_battery_from(&dir), BatteryState::Unavailable);
        let ac = dir.join("ACAD");
        std::fs::create_dir_all(&ac).unwrap();
        std::fs::write(ac.join("online"), "1\n").unwrap();
        // Só fonte AC, sem bateria: continua indisponível.
        assert_eq!(read_battery_from(&dir), BatteryState::Unavailable);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn battery_capacity_clamps_at_100() {
        let dir = fake_sysfs();
        let bat = dir.join("BAT1");
        std::fs::create_dir_all(&bat).unwrap();
        std::fs::write(bat.join("capacity"), "255\n").unwrap();
        std::fs::write(bat.join("status"), "Discharging\n").unwrap();
        // 255 não cabe em u8 via parse de "255"? Cabe (255 é u8).
        // O clamp protege valores >100 vindos de drivers estranhos;
        // aqui o parse dá 255 e o clamp leva a 100.
        assert_eq!(
            read_battery_from(&dir),
            BatteryState::Present {
                level_pct: 100,
                charging: false
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn network_connected_when_iface_up() {
        let dir = fake_sysfs();
        let lo = dir.join("lo");
        let eth = dir.join("eth0");
        std::fs::create_dir_all(&lo).unwrap();
        std::fs::create_dir_all(&eth).unwrap();
        std::fs::write(lo.join("operstate"), "up\n").unwrap();
        std::fs::write(eth.join("operstate"), "down\n").unwrap();
        // `lo` up não conta: nenhuma interface real up.
        assert_eq!(read_network_from(&dir), NetworkState::Disconnected);
        std::fs::write(eth.join("operstate"), "up\n").unwrap();
        assert_eq!(
            read_network_from(&dir),
            NetworkState::Connected {
                interface: "eth0".to_string()
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn network_missing_dir_is_unavailable() {
        assert_eq!(
            read_network_from(Path::new("/definitivamente/inexistente/net")),
            NetworkState::Unavailable
        );
    }

    #[test]
    fn audio_detects_pipewire_socket() {
        let dir = fake_sysfs();
        assert_eq!(read_audio_from(&dir), AudioState::Unavailable);
        std::fs::write(dir.join("pipewire-0"), b"").unwrap();
        assert_eq!(read_audio_from(&dir), AudioState::ServerPresent);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn indicators_read_does_not_panic_on_this_host() {
        // Resultado depende da máquina; o teste só garante resposta
        // sem pânico e textos não vazios.
        let ind = Indicators::read();
        assert!(!ind.battery_text().is_empty());
        assert!(!ind.network_text().is_empty());
        assert!(!ind.audio_text().is_empty());
    }
}
