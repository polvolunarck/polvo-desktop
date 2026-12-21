//! Configuração do Polvo Desktop, em TOML.
//!
//! Arquivo do usuário: `~/.config/polvo/config.toml` (caminho resolvido
//! na Fase 4; aqui só existe parse + padrões). Campos desconhecidos são
//! ignorados de propósito (compatibilidade com versões futuras).

use polvo_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Configuração completa do shell. Só entram aqui opções que o shell
/// realmente lê; opção sem leitor não entra (regra do projeto).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "dark" ou "light".
    pub theme: String,
    /// Animações ligadas: do shell e do compositor próprio
    /// (abrir/fechar/minimizar/janela, deslize de workspace
    /// — ADR 0051). Desligado = tudo imediato.
    pub animations: bool,
    /// Posição do dock: "bottom" (única suportada na v1).
    pub dock_position: String,
    /// Altura do painel superior, em px lógicos.
    pub panel_height: u32,
    /// Favoritos do dock: ids de arquivos `.desktop` (ex.:
    /// "org.gnome.Epiphany", "foot"). Ids desconhecidos no catálogo
    /// são ignorados pelo dock, nunca erro.
    pub favorites: Vec<String>,
    /// Mostra os segundos no relógio do painel (Fase 6).
    pub show_seconds: bool,
    /// Cor de destaque: "blue" (padrão, o azul do tema),
    /// "teal", "purple", "orange" ou "pink" (o shell lê via
    /// `Theme::from_config`).
    pub accent: String,
    /// Não perturbe: banners de notificação não aparecem
    /// (a central continua guardando; tile das configurações
    /// rápidas e interruptor do calendário leem/escrevem).
    pub do_not_disturb: bool,
    /// Modo avião ligado pelo tile das configurações
    /// rápidas (desliga Wi-Fi e Bluetooth ao ligar).
    pub airplane_mode: bool,
    /// Atalhos de teclado do compositor próprio (seção
    /// `[shortcuts]`; o compositor lê via `ShortcutMap`).
    pub shortcuts: ShortcutsConfig,
    /// Tela de bloqueio do compositor próprio (seção `[lock]`;
    /// ADR 0052).
    pub lock: LockConfig,
}

/// Tela de bloqueio do compositor próprio (ADR 0052/0054):
/// relógio gigante sobre o papel de parede escurecido,
/// desbloqueio pela senha (PAM).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockConfig {
    /// Segundos de inatividade (sem tecla nem ponteiro) até
    /// travar sozinho. Padrão 300 (5 min); 0 desliga a trava
    /// automática (o atalho continua valendo).
    pub idle_timeout_seconds: u32,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self {
            idle_timeout_seconds: 300,
        }
    }
}

/// Atalhos de teclado do compositor próprio, no formato
/// `"Mod+Tecla"` (ex.: `"Alt+Tab"`, `"Super+Left"`). String
/// vazia desliga o atalho. A resolução (nomes de tecla,
/// duplicados, inválidos) é do compositor
/// (`crates/polvo-compositor/src/shortcuts.rs`): aqui só
/// vivem os textos, para o TOML ser a única fonte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsConfig {
    /// Encerrar a sessão (volta ao greeter). Lista: qualquer
    /// um deles encerra.
    pub exit: Vec<String>,
    /// Trocar de janela (janelas recentes, estilo Alt+Tab).
    pub switch_window: String,
    /// Trocar de janela no sentido inverso.
    pub switch_window_backward: String,
    /// Fechar a janela focada.
    pub close_window: String,
    /// Encaixar a janela focada na metade esquerda.
    pub snap_left: String,
    /// Encaixar a janela focada na metade direita.
    pub snap_right: String,
    /// Maximizar a janela focada.
    pub maximize: String,
    /// Restaurar (se maximizada/encaixada) ou minimizar
    /// (se flutuante) a janela focada.
    pub restore_or_minimize: String,
    /// Prefixo de modificadores para ir ao workspace 1–9
    /// (ex.: `"Super"` = Super+1 .. Super+9). Vazio desliga.
    pub workspace_prefix: String,
    /// Workspace anterior na mesma saída.
    pub workspace_previous: String,
    /// Workspace seguinte na mesma saída.
    pub workspace_next: String,
    /// Prefixo de modificadores para MOVER a janela focada
    /// ao workspace 1–9 (ex.: `"Super+Shift"` =
    /// Super+Shift+1 .. Super+Shift+9, seguindo a janela —
    /// ADR 0050). Vazio desliga.
    pub move_window_prefix: String,
    /// Mover a janela focada ao workspace anterior (seguindo).
    pub move_window_previous: String,
    /// Mover a janela focada ao workspace seguinte (seguindo;
    /// no último com janelas, o destino é o vazio do fim).
    pub move_window_next: String,
    /// Toque em Super (pressionar e soltar sem outra tecla)
    /// alterna o overview do shell (ADR 0050).
    pub overview_tap: bool,
    /// Travar a tela (tela de bloqueio do compositor, ADR
    /// 0052). Vazio desliga o atalho.
    pub lock: String,
}

impl Default for ShortcutsConfig {
    fn default() -> Self {
        Self {
            exit: vec!["Super+Q".to_string(), "Ctrl+Alt+Backspace".to_string()],
            switch_window: "Alt+Tab".to_string(),
            switch_window_backward: "Alt+Shift+Tab".to_string(),
            close_window: "Alt+F4".to_string(),
            snap_left: "Super+Left".to_string(),
            snap_right: "Super+Right".to_string(),
            maximize: "Super+Up".to_string(),
            restore_or_minimize: "Super+Down".to_string(),
            workspace_prefix: "Super".to_string(),
            workspace_previous: "Ctrl+Alt+Left".to_string(),
            workspace_next: "Ctrl+Alt+Right".to_string(),
            move_window_prefix: "Super+Shift".to_string(),
            move_window_previous: "Ctrl+Alt+Shift+Left".to_string(),
            move_window_next: "Ctrl+Alt+Shift+Right".to_string(),
            overview_tap: true,
            lock: "Super+L".to_string(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            animations: true,
            dock_position: "bottom".to_string(),
            panel_height: 32,
            favorites: Vec::new(),
            show_seconds: false,
            accent: "blue".to_string(),
            do_not_disturb: false,
            airplane_mode: false,
            shortcuts: ShortcutsConfig::default(),
            lock: LockConfig::default(),
        }
    }
}

/// Caminho do arquivo de configuração do usuário:
/// `$XDG_CONFIG_HOME/polvo/config.toml`, ou
/// `~/.config/polvo/config.toml` quando `XDG_CONFIG_HOME` não está
/// definido. Sem `HOME`, retorna `None`.
pub fn config_path() -> Option<std::path::PathBuf> {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("polvo").join("config.toml"))
}

impl std::str::FromStr for Config {
    type Err = Error;

    /// Parse de um texto TOML. TOML inválido é erro, nunca padrão
    /// silencioso: configuração quebrada tem que aparecer no log.
    fn from_str(text: &str) -> std::result::Result<Self, Error> {
        toml::from_str(text).map_err(Error::from)
    }
}

impl Config {
    /// Lê de um arquivo. Arquivo ausente NÃO é erro aqui: quem chama
    /// decide entre usar o padrão ou avisar (o shell usa o padrão).
    pub fn from_file(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        text.parse()
    }

    /// Carrega do caminho padrão do usuário (`config_path()`), ou o
    /// padrão quando o arquivo não existe. TOML inválido é erro.
    pub fn load_or_default() -> Result<Self> {
        match config_path() {
            Some(path) if path.exists() => Self::from_file(&path),
            _ => Ok(Self::default()),
        }
    }

    /// Salva no caminho dado, criando os diretórios pais. Escreve
    /// via arquivo temporário + rename (não deixa TOML pela metade).
    pub fn save_to(&self, path: &Path) -> Result<()> {
        let text = toml::to_string(self)
            .map_err(|e| Error::Config(format!("não serializou config: {e}")))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Salva no caminho padrão do usuário. Sem `HOME`, erro.
    pub fn save(&self) -> Result<()> {
        let path = config_path().ok_or_else(|| {
            Error::Config("sem HOME/XDG_CONFIG_HOME para salvar config".to_string())
        })?;
        self.save_to(&path)
    }

    /// Validação mínima. Tema e posição desconhecidos são erro.
    pub fn validate(&self) -> Result<()> {
        if self.theme != "dark" && self.theme != "light" {
            return Err(Error::Config(format!("theme inválido: {}", self.theme)));
        }
        if self.dock_position != "bottom" {
            return Err(Error::Config(format!(
                "dock_position inválido: {}",
                self.dock_position
            )));
        }
        if self.panel_height == 0 || self.panel_height > 128 {
            return Err(Error::Config(format!(
                "panel_height fora do intervalo: {}",
                self.panel_height
            )));
        }
        if self.shortcuts.exit.iter().any(|e| e.trim().is_empty()) {
            return Err(Error::Config(
                "shortcuts.exit com entrada vazia (remova a entrada para desligar)".to_string(),
            ));
        }
        if !matches!(
            self.accent.as_str(),
            "teal" | "purple" | "orange" | "pink" | "blue"
        ) {
            return Err(Error::Config(format!("accent inválido: {}", self.accent)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    // Testes com env precisam de lock (variáveis são globais).
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn defaults_are_valid() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn parses_partial_toml_with_defaults() {
        let cfg = Config::from_str("theme = \"light\"\n").unwrap();
        assert_eq!(cfg.theme, "light");
        assert!(cfg.animations); // padrão preservado
        assert_eq!(cfg.panel_height, 32);
        // Bloqueio: padrão Super+L + travar após 5 min parado.
        assert_eq!(cfg.shortcuts.lock, "Super+L");
        assert_eq!(cfg.lock.idle_timeout_seconds, 300);
        cfg.validate().unwrap();
    }

    #[test]
    fn parses_lock_section() {
        let cfg = Config::from_str(
            "[shortcuts]\nlock = \"Ctrl+Alt+L\"\n[lock]\nidle_timeout_seconds = 0\n",
        )
        .unwrap();
        assert_eq!(cfg.shortcuts.lock, "Ctrl+Alt+L");
        assert_eq!(cfg.lock.idle_timeout_seconds, 0);
        cfg.validate().unwrap();
    }

    #[test]
    fn invalid_toml_is_an_error() {
        assert!(Config::from_str("theme = [").is_err());
    }

    #[test]
    fn invalid_theme_is_an_error() {
        let cfg = Config {
            theme: "rosa".to_string(),
            ..Default::default()
        };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let p = Path::new("/definitivamente/inexistente/polvo-config.toml");
        assert!(matches!(Config::from_file(p), Err(Error::Io(_))));
    }

    #[test]
    fn favorites_roundtrip_via_file() {
        let dir = std::env::temp_dir().join(format!("polvo-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let cfg = Config {
            favorites: vec!["foot".to_string(), "org.gnome.Epiphany".to_string()],
            ..Default::default()
        };
        cfg.save_to(&path).unwrap();
        let back = Config::from_file(&path).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(back.favorites.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_path_uses_xdg_config_home() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("XDG_CONFIG_HOME", "/tmp/xdg-test-polvo");
        let p = config_path().unwrap();
        assert_eq!(p, Path::new("/tmp/xdg-test-polvo/polvo/config.toml"));
        std::env::remove_var("XDG_CONFIG_HOME");
    }

    #[test]
    fn favorites_default_is_empty() {
        assert!(Config::default().favorites.is_empty());
        let cfg = Config::from_str("theme = \"dark\"\n").unwrap();
        assert!(cfg.favorites.is_empty());
    }

    #[test]
    fn new_fields_have_defaults_and_validate() {
        let cfg = Config::from_str("").unwrap();
        assert!(!cfg.show_seconds);
        assert_eq!(cfg.accent, "blue");
        cfg.validate().unwrap();
        let cfg = Config::from_str("show_seconds = true\naccent = \"purple\"\n").unwrap();
        assert!(cfg.show_seconds);
        assert_eq!(cfg.accent, "purple");
        cfg.validate().unwrap();
    }

    #[test]
    fn invalid_accent_is_an_error() {
        let cfg = Config {
            accent: "rosa".to_string(),
            ..Config::default()
        };
        assert!(cfg.validate().is_err());
        // Campo antigo removido (dock_size) é ignorado, não erro:
        // config de versão anterior continua carregando.
        assert!(Config::from_str(
            "dock_size = 48
"
        )
        .is_ok());
    }

    #[test]
    fn shortcuts_have_gnome_defaults_and_parse_from_toml() {
        let cfg = Config::from_str("").unwrap();
        assert_eq!(cfg.shortcuts.switch_window, "Alt+Tab");
        assert_eq!(cfg.shortcuts.close_window, "Alt+F4");
        assert_eq!(cfg.shortcuts.exit.len(), 2);
        cfg.validate().unwrap();
        let cfg =
            Config::from_str("[shortcuts]\nswitch_window = \"Super+Tab\"\nclose_window = \"\"\n")
                .unwrap();
        assert_eq!(cfg.shortcuts.switch_window, "Super+Tab");
        assert_eq!(cfg.shortcuts.close_window, "");
        // Os demais padrões continuam.
        assert_eq!(cfg.shortcuts.snap_left, "Super+Left");
        assert_eq!(cfg.shortcuts.move_window_prefix, "Super+Shift");
        assert!(cfg.shortcuts.overview_tap);
        cfg.validate().unwrap();
        let cfg = Config::from_str("[shortcuts]\noverview_tap = false\n").unwrap();
        assert!(!cfg.shortcuts.overview_tap);
        // Roundtrip pela serialização preserva a seção.
        let text = toml::to_string(&cfg).unwrap();
        let back = Config::from_str(&text).unwrap();
        assert_eq!(back, cfg);
    }
}
