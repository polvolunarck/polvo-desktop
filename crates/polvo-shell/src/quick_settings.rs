//! Configurações rápidas com toggles funcionais — FASE 6.
//!
//! O modelo é puro: `build_rows` monta as linhas a partir dos
//! snapshots do sistema (Fase 5) + brilho + tema; `scene`
//! desenha; `hit_test` traduz o clique na ação. A execução real
//! fica no `Shell` (`toggle_wifi`, `toggle_bluetooth`, ...):
//! cada ação chama o serviço de verdade e o estado volta no
//! próximo `refresh_system()`. Linha sem serviço/hardware mostra
//! "indisponível" com o motivo — nunca um toggle que não faz nada.

use polvo_renderer::{Rect, Scene, TextStyle};
use polvo_system::audio::{AudioBackend, AudioSnapshot};
use polvo_system::bluetooth::BluetoothSnapshot;
use polvo_system::brightness::BrightnessSnapshot;
use polvo_system::network::NetworkSnapshot;
use polvo_system::power::PowerSnapshot;

use crate::theme::Theme;

/// Geometria das linhas (compartilhada entre cena e hit-test).
pub const QS_TOP: i32 = 80;
pub const QS_ROW_H: i32 = 56;
pub const QS_LEFT: i32 = 24;

/// Ação de uma linha (executada pelo `Shell`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickAction {
    ToggleWifi,
    ToggleBluetooth,
    ToggleMute,
    VolumeDown,
    VolumeUp,
    BrightnessDown,
    BrightnessUp,
    ToggleDarkMode,
    CyclePowerProfile,
    Lock,
    Logout,
    OpenNotifications,
}

/// Tipo de controle da linha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    /// Toggle ligar/desligar. `None` = indisponível (sem serviço).
    Toggle { on: Option<bool> },
    /// Botões − / +. `None` = indisponível.
    Stepper { enabled: bool },
    /// Botão de ação.
    Button,
    /// Botão que alterna entre valores. `None` = indisponível.
    Cycle { value: Option<String> },
}

/// Uma linha das configurações rápidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickRow {
    pub label: &'static str,
    pub value: String,
    pub action: QuickAction,
    pub kind: RowKind,
}

/// Entrada para montar as linhas (snapshots + tema + central).
pub struct QuickSettingsInput<'a> {
    pub network: &'a NetworkSnapshot,
    pub bluetooth: &'a BluetoothSnapshot,
    pub audio: &'a AudioSnapshot,
    pub power: &'a PowerSnapshot,
    pub brightness: &'a BrightnessSnapshot,
    pub dark_mode: bool,
    pub notification_count: usize,
}

/// Monta as linhas a partir do estado real do sistema.
pub fn build_rows(input: &QuickSettingsInput) -> Vec<QuickRow> {
    let mut rows = Vec::new();

    let (wifi_value, wifi_on) = if input.network.available {
        let value = if input.network.wifi_enabled {
            match &input.network.active_ssid {
                Some(ssid) => format!("ligado · {ssid}"),
                None => input.network.state.text().to_string(),
            }
        } else {
            "desligado".to_string()
        };
        (value, Some(input.network.wifi_enabled))
    } else {
        ("indisponível (sem NetworkManager)".to_string(), None)
    };
    rows.push(QuickRow {
        label: "Wi-Fi",
        value: wifi_value,
        action: QuickAction::ToggleWifi,
        kind: RowKind::Toggle { on: wifi_on },
    });

    let (bt_value, bt_on) = if input.bluetooth.available {
        let n = input.bluetooth.devices.len();
        let value = if input.bluetooth.powered {
            format!("ligado · {n} dispositivo(s)")
        } else {
            "desligado".to_string()
        };
        (value, Some(input.bluetooth.powered))
    } else {
        ("indisponível (sem BlueZ)".to_string(), None)
    };
    rows.push(QuickRow {
        label: "Bluetooth",
        value: bt_value,
        action: QuickAction::ToggleBluetooth,
        kind: RowKind::Toggle { on: bt_on },
    });

    let (vol_value, vol_enabled) = match input.audio.backend {
        AudioBackend::None => ("indisponível (sem servidor de áudio)".to_string(), false),
        AudioBackend::Pulse => ("PulseAudio (sem controle nesta fase)".to_string(), false),
        AudioBackend::PipeWire => match input.audio.default_volume() {
            Some(v) => (format!("{:.0}%", v * 100.0), true),
            None => ("sem sink".to_string(), false),
        },
    };
    rows.push(QuickRow {
        label: "Volume",
        value: vol_value,
        action: QuickAction::VolumeUp,
        kind: RowKind::Stepper {
            enabled: vol_enabled,
        },
    });

    let (mute_value, mute_on) = match input.audio.backend {
        AudioBackend::PipeWire => match input
            .audio
            .default_sink
            .as_ref()
            .and_then(|name| input.audio.sinks.iter().find(|s| &s.name == name))
            .and_then(|s| s.muted)
        {
            Some(true) => ("mudo".to_string(), Some(false)),
            Some(false) => ("ligado".to_string(), Some(true)),
            None => ("sem sink".to_string(), None),
        },
        AudioBackend::None => ("indisponível (sem servidor de áudio)".to_string(), None),
        AudioBackend::Pulse => ("PulseAudio (sem controle nesta fase)".to_string(), None),
    };
    rows.push(QuickRow {
        label: "Som",
        value: mute_value,
        action: QuickAction::ToggleMute,
        kind: RowKind::Toggle { on: mute_on },
    });

    let (bright_value, bright_enabled) = if input.brightness.available {
        match input.brightness.level {
            Some(l) => (format!("{:.0}%", l * 100.0), true),
            None => ("sem leitura".to_string(), false),
        }
    } else {
        ("indisponível (sem backlight)".to_string(), false)
    };
    rows.push(QuickRow {
        label: "Brilho",
        value: bright_value,
        action: QuickAction::BrightnessUp,
        kind: RowKind::Stepper {
            enabled: bright_enabled,
        },
    });

    rows.push(QuickRow {
        label: "Modo escuro",
        value: if input.dark_mode {
            "escuro".to_string()
        } else {
            "claro".to_string()
        },
        action: QuickAction::ToggleDarkMode,
        kind: RowKind::Toggle {
            on: Some(input.dark_mode),
        },
    });

    let (profile_value, profile) = match &input.power.profile {
        Some(p) => (p.clone(), Some(p.clone())),
        None => ("indisponível (sem power-profiles-daemon)".to_string(), None),
    };
    rows.push(QuickRow {
        label: "Perfil de energia",
        value: profile_value,
        action: QuickAction::CyclePowerProfile,
        kind: RowKind::Cycle { value: profile },
    });

    rows.push(QuickRow {
        label: "Notificações",
        value: if input.notification_count == 0 {
            "nenhuma".to_string()
        } else if input.notification_count == 1 {
            "1 na central".to_string()
        } else {
            format!("{} na central", input.notification_count)
        },
        action: QuickAction::OpenNotifications,
        kind: RowKind::Button,
    });

    rows.push(QuickRow {
        label: "Bloquear",
        value: "bloqueia a sessão (logind)".to_string(),
        action: QuickAction::Lock,
        kind: RowKind::Button,
    });

    rows.push(QuickRow {
        label: "Sair",
        value: "encerra o Niri (logout)".to_string(),
        action: QuickAction::Logout,
        kind: RowKind::Button,
    });

    rows
}

/// Retângulo do controle da linha (toggle, botões −/+, botão).
fn control_rect(row: &QuickRow, y: i32, width: u32) -> Rect {
    let w = width as i32;
    match row.kind {
        RowKind::Toggle { .. } | RowKind::Cycle { .. } => {
            Rect::new(w - QS_LEFT - 104, y + 12, 104, 32)
        }
        RowKind::Stepper { .. } => Rect::new(w - QS_LEFT - 104, y + 12, 104, 32),
        RowKind::Button => Rect::new(w - QS_LEFT - 128, y + 12, 128, 32),
    }
}

/// Clique em (x, y) → ação, ou `None` (fora de controle / linha
/// indisponível). Linhas de toggle/botão respondem no retângulo
/// da linha inteira; stepper só nos botões −/+.
pub fn hit_test(rows: &[QuickRow], x: i32, y: i32, width: u32) -> Option<QuickAction> {
    if y < QS_TOP {
        return None;
    }
    let idx = ((y - QS_TOP) / QS_ROW_H) as usize;
    let row = rows.get(idx)?;
    let row_y = QS_TOP + idx as i32 * QS_ROW_H;
    match &row.kind {
        RowKind::Toggle { on } => {
            if on.is_none() {
                return None;
            }
            if x >= QS_LEFT && x < width as i32 - QS_LEFT {
                Some(row.action)
            } else {
                None
            }
        }
        RowKind::Stepper { enabled } => {
            if !enabled {
                return None;
            }
            let rect = control_rect(row, row_y, width);
            let minus = Rect::new(rect.x, rect.y, 48, 32);
            let plus = Rect::new(rect.x + 56, rect.y, 48, 32);
            if minus.contains(x, y) {
                Some(match row.action {
                    QuickAction::VolumeUp => QuickAction::VolumeDown,
                    QuickAction::BrightnessUp => QuickAction::BrightnessDown,
                    other => other,
                })
            } else if plus.contains(x, y) {
                Some(row.action)
            } else {
                None
            }
        }
        RowKind::Button => {
            if x >= QS_LEFT && x < width as i32 - QS_LEFT {
                Some(row.action)
            } else {
                None
            }
        }
        RowKind::Cycle { value } => {
            if value.is_none() {
                return None;
            }
            if x >= QS_LEFT && x < width as i32 - QS_LEFT {
                Some(row.action)
            } else {
                None
            }
        }
    }
}

/// Cena das configurações rápidas.
pub fn scene(rows: &[QuickRow], status: Option<&str>, theme: &Theme, width: u32) -> Scene {
    let mut scene = Scene::new();
    let height = QS_TOP + rows.len() as i32 * QS_ROW_H + 48;
    scene.clear(theme.overlay_bg);
    scene.gradient(
        Rect::new(0, 0, width, height as u32),
        theme.overview_gradient(),
        0,
    );
    let title = TextStyle::new(20.0, theme.card_text).bold();
    scene.text("Configurações rápidas", QS_LEFT, 24, title, None);
    for (i, row) in rows.iter().enumerate() {
        let y = QS_TOP + i as i32 * QS_ROW_H;
        scene.text(
            row.label,
            QS_LEFT,
            y,
            TextStyle::new(16.0, theme.card_text),
            None,
        );
        scene.text(
            &row.value,
            QS_LEFT,
            y + 22,
            TextStyle::new(13.0, theme.card_text_dim),
            None,
        );
        let rect = control_rect(row, y, width);
        match &row.kind {
            RowKind::Toggle { on } => {
                let (bg, label) = match on {
                    Some(true) => (theme.accent, "ligado"),
                    Some(false) => (theme.card_bg, "desligado"),
                    None => (theme.card_bg, "—"),
                };
                scene.fill_rect(rect, bg, 8);
                let fg = match on {
                    Some(true) => theme.accent_text,
                    _ => theme.card_text,
                };
                scene.text(
                    label,
                    rect.x + 12,
                    rect.y + 7,
                    TextStyle::new(13.0, fg),
                    None,
                );
            }
            RowKind::Stepper { enabled } => {
                let minus = Rect::new(rect.x, rect.y, 48, 32);
                let plus = Rect::new(rect.x + 56, rect.y, 48, 32);
                scene.fill_rect(minus, theme.card_bg, 8);
                scene.fill_rect(plus, theme.card_bg, 8);
                let fg = if *enabled {
                    theme.card_text
                } else {
                    theme.card_text_dim
                };
                scene.text(
                    "−",
                    minus.x + 18,
                    minus.y + 7,
                    TextStyle::new(14.0, fg),
                    None,
                );
                scene.text("+", plus.x + 18, plus.y + 7, TextStyle::new(14.0, fg), None);
            }
            RowKind::Button => {
                scene.fill_rect(rect, theme.card_bg, 8);
                let label = match row.action {
                    QuickAction::Lock => "Bloquear",
                    QuickAction::Logout => "Sair",
                    QuickAction::OpenNotifications => "Abrir",
                    _ => "Abrir",
                };
                scene.text(
                    label,
                    rect.x + 12,
                    rect.y + 7,
                    TextStyle::new(13.0, theme.card_text),
                    None,
                );
            }
            RowKind::Cycle { value } => {
                scene.fill_rect(rect, theme.card_bg, 8);
                let label = value.as_deref().unwrap_or("—");
                scene.text(
                    label,
                    rect.x + 12,
                    rect.y + 7,
                    TextStyle::new(13.0, theme.card_text),
                    None,
                );
            }
        }
    }
    let footer_y = QS_TOP + rows.len() as i32 * QS_ROW_H + 8;
    match status {
        Some(s) => {
            scene.text(
                s,
                QS_LEFT,
                footer_y,
                TextStyle::new(13.0, theme.card_text),
                None,
            );
        }
        None => {
            scene.text(
                "Esc fecha",
                QS_LEFT,
                footer_y,
                TextStyle::new(13.0, theme.card_text_dim),
                None,
            );
        }
    }
    scene
}

/// Próximo perfil de energia no ciclo balanced → power-saver →
/// performance → balanced. Perfil desconhecido cai para balanced.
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
    use polvo_system::audio::AudioSnapshot;
    use polvo_system::bluetooth::BluetoothSnapshot;
    use polvo_system::network::{NetworkSnapshot, NmState};
    use polvo_system::power::PowerSnapshot;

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
                active_ssid: Some("Casa".to_string()),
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
                    volume: Some(0.5),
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
                available: false,
                level: None,
                device: None,
            },
        )
    }

    fn rows() -> Vec<QuickRow> {
        let (n, b, a, p, br) = input();
        build_rows(&QuickSettingsInput {
            network: &n,
            bluetooth: &b,
            audio: &a,
            power: &p,
            brightness: &br,
            dark_mode: true,
            notification_count: 2,
        })
    }

    #[test]
    fn rows_reflect_real_state() {
        let rows = rows();
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0].label, "Wi-Fi");
        assert!(rows[0].value.contains("Casa"));
        assert_eq!(rows[0].kind, RowKind::Toggle { on: Some(true) });
        assert_eq!(rows[1].kind, RowKind::Toggle { on: Some(false) });
        assert_eq!(rows[2].value, "50%");
        assert_eq!(rows[2].kind, RowKind::Stepper { enabled: true });
        assert_eq!(rows[3].kind, RowKind::Toggle { on: Some(true) });
        // Sem backlight neste host: brilho indisponível, sem stepper.
        assert!(rows[4].value.contains("indisponível"));
        assert_eq!(rows[4].kind, RowKind::Stepper { enabled: false });
        assert_eq!(rows[5].kind, RowKind::Toggle { on: Some(true) });
        assert_eq!(
            rows[6].kind,
            RowKind::Cycle {
                value: Some("balanced".to_string())
            }
        );
        assert_eq!(rows[7].value, "2 na central");
    }

    #[test]
    fn rows_unavailable_without_services() {
        let (mut n, mut b, mut a, mut p, br) = input();
        n.available = false;
        b.available = false;
        a.backend = AudioBackend::None;
        p.profile = None;
        let rows = build_rows(&QuickSettingsInput {
            network: &n,
            bluetooth: &b,
            audio: &a,
            power: &p,
            brightness: &br,
            dark_mode: false,
            notification_count: 0,
        });
        assert_eq!(rows[0].kind, RowKind::Toggle { on: None });
        assert!(rows[0].value.contains("indisponível"));
        assert_eq!(rows[1].kind, RowKind::Toggle { on: None });
        assert_eq!(rows[2].kind, RowKind::Stepper { enabled: false });
        assert_eq!(rows[3].kind, RowKind::Toggle { on: None });
        assert_eq!(rows[6].kind, RowKind::Cycle { value: None });
    }

    #[test]
    fn hit_test_resolves_actions() {
        let rows = rows();
        let width = 1920u32;
        let w = width as i32;
        // Linha do Wi-Fi (y 80..136): clique no meio aciona o toggle.
        assert_eq!(
            hit_test(&rows, 500, 100, width),
            Some(QuickAction::ToggleWifi)
        );
        // Volume (linha 2, y 192..248): botão − à esquerda do controle.
        let minus_x = w - QS_LEFT - 104 + 24;
        assert_eq!(
            hit_test(&rows, minus_x, 192 + 28, width),
            Some(QuickAction::VolumeDown)
        );
        let plus_x = w - QS_LEFT - 104 + 56 + 24;
        assert_eq!(
            hit_test(&rows, plus_x, 192 + 28, width),
            Some(QuickAction::VolumeUp)
        );
        // Brilho indisponível: stepper não responde.
        assert_eq!(hit_test(&rows, plus_x, 304 + 28, width), None);
        // Fora das linhas: nada.
        assert_eq!(hit_test(&rows, 500, 40, width), None);
        assert_eq!(hit_test(&rows, 500, 2000, width), None);
    }

    #[test]
    fn power_profile_cycles() {
        assert_eq!(next_power_profile(Some("balanced")), "power-saver");
        assert_eq!(next_power_profile(Some("power-saver")), "performance");
        assert_eq!(next_power_profile(Some("performance")), "balanced");
        assert_eq!(next_power_profile(None), "balanced");
        assert_eq!(next_power_profile(Some("estranho")), "balanced");
    }

    #[test]
    fn scene_builds_with_rows() {
        let rows = rows();
        let theme = Theme::dark();
        let s = scene(&rows, None, &theme, 1920);
        assert!(!s.commands.is_empty());
        let s2 = scene(&rows, Some("Wi-Fi desligado"), &theme, 1920);
        let texts: Vec<String> = s2
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Wi-Fi desligado"));
    }
}
