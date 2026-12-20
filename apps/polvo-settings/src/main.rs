//! `polvo-settings` — aplicativo de configurações (Fase 6).
//!
//! CLI real: lê e escreve o `config.toml` (polvo-config) e executa
//! ações de sistema (polvo-system / polvo-session). Sem interface
//! gráfica aqui — a UI do shell (configurações rápidas) é o outro
//! lado; este binário é o lado scriptável, com os mesmos efeitos.
//!
//! Códigos de saída: 0 ok, 1 erro de execução (valor inválido,
//! serviço indisponível), 2 erro de uso (comando desconhecido,
//! argumentos errados).

use polvo_apps::Catalog;
use polvo_config::Config;
use polvo_session::LogindSession;
use polvo_system::audio::{Audio, AudioBackend};
use polvo_system::bluetooth::BlueZ;
use polvo_system::brightness;
use polvo_system::dbus::SystemBus;
use polvo_system::network::NetworkManager;
use polvo_system::power::Power;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&args));
}

fn usage() -> &'static str {
    "polvo-settings — configurações do Polvo Desktop\n\
     \n\
     Uso: polvo-settings <comando> [args]\n\
     \n\
     show                          mostra a config e o estado do sistema\n\
     status                        resumo de uma linha do estado do sistema\n\
     set theme dark|light          tema escuro/claro\n\
     set accent teal|purple|orange|blue\n\
     set animations on|off\n\
     set panel-height <px>         1–128\n\
     set dock-size <px>            32–128\n\
     set show-seconds on|off\n\
     favorites list                lista os favoritos do dock\n\
     favorites add <id>            adiciona um app (.desktop) aos favoritos\n\
     favorites remove <id>         remove um favorito\n\
     wifi on|off                   liga/desliga o Wi-Fi (NetworkManager)\n\
     bluetooth on|off              liga/desliga o Bluetooth (BlueZ)\n\
     volume <0-100>                volume do sink padrão (PipeWire)\n\
     mute on|off                   mudo do sink padrão\n\
     power-profile balanced|power-saver|performance\n\
     brightness <0-100>            brilho da tela (sysfs, quando há backlight)\n\
     lock                          bloqueia a sessão (logind)\n\
     logout                        sai do Niri (logout)"
}

fn run(args: &[String]) -> i32 {
    if args.is_empty() || args[0] == "help" || args[0] == "--help" || args[0] == "-h" {
        println!("{}", usage());
        return 0;
    }
    match args[0].as_str() {
        "show" => cmd_show(),
        "status" => cmd_status(),
        "set" => cmd_set(&args[1..]),
        "favorites" => cmd_favorites(&args[1..]),
        "wifi" => cmd_wifi(&args[1..]),
        "bluetooth" => cmd_bluetooth(&args[1..]),
        "volume" => cmd_volume(&args[1..]),
        "mute" => cmd_mute(&args[1..]),
        "power-profile" => cmd_power_profile(&args[1..]),
        "brightness" => cmd_brightness(&args[1..]),
        "lock" => cmd_lock(),
        "logout" => cmd_logout(),
        other => {
            eprintln!(
                "polvo-settings: comando desconhecido '{other}'\n{}",
                usage()
            );
            2
        }
    }
}

/// Carrega a config (ou o padrão). TOML inválido é erro, nunca
/// padrão silencioso.
fn load_config() -> Result<Config, i32> {
    Config::load_or_default().map_err(|e| {
        eprintln!("polvo-settings: não leu a configuração: {e}");
        1
    })
}

fn save_config(cfg: &Config) -> i32 {
    match cfg.save() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("polvo-settings: não salvou a configuração: {e}");
            1
        }
    }
}

/// "on"/"off" (e sinônimos) → bool.
fn parse_on_off(s: &str) -> Option<bool> {
    match s {
        "on" | "true" | "1" | "ligado" | "sim" => Some(true),
        "off" | "false" | "0" | "desligado" | "não" | "nao" => Some(false),
        _ => None,
    }
}

/// "0"–"100" → 0.0–1.0.
fn parse_percent(s: &str) -> Option<f32> {
    s.parse::<f32>()
        .ok()
        .filter(|v| (0.0..=100.0).contains(v))
        .map(|v| v / 100.0)
}

fn need_args(args: &[String], n: usize, what: &str) -> Result<(), i32> {
    if args.len() < n {
        eprintln!("polvo-settings: faltam argumentos: {what}\n{}", usage());
        return Err(2);
    }
    Ok(())
}

fn cmd_show() -> i32 {
    let cfg = match load_config() {
        Ok(c) => c,
        Err(code) => return code,
    };
    println!("tema: {}", cfg.theme);
    println!("destaque: {}", cfg.accent);
    println!("animações: {}", if cfg.animations { "sim" } else { "não" });
    println!("altura do painel: {}px", cfg.panel_height);
    println!("tamanho do dock: {}px", cfg.dock_size);
    println!(
        "segundos no relógio: {}",
        if cfg.show_seconds { "sim" } else { "não" }
    );
    if cfg.favorites.is_empty() {
        println!("favoritos: (nenhum)");
    } else {
        println!("favoritos: {}", cfg.favorites.join(", "));
    }
    println!("---");
    println!("rede: {}", network_summary());
    println!("bluetooth: {}", bluetooth_summary());
    println!("áudio: {}", audio_summary());
    println!("bateria: {}", battery_summary());
    println!("brilho: {}", brightness_summary());
    println!("perfil de energia: {}", profile_summary());
    0
}

fn cmd_status() -> i32 {
    println!(
        "rede={} bluetooth={} áudio={} bateria={} brilho={} perfil={}",
        network_summary(),
        bluetooth_summary(),
        audio_summary(),
        battery_summary(),
        brightness_summary(),
        profile_summary()
    );
    0
}

fn system_bus() -> Result<SystemBus, i32> {
    SystemBus::system().map_err(|e| {
        eprintln!("polvo-settings: sem barramento do sistema: {e}");
        1
    })
}

fn network_summary() -> String {
    match system_bus() {
        Ok(bus) => {
            let snap = NetworkManager::new(bus).snapshot();
            if !snap.available {
                return "indisponível".to_string();
            }
            if !snap.wifi_enabled {
                return "Wi-Fi desligado".to_string();
            }
            match snap.active_ssid {
                Some(ssid) => format!("{} · {ssid}", snap.state.text()),
                None => snap.state.text().to_string(),
            }
        }
        Err(_) => "indisponível".to_string(),
    }
}

fn bluetooth_summary() -> String {
    match system_bus() {
        Ok(bus) => {
            let snap = BlueZ::new(bus).snapshot();
            if !snap.available {
                return "indisponível".to_string();
            }
            if snap.powered {
                format!("ligado · {} dispositivo(s)", snap.devices.len())
            } else {
                "desligado".to_string()
            }
        }
        Err(_) => "indisponível".to_string(),
    }
}

fn audio_summary() -> String {
    let snap = Audio::snapshot();
    match snap.backend {
        AudioBackend::None => "indisponível".to_string(),
        AudioBackend::Pulse => "PulseAudio (sem controle)".to_string(),
        AudioBackend::PipeWire => match snap.default_volume() {
            Some(v) => format!("{:.0}%", v * 100.0),
            None => "sem sink".to_string(),
        },
    }
}

fn battery_summary() -> String {
    match system_bus() {
        Ok(bus) => {
            let snap = Power::new(bus).snapshot();
            if !snap.available {
                return "indisponível".to_string();
            }
            match snap.battery {
                Some(b) => format!("{:.0}% · {}", b.percentage, b.state.text()),
                None => "sem bateria".to_string(),
            }
        }
        Err(_) => "indisponível".to_string(),
    }
}

fn brightness_summary() -> String {
    let snap = brightness::snapshot();
    match snap.level {
        Some(l) => format!("{:.0}%", l * 100.0),
        None => "indisponível".to_string(),
    }
}

fn profile_summary() -> String {
    match system_bus() {
        Ok(bus) => Power::new(bus)
            .snapshot()
            .profile
            .unwrap_or_else(|| "indisponível".to_string()),
        Err(_) => "indisponível".to_string(),
    }
}

fn cmd_set(args: &[String]) -> i32 {
    if let Err(code) = need_args(args, 2, "set <chave> <valor>") {
        return code;
    }
    let mut cfg = match load_config() {
        Ok(c) => c,
        Err(code) => return code,
    };
    let (key, value) = (args[0].as_str(), args[1].as_str());
    let applied = match key {
        "theme" => {
            if value != "dark" && value != "light" {
                eprintln!("polvo-settings: tema inválido '{value}' (dark|light)");
                return 1;
            }
            cfg.theme = value.to_string();
            true
        }
        "accent" => {
            if !matches!(value, "teal" | "purple" | "orange" | "blue") {
                eprintln!("polvo-settings: destaque inválido '{value}'");
                return 1;
            }
            cfg.accent = value.to_string();
            true
        }
        "animations" => match parse_on_off(value) {
            Some(v) => {
                cfg.animations = v;
                true
            }
            None => {
                eprintln!("polvo-settings: valor inválido '{value}' (on|off)");
                return 1;
            }
        },
        "panel-height" => match value.parse::<u32>() {
            Ok(v) => {
                cfg.panel_height = v;
                true
            }
            Err(_) => {
                eprintln!("polvo-settings: altura inválida '{value}'");
                return 1;
            }
        },
        "dock-size" => match value.parse::<u32>() {
            Ok(v) => {
                cfg.dock_size = v;
                true
            }
            Err(_) => {
                eprintln!("polvo-settings: tamanho inválido '{value}'");
                return 1;
            }
        },
        "show-seconds" => match parse_on_off(value) {
            Some(v) => {
                cfg.show_seconds = v;
                true
            }
            None => {
                eprintln!("polvo-settings: valor inválido '{value}' (on|off)");
                return 1;
            }
        },
        other => {
            eprintln!("polvo-settings: chave desconhecida '{other}'\n{}", usage());
            return 2;
        }
    };
    if !applied {
        return 1;
    }
    if let Err(e) = cfg.validate() {
        eprintln!("polvo-settings: configuração inválida: {e}");
        return 1;
    }
    let code = save_config(&cfg);
    if code == 0 {
        println!("{key} = {value}");
        if matches!(key, "panel-height" | "dock-size") {
            println!("(aplica ao reiniciar o shell)");
        }
    }
    code
}

fn cmd_favorites(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("polvo-settings: favorites list|add|remove\n{}", usage());
        return 2;
    }
    match args[0].as_str() {
        "list" => {
            let cfg = match load_config() {
                Ok(c) => c,
                Err(code) => return code,
            };
            if cfg.favorites.is_empty() {
                println!("(nenhum favorito)");
            } else {
                for id in &cfg.favorites {
                    println!("{id}");
                }
            }
            0
        }
        "add" | "remove" => {
            if let Err(code) = need_args(args, 2, "favorites add|remove <id>") {
                return code;
            }
            let id = args[1].clone();
            let mut cfg = match load_config() {
                Ok(c) => c,
                Err(code) => return code,
            };
            if args[0] == "add" {
                let catalog = Catalog::scan();
                if catalog.get(&id).is_none() {
                    eprintln!("polvo-settings: app '{id}' não encontrado no catálogo");
                    return 1;
                }
                if cfg.favorites.contains(&id) {
                    println!("'{id}' já é favorito");
                    return 0;
                }
                cfg.favorites.push(id.clone());
                let code = save_config(&cfg);
                if code == 0 {
                    println!("favorito adicionado: {id}");
                }
                code
            } else {
                if !cfg.favorites.contains(&id) {
                    eprintln!("polvo-settings: '{id}' não é favorito");
                    return 1;
                }
                cfg.favorites.retain(|f| f != &id);
                let code = save_config(&cfg);
                if code == 0 {
                    println!("favorito removido: {id}");
                }
                code
            }
        }
        other => {
            eprintln!(
                "polvo-settings: favorites {other} desconhecido\n{}",
                usage()
            );
            2
        }
    }
}

fn cmd_wifi(args: &[String]) -> i32 {
    let Some(on) = args.first().and_then(|s| parse_on_off(s)) else {
        eprintln!("polvo-settings: wifi on|off\n{}", usage());
        return 2;
    };
    let bus = match system_bus() {
        Ok(b) => b,
        Err(code) => return code,
    };
    match NetworkManager::new(bus).set_wireless_enabled(on) {
        Ok(()) => {
            println!("Wi-Fi {}", if on { "ligado" } else { "desligado" });
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: Wi-Fi falhou: {e}");
            1
        }
    }
}

fn cmd_bluetooth(args: &[String]) -> i32 {
    let Some(on) = args.first().and_then(|s| parse_on_off(s)) else {
        eprintln!("polvo-settings: bluetooth on|off\n{}", usage());
        return 2;
    };
    let bus = match system_bus() {
        Ok(b) => b,
        Err(code) => return code,
    };
    match BlueZ::new(bus).set_powered(on) {
        Ok(()) => {
            println!("Bluetooth {}", if on { "ligado" } else { "desligado" });
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: Bluetooth falhou: {e}");
            1
        }
    }
}

fn cmd_volume(args: &[String]) -> i32 {
    let Some(level) = args.first().and_then(|s| parse_percent(s)) else {
        eprintln!("polvo-settings: volume <0-100>\n{}", usage());
        return 2;
    };
    let Some(sink) = Audio::snapshot().default_sink else {
        eprintln!("polvo-settings: sem sink de áudio");
        return 1;
    };
    match Audio::set_volume(&sink, level) {
        Ok(()) => {
            println!("volume {:.0}%", level * 100.0);
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: volume falhou: {e}");
            1
        }
    }
}

fn cmd_mute(args: &[String]) -> i32 {
    let Some(muted) = args.first().and_then(|s| parse_on_off(s)) else {
        eprintln!("polvo-settings: mute on|off\n{}", usage());
        return 2;
    };
    let Some(sink) = Audio::snapshot().default_sink else {
        eprintln!("polvo-settings: sem sink de áudio");
        return 1;
    };
    match Audio::set_mute(&sink, muted) {
        Ok(()) => {
            println!("som {}", if muted { "mudo" } else { "ligado" });
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: mudo falhou: {e}");
            1
        }
    }
}

fn cmd_power_profile(args: &[String]) -> i32 {
    let Some(profile) = args.first().map(|s| s.as_str()) else {
        eprintln!(
            "polvo-settings: power-profile balanced|power-saver|performance\n{}",
            usage()
        );
        return 2;
    };
    if !matches!(profile, "balanced" | "power-saver" | "performance") {
        eprintln!("polvo-settings: perfil inválido '{profile}'");
        return 1;
    }
    let bus = match system_bus() {
        Ok(b) => b,
        Err(code) => return code,
    };
    match Power::new(bus).set_profile(profile) {
        Ok(()) => {
            println!("perfil de energia: {profile}");
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: perfil de energia falhou: {e}");
            1
        }
    }
}

fn cmd_brightness(args: &[String]) -> i32 {
    let Some(level) = args.first().and_then(|s| parse_percent(s)) else {
        eprintln!("polvo-settings: brightness <0-100>\n{}", usage());
        return 2;
    };
    match brightness::set_level(level) {
        Ok(()) => {
            println!("brilho {:.0}%", level * 100.0);
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: brilho falhou: {e}");
            1
        }
    }
}

fn cmd_lock() -> i32 {
    match LogindSession::current().and_then(|s| s.lock()) {
        Ok(()) => {
            println!("sessão bloqueada");
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: não foi possível bloquear: {e}");
            1
        }
    }
}

fn cmd_logout() -> i32 {
    match polvo_ipc::send_action(&polvo_ipc::Action::Quit {
        skip_confirmation: false,
    }) {
        Ok(()) => {
            println!("logout pedido ao Niri");
            0
        }
        Err(e) => {
            eprintln!("polvo-settings: não foi possível sair: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Testes com env precisam de lock (variáveis são globais).
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Isola HOME e XDG_CONFIG_HOME num tempdir e devolve o dir.
    /// O chamador segura o ENV_LOCK e restaura as variáveis.
    fn temp_home() -> (std::path::PathBuf, Option<String>, Option<String>) {
        let dir = std::env::temp_dir().join(format!("polvo-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old_home = std::env::var("HOME").ok();
        let old_xdg = std::env::var("XDG_CONFIG_HOME").ok();
        std::env::set_var("HOME", &dir);
        std::env::set_var("XDG_CONFIG_HOME", dir.join(".config"));
        (dir, old_home, old_xdg)
    }

    fn restore_home(old_home: Option<String>, old_xdg: Option<String>) {
        match old_home {
            Some(h) => std::env::set_var("HOME", h),
            None => std::env::remove_var("HOME"),
        }
        match old_xdg {
            Some(x) => std::env::set_var("XDG_CONFIG_HOME", x),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
    }

    #[test]
    fn parse_helpers() {
        assert_eq!(parse_on_off("on"), Some(true));
        assert_eq!(parse_on_off("off"), Some(false));
        assert_eq!(parse_on_off("ligado"), Some(true));
        assert_eq!(parse_on_off("desligado"), Some(false));
        assert_eq!(parse_on_off("talvez"), None);
        assert_eq!(parse_percent("0"), Some(0.0));
        assert_eq!(parse_percent("50"), Some(0.5));
        assert_eq!(parse_percent("100"), Some(1.0));
        assert_eq!(parse_percent("101"), None);
        assert_eq!(parse_percent("-1"), None);
        assert_eq!(parse_percent("abc"), None);
    }

    #[test]
    fn no_args_prints_usage() {
        assert_eq!(run(&[]), 0);
        assert_eq!(run(&args(&["--help"])), 0);
        assert_eq!(run(&args(&["comando-inexistente"])), 2);
    }

    #[test]
    fn set_theme_persists_in_temp_home() {
        let _guard = ENV_LOCK.lock().unwrap();
        let (dir, old_home, old_xdg) = temp_home();
        assert_eq!(run(&args(&["set", "theme", "light"])), 0);
        let saved = std::fs::read_to_string(dir.join(".config/polvo/config.toml")).unwrap();
        assert!(saved.contains("theme = \"light\""));
        assert_eq!(run(&args(&["set", "theme", "rosa"])), 1);
        assert_eq!(run(&args(&["set", "dock-size", "16"])), 1);
        assert_eq!(run(&args(&["set", "dock-size", "48"])), 0);
        assert_eq!(run(&args(&["set", "accent", "purple"])), 0);
        assert_eq!(run(&args(&["set", "chave-inexistente", "x"])), 2);
        assert_eq!(run(&args(&["show"])), 0);
        assert_eq!(run(&args(&["status"])), 0);
        restore_home(old_home, old_xdg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn favorites_add_requires_real_app() {
        let _guard = ENV_LOCK.lock().unwrap();
        let (dir, old_home, old_xdg) = temp_home();
        // App de teste no ~/.local/share/applications do temp HOME.
        let apps = dir.join(".local/share/applications");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(
            apps.join("app-teste.desktop"),
            "[Desktop Entry]\nName=App Teste\nExec=/bin/true\nType=Application\n",
        )
        .unwrap();
        assert_eq!(run(&args(&["favorites", "add", "inexistente-xyz"])), 1);
        assert_eq!(run(&args(&["favorites", "add", "app-teste"])), 0);
        assert_eq!(run(&args(&["favorites", "add", "app-teste"])), 0); // idempotente
        assert_eq!(run(&args(&["favorites", "list"])), 0);
        assert_eq!(run(&args(&["favorites", "remove", "app-teste"])), 0);
        assert_eq!(run(&args(&["favorites", "remove", "app-teste"])), 1);
        let cfg = Config::load_or_default().unwrap();
        assert!(cfg.favorites.is_empty());
        restore_home(old_home, old_xdg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn system_actions_fail_cleanly_without_services() {
        let _guard = ENV_LOCK.lock().unwrap();
        let (dir, old_home, old_xdg) = temp_home();
        // Sem barramento do sistema, sem PipeWire e sem Niri aqui:
        // todas as ações falham com exit 1 (nunca 0 falso).
        assert_eq!(run(&args(&["wifi", "off"])), 1);
        assert_eq!(run(&args(&["bluetooth", "off"])), 1);
        assert_eq!(run(&args(&["volume", "50"])), 1);
        assert_eq!(run(&args(&["mute", "on"])), 1);
        assert_eq!(run(&args(&["power-profile", "balanced"])), 1);
        assert_eq!(run(&args(&["brightness", "50"])), 1);
        assert_eq!(run(&args(&["lock"])), 1);
        assert_eq!(run(&args(&["logout"])), 1);
        // Uso errado é 2, não 1.
        assert_eq!(run(&args(&["wifi"])), 2);
        assert_eq!(run(&args(&["volume", "200"])), 2);
        assert_eq!(run(&args(&["power-profile", "turbo"])), 1);
        restore_home(old_home, old_xdg);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
