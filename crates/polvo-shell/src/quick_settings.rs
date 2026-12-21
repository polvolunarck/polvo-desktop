//! Configurações rápidas (mockup QuickSettings, etapa
//! visual 2): popup de 380 px à direita (margem 8, topo 40,
//! raio 20), pílula de bateria + 5 botões circulares
//! (captura, configurações, bloquear, sair, desligar), sliders de
//! volume/brilho e grade 2×3 de tiles (Wi-Fi, Bluetooth,
//! Energia, Não perturbe, Tema escuro, Modo avião).
//!
//! O modelo é puro: `build_tiles`/`sliders` a partir dos
//! snapshots reais do sistema; `scene` desenha sobre fundo
//! transparente (o desktop continua visível atrás do popup);
//! `hit_test` traduz o clique na ação. A execução real fica
//! no `Shell`. Sem serviço/hardware, o tile mostra
//! "Indisponível" e não responde — nunca um toggle falso.

use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, TextStyle};
use polvo_system::audio::{AudioBackend, AudioSnapshot};
use polvo_system::bluetooth::BluetoothSnapshot;
use polvo_system::brightness::BrightnessSnapshot;
use polvo_system::network::NetworkSnapshot;
use polvo_system::power::PowerSnapshot;

use crate::icons::{Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;
use crate::widgets;

/// Ação das configurações rápidas (executada pelo `Shell`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QuickAction {
    ToggleWifi,
    ToggleBluetooth,
    ToggleMute,
    VolumeDown,
    VolumeUp,
    BrightnessDown,
    BrightnessUp,
    /// Slider clicado/arrastado: fração 0–1 do valor real.
    SetVolume(f32),
    SetBrightness(f32),
    ToggleDarkMode,
    CyclePowerProfile,
    ToggleDoNotDisturb,
    ToggleAirplaneMode,
    Screenshot,
    OpenSettings,
    Lock,
    Logout,
    PowerOff,
    OpenNotifications,
}

/// Um tile da grade 2×3.
#[derive(Debug, Clone, PartialEq)]
pub struct QuickTile {
    pub title: &'static str,
    pub state: String,
    pub glyph: Glyph,
    /// Ligado = fundo de destaque; desligado = translúcido.
    pub on: bool,
    /// `false` = sem serviço/hardware (não responde).
    pub enabled: bool,
    pub action: QuickAction,
}

/// Entrada para montar tiles/sliders (snapshots + config).
pub struct QuickSettingsInput<'a> {
    pub network: &'a NetworkSnapshot,
    pub bluetooth: &'a BluetoothSnapshot,
    pub audio: &'a AudioSnapshot,
    pub power: &'a PowerSnapshot,
    pub brightness: &'a BrightnessSnapshot,
    pub dark_mode: bool,
    pub do_not_disturb: bool,
    pub airplane_mode: bool,
    pub notification_count: usize,
}

/// Nome pt-BR do perfil de energia.
pub fn power_profile_label(profile: Option<&str>) -> &'static str {
    match profile {
        Some("balanced") => "Balanceado",
        Some("power-saver") => "Economia",
        Some("performance") => "Desempenho",
        _ => "Indisponível",
    }
}

/// Tiles na ordem do mockup, com estado real.
pub fn build_tiles(input: &QuickSettingsInput) -> Vec<QuickTile> {
    let wifi = if !input.network.available {
        QuickTile {
            title: "Wi-Fi",
            state: "Indisponível".to_string(),
            glyph: Glyph::WifiOff,
            on: false,
            enabled: false,
            action: QuickAction::ToggleWifi,
        }
    } else if input.network.wifi_enabled {
        QuickTile {
            title: "Wi-Fi",
            state: input
                .network
                .active_ssid
                .clone()
                .unwrap_or_else(|| "Ligado".to_string()),
            glyph: Glyph::Wifi,
            on: true,
            enabled: true,
            action: QuickAction::ToggleWifi,
        }
    } else {
        QuickTile {
            title: "Wi-Fi",
            state: "Desligado".to_string(),
            glyph: Glyph::WifiOff,
            on: false,
            enabled: true,
            action: QuickAction::ToggleWifi,
        }
    };
    let bluetooth = if !input.bluetooth.available {
        QuickTile {
            title: "Bluetooth",
            state: "Indisponível".to_string(),
            glyph: Glyph::Bluetooth,
            on: false,
            enabled: false,
            action: QuickAction::ToggleBluetooth,
        }
    } else if input.bluetooth.powered {
        let n = input.bluetooth.devices.len();
        QuickTile {
            title: "Bluetooth",
            state: if n == 0 {
                "Ligado".to_string()
            } else {
                format!("{n} dispositivo(s)")
            },
            glyph: Glyph::Bluetooth,
            on: true,
            enabled: true,
            action: QuickAction::ToggleBluetooth,
        }
    } else {
        QuickTile {
            title: "Bluetooth",
            state: "Desligado".to_string(),
            glyph: Glyph::Bluetooth,
            on: false,
            enabled: true,
            action: QuickAction::ToggleBluetooth,
        }
    };
    let profile = input.power.profile.as_deref();
    vec![
        wifi,
        bluetooth,
        QuickTile {
            title: "Energia",
            state: power_profile_label(profile).to_string(),
            glyph: Glyph::Bolt,
            // Balanceado é o repouso (desligado no mockup);
            // economia/desempenho acendem o tile.
            on: matches!(profile, Some("power-saver") | Some("performance")),
            enabled: profile.is_some(),
            action: QuickAction::CyclePowerProfile,
        },
        QuickTile {
            title: "Não perturbe",
            state: if input.do_not_disturb {
                "Ativado".to_string()
            } else {
                "Desligado".to_string()
            },
            glyph: Glyph::BellOff,
            on: input.do_not_disturb,
            enabled: true,
            action: QuickAction::ToggleDoNotDisturb,
        },
        QuickTile {
            title: "Tema escuro",
            state: if input.dark_mode {
                "Ativado".to_string()
            } else {
                "Desligado".to_string()
            },
            glyph: Glyph::Moon,
            on: input.dark_mode,
            enabled: true,
            action: QuickAction::ToggleDarkMode,
        },
        QuickTile {
            title: "Modo avião",
            state: if input.airplane_mode {
                "Ativado".to_string()
            } else {
                "Desligado".to_string()
            },
            glyph: Glyph::Plane,
            on: input.airplane_mode,
            enabled: true,
            action: QuickAction::ToggleAirplaneMode,
        },
    ]
}

/// Frações dos sliders (volume, brilho); `None` = sem
/// serviço/hardware (trilha vazia, sem valor falso).
pub fn slider_fractions(input: &QuickSettingsInput) -> (Option<f32>, Option<f32>) {
    let volume = match input.audio.backend {
        AudioBackend::PipeWire => input.audio.default_volume(),
        _ => None,
    };
    let brightness = if input.brightness.available {
        input.brightness.level
    } else {
        None
    };
    (volume, brightness)
}

/// Retângulo do popup para uma tela de `width` px.
pub fn popup_rect(width: u32, has_status: bool) -> Rect {
    let w = metrics::QS_POPUP_W.min(width.saturating_sub(16));
    let h = popup_height(has_status);
    Rect::new(
        width as i32 - metrics::QS_POPUP_MARGIN_RIGHT - w as i32,
        metrics::QS_POPUP_TOP,
        w,
        h,
    )
}

pub fn popup_height(has_status: bool) -> u32 {
    let base = metrics::POPUP_PADDING as u32 * 2
        + metrics::CIRCULAR_BUTTON
        + metrics::POPUP_GAP as u32
        + metrics::SLIDER_H
        + metrics::POPUP_GAP as u32
        + metrics::SLIDER_H
        + metrics::POPUP_GAP as u32
        + 3 * metrics::QS_TILE_H
        + 2 * metrics::QS_TILE_GAP as u32;
    if has_status {
        base + 28
    } else {
        base
    }
}

/// Geometria interna do popup (cena e hit-test compartilham).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickLayout {
    pub popup: Rect,
    pub battery_pill: Rect,
    /// Captura, configurações, bloquear, sair, desligar.
    /// (Sair faltava no visual 2 — ADR 0055: sem botão de
    /// logout, o caminho de saída pelas QS não existia.)
    pub header_buttons: [Rect; 5],
    pub volume_slider: Rect,
    pub brightness_slider: Rect,
    pub tiles: Vec<Rect>,
}

pub fn layout(width: u32, has_status: bool) -> QuickLayout {
    let popup = popup_rect(width, has_status);
    let pad = metrics::POPUP_PADDING;
    let inner_x = popup.x + pad;
    let inner_w = popup.width as i32 - pad * 2;
    let header_y = popup.y + pad;
    let btn = metrics::CIRCULAR_BUTTON as i32;
    let buttons_w = 5 * btn + 4 * 8;
    let battery_pill = Rect::new(inner_x, header_y, 92, metrics::CIRCULAR_BUTTON);
    let mut header_buttons = [Rect::new(0, 0, 0, 0); 5];
    for (i, slot) in header_buttons.iter_mut().enumerate() {
        *slot = Rect::new(
            popup.x + popup.width as i32 - pad - buttons_w + i as i32 * (btn + 8),
            header_y,
            metrics::CIRCULAR_BUTTON,
            metrics::CIRCULAR_BUTTON,
        );
    }
    let volume_y = header_y + btn + metrics::POPUP_GAP;
    let brightness_y = volume_y + metrics::SLIDER_H as i32 + metrics::POPUP_GAP;
    let tiles_y = brightness_y + metrics::SLIDER_H as i32 + metrics::POPUP_GAP;
    let tile_w = (inner_w - metrics::QS_TILE_GAP) / 2;
    let mut tiles = Vec::with_capacity(6);
    for i in 0..6 {
        let col = i % 2;
        let row = i / 2;
        tiles.push(Rect::new(
            inner_x + col * (tile_w + metrics::QS_TILE_GAP),
            tiles_y + row * (metrics::QS_TILE_H as i32 + metrics::QS_TILE_GAP),
            tile_w as u32,
            metrics::QS_TILE_H,
        ));
    }
    QuickLayout {
        popup,
        battery_pill,
        header_buttons,
        volume_slider: Rect::new(inner_x, volume_y, inner_w as u32, metrics::SLIDER_H),
        brightness_slider: Rect::new(inner_x, brightness_y, inner_w as u32, metrics::SLIDER_H),
        tiles,
    }
}

/// Clique em (x, y) → ação. `None` fora de controle (quem
/// chama decide fechar; clique dentro do popup sem ação não
/// fecha — ver `popup_rect`).
pub fn hit_test(
    tiles: &[QuickTile],
    fractions: (Option<f32>, Option<f32>),
    x: i32,
    y: i32,
    width: u32,
    has_status: bool,
) -> Option<QuickAction> {
    let l = layout(width, has_status);
    let header_actions = [
        QuickAction::Screenshot,
        QuickAction::OpenSettings,
        QuickAction::Lock,
        QuickAction::Logout,
        QuickAction::PowerOff,
    ];
    for (rect, action) in l.header_buttons.iter().zip(header_actions.iter()) {
        if rect.contains(x, y) {
            return Some(*action);
        }
    }
    if l.volume_slider.contains(x, y) && fractions.0.is_some() {
        return Some(QuickAction::SetVolume(widgets::slider_fraction(
            l.volume_slider,
            x,
        )));
    }
    if l.brightness_slider.contains(x, y) && fractions.1.is_some() {
        return Some(QuickAction::SetBrightness(widgets::slider_fraction(
            l.brightness_slider,
            x,
        )));
    }
    for (rect, tile) in l.tiles.iter().zip(tiles.iter()) {
        if rect.contains(x, y) {
            return if tile.enabled {
                Some(tile.action)
            } else {
                None
            };
        }
    }
    None
}

/// Cena do popup (fundo transparente fora dele).
#[allow(clippy::too_many_arguments)]
pub fn scene(
    input: &QuickSettingsInput,
    battery_pct: Option<u8>,
    status: Option<&str>,
    theme: &Theme,
    width: u32,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
) -> Scene {
    let tiles = build_tiles(input);
    let fractions = slider_fractions(input);
    let l = layout(width, status.is_some());
    let mut scene = Scene::new();
    scene.clear(Color::rgba(0, 0, 0, 0));
    widgets::popup_shadow(&mut scene, l.popup, metrics::RADIUS_POPUP);
    scene.fill_rect(l.popup, theme.popup_bg, metrics::RADIUS_POPUP);
    // Pílula de bateria (nível real ou "Sem bateria").
    scene.fill_rect(l.battery_pill, theme.off_bg, metrics::RADIUS_SLIDER);
    let (glyph, label) = match battery_pct {
        Some(pct) => (Glyph::Battery(pct), format!("{pct}%")),
        None => (Glyph::Battery(0), "Sem bateria".to_string()),
    };
    let img = glyphs.glyph(glyph, theme.card_text, 16);
    scene.image(
        Rect::new(l.battery_pill.x + 14, l.battery_pill.y + 10, 16, 16),
        img,
        1.0,
    );
    scene.text(
        &label,
        l.battery_pill.x + 38,
        l.battery_pill.y + (metrics::CIRCULAR_BUTTON as i32 - metrics::FONT_LABEL as i32) / 2,
        TextStyle::new(metrics::FONT_LABEL, theme.card_text).weight(FontWeight::Medium),
        None,
    );
    for (rect, glyph) in l.header_buttons.iter().zip([
        Glyph::Capture,
        Glyph::Settings,
        Glyph::Lock,
        Glyph::Logout,
        Glyph::Power,
    ]) {
        widgets::circular_button(&mut scene, glyphs, theme, *rect, glyph);
    }
    widgets::slider(
        &mut scene,
        glyphs,
        theme,
        l.volume_slider,
        Glyph::Volume,
        fractions.0,
    );
    widgets::slider(
        &mut scene,
        glyphs,
        theme,
        l.brightness_slider,
        Glyph::Sun,
        fractions.1,
    );
    for (rect, tile) in l.tiles.iter().zip(tiles.iter()) {
        widgets::qs_tile(
            &mut scene,
            renderer,
            glyphs,
            theme,
            *rect,
            tile.glyph,
            tile.title,
            &tile.state,
            tile.on,
        );
    }
    if let Some(status) = status {
        scene.text(
            status,
            l.popup.x + metrics::POPUP_PADDING,
            l.popup.y + l.popup.height as i32 - 24,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
    }
    scene
}

/// Próximo perfil de energia no ciclo balanced →
/// power-saver → performance → balanced.
pub fn next_power_profile(current: Option<&str>) -> &'static str {
    match current {
        Some("balanced") => "power-saver",
        Some("power-saver") => "performance",
        Some("performance") => "balanced",
        _ => "balanced",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;
    use polvo_system::audio::AudioSnapshot;
    use polvo_system::network::NmState;

    fn input() -> (
        NetworkSnapshot,
        BluetoothSnapshot,
        AudioSnapshot,
        PowerSnapshot,
        BrightnessSnapshot,
    ) {
        (
            NetworkSnapshot {
                available: true,
                state: NmState::ConnectedGlobal,
                wifi_enabled: true,
                active_ssid: Some("Casa-5G".to_string()),
                networks: Vec::new(),
            },
            BluetoothSnapshot {
                available: true,
                powered: false,
                discovering: false,
                devices: Vec::new(),
            },
            AudioSnapshot {
                backend: AudioBackend::PipeWire,
                sinks: vec![polvo_system::audio::SinkInfo {
                    name: "sink0".to_string(),
                    description: String::new(),
                    volume: Some(0.62),
                    muted: Some(false),
                }],
                default_sink: Some("sink0".to_string()),
            },
            PowerSnapshot {
                available: true,
                on_battery: false,
                battery: None,
                profile: Some("balanced".to_string()),
            },
            BrightnessSnapshot {
                available: true,
                level: Some(0.8),
                device: None,
            },
        )
    }

    fn tiles() -> Vec<QuickTile> {
        let (n, b, a, p, br) = input();
        build_tiles(&QuickSettingsInput {
            network: &n,
            bluetooth: &b,
            audio: &a,
            power: &p,
            brightness: &br,
            dark_mode: true,
            do_not_disturb: false,
            airplane_mode: false,
            notification_count: 0,
        })
    }

    #[test]
    fn tiles_match_mockup_order_and_state() {
        let tiles = tiles();
        let titles: Vec<&str> = tiles.iter().map(|t| t.title).collect();
        assert_eq!(
            titles,
            [
                "Wi-Fi",
                "Bluetooth",
                "Energia",
                "Não perturbe",
                "Tema escuro",
                "Modo avião"
            ]
        );
        assert!(tiles[0].on && tiles[0].state == "Casa-5G");
        assert!(!tiles[1].on && tiles[1].state == "Desligado");
        assert!(!tiles[2].on && tiles[2].state == "Balanceado");
        assert!(tiles[4].on && tiles[4].state == "Ativado");
    }

    #[test]
    fn popup_geometry_matches_mockup() {
        let l = layout(1280, false);
        assert_eq!(l.popup.x, 1280 - 8 - 380);
        assert_eq!(l.popup.y, 40);
        assert_eq!(l.popup.width, 380);
        assert_eq!(l.tiles.len(), 6);
        assert_eq!(l.tiles[0].height, 52);
        assert_eq!(l.volume_slider.height, 36);
        assert_eq!(l.header_buttons[0].width, 36);
    }

    #[test]
    fn hit_test_resolves_tiles_sliders_and_header() {
        let tiles = tiles();
        let l = layout(1280, false);
        let wifi = l.tiles[0];
        assert_eq!(
            hit_test(
                &tiles,
                (Some(0.62), Some(0.8)),
                wifi.x + 20,
                wifi.y + 20,
                1280,
                false
            ),
            Some(QuickAction::ToggleWifi)
        );
        let vol = l.volume_slider;
        match hit_test(
            &tiles,
            (Some(0.62), Some(0.8)),
            vol.x + vol.width as i32 / 2,
            vol.y + 10,
            1280,
            false,
        ) {
            Some(QuickAction::SetVolume(f)) => assert!((f - 0.5).abs() < 0.02),
            other => panic!("esperava SetVolume, veio {other:?}"),
        }
        // Slider indisponível não responde.
        assert_eq!(
            hit_test(&tiles, (None, None), vol.x + 20, vol.y + 10, 1280, false),
            None
        );
        let lock = l.header_buttons[2];
        assert_eq!(
            hit_test(&tiles, (None, None), lock.x + 5, lock.y + 5, 1280, false),
            Some(QuickAction::Lock)
        );
        // Sair (ADR 0055): o 4.º circular é Logout, o 5.º
        // continua Desligar — sem este botão não havia saída
        // pelas configurações rápidas no visual 2.
        let logout = l.header_buttons[3];
        assert_eq!(
            hit_test(
                &tiles,
                (None, None),
                logout.x + 5,
                logout.y + 5,
                1280,
                false
            ),
            Some(QuickAction::Logout)
        );
        let power = l.header_buttons[4];
        assert_eq!(
            hit_test(&tiles, (None, None), power.x + 5, power.y + 5, 1280, false),
            Some(QuickAction::PowerOff)
        );
        assert_eq!(hit_test(&tiles, (None, None), 10, 10, 1280, false), None);
    }

    #[test]
    fn scene_builds_popup_with_battery() {
        let (n, b, a, p, br) = input();
        let input = QuickSettingsInput {
            network: &n,
            bluetooth: &b,
            audio: &a,
            power: &p,
            brightness: &br,
            dark_mode: true,
            do_not_disturb: false,
            airplane_mode: false,
            notification_count: 0,
        };
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        let mut glyphs = GlyphCache::new();
        let s = scene(
            &input,
            Some(87),
            None,
            &Theme::dark(),
            1280,
            &mut r,
            &mut glyphs,
        );
        let texts: Vec<String> = s
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "87%"));
        assert!(texts.iter().any(|t| t == "Casa-5G"));
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { rect, color, radius: 20 }
                if *rect == popup_rect(1280, false) && *color == Theme::dark().popup_bg
        )));
    }

    #[test]
    fn power_profile_cycles() {
        assert_eq!(next_power_profile(Some("balanced")), "power-saver");
        assert_eq!(next_power_profile(Some("power-saver")), "performance");
        assert_eq!(next_power_profile(Some("performance")), "balanced");
        assert_eq!(next_power_profile(None), "balanced");
    }
}
