//! Brilho da tela via sysfs (`/sys/class/backlight`) — FASE 6.
//!
//! Leitura real do nível quando há um backlight; sem backlight
//! (desktop sem controle, VM sem GPU — como este host), o snapshot
//! é `available: false` e `set_level` falha com erro claro, nunca
//! com um controle falso. Escrever em sysfs exige permissão (root
//! ou regra udev de backlight); sem ela, o erro do SO é devolvido.
//!
//! Os leitores recebem o diretório-base para poderem ser testados
//! com um sysfs falso (mesmo padrão de `indicators.rs`).

use std::path::{Path, PathBuf};

use polvo_core::{Error, Result};

/// Nível de brilho num instante.
#[derive(Debug, Clone, PartialEq)]
pub struct BrightnessSnapshot {
    /// Há um backlight legível.
    pub available: bool,
    /// Nível atual, 0.0–1.0 (`brightness / max_brightness`).
    pub level: Option<f32>,
    /// Dispositivo usado (ex.: `intel_backlight`).
    pub device: Option<String>,
}

impl BrightnessSnapshot {
    pub fn unavailable() -> Self {
        Self {
            available: false,
            level: None,
            device: None,
        }
    }
}

/// Lê o brilho do sistema (`/sys/class/backlight`).
pub fn snapshot() -> BrightnessSnapshot {
    snapshot_from(Path::new("/sys"))
}

/// Lê o brilho a partir de uma raiz sysfs (para testes).
pub fn snapshot_from(root: &Path) -> BrightnessSnapshot {
    let Some((device, level)) = read_level(root) else {
        return BrightnessSnapshot::unavailable();
    };
    BrightnessSnapshot {
        available: true,
        level: Some(level),
        device: Some(device),
    }
}

/// Escreve o nível (0.0–1.0) no primeiro backlight do sistema.
pub fn set_level(level: f32) -> Result<()> {
    set_level_from(Path::new("/sys"), level)
}

/// Escreve o nível a partir de uma raiz sysfs (para testes).
pub fn set_level_from(root: &Path, level: f32) -> Result<()> {
    let level = level.clamp(0.0, 1.0);
    let backlight = root.join("class").join("backlight");
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(&backlight) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(e) => {
            return Err(Error::Unsupported(format!(
                "sem backlight ({})",
                io_kind_text(&e)
            )));
        }
    };
    entries.sort();
    for dir in entries {
        let max = match read_u32(&dir.join("max_brightness")) {
            Some(m) if m > 0 => m,
            _ => continue,
        };
        let raw = (level * max as f32).round() as u32;
        let raw = raw.min(max);
        return std::fs::write(dir.join("brightness"), raw.to_string()).map_err(|e| {
            Error::Io(std::io::Error::new(
                e.kind(),
                format!(
                    "sem permissão para escrever o brilho em {} ({})",
                    dir.display(),
                    io_kind_text(&e)
                ),
            ))
        });
    }
    Err(Error::Unsupported(
        "sem backlight com max_brightness válido".to_string(),
    ))
}

/// Primeiro backlight válido: (nome do dispositivo, nível 0–1).
fn read_level(root: &Path) -> Option<(String, f32)> {
    let backlight = root.join("class").join("backlight");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&backlight)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for dir in entries {
        let Some(max) = read_u32(&dir.join("max_brightness")).filter(|m| *m > 0) else {
            continue;
        };
        let Some(current) = read_u32(&dir.join("brightness")) else {
            continue;
        };
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Some((name, (current as f32 / max as f32).clamp(0.0, 1.0)));
    }
    None
}

fn read_u32(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
}

fn io_kind_text(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "não encontrado".to_string(),
        std::io::ErrorKind::PermissionDenied => "permissão negada".to_string(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_sysfs(device: &str, brightness: u32, max: u32) -> PathBuf {
        // Tempdir manual (sem dependência nova): diretório único por pid+tempo.
        let dir = std::env::temp_dir().join(format!(
            "polvo-brightness-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let dev = dir.join("class").join("backlight").join(device);
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("brightness"), brightness.to_string()).unwrap();
        std::fs::write(dev.join("max_brightness"), max.to_string()).unwrap();
        dir
    }

    #[test]
    fn snapshot_reads_level_from_fake_sysfs() {
        let root = fake_sysfs("intel_backlight", 300, 1200);
        let snap = snapshot_from(&root);
        assert!(snap.available);
        assert_eq!(snap.device.as_deref(), Some("intel_backlight"));
        assert!((snap.level.unwrap() - 0.25).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_unavailable_without_backlight() {
        let root =
            std::env::temp_dir().join(format!("polvo-brightness-vazio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let snap = snapshot_from(&root);
        assert!(!snap.available);
        assert!(snap.level.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_ignores_device_without_max() {
        let root = fake_sysfs("acpi_video0", 50, 0);
        let snap = snapshot_from(&root);
        assert!(!snap.available);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_skips_invalid_device_for_next() {
        // Primeiro dispositivo sem max válido, segundo válido: o
        // snapshot usa o segundo (não desiste no primeiro).
        let root = fake_sysfs("acpi_video0", 50, 0);
        let dev2 = root.join("class/backlight/intel_backlight");
        std::fs::create_dir_all(&dev2).unwrap();
        std::fs::write(dev2.join("brightness"), "600").unwrap();
        std::fs::write(dev2.join("max_brightness"), "1200").unwrap();
        let snap = snapshot_from(&root);
        assert!(snap.available);
        assert_eq!(snap.device.as_deref(), Some("intel_backlight"));
        assert!((snap.level.unwrap() - 0.5).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn set_level_writes_scaled_value() {
        let root = fake_sysfs("intel_backlight", 0, 100);
        set_level_from(&root, 0.42).unwrap();
        let written =
            std::fs::read_to_string(root.join("class/backlight/intel_backlight/brightness"))
                .unwrap();
        assert_eq!(written.trim(), "42");
        // Clamp: acima de 1.0 vira o máximo.
        set_level_from(&root, 2.0).unwrap();
        let written =
            std::fs::read_to_string(root.join("class/backlight/intel_backlight/brightness"))
                .unwrap();
        assert_eq!(written.trim(), "100");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn set_level_without_backlight_is_an_error() {
        let root =
            std::env::temp_dir().join(format!("polvo-brightness-vazio2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        assert!(set_level_from(&root, 0.5).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_on_this_host_is_unavailable() {
        // Este host não tem /sys/class/backlight — o comportamento
        // real aqui é "indisponível", não um valor inventado.
        let snap = snapshot();
        assert!(!snap.available);
        assert!(set_level(0.5).is_err());
    }
}
