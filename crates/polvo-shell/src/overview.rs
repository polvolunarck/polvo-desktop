//! Overview do tema (mockup do usuário, ADR 0053): tela cheia
//! centrada — busca no topo, miniaturas de workspace, janelas
//! do workspace focado em cartões grandes com anel de seleção
//! e nome do app abaixo, dock visível embaixo (réplica desenhada
//! pelo `Shell`, que compõe a cena do dock transladada).
//!
//! Miniatura real do conteúdo exigiria capturar buffers no
//! compositor e passar pelo IPC: custo e risco altos no
//! hardware alvo (Ironlake/llvmpipe) e o IPC não carrega
//! geometria nem pixels. O cartão é fiel ao layout do mockup
//! (mesmo tamanho/raio/anel/nome) com ícone e título reais da
//! janela — sem fingir conteúdo que não temos (limite
//! registrado na ADR 0053). A miniatura de workspace mostra o
//! papel de parede em gradiente com retângulos das janelas
//! daquele workspace (posição ilustrativa em cascata, o IPC não
//! dá geometria).
//!
//! Sem busca: janelas do workspace focado (como no GNOME e no
//! mockup). Com busca: todas as que casam, de qualquer
//! workspace. Clicar num cartão foca (trocando de workspace se
//! preciso); clicar numa miniatura troca de workspace e a
//! overview fica aberta; Esc fecha.

use polvo_apps::icons::IconCache;
use polvo_apps::search::normalize;
use polvo_apps::Catalog;
use polvo_ipc::{Window, Workspace};
use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, Shadow, TextStyle};

use crate::icons::{app_tile, Glyph, GlyphCache};
use crate::metrics;
use crate::theme::{draw_soft_circles, Theme};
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
    /// Texto do relógio do painel (a overview mantém o painel
    /// visível no topo, como na referência).
    pub clock_text: String,
    glyphs: GlyphCache,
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
            clock_text: String::new(),
            glyphs: GlyphCache::new(),
        }
    }

    /// Workspace focado (ou o primeiro ativo, ou nenhum).
    pub fn focused_workspace(&self) -> Option<&Workspace> {
        self.workspaces
            .iter()
            .find(|w| w.is_focused)
            .or_else(|| self.workspaces.iter().find(|w| w.is_active))
    }

    /// Janelas exibidas: do workspace focado; com busca, todas
    /// as que casam (ordenadas por workspace e id).
    pub fn filtered_windows(&self) -> Vec<&Window> {
        let q = normalize(self.query.trim());
        let focused_id = self.focused_workspace().map(|w| w.id);
        let mut windows: Vec<&Window> = self
            .windows
            .iter()
            .filter(|w| {
                if q.is_empty() {
                    // Sem busca e sem workspace conhecido (Niri
                    // sem estado): mostra tudo, não esconde.
                    focused_id.is_none() || w.workspace_id == focused_id
                } else {
                    let hay = normalize(&format!(
                        "{} {}",
                        w.display_title(),
                        w.app_id.clone().unwrap_or_default()
                    ));
                    hay.contains(&q)
                }
            })
            .collect();
        windows.sort_by_key(|w| (w.workspace_id.unwrap_or(0), w.id));
        windows
    }

    /// Campo de busca: 420×40 centrado, abaixo do painel.
    pub fn search_rect(&self) -> Rect {
        let w = metrics::OVERVIEW_SEARCH_W.min(self.width.saturating_sub(32));
        Rect::new(
            (self.width as i32 - w as i32) / 2,
            metrics::PANEL_HEIGHT as i32 + 20,
            w,
            metrics::OVERVIEW_SEARCH_H,
        )
    }

    /// Miniaturas de workspace: fileira centrada a 112 px do
    /// topo, encolhendo se houver muitas.
    pub fn workspace_rects(&self) -> Vec<Rect> {
        let n = self.workspaces.len();
        if n == 0 {
            return Vec::new();
        }
        let avail = self.width as i32 - 48;
        let gap = metrics::OVERVIEW_WORKSPACE_GAP;
        let w = ((avail - (n as i32 - 1) * gap) / n as i32)
            .clamp(64, metrics::OVERVIEW_WORKSPACE_W as i32);
        let h = (w * metrics::OVERVIEW_WORKSPACE_H as i32 / metrics::OVERVIEW_WORKSPACE_W as i32)
            .max(36);
        let total = n as i32 * w + (n as i32 - 1) * gap;
        let mut x = (self.width as i32 - total) / 2;
        let mut rects = Vec::with_capacity(n);
        for _ in 0..n {
            rects.push(Rect::new(
                x,
                metrics::OVERVIEW_WORKSPACES_TOP,
                w as u32,
                h as u32,
            ));
            x += w + gap;
        }
        rects
    }

    /// Cartões de janela: grade centrada abaixo das miniaturas
    /// de workspace, cartão de até 440×270 encolhendo para
    /// caber (largura e altura, deixando o dock livre).
    pub fn card_rects(&self, count: usize) -> Vec<Rect> {
        if count == 0 {
            return Vec::new();
        }
        let gap = metrics::OVERVIEW_WINDOW_GAP;
        let avail_w = self.width as i32 - 64;
        let cols =
            ((avail_w + gap) / (metrics::OVERVIEW_WINDOW_W as i32 + gap)).clamp(1, count as i32);
        let rows = (count as i32 + cols - 1) / cols;
        let top = metrics::OVERVIEW_WORKSPACES_TOP
            + metrics::OVERVIEW_WORKSPACE_H as i32
            + metrics::OVERVIEW_SECTION_GAP;
        // Reserva: nome sob o cartão + dock flutuante.
        let avail_h = self.height as i32 - top - 120;
        let mut w = ((avail_w - (cols - 1) * gap) / cols).min(metrics::OVERVIEW_WINDOW_W as i32);
        let mut h = w * metrics::OVERVIEW_WINDOW_H as i32 / metrics::OVERVIEW_WINDOW_W as i32;
        let row_h = h + 34;
        if rows * row_h + (rows - 1) * gap > avail_h && avail_h > 80 {
            h = ((avail_h - (rows - 1) * gap) / rows - 34).max(60);
            w = (h * metrics::OVERVIEW_WINDOW_W as i32 / metrics::OVERVIEW_WINDOW_H as i32).min(w);
        }
        let total_w = cols * w + (cols - 1) * gap;
        let x0 = (self.width as i32 - total_w) / 2;
        let mut rects = Vec::with_capacity(count);
        for i in 0..count as i32 {
            let col = i % cols;
            let row = i / cols;
            // Última fileira incompleta também centrada.
            let in_row = (count as i32 - row * cols).min(cols);
            let row_w = in_row * w + (in_row - 1) * gap;
            let rx = if in_row < cols {
                (self.width as i32 - row_w) / 2
            } else {
                x0
            };
            rects.push(Rect::new(
                rx + col * (w + gap),
                top + row * (h + 34 + gap),
                w as u32,
                h as u32,
            ));
        }
        rects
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
        let count = self.filtered_windows().len();
        let cols = self
            .card_rects(count)
            .iter()
            .take_while(|r| count == 0 || r.y == self.card_rects(count)[0].y)
            .count()
            .max(1);
        self.move_selection(delta * cols as isize);
    }

    pub fn selected_window(&self) -> Option<&Window> {
        self.filtered_windows().get(self.selected).copied()
    }

    /// Cena do overview (sem o dock: o `Shell` compõe a réplica
    /// do dock por cima, no rodapé).
    pub fn build_scene(
        &mut self,
        theme: &Theme,
        catalog: &Catalog,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        let full = Rect::new(0, 0, self.width, self.height);
        scene.clear(theme.overlay_bg);
        scene.gradient(full, theme.overview_gradient(), 0);
        draw_soft_circles(&mut scene, theme, full);
        self.draw_panel_strip(&mut scene, theme, renderer);
        self.draw_search(&mut scene, theme);
        self.draw_workspaces(&mut scene, theme);
        self.draw_windows(&mut scene, theme, catalog, icons, renderer);
        scene
    }

    /// Faixa do painel no topo (Atividades + relógio), como na
    /// referência — a overview não apaga o painel.
    fn draw_panel_strip(&self, scene: &mut Scene, theme: &Theme, renderer: &mut dyn Renderer) {
        scene.fill_rect(
            Rect::new(0, 0, self.width, metrics::PANEL_HEIGHT),
            theme.panel_bg,
            0,
        );
        let (act_w, _) = renderer.measure_text_styled(
            "Atividades",
            metrics::PANEL_FONT_SIZE,
            FontWeight::Medium,
        );
        let pill = Rect::new(
            metrics::PANEL_PADDING_X,
            (metrics::PANEL_HEIGHT as i32 - metrics::PANEL_PILL_HEIGHT as i32) / 2,
            act_w as u32 + 24,
            metrics::PANEL_PILL_HEIGHT,
        );
        scene.fill_rect(pill, theme.panel_pill_bg, metrics::PANEL_PILL_RADIUS);
        scene.text(
            "Atividades",
            pill.x + 12,
            pill.y + (pill.height as i32 - metrics::PANEL_FONT_SIZE as i32) / 2,
            TextStyle::new(metrics::PANEL_FONT_SIZE, theme.panel_text).weight(FontWeight::Medium),
            None,
        );
        if !self.clock_text.is_empty() {
            let (w, _) = renderer.measure_text_styled(
                &self.clock_text,
                metrics::PANEL_FONT_SIZE,
                FontWeight::Medium,
            );
            scene.text(
                &self.clock_text,
                (self.width as i32 - w as i32) / 2,
                pill.y + (pill.height as i32 - metrics::PANEL_FONT_SIZE as i32) / 2,
                TextStyle::new(metrics::PANEL_FONT_SIZE, theme.panel_text)
                    .weight(FontWeight::Medium),
                None,
            );
        }
    }

    fn draw_search(&mut self, scene: &mut Scene, theme: &Theme) {
        let rect = self.search_rect();
        let bg = if theme.light {
            Color::rgba(0x1d, 0x1d, 0x23, 0x14)
        } else {
            Color::rgba(255, 255, 255, 0x24)
        };
        scene.fill_rect(rect, bg, metrics::OVERVIEW_SEARCH_RADIUS);
        let lupa = self.glyphs.glyph(Glyph::Search, theme.card_text, 16);
        scene.image(Rect::new(rect.x + 16, rect.y + 12, 16, 16), lupa, 1.0);
        let (text, color) = if self.query.is_empty() {
            ("Digite para pesquisar", theme.card_text_dim)
        } else {
            (self.query.as_str(), theme.card_text)
        };
        scene.text(
            text,
            rect.x + 42,
            rect.y + (rect.height as i32 - 14) / 2,
            TextStyle::new(14.0, color),
            None,
        );
    }

    fn draw_workspaces(&self, scene: &mut Scene, theme: &Theme) {
        let rects = self.workspace_rects();
        for (ws, rect) in self.workspaces.iter().zip(rects.iter()) {
            scene.gradient(
                *rect,
                theme.wallpaper_gradient(),
                metrics::OVERVIEW_WORKSPACE_RADIUS,
            );
            // Retângulos das janelas do workspace (cascata).
            let wins: Vec<&Window> = self
                .windows
                .iter()
                .filter(|w| w.workspace_id == Some(ws.id))
                .collect();
            for (i, win) in wins.iter().take(4).enumerate() {
                let mw = rect.width as i32 * 45 / 100;
                let mh = rect.height as i32 * 55 / 100;
                let mx = rect.x + 10 + i as i32 * 14;
                let my = rect.y + 10 + i as i32 * 10;
                let mini = Rect::new(
                    mx.min(rect.x + rect.width as i32 - mw - 6),
                    my.min(rect.y + rect.height as i32 - mh - 6),
                    mw as u32,
                    mh as u32,
                );
                let (bg, _) = window_card_colors(theme, win);
                scene.fill_rect(mini, bg, 5);
            }
            let active = ws.is_focused || ws.is_active;
            if active {
                scene.border(
                    *rect,
                    polvo_renderer::Border::new(metrics::OVERVIEW_RING_W, theme.accent),
                    metrics::OVERVIEW_WORKSPACE_RADIUS,
                );
            } else {
                // Opacidade 0.8 nos demais: véu escuro translúcido.
                scene.fill_rect(
                    *rect,
                    Color::rgba(0, 0, 0, 51),
                    metrics::OVERVIEW_WORKSPACE_RADIUS,
                );
            }
        }
    }

    fn draw_windows(
        &mut self,
        scene: &mut Scene,
        theme: &Theme,
        catalog: &Catalog,
        icons: &mut IconCache,
        renderer: &mut dyn Renderer,
    ) {
        let wins: Vec<Window> = self.filtered_windows().into_iter().cloned().collect();
        if wins.is_empty() {
            let msg = if self.query.is_empty() {
                "Nenhuma janela aberta."
            } else {
                "Nenhum resultado."
            };
            let (w, _) = renderer.measure_text(msg, 14.0);
            scene.text(
                msg,
                (self.width as i32 - w as i32) / 2,
                metrics::OVERVIEW_WORKSPACES_TOP
                    + metrics::OVERVIEW_WORKSPACE_H as i32
                    + metrics::OVERVIEW_SECTION_GAP,
                TextStyle::new(14.0, theme.card_text_dim),
                None,
            );
            return;
        }
        let rects = self.card_rects(wins.len());
        for (i, (win, rect)) in wins.iter().zip(rects.iter()).enumerate() {
            let (bg, bar) = window_card_colors(theme, win);
            scene.shadow(
                *rect,
                Shadow::new(0, 8, 26, Color::rgba(0, 0, 0, 110)),
                metrics::OVERVIEW_WINDOW_RADIUS,
            );
            scene.fill_rect(*rect, bg, metrics::OVERVIEW_WINDOW_RADIUS);
            // Barra do cartão (topo arredondado, base reta).
            let bar_h = 30.min(rect.height / 4);
            scene.fill_rect(
                Rect::new(rect.x, rect.y, rect.width, bar_h),
                bar,
                metrics::OVERVIEW_WINDOW_RADIUS,
            );
            scene.fill_rect(
                Rect::new(rect.x, rect.y + bar_h as i32 - 10, rect.width, 10),
                bar,
                0,
            );
            // Ícone do app centrado no corpo do cartão.
            let app_id = win.app_id.clone().unwrap_or_default();
            let app_name = catalog
                .by_app_id(&app_id)
                .map(|e| e.name.clone())
                // Sem catálogo, o título real da janela é o
                // nome legível (não o app_id cru).
                .unwrap_or_else(|| win.display_title());
            let tile = 64u32.min(rect.width / 3).max(32);
            let tile_rect = Rect::new(
                rect.x + (rect.width as i32 - tile as i32) / 2,
                rect.y + bar_h as i32 + (rect.height as i32 - bar_h as i32 - tile as i32) / 2 - 12,
                tile,
                tile,
            );
            let (tile_bg, glyph) = app_tile(&app_id, &app_name);
            let mut drew = false;
            if glyph == Glyph::Generic {
                if let Some(name) = catalog.by_app_id(&app_id).and_then(|e| e.icon.clone()) {
                    if let Some(img) = icons.get(&name) {
                        scene.image(tile_rect, img, 1.0);
                        drew = true;
                    }
                }
            }
            if !drew {
                let img = self.glyphs.tile(glyph, tile_bg, tile);
                scene.image(tile_rect, img, 1.0);
            }
            // Título real da janela, discreto, sob o ícone.
            let title = truncate_text(
                &win.display_title(),
                (rect.width - 32) as f32,
                12.0,
                renderer,
            );
            let (tw, _) = renderer.measure_text(&title, 12.0);
            let title_color = if bg == Theme::light().window_bg {
                Theme::light().card_text_dim
            } else {
                Theme::dark().card_text_dim
            };
            scene.text(
                &title,
                rect.x + (rect.width as i32 - tw as i32) / 2,
                tile_rect.y + tile as i32 + 10,
                TextStyle::new(12.0, title_color),
                None,
            );
            if win.is_minimized {
                scene.text(
                    "minimizada",
                    rect.x + 12,
                    rect.y + 8,
                    TextStyle::new(11.0, title_color),
                    None,
                );
            }
            // Anel de seleção (janela focada/selecionada).
            if i == self.selected {
                scene.border(
                    *rect,
                    polvo_renderer::Border::new(metrics::OVERVIEW_RING_W, theme.accent),
                    metrics::OVERVIEW_WINDOW_RADIUS,
                );
            }
            // Nome do app abaixo do cartão, centrado.
            let name = truncate_text(
                &app_name,
                rect.width as f32,
                metrics::OVERVIEW_NAME_FONT_SIZE,
                renderer,
            );
            let (nw, _) = renderer.measure_text_styled(
                &name,
                metrics::OVERVIEW_NAME_FONT_SIZE,
                FontWeight::Medium,
            );
            scene.text(
                &name,
                rect.x + (rect.width as i32 - nw as i32) / 2,
                rect.y + rect.height as i32 + 8,
                TextStyle::new(metrics::OVERVIEW_NAME_FONT_SIZE, theme.card_text)
                    .weight(FontWeight::Medium),
                None,
            );
        }
    }

    /// Região clicável em (x, y).
    pub fn hit_test(&self, x: i32, y: i32) -> OverviewHit {
        if self.search_rect().contains(x, y) {
            return OverviewHit::SearchField;
        }
        for (i, rect) in self.workspace_rects().iter().enumerate() {
            if rect.contains(x, y) {
                return OverviewHit::Workspace(i);
            }
        }
        let count = self.filtered_windows().len();
        for (i, rect) in self.card_rects(count).iter().enumerate() {
            if rect.contains(x, y) {
                return OverviewHit::Window(i);
            }
        }
        OverviewHit::None
    }
}

/// Cores do cartão-janela: app de configurações claro como na
/// referência, demais no fundo de janela do tema.
fn window_card_colors(theme: &Theme, win: &Window) -> (Color, Color) {
    let app_id = win.app_id.clone().unwrap_or_default().to_ascii_lowercase();
    if app_id.contains("settings") || app_id.contains("config") {
        let l = Theme::light();
        (l.window_bg, l.window_bar_bg)
    } else {
        (theme.window_bg, theme.window_bar_bg)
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
            is_floating: true,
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
        let mut m = OverviewModel::new(1280, 720);
        m.workspaces = vec![workspace(1, 1, true, true), workspace(2, 2, false, false)];
        m.windows = vec![
            window(1, "foot", 1, "Terminal", true),
            window(2, "org.gnome.Settings", 1, "Configurações", false),
            window(3, "foot", 2, "Terminal 2", false),
        ];
        m.clock_text = "dom 20 dez  08:52".to_string();
        m
    }

    #[test]
    fn shows_focused_workspace_windows_search_shows_all() {
        let mut m = model();
        let wins = m.filtered_windows();
        assert_eq!(wins.iter().map(|w| w.id).collect::<Vec<_>>(), vec![1, 2]);
        m.query = "terminal".to_string();
        let wins = m.filtered_windows();
        assert_eq!(wins.iter().map(|w| w.id).collect::<Vec<_>>(), vec![1, 3]);
    }

    #[test]
    fn geometry_is_centered_full_screen() {
        let m = model();
        // Busca 420×40 centrada.
        let search = m.search_rect();
        assert_eq!((search.width, search.height), (420, 40));
        assert_eq!(search.x + 210, 640);
        // Workspaces 200×112 a 112 px do topo, centrados.
        let ws = m.workspace_rects();
        assert_eq!(ws.len(), 2);
        assert_eq!((ws[0].width, ws[0].height, ws[0].y), (200, 112, 112));
        let total = ws[1].x + 200 - ws[0].x;
        assert_eq!(ws[0].x, (1280 - total) / 2);
        // Cartões 440×270 centrados (não no canto superior
        // esquerdo — defeito da prova na VM).
        let cards = m.card_rects(2);
        assert_eq!((cards[0].width, cards[0].height), (440, 270));
        let span = cards[1].x + 440 - cards[0].x;
        assert_eq!(cards[0].x, (1280 - span) / 2);
        assert!(cards[0].y > 224);
        // Hit-test bate com a geometria desenhada.
        assert_eq!(m.hit_test(640, search.y + 20), OverviewHit::SearchField);
        assert_eq!(
            m.hit_test(ws[1].x + 10, ws[1].y + 10),
            OverviewHit::Workspace(1)
        );
        assert_eq!(
            m.hit_test(cards[0].x + 10, cards[0].y + 10),
            OverviewHit::Window(0)
        );
        assert_eq!(m.hit_test(10, 700), OverviewHit::None);
    }

    #[test]
    fn selection_clamps_and_moves() {
        let mut m = model();
        assert_eq!(m.selected_window().unwrap().id, 1);
        m.move_selection(1);
        assert_eq!(m.selected_window().unwrap().id, 2);
        m.move_selection(5);
        assert_eq!(m.selected_window().unwrap().id, 2);
        m.move_selection(-5);
        assert_eq!(m.selected_window().unwrap().id, 1);
    }

    #[test]
    fn scene_matches_mockup_structure() {
        use polvo_renderer_software::SoftwareRenderer;
        let mut m = model();
        let cat = Catalog::scan();
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        let scene = m.build_scene(&Theme::dark(), &cat, &mut icons, &mut r);
        let texts: Vec<String> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Digite para pesquisar"));
        assert!(texts.iter().any(|t| t == "dom 20 dez  08:52"));
        assert!(texts.iter().any(|t| t == "Atividades"));
        // Anéis: workspace ativo + janela selecionada, accent 3px.
        let rings = scene
            .commands
            .iter()
            .filter(|c| {
                matches!(
                    c,
                    polvo_renderer::DrawCommand::Border { border, .. }
                        if border.width == 3 && border.color == Theme::dark().accent
                )
            })
            .count();
        assert_eq!(rings, 2);
        // Gradiente de fundo da overview (três paradas).
        assert!(scene.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::Gradient { gradient, rect, .. }
                if rect.width == 1280 && gradient.mid.is_some()
        )));
    }

    #[test]
    fn empty_workspace_shows_honest_message() {
        use polvo_renderer_software::SoftwareRenderer;
        let mut m = OverviewModel::new(1280, 720);
        m.workspaces = vec![workspace(1, 1, true, true)];
        let cat = Catalog::scan();
        let mut icons = IconCache::new();
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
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
