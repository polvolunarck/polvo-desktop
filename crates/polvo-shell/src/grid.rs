//! Grade de aplicativos: catálogo real, busca, categorias,
//! favoritos, lançamento.
//!
//! Os resultados vêm do `SearchIndex` sobre o catálogo (sem
//! catálogo fictício). Célula de 104x104 com ícone de 48 px e
//! nome truncado; favorito tem um ponto de destaque. Ícone PNG
//! decodificado de verdade; sem ícone, azulejo com a inicial.
//! A grade é re-montada quando a consulta muda ou o catálogo
//! muda (`needs_rescan`).

use polvo_apps::icons::IconCache;
use polvo_apps::search::SearchIndex;
use polvo_apps::{Catalog, DesktopEntry};
use polvo_renderer::{Rect, Renderer, Scene, TextStyle};

use crate::theme::Theme;
use crate::util::truncate_text;

/// Um resultado da grade (entrada + pontuação + favorito).
#[derive(Debug, Clone)]
pub struct GridResult {
    pub entry: DesktopEntry,
    pub score: u32,
    pub favorite: bool,
}

pub struct GridModel {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub results: Vec<GridResult>,
    pub width: u32,
    pub height: u32,
}

impl GridModel {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            open: false,
            query: String::new(),
            selected: 0,
            results: Vec::new(),
            width,
            height,
        }
    }

    /// Re-monta os resultados para a consulta atual.
    pub fn rebuild(&mut self, catalog: &Catalog, favorites: &[String]) {
        let index = SearchIndex::new(catalog);
        let hits = index.search(&self.query, 0);
        self.results = hits
            .into_iter()
            .map(|h| GridResult {
                favorite: favorites.iter().any(|f| f == &h.entry.id),
                entry: h.entry.clone(),
                score: h.score,
            })
            .collect();
        if self.selected >= self.results.len() {
            self.selected = self.results.len().saturating_sub(1);
        }
    }

    /// Categorias presentes nos resultados (para filtro futuro).
    /// Hoje só lista; o filtro por categoria é Fase 5.
    pub fn categories(&self) -> Vec<String> {
        let mut cats: Vec<String> = self
            .results
            .iter()
            .flat_map(|r| r.entry.categories.iter().cloned())
            .collect();
        cats.sort();
        cats.dedup();
        cats
    }

    /// Geometria das células: (colunas, área, largura, altura).
    pub fn cell_layout(&self) -> (u32, Rect, u32, u32) {
        let cols = ((self.width.saturating_sub(48)) / 120).max(1);
        let area = Rect::new(24, 120, self.width - 48, self.height.saturating_sub(144));
        (cols, area, 104, 104)
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            self.selected = 0;
            return;
        }
        let next = self.selected as isize + delta;
        self.selected = next.clamp(0, self.results.len() as isize - 1) as usize;
    }

    pub fn move_selection_by_row(&mut self, delta: isize) {
        let (cols, _, _, _) = self.cell_layout();
        self.move_selection(delta * cols as isize);
    }

    pub fn selected(&self) -> Option<&GridResult> {
        self.results.get(self.selected)
    }

    /// Cena da grade.
    pub fn build_scene(
        &self,
        theme: &Theme,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        scene.clear(theme.overlay_bg);
        crate::theme::draw_wallpaper(&mut scene, theme, Rect::new(0, 0, self.width, self.height));
        let title_style = TextStyle::new(20.0, theme.card_text).bold();
        scene.text("Aplicativos", 24, 24, title_style, None);
        let search_rect = Rect::new(24, 64, (self.width - 48).min(480), 36);
        scene.fill_rect(search_rect, theme.card_bg, 18);
        let query = if self.query.is_empty() {
            "Buscar aplicativos…".to_string()
        } else {
            self.query.clone()
        };
        let qstyle = if self.query.is_empty() {
            TextStyle::new(14.0, theme.card_text_dim)
        } else {
            TextStyle::new(14.0, theme.card_text)
        };
        scene.text(&query, search_rect.x + 12, search_rect.y + 10, qstyle, None);
        let (cols, area, cw, ch) = self.cell_layout();
        let gap = 16i32;
        for (i, result) in self.results.iter().enumerate() {
            let col = (i as u32 % cols) as i32;
            let row = (i as u32 / cols) as i32;
            let rect = Rect::new(
                area.x + col * (cw as i32 + gap),
                area.y + 8 + row * (ch as i32 + gap),
                cw,
                ch,
            );
            let selected = i == self.selected;
            if selected {
                scene.fill_rect(rect, theme.card_bg_selected, 10);
                scene.border(rect, polvo_renderer::Border::new(2, theme.accent), 10);
            }
            let icon_rect = Rect::new(rect.x + 28, rect.y + 10, 48, 48);
            let mut drew = false;
            if let Some(icon_name) = &result.entry.icon {
                if let Some(img) = icons.get(icon_name) {
                    scene.image(icon_rect, img, 1.0);
                    drew = true;
                }
            }
            if !drew {
                scene.fill_rect(icon_rect, theme.dock_icon_bg, 10);
                let initial = result
                    .entry
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_string());
                let (tw, _) = renderer.measure_text(&initial, 24.0);
                scene.text(
                    &initial,
                    icon_rect.x + (48 - tw as i32) / 2,
                    icon_rect.y + 12,
                    TextStyle::new(24.0, theme.card_text),
                    None,
                );
            }
            if result.favorite {
                let dot = Rect::new(rect.x + rect.width as i32 / 2 - 3, rect.y + 66, 6, 6);
                scene.fill_rect(dot, theme.accent, 3);
            }
            let name = truncate_text(&result.entry.name, (cw - 12) as f32, 12.0, renderer);
            let (tw, _) = renderer.measure_text(&name, 12.0);
            scene.text(
                &name,
                rect.x + (cw as i32 - tw as i32) / 2,
                rect.y + 76,
                TextStyle::new(12.0, theme.card_text),
                None,
            );
        }
        if self.results.is_empty() {
            let msg = if self.query.is_empty() {
                "Nenhum aplicativo instalado."
            } else {
                "Nenhum aplicativo encontrado."
            };
            scene.text(
                msg,
                24,
                160,
                TextStyle::new(14.0, theme.card_text_dim),
                None,
            );
        }
        scene
    }

    /// Índice do resultado em (x, y), se houver.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        let (cols, area, cw, ch) = self.cell_layout();
        let gap = 16i32;
        for (i, _) in self.results.iter().enumerate() {
            let col = (i as u32 % cols) as i32;
            let row = (i as u32 / cols) as i32;
            let rect = Rect::new(
                area.x + col * (cw as i32 + gap),
                area.y + 8 + row * (ch as i32 + gap),
                cw,
                ch,
            );
            if rect.contains(x, y) {
                return Some(i);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    #[test]
    fn rebuild_empty_query_lists_all_apps() {
        let cat = Catalog::scan();
        let mut grid = GridModel::new(1920, 1080);
        grid.rebuild(&cat, &[]);
        assert_eq!(grid.results.len(), cat.len());
        assert!(!grid.results.is_empty());
    }

    #[test]
    fn rebuild_query_filters() {
        let cat = Catalog::scan();
        let mut grid = GridModel::new(1920, 1080);
        grid.query = "libreoffice".to_string();
        grid.rebuild(&cat, &[]);
        assert!(!grid.results.is_empty());
        assert_eq!(grid.results[0].entry.id, "libreoffice-startcenter");
    }

    #[test]
    fn rebuild_marks_favorites() {
        let cat = Catalog::scan();
        let mut grid = GridModel::new(1920, 1080);
        grid.rebuild(&cat, &["libreoffice-startcenter".to_string()]);
        let fav = grid
            .results
            .iter()
            .find(|r| r.entry.id == "libreoffice-startcenter")
            .unwrap();
        assert!(fav.favorite);
    }

    #[test]
    fn categories_come_from_results() {
        let cat = Catalog::scan();
        let mut grid = GridModel::new(1920, 1080);
        grid.rebuild(&cat, &[]);
        let cats = grid.categories();
        assert!(cats.iter().any(|c| c == "Office"));
    }

    #[test]
    fn selection_moves_and_clamps() {
        let cat = Catalog::scan();
        let mut grid = GridModel::new(1920, 1080);
        grid.rebuild(&cat, &[]);
        assert!(!grid.results.is_empty());
        let last = grid.results.len() - 1;
        grid.move_selection(1);
        assert_eq!(grid.selected, 1.min(last));
        grid.move_selection(-5);
        assert_eq!(grid.selected, 0);
        grid.move_selection(10_000);
        assert_eq!(grid.selected, last);
    }

    #[test]
    fn scene_draws_icons_and_names() {
        let cat = Catalog::scan();
        let mut grid = GridModel::new(1920, 1080);
        grid.rebuild(&cat, &[]);
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(1920, 1080).unwrap();
        let scene = grid.build_scene(&Theme::dark(), &mut icons, &mut r);
        // O ícone do LibreOffice (PNG real) vira comando Image.
        assert!(scene
            .commands
            .iter()
            .any(|c| matches!(c, polvo_renderer::DrawCommand::Image { .. })));
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Aplicativos"));
        assert!(texts.iter().any(|t| t == "LibreOffice"));
    }

    #[test]
    fn empty_query_with_no_apps_is_honest() {
        let cat = Catalog::new();
        let mut grid = GridModel::new(800, 600);
        grid.rebuild(&cat, &[]);
        assert!(grid.results.is_empty());
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(800, 600).unwrap();
        let scene = grid.build_scene(&Theme::dark(), &mut icons, &mut r);
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("Nenhum aplicativo")));
    }
}
