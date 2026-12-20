//! Overview própria: workspaces, janelas abertas, busca integrada.
//!
//! Não depende do overview do Niri: os cartões são construídos do
//! estado IPC (título/app_id/ícone) — no compositor próprio, o
//! estado real vindo do socket IPC dele (ADR 0050). Nenhum dos
//! dois fornece miniaturas via IPC — os cartões mostram título,
//! app, workspace e ícone, sem fingir miniatura (miniatura de
//! verdade exigiria capturar buffers no compositor: custo e
//! risco altos no hardware alvo, decisão registrada na ADR).
//! Mostra as janelas de TODOS os workspaces (ordenadas por
//! workspace), com o workspace e o estado minimizada no cartão:
//! clicar numa janela foca e troca de workspace se preciso;
//! clicar numa pílula troca de workspace e o overview fica
//! aberto mostrando o estado novo; Esc fecha. Fechar
//! (`CloseWindow`) é ação real via IPC; arrastar não existe.

use polvo_apps::icons::IconCache;
use polvo_apps::search::normalize;
use polvo_apps::Catalog;
use polvo_ipc::{Window, Workspace};
use polvo_renderer::{Rect, Renderer, Scene, TextStyle};

use crate::theme::Theme;
use crate::util::truncate_text;

/// Região clicável do overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverviewHit {
    Workspace(usize),
    Window(usize),
    SearchField,
    None,
}

pub struct OverviewModel {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
    pub width: u32,
    pub height: u32,
}

impl OverviewModel {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            open: false,
            query: String::new(),
            selected: 0,
            workspaces: Vec::new(),
            windows: Vec::new(),
            width,
            height,
        }
    }

    /// Workspace focado (ou o primeiro ativo, ou nenhum).
    pub fn focused_workspace(&self) -> Option<&Workspace> {
        self.workspaces
            .iter()
            .find(|w| w.is_focused)
            .or_else(|| self.workspaces.iter().find(|w| w.is_active))
    }

    /// Índice (1-based) do workspace de uma janela, para o
    /// rótulo do cartão e a ordenação.
    fn workspace_idx(&self, window: &Window) -> u8 {
        window
            .workspace_id
            .and_then(|id| self.workspaces.iter().find(|w| w.id == id))
            .map(|w| w.idx)
            .unwrap_or(0)
    }

    /// Janelas de todos os workspaces, ordenadas por
    /// workspace e id, filtradas pela busca.
    pub fn filtered_windows(&self) -> Vec<&Window> {
        let q = normalize(self.query.trim());
        let mut windows: Vec<&Window> = self
            .windows
            .iter()
            .filter(|w| {
                if q.is_empty() {
                    return true;
                }
                let hay = normalize(&format!(
                    "{} {}",
                    w.display_title(),
                    w.app_id.clone().unwrap_or_default()
                ));
                hay.contains(&q)
            })
            .collect();
        windows.sort_by_key(|w| (self.workspace_idx(w), w.id));
        windows
    }

    /// Geometria dos cartões (colunas conforme a largura).
    pub fn card_layout(&self) -> (u32, Rect, u32, u32) {
        // (colunas, área dos cartões, largura, altura do cartão)
        let cols = ((self.width.saturating_sub(48)) / 256).max(1);
        let area = Rect::new(24, 152, self.width - 48, self.height.saturating_sub(176));
        (cols, area, 240, 110)
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.filtered_windows().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = self.selected as isize + delta;
        self.selected = next.clamp(0, len as isize - 1) as usize;
    }

    pub fn move_selection_by_column(&mut self, delta: isize) {
        let (cols, _, _, _) = self.card_layout();
        self.move_selection(delta * cols as isize);
    }

    pub fn selected_window(&self) -> Option<&Window> {
        self.filtered_windows().get(self.selected).copied()
    }

    /// Cena do overview.
    pub fn build_scene(
        &self,
        theme: &Theme,
        catalog: &Catalog,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        scene.fill_rect(
            Rect::new(0, 0, self.width, self.height),
            theme.overlay_bg,
            0,
        );
        let title_style = TextStyle::new(20.0, theme.card_text).bold();
        scene.text("Visão geral", 24, 24, title_style, None);
        // Campo de busca.
        let search_rect = Rect::new(24, 64, (self.width - 48).min(480), 36);
        scene.fill_rect(search_rect, theme.card_bg, 8);
        let query = if self.query.is_empty() {
            "Buscar janelas e aplicativos…".to_string()
        } else {
            self.query.clone()
        };
        let qstyle = if self.query.is_empty() {
            TextStyle::new(14.0, theme.card_text_dim)
        } else {
            TextStyle::new(14.0, theme.card_text)
        };
        scene.text(&query, search_rect.x + 12, search_rect.y + 10, qstyle, None);
        // Pílulas de workspaces.
        let mut x = 24i32;
        let pill_y = 112;
        for ws in self.workspaces.iter() {
            let name = ws.display_name();
            let (tw, _) = renderer.measure_text(&name, 14.0);
            let w = tw as i32 + 24;
            let rect = Rect::new(x, pill_y, w as u32, 28);
            let bg = if ws.is_focused {
                theme.accent
            } else {
                theme.card_bg
            };
            let fg = if ws.is_focused {
                theme.accent_text
            } else {
                theme.card_text
            };
            scene.fill_rect(rect, bg, 14);
            scene.text(
                &name,
                rect.x + 12,
                rect.y + 6,
                TextStyle::new(14.0, fg),
                None,
            );
            x += w + 8;
        }
        // Cartões de janelas.
        let (cols, area, cw, ch) = self.card_layout();
        let wins = self.filtered_windows();
        let gap = 16i32;
        for (i, win) in wins.iter().enumerate() {
            let col = (i as u32 % cols) as i32;
            let row = (i as u32 / cols) as i32;
            let rect = Rect::new(
                area.x + col * (cw as i32 + gap),
                area.y + 8 + row * (ch as i32 + gap),
                cw,
                ch,
            );
            let selected = i == self.selected;
            let bg = if selected {
                theme.card_bg_selected
            } else {
                theme.card_bg
            };
            scene.fill_rect(rect, bg, 10);
            if selected {
                scene.border(rect, polvo_renderer::Border::new(2, theme.accent), 10);
            }
            // Ícone do app (ou inicial).
            let app_id = win.app_id.clone().unwrap_or_default();
            let icon_name = catalog.by_app_id(&app_id).and_then(|e| e.icon.clone());
            let icon_rect = Rect::new(rect.x + 12, rect.y + 12, 32, 32);
            let mut drew = false;
            if let Some(name) = icon_name {
                if let Some(img) = icons.get(&name) {
                    scene.image(icon_rect, img, 1.0);
                    drew = true;
                }
            }
            if !drew {
                let initial = app_id
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_string());
                scene.text(
                    &initial,
                    icon_rect.x + 8,
                    icon_rect.y + 6,
                    TextStyle::new(20.0, theme.card_text),
                    None,
                );
            }
            let title = truncate_text(&win.display_title(), (cw - 24) as f32, 14.0, renderer);
            scene.text(
                &title,
                rect.x + 12,
                rect.y + 52,
                TextStyle::new(14.0, theme.card_text),
                None,
            );
            let app = truncate_text(&app_id, (cw - 24) as f32, 12.0, renderer);
            scene.text(
                &app,
                rect.x + 12,
                rect.y + 74,
                TextStyle::new(12.0, theme.card_text_dim),
                None,
            );
            // Estado real: workspace da janela, minimizada,
            // em foco — nada inventado.
            let ws_idx = self.workspace_idx(win);
            let mut status = if ws_idx > 0 {
                format!("Área {ws_idx}")
            } else {
                String::new()
            };
            if win.is_minimized {
                if !status.is_empty() {
                    status.push_str(" · ");
                }
                status.push_str("minimizada");
            }
            if win.is_focused {
                if !status.is_empty() {
                    status.push_str(" · ");
                }
                status.push_str("em foco");
            }
            if !status.is_empty() {
                scene.text(
                    &status,
                    rect.x + 12,
                    rect.y + 92,
                    TextStyle::new(11.0, theme.accent),
                    None,
                );
            }
        }
        if wins.is_empty() {
            scene.text(
                "Nenhuma janela aberta.",
                24,
                160,
                TextStyle::new(14.0, theme.card_text_dim),
                None,
            );
        }
        scene
    }

    /// Região clicável em (x, y).
    pub fn hit_test(&self, x: i32, y: i32, renderer: &mut dyn Renderer) -> OverviewHit {
        // Campo de busca.
        let search_rect = Rect::new(24, 64, (self.width - 48).min(480), 36);
        if search_rect.contains(x, y) {
            return OverviewHit::SearchField;
        }
        // Pílulas de workspaces.
        let mut px = 24i32;
        for (i, ws) in self.workspaces.iter().enumerate() {
            let (tw, _) = renderer.measure_text(&ws.display_name(), 14.0);
            let w = tw as i32 + 24;
            if Rect::new(px, 112, w as u32, 28).contains(x, y) {
                return OverviewHit::Workspace(i);
            }
            px += w + 8;
        }
        // Cartões.
        let (cols, area, cw, ch) = self.card_layout();
        let gap = 16i32;
        let wins = self.filtered_windows();
        for (i, _) in wins.iter().enumerate() {
            let col = (i as u32 % cols) as i32;
            let row = (i as u32 / cols) as i32;
            let rect = Rect::new(
                area.x + col * (cw as i32 + gap),
                area.y + 8 + row * (ch as i32 + gap),
                cw,
                ch,
            );
            if rect.contains(x, y) {
                return OverviewHit::Window(i);
            }
        }
        OverviewHit::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, app_id: &str, ws: u64, title: &str, focused: bool) -> Window {
        Window {
            id,
            title: Some(title.to_string()),
            app_id: Some(app_id.to_string()),
            pid: None,
            workspace_id: Some(ws),
            is_focused: focused,
            is_floating: false,
            is_minimized: false,
        }
    }

    fn workspace(id: u64, idx: u8, focused: bool, active: bool) -> Workspace {
        Workspace {
            id,
            idx,
            name: None,
            output: Some("HDMI-A-1".to_string()),
            is_active: active,
            is_focused: focused,
            active_window_id: None,
        }
    }

    fn model() -> OverviewModel {
        let mut m = OverviewModel::new(1920, 1080);
        m.workspaces = vec![workspace(1, 1, true, true), workspace(2, 2, false, false)];
        m.windows = vec![
            window(1, "foot", 1, "Terminal", true),
            window(2, "org.gnome.Epiphany", 1, "Polvo OS — Epiphany", false),
            window(3, "foot", 2, "Terminal 2", false),
        ];
        m
    }

    #[test]
    fn filtered_windows_all_workspaces_ordered() {
        // Todas as janelas (clicar foca e troca de workspace
        // se preciso), ordenadas por workspace.
        let m = model();
        let wins = m.filtered_windows();
        assert_eq!(wins.len(), 3);
        assert_eq!(wins.iter().map(|w| w.id).collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn query_filters_by_title_and_app() {
        let mut m = model();
        m.query = "epiphany".to_string();
        let wins = m.filtered_windows();
        assert_eq!(wins.len(), 1);
        assert_eq!(wins[0].id, 2);
        m.query = "terminal".to_string();
        assert_eq!(m.filtered_windows().len(), 2);
    }

    #[test]
    fn selection_clamps_and_moves() {
        let mut m = model();
        assert_eq!(m.selected_window().unwrap().id, 1);
        m.move_selection(1);
        assert_eq!(m.selected_window().unwrap().id, 2);
        m.move_selection(5);
        assert_eq!(m.selected_window().unwrap().id, 3);
        m.move_selection(-5);
        assert_eq!(m.selected_window().unwrap().id, 1);
    }

    #[test]
    fn scene_shows_workspaces_and_cards() {
        use polvo_renderer_software::SoftwareRenderer;
        let m = model();
        let cat = Catalog::scan();
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(1920, 1080).unwrap();
        let scene = m.build_scene(&Theme::dark(), &cat, &mut icons, &mut r);
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Visão geral"));
        assert!(texts.iter().any(|t| t == "Área 1"));
        assert!(texts.iter().any(|t| t == "Terminal"));
        assert!(texts.iter().any(|t| t.contains("Epiphany")));
    }

    #[test]
    fn empty_workspace_shows_honest_message() {
        use polvo_renderer_software::SoftwareRenderer;
        let mut m = OverviewModel::new(1920, 1080);
        m.workspaces = vec![workspace(1, 1, true, true)];
        let cat = Catalog::scan();
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(1920, 1080).unwrap();
        let scene = m.build_scene(&Theme::dark(), &cat, &mut icons, &mut r);
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("Nenhuma janela")));
    }
}
