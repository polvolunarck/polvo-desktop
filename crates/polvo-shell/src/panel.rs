//! Painel superior: relógio/data reais, indicadores de sistema e
//! acesso às configurações rápidas.
//!
//! Geometria (altura 32 por padrão, largura = saída):
//! `[Atividades] [título da janela focada ...] [rede] [som] [bat] [Config] [relógio]`
//! O relógio é texto real do `Clock`; os indicadores vêm do
//! `polvo-system` (sysfs) e mostram "indisponível" quando o
//! hardware/serviço não existe. Clicar em "Config" abre o overlay
//! de configurações rápidas (placeholder honesto da Fase 5/6);
//! clicar em "Atividades" abre o overview.

use polvo_renderer::{Rect, Renderer, Scene, TextStyle};
use polvo_system::indicators::Indicators;

use crate::clock::LocalTime;
use crate::theme::Theme;
use crate::util::truncate_text;

/// Região clicável do painel. O relógio e os indicadores são só
/// exibição (sem ação); só "Atividades" e "Config" são botões.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelHit {
    Activities,
    QuickSettings,
    None,
}

/// Geometria calculada do painel (para cena e hit-test).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelLayout {
    pub activities: Rect,
    pub title: Rect,
    pub network: Rect,
    pub audio: Rect,
    pub battery: Rect,
    pub quick_settings: Rect,
    pub clock: Rect,
}

pub struct PanelModel {
    pub width: u32,
    pub height: u32,
    pub clock: LocalTime,
    pub indicators: Indicators,
    pub focused_title: Option<String>,
    pub ipc_connected: bool,
    /// Mostra os segundos no relógio (Fase 6, da config).
    pub show_seconds: bool,
}

impl PanelModel {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            clock: LocalTime {
                year: 1970,
                month: 1,
                day: 1,
                weekday: 4,
                hour: 0,
                minute: 0,
                second: 0,
            },
            indicators: Indicators {
                battery: polvo_system::indicators::BatteryState::Unavailable,
                network: polvo_system::indicators::NetworkState::Unavailable,
                audio: polvo_system::indicators::AudioState::Unavailable,
            },
            focused_title: None,
            ipc_connected: false,
            show_seconds: false,
        }
    }

    /// Texto do relógio conforme `show_seconds`.
    pub fn clock_text(&self) -> String {
        if self.show_seconds {
            self.clock.format_time_with_seconds()
        } else {
            self.clock.format_time()
        }
    }

    /// Atualiza relógio/indicadores. Retorna `true` se algo mudou
    /// e o painel precisa redesenhar.
    pub fn tick(&mut self, clock: LocalTime, indicators: Indicators) -> bool {
        let changed = if self.show_seconds {
            self.clock != clock || self.indicators != indicators
        } else {
            self.clock.minute != clock.minute
                || self.clock.day != clock.day
                || self.indicators != indicators
        };
        self.clock = clock;
        self.indicators = indicators;
        changed
    }

    /// Textos dos indicadores, na ordem de exibição.
    fn indicator_texts(&self) -> (&'static str, &'static str, String) {
        let battery = match &self.indicators.battery {
            polvo_system::indicators::BatteryState::Present {
                level_pct,
                charging,
            } => {
                if *charging {
                    format!("{level_pct}%+")
                } else {
                    format!("{level_pct}%")
                }
            }
            polvo_system::indicators::BatteryState::Unavailable => "sem bat".to_string(),
        };
        (
            self.indicators.network_text(),
            self.indicators.audio_text(),
            battery,
        )
    }

    /// Calcula a geometria (mede os textos no renderer).
    pub fn layout(&self, renderer: &mut dyn Renderer) -> PanelLayout {
        let pad = 8;
        let gap = 16;
        let (act_w, _) = renderer.measure_text("Atividades", 14.0);
        let activities = Rect::new(pad, 0, (act_w as u32) + 16, self.height);

        let clock_text = self.clock_text();
        let (clock_w, _) = renderer.measure_text(&clock_text, 14.0);
        let clock = Rect::new(
            self.width as i32 - pad - clock_w as i32,
            0,
            clock_w as u32,
            self.height,
        );
        let (cfg_w, _) = renderer.measure_text("Config", 14.0);
        let quick_settings = Rect::new(clock.x - gap - cfg_w as i32, 0, cfg_w as u32, self.height);
        let (net, audio, battery) = self.indicator_texts();
        let mut x = quick_settings.x - gap;
        let mut rects = Vec::new();
        for text in [battery.as_str(), audio, net] {
            let (w, _) = renderer.measure_text(text, 14.0);
            let r = Rect::new(x - w as i32, 0, w as u32, self.height);
            rects.push(r);
            x = r.x - gap;
        }
        // rects: [battery, audio, network] (da direita p/ esquerda).
        let battery_r = rects[0];
        let audio_r = rects[1];
        let network_r = rects[2];
        let title_x = activities.x + activities.width as i32 + gap;
        let title_w = (network_r.x - gap - title_x).max(0) as u32;
        let title = Rect::new(title_x, 0, title_w, self.height);
        PanelLayout {
            activities,
            title,
            network: network_r,
            audio: audio_r,
            battery: battery_r,
            quick_settings,
            clock,
        }
    }

    /// Cena do painel.
    pub fn build_scene(&self, theme: &Theme, renderer: &mut dyn Renderer) -> Scene {
        let mut scene = Scene::new();
        scene.fill_rect(Rect::new(0, 0, self.width, self.height), theme.panel_bg, 0);
        let layout = self.layout(renderer);
        let style = TextStyle::new(14.0, theme.panel_text);
        let dim = TextStyle::new(14.0, theme.panel_text_dim);
        let y = (self.height as f32 / 2.0 - 7.0) as i32;
        scene.text("Atividades", layout.activities.x + 8, y, style, None);
        if let Some(title) = &self.focused_title {
            let shown = truncate_text(title, layout.title.width as f32, 14.0, renderer);
            scene.text(&shown, layout.title.x, y, dim, None);
        } else if !self.ipc_connected {
            scene.text("sem compositor", layout.title.x, y, dim, None);
        }
        let (net, audio, battery) = self.indicator_texts();
        scene.text(net, layout.network.x, y, dim, None);
        scene.text(audio, layout.audio.x, y, dim, None);
        scene.text(&battery, layout.battery.x, y, dim, None);
        scene.text("Config", layout.quick_settings.x, y, style, None);
        scene.text(&self.clock_text(), layout.clock.x, y, style.bold(), None);
        scene
    }

    /// Região clicável em (x, y) (px lógicos).
    pub fn hit_test(&self, x: i32, y: i32, renderer: &mut dyn Renderer) -> PanelHit {
        let layout = self.layout(renderer);
        if layout.activities.contains(x, y) {
            PanelHit::Activities
        } else if layout.quick_settings.contains(x, y) {
            PanelHit::QuickSettings
        } else {
            PanelHit::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;
    use polvo_system::indicators::{AudioState, BatteryState, NetworkState};

    fn model() -> PanelModel {
        let mut m = PanelModel::new(1920, 32);
        m.clock = LocalTime {
            year: 2026,
            month: 12,
            day: 8,
            weekday: 2,
            hour: 18,
            minute: 42,
            second: 0,
        };
        m.indicators = Indicators {
            battery: BatteryState::Present {
                level_pct: 87,
                charging: false,
            },
            network: NetworkState::Connected {
                interface: "wlan0".to_string(),
            },
            audio: AudioState::ServerPresent,
        };
        m.focused_title = Some("Terminal — foot".to_string());
        m.ipc_connected = true;
        m
    }

    #[test]
    fn layout_orders_left_to_right() {
        let m = model();
        let mut r = SoftwareRenderer::new(1920, 32).unwrap();
        let l = m.layout(&mut r);
        assert!(l.activities.x < l.title.x);
        assert!(l.title.x < l.network.x);
        assert!(l.network.x < l.audio.x);
        assert!(l.audio.x < l.battery.x);
        assert!(l.battery.x < l.quick_settings.x);
        assert!(l.quick_settings.x < l.clock.x);
        assert_eq!(l.clock.x + l.clock.width as i32, 1920 - 8);
    }

    #[test]
    fn scene_has_background_and_texts() {
        let m = model();
        let mut r = SoftwareRenderer::new(1920, 32).unwrap();
        let scene = m.build_scene(&Theme::dark(), &mut r);
        assert!(!scene.commands.is_empty());
        let texts: Vec<&str> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"Atividades"));
        assert!(texts.contains(&"18:42"));
        assert!(texts.contains(&"87%"));
        assert!(texts.contains(&"Config"));
    }

    #[test]
    fn hit_test_finds_activities_and_config() {
        let m = model();
        let mut r = SoftwareRenderer::new(1920, 32).unwrap();
        let l = m.layout(&mut r);
        assert_eq!(
            m.hit_test(l.activities.x + 2, 16, &mut r),
            PanelHit::Activities
        );
        assert_eq!(
            m.hit_test(l.quick_settings.x + 2, 16, &mut r),
            PanelHit::QuickSettings
        );
        // Relógio é só exibição: clicar nele não é botão.
        assert_eq!(m.hit_test(l.clock.x + 2, 16, &mut r), PanelHit::None);
        assert_eq!(m.hit_test(960, 16, &mut r), PanelHit::None);
    }

    #[test]
    fn tick_detects_minute_change() {
        let mut m = model();
        let same = m.clock;
        assert!(!m.tick(same, m.indicators.clone()));
        let mut next = same;
        next.minute = 43;
        assert!(m.tick(next, m.indicators.clone()));
    }

    #[test]
    fn unavailable_indicators_show_honest_text() {
        let mut m = PanelModel::new(800, 32);
        m.ipc_connected = false;
        let mut r = SoftwareRenderer::new(800, 32).unwrap();
        let scene = m.build_scene(&Theme::dark(), &mut r);
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "sem compositor"));
        assert!(texts.iter().any(|t| t == "sem bat"));
    }
}
