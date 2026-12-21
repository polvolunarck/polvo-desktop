//! Grade de aplicativos (mockup AppGrid, etapa visual 2):
//! fundo da overview, busca 420×40 centrada, 6 colunas de
//! ícones 72×72 raio 18 com nome 13/500, páginas com pílula
//! 22×8 + bolinhas 8×8 e dock visível embaixo (composto
//! pelo `Shell`, com "Mostrar aplicativos" realçado).
//!
//! Os resultados vêm do `SearchIndex` sobre o catálogo (sem
//! catálogo fictício). Ícone real do tema quando o app é
//! genérico para nós; conhecido ganha o azulejo colorido do
//! mockup. Favorito tem um ponto de destaque sob o nome.

use polvo_apps::icons::IconCache;
use polvo_apps::search::SearchIndex;
use polvo_apps::{Catalog, DesktopEntry};
use polvo_renderer::{FontWeight, Rect, Renderer, Scene, TextStyle};

use crate::icons::{app_tile, Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;
use crate::util::truncate_text;
use crate::widgets;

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
    /// Página atual (0-based); segue a seleção.
    pub page: usize,
    glyphs: GlyphCache,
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
            page: 0,
            glyphs: GlyphCache::new(),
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
        self.page = self.page_of(self.selected);
    }

    /// Categorias presentes nos resultados.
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

    /// Fileiras por página (a 720p: 3 fileiras = 18 apps,
    /// como no mockup; o dock e os pontinhos ficam livres).
    pub fn rows_per_page(&self) -> u32 {
        let avail = self.height as i32 - metrics::GRID_TOP - 170;
        (avail / metrics::GRID_ROW_H as i32).max(1) as u32
    }

    pub fn page_size(&self) -> usize {
        (metrics::GRID_COLUMNS * self.rows_per_page()) as usize
    }

    pub fn page_count(&self) -> usize {
        if self.results.is_empty() {
            1
        } else {
            self.results.len().div_ceil(self.page_size())
        }
    }

    fn page_of(&self, index: usize) -> usize {
        index / self.page_size().max(1)
    }

    /// Campo de busca 420×40 centrado a 52 px do topo.
    pub fn search_rect(&self) -> Rect {
        let w = metrics::SEARCH_W.min(self.width.saturating_sub(32));
        Rect::new(
            (self.width as i32 - w as i32) / 2,
            metrics::GRID_SEARCH_TOP,
            w,
            metrics::SEARCH_H,
        )
    }

    /// Retângulo da célula `index` dentro da página dela
    /// (área de 900 px centrada a 1280, 6 colunas).
    pub fn cell_rect(&self, index: usize) -> Rect {
        let cols = metrics::GRID_COLUMNS as i32;
        let cell_w = metrics::GRID_CELL_W as i32;
        let area_w = (cols * cell_w).min(self.width as i32 - 32);
        let cw = area_w / cols;
        let x0 = (self.width as i32 - area_w) / 2;
        let in_page = index % self.page_size().max(1);
        let col = in_page as i32 % cols;
        let row = in_page as i32 / cols;
        Rect::new(
            x0 + col * cw,
            metrics::GRID_TOP + row * metrics::GRID_ROW_H as i32,
            cw as u32,
            metrics::GRID_ROW_H,
        )
    }

    /// Retângulos do indicador de páginas (pílula ativa +
    /// bolinhas), centrados acima do dock.
    pub fn page_dot_rects(&self) -> Vec<Rect> {
        let count = self.page_count();
        if count <= 1 {
            // Mockup mostra pílula + bolinha mesmo com 2
            // páginas de apps; com 1 página, só a pílula.
            let w = metrics::GRID_PAGE_ACTIVE_W as i32;
            return vec![Rect::new(
                (self.width as i32 - w) / 2,
                self.page_dots_y(),
                w as u32,
                metrics::GRID_PAGE_DOT,
            )];
        }
        let gap = metrics::GRID_PAGE_GAP;
        let total: i32 = (0..count)
            .map(|i| {
                if i == self.page {
                    metrics::GRID_PAGE_ACTIVE_W as i32
                } else {
                    metrics::GRID_PAGE_DOT as i32
                }
            })
            .sum::<i32>()
            + gap * (count as i32 - 1);
        let mut x = (self.width as i32 - total) / 2;
        (0..count)
            .map(|i| {
                let w = if i == self.page {
                    metrics::GRID_PAGE_ACTIVE_W
                } else {
                    metrics::GRID_PAGE_DOT
                };
                let rect = Rect::new(x, self.page_dots_y(), w, metrics::GRID_PAGE_DOT);
                x += w as i32 + gap;
                rect
            })
            .collect()
    }

    fn page_dots_y(&self) -> i32 {
        // 540 a 720p: acima do dock flutuante.
        (self.height as i32 - 180).max(metrics::GRID_TOP)
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            self.selected = 0;
            return;
        }
        let next = self.selected as isize + delta;
        self.selected = next.clamp(0, self.results.len() as isize - 1) as usize;
        self.page = self.page_of(self.selected);
    }

    pub fn move_selection_by_row(&mut self, delta: isize) {
        self.move_selection(delta * metrics::GRID_COLUMNS as isize);
    }

    pub fn selected(&self) -> Option<&GridResult> {
        self.results.get(self.selected)
    }

    /// Cena da grade (sem painel/dock: o `Shell` compõe os
    /// dois por cima, como na overview).
    pub fn build_scene(
        &mut self,
        theme: &Theme,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        let full = Rect::new(0, 0, self.width, self.height);
        scene.clear(theme.overlay_bg);
        crate::theme::draw_overview_background(&mut scene, theme, full);
        let search_rect = self.search_rect();
        let query = self.query.clone();
        widgets::search_field(
            &mut scene,
            renderer,
            &mut self.glyphs,
            theme,
            search_rect,
            &query,
            "Digite para pesquisar",
            None,
            metrics::FONT_BODY,
        );
        if self.results.is_empty() {
            let msg = if self.query.is_empty() {
                "Nenhum aplicativo instalado."
            } else {
                "Nenhum aplicativo encontrado."
            };
            let (w, _) = renderer.measure_text(msg, metrics::FONT_BODY);
            scene.text(
                msg,
                (self.width as i32 - w as i32) / 2,
                metrics::GRID_TOP + 40,
                TextStyle::new(metrics::FONT_BODY, theme.card_text_dim),
                None,
            );
        }
        let start = self.page * self.page_size();
        let end = (start + self.page_size()).min(self.results.len());
        for i in start..end {
            let result = &self.results[i];
            let cell = self.cell_rect(i);
            let icon = metrics::GRID_ICON;
            let icon_rect = Rect::new(
                cell.x + (cell.width as i32 - icon as i32) / 2,
                cell.y,
                icon,
                icon,
            );
            if i == self.selected && !self.query.is_empty() {
                // Seleção visível ao buscar (foco de lista).
                scene.fill_rect(
                    Rect::new(cell.x + 8, cell.y - 8, cell.width - 16, cell.height - 16),
                    theme.focus_bg,
                    metrics::RADIUS_GRID_ICON,
                );
            }
            let (bg, glyph) = app_tile(&result.entry.app_id, &result.entry.name);
            let mut drew = false;
            if glyph == Glyph::Generic {
                if let Some(icon_name) = &result.entry.icon {
                    if let Some(img) = icons.get(icon_name) {
                        scene.fill_rect(icon_rect, theme.dock_icon_bg, metrics::RADIUS_GRID_ICON);
                        let inner =
                            Rect::new(icon_rect.x + 10, icon_rect.y + 10, icon - 20, icon - 20);
                        scene.image(inner, img, 1.0);
                        drew = true;
                    }
                }
            }
            if !drew {
                let img = self
                    .glyphs
                    .tile_radius(glyph, bg, icon, metrics::RADIUS_GRID_ICON);
                scene.image(icon_rect, img, 1.0);
                if glyph == Glyph::Generic {
                    let initial = result
                        .entry
                        .name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "?".to_string());
                    widgets::centered_text(
                        &mut scene,
                        renderer,
                        icon_rect,
                        &initial,
                        28.0,
                        FontWeight::Semibold,
                        theme.card_text,
                    );
                }
            }
            let name = truncate_text(
                &result.entry.name,
                (cell.width - 16) as f32,
                metrics::FONT_LABEL,
                renderer,
            );
            let (tw, _) =
                renderer.measure_text_styled(&name, metrics::FONT_LABEL, FontWeight::Medium);
            scene.text(
                &name,
                cell.x + (cell.width as i32 - tw as i32) / 2,
                cell.y + icon as i32 + 10,
                TextStyle::new(metrics::FONT_LABEL, theme.card_text).weight(FontWeight::Medium),
                None,
            );
            if result.favorite {
                let dot = Rect::new(
                    cell.x + cell.width as i32 / 2 - 3,
                    cell.y + icon as i32 + 32,
                    6,
                    6,
                );
                scene.fill_rect(dot, theme.accent, 3);
            }
        }
        // Indicador de páginas.
        for (i, rect) in self.page_dot_rects().iter().enumerate() {
            let color = if i == self.page {
                theme.card_text
            } else {
                polvo_renderer::Color::rgba(
                    theme.card_text.r,
                    theme.card_text.g,
                    theme.card_text.b,
                    102,
                )
            };
            scene.fill_rect(*rect, color, metrics::GRID_PAGE_DOT / 2);
        }
        scene
    }

    /// Índice do resultado em (x, y) na página atual.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        let start = self.page * self.page_size();
        let end = (start + self.page_size()).min(self.results.len());
        (start..end).find(|&i| self.cell_rect(i).contains(x, y))
    }

    /// Página clicada no indicador, se houver.
    pub fn hit_page(&self, x: i32, y: i32) -> Option<usize> {
        self.page_dot_rects()
            .iter()
            .position(|r| r.inflate(6, 10).contains(x, y))
    }

    pub fn set_page(&mut self, page: usize) {
        self.page = page.min(self.page_count() - 1);
        let first = self.page * self.page_size();
        if first < self.results.len() {
            self.selected = first;
        }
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
        assert!(texts.iter().any(|t| t == "Digite para pesquisar"));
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
