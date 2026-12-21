//! Janela de Configurações (mockup SettingsApp, etapa
//! visual 2): `xdg_toplevel` 1000×560 desenhado por
//! software com a cena pura do shell (`settings_ui`). A
//! barra de título é SSD do compositor; aqui vai só o
//! conteúdo. Aparência grava no `config.toml` (o shell
//! recarrega ao vivo); Wi-Fi/Bluetooth/Som/Energia agem nos
//! serviços reais; sem serviço, a linha diz "Indisponível".

use polvo_config::Config;
use polvo_renderer::Renderer as _;
use polvo_renderer_software::SoftwareRenderer;
use polvo_shell::icons::GlyphCache;
use polvo_shell::metrics;
use polvo_shell::settings_ui::{
    hit_test, scene, SettingsHit, SettingsPage, SettingsRow, SettingsState,
};
use polvo_system::audio::{Audio, AudioBackend};
use polvo_system::bluetooth::BlueZ;
use polvo_system::brightness;
use polvo_system::dbus::SystemBus;
use polvo_system::network::NetworkManager;
use polvo_system::power::Power;
use polvo_wayland::{Client, InputEvent};

const BTN_LEFT: u32 = 0x110;

pub fn run_gui() -> i32 {
    let mut config = match Config::load_or_default() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("polvo-settings: não leu a configuração: {e}");
            return 1;
        }
    };
    let mut client = match Client::connect() {
        Ok(client) => client,
        Err(e) => {
            eprintln!("polvo-settings: sem sessão Wayland ({e})");
            return 1;
        }
    };
    if let Err(e) = client.create_toplevel("Configurações", "polvo-settings") {
        eprintln!("polvo-settings: não criou a janela ({e})");
        return 1;
    }
    let scale = client.effective_scale();
    let (mut width, mut height) = (metrics::SETTINGS_W, metrics::SETTINGS_H);
    if let Some((w, h)) = client.toplevel_size() {
        width = w.max(640);
        height = h.max(420);
    }
    let mut renderer = match SoftwareRenderer::new(
        (width as f32 * scale).round() as u32,
        (height as f32 * scale).round() as u32,
    ) {
        Some(renderer) => renderer,
        None => {
            eprintln!("polvo-settings: sem renderizador");
            return 1;
        }
    };
    renderer.set_scale_factor(scale);
    let mut glyphs = GlyphCache::new();
    let mut state = SettingsState {
        page: SettingsPage::Appearance,
        dark_mode: config.theme == "dark",
        accent: config.accent.clone(),
        animations: config.animations,
        show_seconds: config.show_seconds,
        rows: Vec::new(),
        status: None,
    };
    refresh_rows(&mut state, &config);
    let mut dirty = true;
    let mut pointer = (0.0f64, 0.0f64);
    loop {
        if dirty {
            let scene = scene(&state, width, height, false, &mut renderer, &mut glyphs);
            if renderer.draw(&scene).is_ok() {
                let (w, h) = renderer.size();
                let pixels = renderer.pixels().to_vec();
                if let Err(e) = client.present_shm(w, h, &pixels) {
                    eprintln!("polvo-settings: não apresentou o quadro ({e})");
                    return 1;
                }
            }
            dirty = false;
        }
        if client.toplevel_closed() {
            break;
        }
        // Espera entrada (poll no socket Wayland).
        let guard = client.prepare_read();
        if guard.is_some() {
            use std::os::fd::AsRawFd;
            let mut pfd = libc::pollfd {
                fd: client.poll_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, 1000) };
            if ready > 0 {
                if let Some(guard) = guard {
                    if Client::read_events(guard).is_err() {
                        break;
                    }
                }
            }
        }
        if client.dispatch_pending().is_err() {
            break;
        }
        if let Some((w, h)) = client.toplevel_size() {
            let (w, h) = (w.max(640), h.max(420));
            if (w, h) != (width, height) {
                width = w;
                height = h;
                let _ = renderer.resize(
                    (width as f32 * scale).round() as u32,
                    (height as f32 * scale).round() as u32,
                );
                dirty = true;
            }
        }
        for event in client.take_input_events() {
            match event {
                InputEvent::PointerEnter { x, y } | InputEvent::PointerMotion { x, y } => {
                    pointer = (x, y);
                }
                InputEvent::PointerButton { button, pressed } if pressed && button == BTN_LEFT => {
                    let hit = hit_test(
                        &state,
                        pointer.0 as i32,
                        pointer.1 as i32,
                        width,
                        height,
                        false,
                    );
                    if apply_hit(hit, &mut state, &mut config) {
                        dirty = true;
                    }
                }
                InputEvent::Key { key, pressed, .. } if pressed && key == 1 => {
                    // Esc fecha a janela.
                    client.close_toplevel();
                    return 0;
                }
                _ => {}
            }
        }
    }
    client.close_toplevel();
    0
}

/// Linhas reais da página atual (fora de Aparência).
fn refresh_rows(state: &mut SettingsState, config: &Config) {
    state.rows = match state.page {
        SettingsPage::Appearance => Vec::new(),
        SettingsPage::Wifi => {
            let snap = SystemBus::system()
                .map(NetworkManager::new)
                .map(|nm| nm.snapshot())
                .unwrap_or_else(|_| polvo_system::network::NetworkSnapshot::unavailable());
            if !snap.available {
                vec![SettingsRow::plain(
                    "Wi-Fi",
                    "NetworkManager indisponível nesta sessão",
                )]
            } else {
                let mut rows = vec![SettingsRow::switch(
                    "Wi-Fi",
                    if snap.wifi_enabled {
                        "Ligado"
                    } else {
                        "Desligado"
                    },
                    snap.wifi_enabled,
                    "wifi",
                )];
                if let Some(ssid) = &snap.active_ssid {
                    rows.push(SettingsRow::value("Rede atual", "Conectado", ssid));
                }
                for net in snap.networks.iter().take(4) {
                    rows.push(SettingsRow::value(
                        &net.ssid,
                        if net.secured { "Protegida" } else { "Aberta" },
                        &format!("{}%", net.strength),
                    ));
                }
                rows
            }
        }
        SettingsPage::Bluetooth => {
            let snap = SystemBus::system()
                .map(BlueZ::new)
                .map(|bt| bt.snapshot())
                .unwrap_or_else(|_| polvo_system::bluetooth::BluetoothSnapshot::unavailable());
            if !snap.available {
                vec![SettingsRow::plain(
                    "Bluetooth",
                    "BlueZ indisponível nesta sessão",
                )]
            } else {
                let mut rows = vec![SettingsRow::switch(
                    "Bluetooth",
                    if snap.powered { "Ligado" } else { "Desligado" },
                    snap.powered,
                    "bluetooth",
                )];
                for device in snap.devices.iter().take(4) {
                    rows.push(SettingsRow::value(
                        device.name.as_deref().unwrap_or(&device.address),
                        if device.connected {
                            "Conectado"
                        } else {
                            "Pareado"
                        },
                        "",
                    ));
                }
                rows
            }
        }
        SettingsPage::Wallpaper => vec![
            SettingsRow::value(
                "Papel de parede",
                "Gradiente do tema (160°)",
                if config.theme == "dark" {
                    "Escuro"
                } else {
                    "Claro"
                },
            ),
            SettingsRow::plain("Imagem própria", "Ainda não suportado nesta versão"),
        ],
        SettingsPage::Sound => {
            let snap = Audio::snapshot();
            match snap.backend {
                AudioBackend::PipeWire => {
                    let volume = snap
                        .default_volume()
                        .map(|v| format!("{:.0}%", v * 100.0))
                        .unwrap_or_else(|| "—".to_string());
                    let muted = snap
                        .default_sink
                        .as_ref()
                        .and_then(|name| snap.sinks.iter().find(|s| &s.name == name))
                        .and_then(|s| s.muted)
                        .unwrap_or(false);
                    vec![
                        SettingsRow::value("Volume", "Saída padrão (PipeWire)", &volume),
                        SettingsRow::switch("Mudo", "Silencia a saída padrão", muted, "mute"),
                    ]
                }
                _ => vec![SettingsRow::plain(
                    "Som",
                    "PipeWire indisponível nesta sessão",
                )],
            }
        }
        SettingsPage::Power => {
            let snap = SystemBus::system()
                .map(Power::new)
                .map(|p| p.snapshot())
                .unwrap_or_else(|_| polvo_system::power::PowerSnapshot::unavailable());
            let mut rows = Vec::new();
            if let Some(battery) = &snap.battery {
                rows.push(SettingsRow::value(
                    "Bateria",
                    battery.state.text(),
                    &format!("{:.0}%", battery.percentage),
                ));
            } else {
                rows.push(SettingsRow::plain("Bateria", "Sem bateria detectada"));
            }
            match &snap.profile {
                Some(profile) => rows.push(SettingsRow::switch(
                    "Perfil de energia",
                    "Clique para alternar",
                    profile != "balanced",
                    "power-profile",
                )),
                None => rows.push(SettingsRow::plain(
                    "Perfil de energia",
                    "power-profiles-daemon indisponível",
                )),
            }
            let bright = brightness::snapshot();
            if bright.available {
                if let Some(level) = bright.level {
                    rows.push(SettingsRow::value(
                        "Brilho",
                        "Tela interna",
                        &format!("{:.0}%", level * 100.0),
                    ));
                }
            }
            rows
        }
        SettingsPage::Keyboard => {
            let layout = std::env::var("XKB_DEFAULT_LAYOUT")
                .unwrap_or_else(|_| "Padrão do sistema".to_string());
            vec![
                SettingsRow::value("Layout", "Teclado da sessão", &layout),
                SettingsRow::plain("Atalhos", "Configuráveis no config.toml ([shortcuts])"),
            ]
        }
        SettingsPage::Mouse => vec![SettingsRow::plain(
            "Mouse e touchpad",
            "Padrão do sistema nesta versão",
        )],
        SettingsPage::Windows => vec![
            SettingsRow::switch(
                "Animações",
                "Transições curtas da interface",
                config.animations,
                "animations",
            ),
            SettingsRow::value(
                "Altura do painel",
                "Vale no próximo início do shell",
                &format!("{} px", config.panel_height),
            ),
        ],
        SettingsPage::About => vec![
            SettingsRow::value(
                "Polvo Desktop",
                "Shell + compositor próprio",
                polvo_core::VERSION,
            ),
            SettingsRow::value(
                "Tema",
                "Modo atual",
                if config.theme == "dark" {
                    "Escuro"
                } else {
                    "Claro"
                },
            ),
        ],
    };
}

fn save(state: &mut SettingsState, config: &Config) {
    match config.save() {
        Ok(()) => state.status = None,
        Err(e) => state.status = Some(format!("Não salvou a configuração ({e})")),
    }
}

/// Aplica o clique; `true` se precisa redesenhar.
fn apply_hit(hit: SettingsHit, state: &mut SettingsState, config: &mut Config) -> bool {
    match hit {
        SettingsHit::Page(page) => {
            state.page = page;
            state.status = None;
            refresh_rows(state, config);
            true
        }
        SettingsHit::DarkMode(dark) => {
            config.theme = if dark { "dark" } else { "light" }.to_string();
            state.dark_mode = dark;
            save(state, config);
            true
        }
        SettingsHit::Accent(name) => {
            config.accent = name.to_string();
            state.accent = name.to_string();
            save(state, config);
            true
        }
        SettingsHit::ToggleAnimations => {
            config.animations = !config.animations;
            state.animations = config.animations;
            save(state, config);
            true
        }
        SettingsHit::ToggleSeconds => {
            config.show_seconds = !config.show_seconds;
            state.show_seconds = config.show_seconds;
            save(state, config);
            true
        }
        SettingsHit::Row(id) => {
            apply_row(id, state, config);
            refresh_rows(state, config);
            true
        }
        SettingsHit::None => false,
    }
}

fn apply_row(id: &str, state: &mut SettingsState, config: &mut Config) {
    match id {
        "wifi" => {
            let snap = SystemBus::system()
                .map(NetworkManager::new)
                .map(|nm| nm.snapshot())
                .unwrap_or_else(|_| polvo_system::network::NetworkSnapshot::unavailable());
            let target = !snap.wifi_enabled;
            let result = SystemBus::system()
                .map(NetworkManager::new)
                .and_then(|nm| nm.set_wireless_enabled(target));
            state.status = match result {
                Ok(()) => None,
                Err(e) => Some(format!("Wi-Fi: falhou ({e})")),
            };
        }
        "bluetooth" => {
            let snap = SystemBus::system()
                .map(BlueZ::new)
                .map(|bt| bt.snapshot())
                .unwrap_or_else(|_| polvo_system::bluetooth::BluetoothSnapshot::unavailable());
            let target = !snap.powered;
            let result = SystemBus::system()
                .map(BlueZ::new)
                .and_then(|bt| bt.set_powered(target));
            state.status = match result {
                Ok(()) => None,
                Err(e) => Some(format!("Bluetooth: falhou ({e})")),
            };
        }
        "mute" => {
            let snap = Audio::snapshot();
            if let Some(name) = &snap.default_sink {
                let muted = snap
                    .sinks
                    .iter()
                    .find(|s| &s.name == name)
                    .and_then(|s| s.muted)
                    .unwrap_or(false);
                state.status = match Audio::set_mute(name, !muted) {
                    Ok(()) => None,
                    Err(e) => Some(format!("Som: falhou ({e})")),
                };
            }
        }
        "power-profile" => {
            let snap = SystemBus::system()
                .map(Power::new)
                .map(|p| p.snapshot())
                .unwrap_or_else(|_| polvo_system::power::PowerSnapshot::unavailable());
            let next = polvo_shell::quick_settings::next_power_profile(snap.profile.as_deref());
            let result = SystemBus::system()
                .map(Power::new)
                .and_then(|p| p.set_profile(next));
            state.status = match result {
                Ok(()) => Some(format!("Perfil de energia: {next}")),
                Err(e) => Some(format!("Perfil de energia: falhou ({e})")),
            };
        }
        "animations" => {
            config.animations = !config.animations;
            state.animations = config.animations;
            save(state, config);
        }
        _ => {}
    }
}
