//! Dock flutuante do tema (mockup do usuário, ADR 0053):
//! pílula translúcida centrada, 14 px acima da borda inferior,
//! azulejos coloridos de 44 px com glifo de traço branco, ponto
//! branco sob app aberto e "Mostrar aplicativos" (grade 3×3) à
//! direita, separado por linha vertical. A superfície é a faixa
//! inferior inteira (transparente fora da pílula, com região de
//! entrada só na pílula) e vive na camada Top — sempre acima
//! das janelas, inclusive snap/maximizada (defeito da prova VM).
//!
//! Ordem: favoritos primeiro (na ordem do config), depois apps em
//! execução que não são favoritos (por nome), grade por último.
//! Clique esquerdo: lança (se parado) ou foca a primeira janela
//! (se rodando; se já focada, foca a próxima janela do app).
//! Clique direito: alterna favorito (persiste no TOML).

use polvo_apps::icons::IconCache;
use polvo_apps::Catalog;
use polvo_ipc::Window;
use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, TextStyle};

use crate::icons::{app_tile, Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;

/// Item do dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockItem {
    /// Id `.desktop` (vazio para o lançador "Apps" e para apps sem
    /// catálogo — nesses casos `app_id` identifica).
    pub desktop_id: String,
    pub name: String,
    pub icon: Option<String>,
    pub app_id: String,
    pub running: bool,
    pub window_ids: Vec<u64>,
    pub focused: bool,
    /// Item fixo "Apps" (abre a grade), não é um app.
    pub is_launcher: bool,
}

impl DockItem {
    fn launcher() -> Self {
        Self {
            desktop_id: String::new(),
            name: "Mostrar aplicativos".to_string(),
            icon: None,
            app_id: "polvo-grid".to_string(),
            running: false,
            window_ids: Vec::new(),
            focused: false,
            is_launcher: true,
        }
    }
}

pub struct DockModel {
    /// Largura da saída (a superfície é a faixa inteira).
    pub width: u32,
    /// Altura da superfície (pílula + margem inferior).
    pub height: u32,
    pub items: Vec<DockItem>,
    /// "Mostrar aplicativos" realçado (grade aberta).
    pub launcher_highlight: bool,
    pub favorites: Vec<String>,
    glyphs: GlyphCache,
}

/// Altura da pílula do dock (padding + azulejo).
pub fn dock_pill_height() -> u32 {
    (metrics::DOCK_PADDING.0 + metrics::DOCK_ICON_TILE as i32 + metrics::DOCK_PADDING.2) as u32
}

/// Altura da superfície do dock (pílula + margem da borda).
pub fn dock_surface_height() -> u32 {
    dock_pill_height() + metrics::DOCK_MARGIN_BOTTOM as u32
}

impl DockModel {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            items: vec![DockItem::launcher()],
            launcher_highlight: false,
            favorites: Vec::new(),
            glyphs: GlyphCache::new(),
        }
    }

    /// Reconstrói os itens a partir do catálogo, das janelas do
    /// Niri e dos favoritos. Janelas são agrupadas por app_id.
    pub fn rebuild(&mut self, catalog: &Catalog, windows: &[Window], favorites: &[String]) {
        self.favorites = favorites.to_vec();
        // Agrupa janelas por app_id.
        let mut by_app: Vec<(String, Vec<&Window>)> = Vec::new();
        for w in windows {
            let app_id = w.app_id.clone().unwrap_or_default();
            if app_id.is_empty() {
                continue;
            }
            match by_app.iter_mut().find(|(id, _)| *id == app_id) {
                Some((_, list)) => list.push(w),
                None => by_app.push((app_id, vec![w])),
            }
        }
        let mut items: Vec<DockItem> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        // Favoritos primeiro.
        for fav in favorites {
            if let Some(entry) = catalog.get(fav) {
                let (running, window_ids, focused) = app_state(&by_app, &entry.app_id);
                items.push(DockItem {
                    desktop_id: entry.id.clone(),
                    name: entry.name.clone(),
                    icon: entry.icon.clone(),
                    app_id: entry.app_id.clone(),
                    running,
                    window_ids,
                    focused,
                    is_launcher: false,
                });
                seen.push(entry.app_id.clone());
            }
        }
        // Apps em execução que não são favoritos.
        let mut running: Vec<(String, Vec<&Window>)> = by_app
            .into_iter()
            .filter(|(id, _)| !seen.contains(id))
            .collect();
        running.sort_by_key(|a| app_display_name(catalog, &a.0));
        for (app_id, wins) in running {
            let (name, icon, desktop_id) = match catalog.by_app_id(&app_id) {
                Some(entry) => (entry.name.clone(), entry.icon.clone(), entry.id.clone()),
                None => (app_id.clone(), None, String::new()),
            };
            items.push(DockItem {
                desktop_id,
                name,
                icon,
                app_id,
                running: true,
                window_ids: wins.iter().map(|w| w.id).collect(),
                focused: wins.iter().any(|w| w.is_focused),
                is_launcher: false,
            });
        }
        // Grade ("Mostrar aplicativos") sempre por último, à
        // direita do separador, como na referência.
        items.push(DockItem::launcher());
        self.items = items;
    }

    /// Retângulo da pílula do dock (centrada, 14 px acima da
    /// borda inferior da superfície). Também é a região de
    /// entrada da superfície: fora dela o clique atravessa.
    pub fn pill_rect(&self) -> Rect {
        let n = self.items.len().max(1) as i32;
        let tile = metrics::DOCK_ICON_TILE as i32;
        // Ícones + espaços + separador (com respiro dos dois lados).
        let inner = n * tile
            + (n - 1) * metrics::DOCK_GAP
            + metrics::DOCK_GAP
            + metrics::DOCK_SEPARATOR_W as i32;
        let w = inner + metrics::DOCK_PADDING.3 + metrics::DOCK_PADDING.1;
        let h = dock_pill_height() as i32;
        Rect::new(
            (self.width as i32 - w) / 2,
            self.height as i32 - metrics::DOCK_MARGIN_BOTTOM - h,
            w as u32,
            h as u32,
        )
    }

    /// Retângulos dos azulejos, na ordem dos itens (grade por
    /// último, depois do separador).
    pub fn layout(&self) -> Vec<Rect> {
        let pill = self.pill_rect();
        let tile = metrics::DOCK_ICON_TILE as i32;
        let mut x = pill.x + metrics::DOCK_PADDING.3;
        let y = pill.y + metrics::DOCK_PADDING.0;
        let mut rects = Vec::with_capacity(self.items.len());
        for (i, _) in self.items.iter().enumerate() {
            if i + 1 == self.items.len() && self.items.len() > 1 {
                // Separador antes da grade.
                x += metrics::DOCK_SEPARATOR_W as i32 + metrics::DOCK_GAP;
            }
            rects.push(Rect::new(
                x,
                y,
                metrics::DOCK_ICON_TILE,
                metrics::DOCK_ICON_TILE,
            ));
            x += tile + metrics::DOCK_GAP;
        }
        rects
    }

    /// Retângulo do separador vertical (antes da grade).
    pub fn separator_rect(&self) -> Option<Rect> {
        if self.items.len() < 2 {
            return None;
        }
        let rects = self.layout();
        let grid = rects[rects.len() - 1];
        Some(Rect::new(
            grid.x - metrics::DOCK_GAP - metrics::DOCK_SEPARATOR_W as i32,
            grid.y + (metrics::DOCK_ICON_TILE as i32 - metrics::DOCK_SEPARATOR_H as i32) / 2,
            metrics::DOCK_SEPARATOR_W,
            metrics::DOCK_SEPARATOR_H,
        ))
    }

    /// Cena do dock. `icons` (ícones do tema do sistema) só é
    /// usado para app genérico com ícone real no catálogo; os
    /// conhecidos ganham o azulejo colorido do tema.
    pub fn build_scene(
        &mut self,
        theme: &Theme,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        scene.clear(Color::rgba(0, 0, 0, 0));
        let pill = self.pill_rect();
        // Sem sombra: a especificação reserva sombra para
        // janela/popup (a sombra antiga vazava dos cantos
        // arredondados — defeito relatado).
        scene.fill_rect(pill, theme.dock_bg, metrics::DOCK_RADIUS);
        if let Some(sep) = self.separator_rect() {
            scene.fill_rect(sep, theme.dock_separator, 0);
        }
        let rects = self.layout();
        for (item, rect) in self.items.iter().zip(rects.iter()) {
            if item.is_launcher {
                // Translúcido como no mockup; com a grade
                // aberta, realçado a 0,30.
                let bg = if self.launcher_highlight {
                    theme.dock_launcher_highlight
                } else {
                    theme.panel_pill_bg
                };
                scene.fill_rect(*rect, bg, metrics::DOCK_ICON_RADIUS);
                let img = self.glyphs.glyph(Glyph::Grid, theme.panel_text, 20);
                scene.image(Rect::new(rect.x + 12, rect.y + 12, 20, 20), img, 1.0);
            } else {
                let (bg, glyph) = app_tile(&item.app_id, &item.name);
                let mut drew_real = false;
                if glyph == Glyph::Generic {
                    if let Some(icon_name) = &item.icon {
                        if let Some(img) = icons.get(icon_name) {
                            scene.fill_rect(*rect, theme.dock_icon_bg, metrics::DOCK_ICON_RADIUS);
                            let inner = Rect::new(
                                rect.x + 6,
                                rect.y + 6,
                                rect.width - 12,
                                rect.height - 12,
                            );
                            scene.image(inner, img, 1.0);
                            drew_real = true;
                        }
                    }
                }
                if !drew_real {
                    let img = self.glyphs.tile(glyph, bg, metrics::DOCK_ICON_TILE);
                    scene.image(*rect, img, 1.0);
                    if glyph == Glyph::Generic {
                        // Inicial do app sobre o azulejo genérico.
                        let initial = item
                            .name
                            .chars()
                            .next()
                            .map(|c| c.to_uppercase().to_string())
                            .unwrap_or_else(|| "?".to_string());
                        let (tw, _) =
                            renderer.measure_text_styled(&initial, 18.0, FontWeight::Semibold);
                        scene.text(
                            &initial,
                            rect.x + (rect.width as i32 - tw as i32) / 2,
                            rect.y + 13,
                            TextStyle::new(18.0, Color::rgb(255, 255, 255))
                                .weight(FontWeight::Semibold),
                            None,
                        );
                    }
                }
            }
            if item.running {
                // Ponto branco de app aberto, sob o azulejo.
                let dot = Rect::new(
                    rect.x + rect.width as i32 / 2 - metrics::DOCK_RUNNING_DOT as i32 / 2,
                    rect.y + rect.height as i32 + 5,
                    metrics::DOCK_RUNNING_DOT,
                    metrics::DOCK_RUNNING_DOT,
                );
                scene.fill_rect(dot, theme.panel_text, metrics::DOCK_RUNNING_DOT / 2);
            }
        }
        scene
    }

    /// Índice do item em (x, y), se houver.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.layout().iter().position(|r| r.contains(x, y))
    }

    /// Alterna favorito. Retorna `true` se virou favorito.
    pub fn toggle_favorite(&mut self, desktop_id: &str) -> bool {
        if let Some(pos) = self.favorites.iter().position(|f| f == desktop_id) {
            self.favorites.remove(pos);
            false
        } else {
            self.favorites.push(desktop_id.to_string());
            true
        }
    }
}

fn app_state(by_app: &[(String, Vec<&Window>)], app_id: &str) -> (bool, Vec<u64>, bool) {
    match by_app.iter().find(|(id, _)| id == app_id) {
        Some((_, wins)) => (
            true,
            wins.iter().map(|w| w.id).collect(),
            wins.iter().any(|w| w.is_focused),
        ),
        None => (false, Vec::new(), false),
    }
}

fn app_display_name(catalog: &Catalog, app_id: &str) -> String {
    catalog
        .by_app_id(app_id)
        .map(|e| e.name.clone())
        .unwrap_or_else(|| app_id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    fn window(id: u64, app_id: &str, focused: bool) -> Window {
        Window {
            id,
            title: Some(format!("Janela {id}")),
            app_id: Some(app_id.to_string()),
            pid: None,
            workspace_id: Some(1),
            is_focused: focused,
            is_floating: false,
            is_minimized: false,
        }
    }

    #[test]
    fn rebuild_favorites_first_grid_last() {
        let cat = Catalog::scan();
        let mut dock = DockModel::new(1280, dock_surface_height());
        let wins = vec![
            window(1, "libreoffice-startcenter", true),
            window(2, "org.unknown.App", false),
        ];
        dock.rebuild(&cat, &wins, &["libreoffice-startcenter".to_string()]);
        // [LibreOffice (fav+rodando), App desconhecido, Grade]
        assert_eq!(dock.items.len(), 3);
        assert_eq!(dock.items[0].desktop_id, "libreoffice-startcenter");
        assert!(dock.items[0].running);
        assert!(dock.items[0].focused);
        assert_eq!(dock.items[0].window_ids, vec![1]);
        assert_eq!(dock.items[1].name, "org.unknown.App");
        assert!(dock.items[1].running);
        assert!(dock.items[2].is_launcher);
    }

    #[test]
    fn rebuild_groups_multiple_windows_of_same_app() {
        let cat = Catalog::scan();
        let mut dock = DockModel::new(1280, dock_surface_height());
        let wins = vec![
            window(1, "foot", false),
            window(2, "foot", true),
            window(3, "foot", false),
        ];
        dock.rebuild(&cat, &wins, &[]);
        assert_eq!(dock.items.len(), 2); // foot + grade
        assert_eq!(dock.items[0].window_ids, vec![1, 2, 3]);
        assert!(dock.items[0].focused);
        assert!(dock.items[1].is_launcher);
    }

    #[test]
    fn pill_geometry_matches_mockup() {
        let mut dock = DockModel::new(1280, dock_surface_height());
        dock.items = vec![
            DockItem::launcher(),
            DockItem::launcher(),
            DockItem::launcher(),
            DockItem::launcher(),
            DockItem::launcher(),
        ];
        let pill = dock.pill_rect();
        // 14 px acima da borda inferior; altura 8+44+14.
        assert_eq!(pill.y + pill.height as i32, dock.height as i32 - 14);
        assert_eq!(pill.height, 66);
        // Centrada.
        assert!((pill.x + pill.width as i32 / 2 - 640).abs() <= 1);
        let rects = dock.layout();
        assert_eq!(rects[0].width, 44);
        assert_eq!(rects[0].x, pill.x + 10);
        assert_eq!(rects[0].y, pill.y + 8);
        assert_eq!(rects[1].x - (rects[0].x + 44), 10);
        // Separador 1×28 centrado antes da grade (visual 2:
        // 44 encostava nas bordas e virava pontinhos cinzas).
        let sep = dock.separator_rect().unwrap();
        assert_eq!((sep.width, sep.height), (1, 28));
        assert_eq!(sep.y, pill.y + 8 + (44 - 28) / 2);
        assert_eq!(rects[4].x - (sep.x + 1), 10);
        assert_eq!(rects[4].x + 44, pill.x + pill.width as i32 - 10);
    }

    #[test]
    fn hit_test_finds_icons() {
        let mut dock = DockModel::new(1280, dock_surface_height());
        dock.items = vec![DockItem::launcher(), DockItem::launcher()];
        let rects = dock.layout();
        assert_eq!(dock.hit_test(rects[0].x + 5, rects[0].y + 5), Some(0));
        assert_eq!(dock.hit_test(rects[1].x + 5, rects[1].y + 5), Some(1));
        assert_eq!(dock.hit_test(0, 0), None);
    }

    #[test]
    fn toggle_favorite_adds_and_removes() {
        let mut dock = DockModel::new(1280, dock_surface_height());
        assert!(dock.toggle_favorite("foot"));
        assert_eq!(dock.favorites, vec!["foot".to_string()]);
        assert!(!dock.toggle_favorite("foot"));
        assert!(dock.favorites.is_empty());
    }

    #[test]
    fn scene_is_floating_pill_with_running_dot() {
        let mut dock = DockModel::new(1280, dock_surface_height());
        let mut item = DockItem::launcher();
        item.is_launcher = false;
        item.app_id = "foot".to_string();
        item.name = "Terminal".to_string();
        item.running = true;
        dock.items = vec![item, DockItem::launcher()];
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(1280, dock_surface_height()).unwrap();
        let scene = dock.build_scene(&Theme::dark(), &mut icons, &mut r);
        // Clear transparente (flutuante) e pílula translúcida.
        assert!(matches!(
            scene.commands[0],
            polvo_renderer::DrawCommand::Clear(c) if c.a == 0
        ));
        let pill = dock.pill_rect();
        assert!(scene.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { rect, color, radius }
                if *rect == pill && *color == Theme::dark().dock_bg && *radius == 22
        )));
        // Ponto branco 4×4 sob o app aberto; grade sem ponto.
        let dots = scene
            .commands
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    polvo_renderer::DrawCommand::FillRect { rect, .. }
                        if rect.width == 4 && rect.height == 4
                )
            })
            .count();
        assert_eq!(dots, 1);
    }
}
