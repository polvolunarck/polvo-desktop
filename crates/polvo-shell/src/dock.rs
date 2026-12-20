//! Dock inferior: favoritos (persistidos no TOML), apps em
//! execução, indicador de abertos, abrir/focar apps.
//!
//! Ordem: favoritos primeiro (na ordem do config), depois apps em
//! execução que não são favoritos (por nome). Janelas sem app no
//! catálogo aparecem com o app_id como nome e sem ícone (o dock
//! mostra o que está rodando de verdade). Clique esquerdo: lança
//! (se parado) ou foca a primeira janela (se rodando; se já
//! focada, foca a próxima janela do app). Clique direito: alterna
//! favorito (persiste no TOML). O primeiro item é o lançador da
//! grade ("Apps").

use polvo_apps::icons::IconCache;
use polvo_apps::Catalog;
use polvo_ipc::Window;
use polvo_renderer::{Rect, Renderer, Scene, TextStyle};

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
            name: "Apps".to_string(),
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
    pub width: u32,
    pub height: u32,
    pub icon_size: u32,
    pub items: Vec<DockItem>,
    pub favorites: Vec<String>,
}

impl DockModel {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            icon_size: 48,
            items: vec![DockItem::launcher()],
            favorites: Vec::new(),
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
        let mut items = vec![DockItem::launcher()];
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
        self.items = items;
    }

    /// Retângulos dos ícones, centralizados na largura.
    pub fn layout(&self) -> Vec<Rect> {
        let gap = 8i32;
        let size = self.icon_size as i32;
        let total = self.items.len() as i32 * size + (self.items.len() as i32 - 1) * gap;
        let mut x = (self.width as i32 - total) / 2;
        let y = (self.height as i32 - size) / 2;
        let mut rects = Vec::with_capacity(self.items.len());
        for _ in &self.items {
            rects.push(Rect::new(x, y, self.icon_size, self.icon_size));
            x += size + gap;
        }
        rects
    }

    /// Cena do dock.
    pub fn build_scene(
        &self,
        theme: &Theme,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        scene.fill_rect(Rect::new(0, 0, self.width, self.height), theme.dock_bg, 0);
        let rects = self.layout();
        for (item, rect) in self.items.iter().zip(rects.iter()) {
            let bg = if item.focused {
                theme.accent
            } else {
                theme.dock_icon_bg
            };
            scene.fill_rect(*rect, bg, 10);
            let icon_rect = Rect::new(rect.x + 4, rect.y + 4, rect.width - 8, rect.height - 8);
            let mut drew_icon = false;
            if let Some(icon_name) = &item.icon {
                if let Some(img) = icons.get(icon_name) {
                    scene.image(icon_rect, img, 1.0);
                    drew_icon = true;
                }
            }
            if !drew_icon {
                // Fallback honesto: inicial do nome no azulejo.
                let initial = item
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "?".to_string());
                let (tw, _) = renderer.measure_text(&initial, 24.0);
                scene.text(
                    &initial,
                    rect.x + (rect.width as i32 - tw as i32) / 2,
                    rect.y + 12,
                    TextStyle::new(24.0, theme.panel_text),
                    None,
                );
            }
            if item.running {
                // Indicador de aberto: bolinha sob o ícone.
                let dot = Rect::new(
                    rect.x + rect.width as i32 / 2 - 3,
                    rect.y + rect.height as i32 - 4,
                    6,
                    6,
                );
                scene.fill_rect(dot, theme.accent, 3);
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
    fn rebuild_favorites_first_then_running() {
        let cat = Catalog::scan();
        let mut dock = DockModel::new(1920, 64);
        let wins = vec![
            window(1, "libreoffice-startcenter", true),
            window(2, "org.unknown.App", false),
        ];
        dock.rebuild(&cat, &wins, &["libreoffice-startcenter".to_string()]);
        // [Apps, LibreOffice (fav+rodando), App desconhecido]
        assert_eq!(dock.items.len(), 3);
        assert!(dock.items[0].is_launcher);
        assert_eq!(dock.items[1].desktop_id, "libreoffice-startcenter");
        assert!(dock.items[1].running);
        assert!(dock.items[1].focused);
        assert_eq!(dock.items[1].window_ids, vec![1]);
        assert_eq!(dock.items[2].name, "org.unknown.App");
        assert!(dock.items[2].running);
    }

    #[test]
    fn rebuild_groups_multiple_windows_of_same_app() {
        let cat = Catalog::scan();
        let mut dock = DockModel::new(1920, 64);
        let wins = vec![
            window(1, "foot", false),
            window(2, "foot", true),
            window(3, "foot", false),
        ];
        dock.rebuild(&cat, &wins, &[]);
        assert_eq!(dock.items.len(), 2); // Apps + foot
        assert_eq!(dock.items[1].window_ids, vec![1, 2, 3]);
        assert!(dock.items[1].focused);
    }

    #[test]
    fn rebuild_without_windows_is_just_launcher_and_favorites() {
        let cat = Catalog::scan();
        let mut dock = DockModel::new(1920, 64);
        dock.rebuild(&cat, &[], &["libreoffice-startcenter".to_string()]);
        assert_eq!(dock.items.len(), 2);
        assert!(!dock.items[1].running);
        assert!(dock.items[1].window_ids.is_empty());
    }

    #[test]
    fn layout_centers_icons() {
        let mut dock = DockModel::new(1920, 64);
        dock.items = vec![
            DockItem::launcher(),
            DockItem::launcher(),
            DockItem::launcher(),
        ];
        let rects = dock.layout();
        assert_eq!(rects.len(), 3);
        let total = 3 * 48 + 2 * 8;
        assert_eq!(rects[0].x, (1920 - total) / 2);
        assert_eq!(rects[2].x + 48, (1920 + total) / 2);
    }

    #[test]
    fn hit_test_finds_icons() {
        let mut dock = DockModel::new(1920, 64);
        dock.items = vec![DockItem::launcher(), DockItem::launcher()];
        let rects = dock.layout();
        assert_eq!(dock.hit_test(rects[0].x + 5, rects[0].y + 5), Some(0));
        assert_eq!(dock.hit_test(rects[1].x + 5, rects[1].y + 5), Some(1));
        assert_eq!(dock.hit_test(0, 0), None);
    }

    #[test]
    fn toggle_favorite_adds_and_removes() {
        let mut dock = DockModel::new(1920, 64);
        assert!(dock.toggle_favorite("foot"));
        assert_eq!(dock.favorites, vec!["foot".to_string()]);
        assert!(!dock.toggle_favorite("foot"));
        assert!(dock.favorites.is_empty());
    }

    #[test]
    fn scene_draws_launcher_initial_without_icon() {
        let dock = DockModel::new(800, 64);
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(800, 64).unwrap();
        let scene = dock.build_scene(&Theme::dark(), &mut icons, &mut r);
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "A")); // inicial de "Apps"
    }
}
