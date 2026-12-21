//! Catálogo de aplicativos: varredura real de diretórios `.desktop`.
//!
//! Diretórios (em ordem de precedência — o primeiro `id` vence):
//!
//! 1. `$XDG_DATA_HOME/applications` ou `~/.local/share/applications`
//! 2. Cada `$XDG_DATA_DIRS/applications` (padrão
//!    `/usr/local/share:/usr/share`)
//! 3. Export do Flatpak do usuário e do sistema
//!    (`~/.local/share/flatpak/exports/share/applications`,
//!    `/var/lib/flatpak/exports/share/applications`)
//!
//! `rescan_if_changed()` compara um snapshot de (caminho, mtime)
//! de todos os `.desktop` — sem inotify, sem dependência nova.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::desktop::{parse_desktop_file, DesktopEntry};

/// Catálogo de aplicativos instalados.
#[derive(Debug, Default)]
pub struct Catalog {
    entries: Vec<DesktopEntry>,
    by_id: HashMap<String, usize>,
    /// Snapshot de (caminho, mtime) da última varredura.
    snapshot: Vec<(PathBuf, SystemTime)>,
}

impl Catalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Catálogo a partir de entradas já montadas (capturas
    /// de evidência e testes com conjunto controlado).
    pub fn from_entries(mut entries: Vec<DesktopEntry>) -> Self {
        entries.sort_by_key(|a| a.name.to_lowercase());
        let by_id = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), i))
            .collect();
        Self {
            entries,
            by_id,
            snapshot: Vec::new(),
        }
    }

    /// Varre os diretórios padrão e constrói o catálogo.
    pub fn scan() -> Self {
        let mut cat = Self::new();
        cat.rescan();
        cat
    }

    /// Varre de novo (usado no início e quando `needs_rescan()`).
    pub fn rescan(&mut self) {
        self.entries.clear();
        self.by_id.clear();
        self.snapshot.clear();
        for dir in application_dirs() {
            self.scan_dir(&dir);
        }
        self.entries.sort_by_key(|a| a.name.to_lowercase());
        self.by_id = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.clone(), i))
            .collect();
    }

    fn scan_dir(&mut self, dir: &Path) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut files: Vec<PathBuf> = read
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|x| x == "desktop").unwrap_or(false))
            .collect();
        files.sort();
        for file in files {
            if let Ok(meta) = std::fs::metadata(&file) {
                if let Ok(mtime) = meta.modified() {
                    self.snapshot.push((file.clone(), mtime));
                }
            }
            if self.by_id.contains_key(
                &file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ) {
                // Precedência: o primeiro diretório vence.
                continue;
            }
            if let Some(entry) = parse_desktop_file(&file) {
                if entry.should_show() {
                    self.by_id.insert(entry.id.clone(), self.entries.len());
                    self.entries.push(entry);
                }
            }
        }
    }

    /// O catálogo mudou desde a última varredura? (arquivo novo,
    /// removido ou com mtime diferente).
    pub fn needs_rescan(&self) -> bool {
        let mut current: Vec<(PathBuf, SystemTime)> = Vec::new();
        for dir in application_dirs() {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read.filter_map(|e| e.ok()) {
                let p = entry.path();
                if p.extension().map(|x| x == "desktop").unwrap_or(false) {
                    if let Ok(meta) = std::fs::metadata(&p) {
                        if let Ok(mtime) = meta.modified() {
                            current.push((p, mtime));
                        }
                    }
                }
            }
        }
        current.sort();
        let mut snapshot = self.snapshot.clone();
        snapshot.sort();
        current != snapshot
    }

    /// Todos os apps visíveis, ordenados por nome.
    pub fn all(&self) -> &[DesktopEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Busca por id (nome do arquivo `.desktop` sem extensão).
    pub fn get(&self, id: &str) -> Option<&DesktopEntry> {
        self.by_id.get(id).map(|&i| &self.entries[i])
    }

    /// Busca por app_id (StartupWMClass ou id) — para casar
    /// janelas do Niri com o app.
    pub fn by_app_id(&self, app_id: &str) -> Option<&DesktopEntry> {
        self.entries.iter().find(|e| e.app_id == app_id)
    }
}

/// Diretórios de aplicativos, em ordem de precedência.
pub fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // 1. Diretório do usuário.
    let data_home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        });
    if let Some(home) = data_home {
        dirs.push(home.join("applications"));
    }
    // 2. Diretórios do sistema (XDG_DATA_DIRS).
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    for base in data_dirs.split(':') {
        if !base.is_empty() {
            dirs.push(PathBuf::from(base).join("applications"));
        }
    }
    // 3. Flatpak (usuário e sistema).
    if let Some(home) = std::env::var("HOME").ok().filter(|v| !v.trim().is_empty()) {
        dirs.push(PathBuf::from(&home).join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_real_apps_on_this_host() {
        let cat = Catalog::scan();
        // Este host tem libreoffice, qemu, python3, openjdk...
        // (vim existe como .desktop mas o binário não está instalado,
        // então o TryExec o esconde — comportamento correto.)
        assert!(
            !cat.is_empty(),
            "nenhum .desktop encontrado em {:?}",
            application_dirs()
        );
        assert!(
            cat.get("libreoffice-startcenter").is_some(),
            "libreoffice-startcenter.desktop deveria existir"
        );
        let lo = cat.get("libreoffice-startcenter").unwrap();
        assert_eq!(lo.name, "LibreOffice");
    }

    #[test]
    fn scan_is_sorted_by_name() {
        let cat = Catalog::scan();
        let names: Vec<&str> = cat.all().iter().map(|e| e.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|a| a.to_lowercase());
        assert_eq!(names, sorted);
    }

    #[test]
    fn no_rescan_needed_right_after_scan() {
        let cat = Catalog::scan();
        assert!(!cat.needs_rescan());
    }

    #[test]
    fn application_dirs_include_system_and_user() {
        let dirs = application_dirs();
        assert!(dirs
            .iter()
            .any(|d| d == &PathBuf::from("/usr/share/applications")));
        assert!(dirs.iter().any(|d| d
            .to_string_lossy()
            .contains("flatpak/exports/share/applications")));
    }
}
