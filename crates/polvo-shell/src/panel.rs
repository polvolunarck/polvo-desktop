//! Painel superior do tema (mockup do usuário, ADR 0053):
//!
//! `[Atividades] ●━●○        dom 20 dez  08:52        [rede som bateria 87%]`
//!
//! Esquerda: pílula "Atividades" + indicador de workspaces
//! (pílula branca no ativo, círculos nos demais). Centro:
//! data/hora. Direita: pílula única com ícones de traço
//! rede/som/bateria + porcentagem — clicar abre as
//! configurações rápidas. Sem título da janela focada (o mockup
//! não tem; e era ele que deixava o "título fantasma" da prova
//! na VM). Fundo sólido + `Clear` da cena: nada do quadro
//! anterior vaza para o próximo.

use polvo_renderer::{FontWeight, Rect, Renderer, Scene, TextStyle};
use polvo_system::indicators::{AudioState, BatteryState, Indicators, NetworkState};

use crate::clock::LocalTime;
use crate::icons::{Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;

/// Região clicável do painel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelHit {
    Activities,
    QuickSettings,
    DateMenu,
    None,
}

/// Popup aberto a partir do painel (a pílula de origem
/// fica a 0,28 de branco, como no mockup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelPopup {
    #[default]
    None,
    QuickSettings,
    DateMenu,
}

/// Geometria calculada do painel (para cena e hit-test).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelLayout {
    pub activities: Rect,
    /// Indicadores de workspace (um retângulo por workspace).
    pub workspaces: Vec<Rect>,
    pub clock: Rect,
    pub indicators: Rect,
}

pub struct PanelModel {
    pub width: u32,
    pub height: u32,
    pub clock: LocalTime,
    pub indicators: Indicators,
    pub ipc_connected: bool,
    /// Mostra os segundos no relógio (config).
    pub show_seconds: bool,
    /// Total de workspaces e índice do ativo (indicador).
    pub workspace_count: usize,
    pub workspace_active: usize,
    /// Popup aberto (pílula de origem realçada a 0,28).
    pub open_popup: PanelPopup,
    /// Atividades realçada (overview/grade abertas).
    pub activities_open: bool,
    /// Pontinhos de workspace visíveis (some na grade,
    /// como no mockup AppGrid).
    pub workspaces_visible: bool,
    glyphs: GlyphCache,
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
                battery: BatteryState::Unavailable,
                network: NetworkState::Unavailable,
                audio: AudioState::Unavailable,
            },
            ipc_connected: false,
            show_seconds: false,
            workspace_count: 1,
            workspace_active: 0,
            open_popup: PanelPopup::None,
            activities_open: false,
            workspaces_visible: true,
            glyphs: GlyphCache::new(),
        }
    }

    /// Texto do relógio do painel ("dom 20 dez  08:52").
    pub fn clock_text(&self) -> String {
        if self.show_seconds {
            format!("{}:{:02}", self.clock.format_panel(), self.clock.second)
        } else {
            self.clock.format_panel()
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

    /// Porcentagem da bateria, se houver bateria de verdade.
    fn battery_text(&self) -> Option<String> {
        match &self.indicators.battery {
            BatteryState::Present {
                level_pct,
                charging,
            } => Some(if *charging {
                format!("{level_pct}%+")
            } else {
                format!("{level_pct}%")
            }),
            BatteryState::Unavailable => None,
        }
    }

    /// Calcula a geometria (mede os textos no renderer, no peso
    /// em que são desenhados).
    pub fn layout(&self, renderer: &mut dyn Renderer) -> PanelLayout {
        let pill_y = (self.height as i32 - metrics::PANEL_PILL_HEIGHT as i32) / 2;
        let (act_w, _) = renderer.measure_text_styled(
            "Atividades",
            metrics::PANEL_FONT_SIZE,
            FontWeight::Medium,
        );
        let activities = Rect::new(
            metrics::PANEL_PADDING_X,
            pill_y,
            act_w as u32 + 24,
            metrics::PANEL_PILL_HEIGHT,
        );
        // Indicador de workspaces logo depois da pílula.
        let mut workspaces = Vec::with_capacity(self.workspace_count);
        let mut x = activities.x + activities.width as i32 + 12;
        let dot_y = (self.height as i32 - metrics::WORKSPACE_DOT as i32) / 2;
        for i in 0..self.workspace_count {
            let w = if i == self.workspace_active {
                metrics::WORKSPACE_ACTIVE_W
            } else {
                metrics::WORKSPACE_DOT
            };
            workspaces.push(Rect::new(x, dot_y, w, metrics::WORKSPACE_DOT));
            x += w as i32 + metrics::WORKSPACE_DOT_GAP;
        }
        // Relógio centrado na tela.
        let clock_text = self.clock_text();
        let (clock_w, _) =
            renderer.measure_text_styled(&clock_text, metrics::PANEL_FONT_SIZE, FontWeight::Medium);
        let clock = Rect::new(
            (self.width as i32 - clock_w as i32 - 24) / 2,
            pill_y,
            clock_w as u32 + 24,
            metrics::PANEL_PILL_HEIGHT,
        );
        // Pílula de indicadores à direita: rede, som, bateria
        // (+porcentagem quando há bateria).
        let mut inner = metrics::PANEL_ICON_SIZE as i32 * 2 + metrics::PANEL_INDICATOR_GAP;
        if let Some(text) = self.battery_text() {
            let (bw, _) = renderer.measure_text_styled(
                &text,
                metrics::PANEL_BATTERY_FONT_SIZE,
                FontWeight::Medium,
            );
            inner += metrics::PANEL_INDICATOR_GAP + metrics::PANEL_ICON_SIZE as i32 + 4 + bw as i32;
        }
        let indicators_w = (inner + 24) as u32;
        let indicators = Rect::new(
            self.width as i32 - metrics::PANEL_PADDING_X - indicators_w as i32,
            pill_y,
            indicators_w,
            metrics::PANEL_PILL_HEIGHT,
        );
        PanelLayout {
            activities,
            workspaces,
            clock,
            indicators,
        }
    }

    /// Cena do painel.
    pub fn build_scene(&mut self, theme: &Theme, renderer: &mut dyn Renderer) -> Scene {
        let mut scene = Scene::new();
        // Clear + fundo sólido: o quadro anterior nunca aparece
        // atrás (o defeito do título fantasma).
        // Clear transparente: o fundo sólido abaixo cobre a
        // superfície inteira e a cena pode ser composta sobre
        // a grade sem apagar o fundo dela.
        scene.clear(polvo_renderer::Color::rgba(0, 0, 0, 0));
        scene.fill_rect(Rect::new(0, 0, self.width, self.height), theme.panel_bg, 0);
        let layout = self.layout(renderer);
        let text_y =
            |pill: Rect| pill.y + (pill.height as i32 - metrics::PANEL_FONT_SIZE as i32) / 2;
        // Atividades.
        scene.fill_rect(
            layout.activities,
            if self.activities_open {
                theme.panel_pill_open_bg
            } else {
                theme.panel_pill_bg
            },
            metrics::PANEL_PILL_RADIUS,
        );
        scene.text(
            "Atividades",
            layout.activities.x + 12,
            text_y(layout.activities),
            TextStyle::new(metrics::PANEL_FONT_SIZE, theme.panel_text).weight(FontWeight::Medium),
            None,
        );
        // Workspaces: ativo branco, demais translúcidos.
        for (i, rect) in layout
            .workspaces
            .iter()
            .enumerate()
            .filter(|_| self.workspaces_visible)
        {
            let color = if i == self.workspace_active {
                theme.panel_text
            } else {
                polvo_renderer::Color::rgba(
                    theme.panel_text.r,
                    theme.panel_text.g,
                    theme.panel_text.b,
                    102,
                )
            };
            scene.fill_rect(*rect, color, metrics::WORKSPACE_DOT / 2);
        }
        // Relógio centrado: pílula transparente no repouso,
        // 0,28 com o calendário aberto. Sem IPC, o aviso fica
        // discreto ao lado.
        if self.open_popup == PanelPopup::DateMenu {
            scene.fill_rect(
                layout.clock,
                theme.panel_pill_open_bg,
                metrics::PANEL_PILL_RADIUS,
            );
        }
        scene.text(
            &self.clock_text(),
            layout.clock.x + 12,
            text_y(layout.clock),
            TextStyle::new(metrics::PANEL_FONT_SIZE, theme.panel_text).weight(FontWeight::Medium),
            None,
        );
        if !self.ipc_connected {
            let (w, _) = renderer.measure_text("sem compositor", metrics::FONT_SECONDARY);
            scene.text(
                "sem compositor",
                layout.clock.x - w as i32 - 12,
                text_y(layout.clock) + 1,
                TextStyle::new(metrics::FONT_SECONDARY, theme.panel_text_dim),
                None,
            );
        }
        // Pílula de indicadores: ícones de traço reais do estado.
        scene.fill_rect(
            layout.indicators,
            if self.open_popup == PanelPopup::QuickSettings {
                theme.panel_pill_open_bg
            } else {
                theme.panel_pill_bg
            },
            metrics::PANEL_PILL_RADIUS,
        );
        let icon_y = layout.indicators.y
            + (layout.indicators.height as i32 - metrics::PANEL_ICON_SIZE as i32) / 2;
        let mut x = layout.indicators.x + 12;
        let network = match self.indicators.network {
            NetworkState::Connected { .. } => Glyph::Wifi,
            _ => Glyph::WifiOff,
        };
        let img = self
            .glyphs
            .glyph(network, theme.panel_text, metrics::PANEL_ICON_SIZE);
        scene.image(
            Rect::new(
                x,
                icon_y,
                metrics::PANEL_ICON_SIZE,
                metrics::PANEL_ICON_SIZE,
            ),
            img,
            1.0,
        );
        x += metrics::PANEL_ICON_SIZE as i32 + metrics::PANEL_INDICATOR_GAP;
        let audio = match self.indicators.audio {
            AudioState::ServerPresent => Glyph::Volume,
            AudioState::Unavailable => Glyph::VolumeOff,
        };
        let img = self
            .glyphs
            .glyph(audio, theme.panel_text, metrics::PANEL_ICON_SIZE);
        scene.image(
            Rect::new(
                x,
                icon_y,
                metrics::PANEL_ICON_SIZE,
                metrics::PANEL_ICON_SIZE,
            ),
            img,
            1.0,
        );
        x += metrics::PANEL_ICON_SIZE as i32;
        if let (BatteryState::Present { level_pct, .. }, Some(text)) =
            (&self.indicators.battery, self.battery_text())
        {
            x += metrics::PANEL_INDICATOR_GAP;
            let img = self.glyphs.glyph(
                Glyph::Battery(*level_pct),
                theme.panel_text,
                metrics::PANEL_ICON_SIZE,
            );
            scene.image(
                Rect::new(
                    x,
                    icon_y,
                    metrics::PANEL_ICON_SIZE,
                    metrics::PANEL_ICON_SIZE,
                ),
                img,
                1.0,
            );
            x += metrics::PANEL_ICON_SIZE as i32 + 4;
            scene.text(
                &text,
                x,
                layout.indicators.y
                    + (layout.indicators.height as i32 - metrics::PANEL_BATTERY_FONT_SIZE as i32)
                        / 2,
                TextStyle::new(metrics::PANEL_BATTERY_FONT_SIZE, theme.panel_text)
                    .weight(FontWeight::Medium),
                None,
            );
        }
        scene
    }

    /// Região clicável em (x, y) (px lógicos).
    pub fn hit_test(&self, x: i32, y: i32, renderer: &mut dyn Renderer) -> PanelHit {
        let layout = self.layout(renderer);
        if layout.activities.contains(x, y) {
            PanelHit::Activities
        } else if layout.indicators.contains(x, y) {
            PanelHit::QuickSettings
        } else if layout.clock.contains(x, y) {
            PanelHit::DateMenu
        } else {
            PanelHit::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    fn model() -> PanelModel {
        let mut m = PanelModel::new(1280, 32);
        m.clock = LocalTime {
            year: 2026,
            month: 12,
            day: 20,
            weekday: 0,
            hour: 8,
            minute: 52,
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
        m.ipc_connected = true;
        m.workspace_count = 3;
        m.workspace_active = 0;
        m
    }

    #[test]
    fn layout_matches_mockup() {
        let m = model();
        let mut r = SoftwareRenderer::new(1280, 32).unwrap();
        let l = m.layout(&mut r);
        // Pílulas de 24 px centradas no painel de 32.
        assert_eq!(l.activities.height, 24);
        assert_eq!(l.activities.y, 4);
        assert_eq!(l.indicators.y, 4);
        assert_eq!(l.indicators.x + l.indicators.width as i32, 1280 - 8);
        // Relógio centrado.
        let center = l.clock.x + l.clock.width as i32 / 2;
        assert!((center - 640).abs() <= 1);
        // Workspaces: ativo 22×8, demais 8×8.
        assert_eq!(l.workspaces.len(), 3);
        assert_eq!(l.workspaces[0].width, 22);
        assert_eq!(l.workspaces[1].width, 8);
        assert!(l.workspaces[0].x > l.activities.x + l.activities.width as i32);
    }

    #[test]
    fn scene_has_pills_clock_and_battery() {
        let mut m = model();
        let mut r = SoftwareRenderer::new(1280, 32).unwrap();
        let scene = m.build_scene(&Theme::dark(), &mut r);
        // Clear transparente + fundo sólido por cima: a cena
        // compõe sobre a grade sem apagar o fundo dela.
        assert!(matches!(
            scene.commands[0],
            polvo_renderer::DrawCommand::Clear(c) if c.a == 0
        ));
        assert!(scene.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { color, .. }
                if *color == Theme::dark().panel_bg
        )));
        let texts: Vec<&str> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"Atividades"));
        assert!(texts.contains(&"dom 20 dez  08:52"));
        assert!(texts.contains(&"87%"));
        // Sem título de janela nem "Config" (mockup não tem).
        assert!(!texts.contains(&"Config"));
        // Três ícones de traço (rede/som/bateria).
        let images = scene
            .commands
            .iter()
            .filter(|c| matches!(c, polvo_renderer::DrawCommand::Image { .. }))
            .count();
        assert_eq!(images, 3);
    }

    #[test]
    fn hit_test_finds_activities_and_indicators() {
        let m = model();
        let mut r = SoftwareRenderer::new(1280, 32).unwrap();
        let l = m.layout(&mut r);
        assert_eq!(
            m.hit_test(l.activities.x + 2, 16, &mut r),
            PanelHit::Activities
        );
        assert_eq!(
            m.hit_test(l.indicators.x + 2, 16, &mut r),
            PanelHit::QuickSettings
        );
        assert_eq!(m.hit_test(640, 16, &mut r), PanelHit::DateMenu);
    }

    #[test]
    fn tick_detects_minute_change() {
        let mut m = model();
        let same = m.clock;
        assert!(!m.tick(same, m.indicators.clone()));
        let mut next = same;
        next.minute = 53;
        assert!(m.tick(next, m.indicators.clone()));
    }

    #[test]
    fn no_battery_no_percentage() {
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
        assert!(!texts.iter().any(|t| t.contains('%')));
    }
}
