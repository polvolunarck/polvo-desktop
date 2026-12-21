//! Lançador/busca (mockup Runner, etapa visual 2): cartão
//! de 620 px sobre fundo escurecido 0,5, campo de 52 px com
//! chip Esc, seções "Aplicativos" e "Arquivos recentes"
//! (rótulo 12/600 a 60%), linhas de 56 px com ícone 40 e
//! selecionada em foco de lista, rodapé de dicas.
//!
//! Apps vêm do `SearchIndex` do catálogo; arquivos recentes
//! vêm de `~/.local/share/recently-used.xbel` (o arquivo
//! padrão do GTK — só os que ainda existem no disco). Sem
//! recentes, a seção some; nada é inventado.

use std::path::{Path, PathBuf};

use polvo_apps::icons::IconCache;
use polvo_apps::search::SearchIndex;
use polvo_apps::{Catalog, DesktopEntry};
use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, TextStyle};

use crate::icons::{app_tile, Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;
use crate::util::truncate_text;
use crate::widgets;

/// Arquivo recente real (nome + caminho no disco).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    pub name: String,
    pub path: PathBuf,
}

/// Item selecionável do lançador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerItem {
    App(Box<DesktopEntry>),
    File(RecentFile),
}

pub struct RunnerModel {
    pub query: String,
    /// Índice global entre apps + arquivos.
    pub selected: usize,
    pub apps: Vec<DesktopEntry>,
    pub files: Vec<RecentFile>,
    glyphs: GlyphCache,
}

impl Default for RunnerModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RunnerModel {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            selected: 0,
            apps: Vec::new(),
            files: Vec::new(),
            glyphs: GlyphCache::new(),
        }
    }

    /// Re-monta resultados: até 4 apps + até 3 recentes que
    /// casam com a consulta (vazia = recentes mais novos).
    pub fn rebuild(&mut self, catalog: &Catalog, recents: &[RecentFile]) {
        let index = SearchIndex::new(catalog);
        self.apps = index
            .search(&self.query, 4)
            .into_iter()
            .map(|h| h.entry.clone())
            .collect();
        let q = self.query.to_lowercase();
        self.files = recents
            .iter()
            .filter(|f| q.is_empty() || f.name.to_lowercase().contains(&q))
            .take(3)
            .cloned()
            .collect();
        if self.selected >= self.item_count() {
            self.selected = self.item_count().saturating_sub(1);
        }
    }

    pub fn item_count(&self) -> usize {
        self.apps.len() + self.files.len()
    }

    pub fn selected_item(&self) -> Option<RunnerItem> {
        if self.selected < self.apps.len() {
            Some(RunnerItem::App(Box::new(self.apps[self.selected].clone())))
        } else {
            self.files
                .get(self.selected - self.apps.len())
                .cloned()
                .map(RunnerItem::File)
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.item_count() == 0 {
            self.selected = 0;
            return;
        }
        let next = self.selected as isize + delta;
        self.selected = next.clamp(0, self.item_count() as isize - 1) as usize;
    }

    /// Retângulo do cartão (620 px, topo a ~21% da altura —
    /// 150 a 720p, como no mockup).
    pub fn card_rect(&self, width: u32, height: u32) -> Rect {
        let w = metrics::RUNNER_W.min(width.saturating_sub(32));
        let mut h = metrics::RUNNER_PADDING * 2
            + metrics::RUNNER_FIELD_H as i32
            + metrics::RUNNER_SECTION_GAP;
        if !self.apps.is_empty() {
            h += metrics::RUNNER_SECTION_LABEL_H
                + metrics::RUNNER_ROW_H as i32 * self.apps.len() as i32
                + metrics::RUNNER_SECTION_GAP;
        }
        if !self.files.is_empty() {
            h += metrics::RUNNER_SECTION_LABEL_H
                + metrics::RUNNER_ROW_H as i32 * self.files.len() as i32
                + metrics::RUNNER_SECTION_GAP;
        }
        if self.item_count() == 0 {
            h += 40 + metrics::RUNNER_SECTION_GAP;
        }
        h += metrics::RUNNER_FOOTER_H;
        Rect::new(
            (width as i32 - w as i32) / 2,
            (height as i32 * 21 / 100).max(48),
            w,
            h as u32,
        )
    }

    /// Retângulos das linhas (apps primeiro, depois arquivos).
    pub fn row_rects(&self, width: u32, height: u32) -> Vec<Rect> {
        let card = self.card_rect(width, height);
        let pad = metrics::RUNNER_PADDING;
        let mut y = card.y + pad + metrics::RUNNER_FIELD_H as i32 + metrics::RUNNER_SECTION_GAP;
        let mut rects = Vec::with_capacity(self.item_count());
        if !self.apps.is_empty() {
            y += metrics::RUNNER_SECTION_LABEL_H;
            for _ in &self.apps {
                rects.push(Rect::new(
                    card.x + pad,
                    y,
                    card.width - pad as u32 * 2,
                    metrics::RUNNER_ROW_H,
                ));
                y += metrics::RUNNER_ROW_H as i32;
            }
            y += metrics::RUNNER_SECTION_GAP;
        }
        if !self.files.is_empty() {
            y += metrics::RUNNER_SECTION_LABEL_H;
            for _ in &self.files {
                rects.push(Rect::new(
                    card.x + pad,
                    y,
                    card.width - pad as u32 * 2,
                    metrics::RUNNER_ROW_H,
                ));
                y += metrics::RUNNER_ROW_H as i32;
            }
        }
        rects
    }

    pub fn hit_test(&self, x: i32, y: i32, width: u32, height: u32) -> Option<usize> {
        self.row_rects(width, height)
            .iter()
            .position(|r| r.contains(x, y))
    }

    /// Cena completa: fundo escurecido 0,5 + cartão.
    pub fn build_scene(
        &mut self,
        theme: &Theme,
        icons: &mut IconCache,
        width: u32,
        height: u32,
        renderer: &mut dyn Renderer,
    ) -> Scene {
        let mut scene = Scene::new();
        scene.clear(Color::rgba(0, 0, 0, 0));
        scene.fill_rect(Rect::new(0, 0, width, height), Color::rgba(0, 0, 0, 128), 0);
        let card = self.card_rect(width, height);
        widgets::popup_shadow(&mut scene, card, metrics::RADIUS_RUNNER_CARD);
        scene.fill_rect(card, theme.popup_bg, metrics::RADIUS_RUNNER_CARD);
        let pad = metrics::RUNNER_PADDING;
        let field = Rect::new(
            card.x + pad,
            card.y + pad,
            card.width - pad as u32 * 2,
            metrics::RUNNER_FIELD_H,
        );
        widgets::search_field(
            &mut scene,
            renderer,
            &mut self.glyphs,
            theme,
            field,
            &self.query,
            "Pesquisar aplicativos e arquivos…",
            Some("Esc"),
            16.0,
        );
        let rows = self.row_rects(width, height);
        let label_color = Color::rgba(theme.card_text.r, theme.card_text.g, theme.card_text.b, 153);
        let mut y = field.y + field.height as i32 + metrics::RUNNER_SECTION_GAP;
        if !self.apps.is_empty() {
            scene.text(
                "Aplicativos",
                card.x + pad + 8,
                y + 2,
                TextStyle::new(metrics::FONT_SECONDARY, label_color).weight(FontWeight::Semibold),
                None,
            );
            y += metrics::RUNNER_SECTION_LABEL_H
                + metrics::RUNNER_ROW_H as i32 * self.apps.len() as i32
                + metrics::RUNNER_SECTION_GAP;
        }
        if !self.files.is_empty() {
            scene.text(
                "Arquivos recentes",
                card.x + pad + 8,
                y + 2,
                TextStyle::new(metrics::FONT_SECONDARY, label_color).weight(FontWeight::Semibold),
                None,
            );
        }
        if self.item_count() == 0 {
            scene.text(
                "Nada encontrado.",
                card.x + pad + 8,
                y + 8,
                TextStyle::new(metrics::FONT_BODY, theme.card_text_dim),
                None,
            );
        }
        for (i, rect) in rows.iter().enumerate() {
            if i == self.selected {
                scene.fill_rect(*rect, theme.focus_bg, 16);
            }
            let icon_rect = Rect::new(
                rect.x + 8,
                rect.y + (metrics::RUNNER_ROW_H as i32 - metrics::RUNNER_ICON as i32) / 2,
                metrics::RUNNER_ICON,
                metrics::RUNNER_ICON,
            );
            let (name, detail) = if i < self.apps.len() {
                let entry = &self.apps[i];
                let (bg, glyph) = app_tile(&entry.app_id, &entry.name);
                let mut drew = false;
                if glyph == Glyph::Generic {
                    if let Some(icon_name) = &entry.icon {
                        if let Some(img) = icons.get(icon_name) {
                            scene.fill_rect(icon_rect, theme.dock_icon_bg, 12);
                            scene.image(icon_rect.inflate(-6, -6), img, 1.0);
                            drew = true;
                        }
                    }
                }
                if !drew {
                    let img = self.glyphs.tile_radius(glyph, bg, metrics::RUNNER_ICON, 12);
                    scene.image(icon_rect, img, 1.0);
                    if glyph == Glyph::Generic {
                        let initial = entry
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
                            18.0,
                            FontWeight::Semibold,
                            theme.card_text,
                        );
                    }
                }
                (
                    entry.name.clone(),
                    entry
                        .comment
                        .clone()
                        .unwrap_or_else(|| "Aplicativo".to_string()),
                )
            } else {
                let file = &self.files[i - self.apps.len()];
                let img = self.glyphs.tile_radius(
                    Glyph::Document,
                    Color::rgb(0x3a, 0x6e, 0xa5),
                    metrics::RUNNER_ICON,
                    12,
                );
                scene.image(icon_rect, img, 1.0);
                let parent = file
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                (file.name.clone(), parent)
            };
            let text_x = icon_rect.x + metrics::RUNNER_ICON as i32 + 12;
            let max_w = (rect.x + rect.width as i32 - 12 - text_x) as f32;
            let name = truncate_text(&name, max_w, metrics::FONT_BODY, renderer);
            scene.text(
                &name,
                text_x,
                rect.y + 10,
                TextStyle::new(metrics::FONT_BODY, theme.card_text).weight(FontWeight::Medium),
                None,
            );
            let detail = truncate_text(&detail, max_w, metrics::FONT_SECONDARY, renderer);
            scene.text(
                &detail,
                text_x,
                rect.y + 31,
                TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
                None,
            );
        }
        // Rodapé de dicas (mockup: ↑ ↓ navegar · Enter abrir · Esc fechar).
        let footer_y = card.y + card.height as i32 - pad - metrics::RUNNER_FOOTER_H + 12;
        scene.text(
            "↑ ↓ navegar",
            card.x + pad + 8,
            footer_y,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
        let mid = "Enter abrir";
        let (mw, _) = renderer.measure_text(mid, metrics::FONT_SECONDARY);
        scene.text(
            mid,
            card.x + (card.width as i32 - mw as i32) / 2,
            footer_y,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
        let right = "Esc fechar";
        let (rw, _) = renderer.measure_text(right, metrics::FONT_SECONDARY);
        scene.text(
            right,
            card.x + card.width as i32 - pad - 8 - rw as i32,
            footer_y,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
        scene
    }
}

/// Lê os arquivos recentes do xbel padrão do GTK
/// (`~/.local/share/recently-used.xbel`), mais novos
/// primeiro, só os que ainda existem. Sem arquivo → vazio.
pub fn load_recent_files() -> Vec<RecentFile> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };
    let path = PathBuf::from(home).join(".local/share/recently-used.xbel");
    match std::fs::read_to_string(&path) {
        Ok(text) => parse_recent_files(&text)
            .into_iter()
            .filter(|f| f.path.exists())
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Extrai `href="file://…"` do xbel (ordem do arquivo é do
/// mais antigo ao mais novo; devolve invertida, sem
/// duplicados). Percent-decoding básico p/ UTF-8.
pub fn parse_recent_files(xbel: &str) -> Vec<RecentFile> {
    let mut files: Vec<RecentFile> = Vec::new();
    for part in xbel.split("href=\"file://").skip(1) {
        let Some(end) = part.find('"') else { continue };
        let encoded = &part[..end];
        let decoded = percent_decode(encoded);
        let path = PathBuf::from(&decoded);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| decoded.clone());
        if !files.iter().any(|f| f.path == path) {
            files.push(RecentFile { name, path });
        }
    }
    files.reverse();
    files
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Abre um arquivo recente com o app padrão (`xdg-open`).
pub fn open_recent_file(path: &Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    fn entry(name: &str, id: &str) -> DesktopEntry {
        let mut e = DesktopEntry::new(id, name, id);
        e.comment = Some("Aplicativo".to_string());
        e
    }

    #[test]
    fn parse_xbel_newest_first_decoded() {
        let xbel = r#"<?xml version="1.0"?>
<xbel>
 <bookmark href="file:///home/teste/Documentos/antigo.txt"/>
 <bookmark href="file:///home/teste/relat%C3%B3rio.pdf"/>
 <bookmark href="https://exemplo.com/ignorar"/>
</xbel>"#;
        let files = parse_recent_files(xbel);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "relatório.pdf");
        assert_eq!(files[1].name, "antigo.txt");
    }

    #[test]
    fn scene_has_sections_rows_and_esc_chip() {
        let catalog = Catalog::from_entries(vec![
            entry("Arquivos", "org.gnome.Nautilus"),
            entry("Terminal", "foot"),
        ]);
        let recents = vec![RecentFile {
            name: "relatório.pdf".to_string(),
            path: PathBuf::from("/home/teste/Documentos/relatório.pdf"),
        }];
        let mut model = RunnerModel::new();
        model.rebuild(&catalog, &recents);
        assert_eq!(model.item_count(), 3);
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        let mut icons = IconCache::new();
        let s = model.build_scene(&Theme::dark(), &mut icons, 1280, 720, &mut r);
        let texts: Vec<String> = s
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Aplicativos"));
        assert!(texts.iter().any(|t| t == "Arquivos recentes"));
        assert!(texts.iter().any(|t| t == "Esc"));
        assert!(texts.iter().any(|t| t == "relatório.pdf"));
        let card = model.card_rect(1280, 720);
        assert_eq!(card.width, 620);
        // Selecionada em foco de lista.
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { color, radius: 16, .. }
                if *color == Theme::dark().focus_bg
        )));
        let rows = model.row_rects(1280, 720);
        assert_eq!(rows[0].height, 56);
        assert_eq!(
            model.hit_test(rows[2].x + 10, rows[2].y + 10, 1280, 720),
            Some(2)
        );
        model.move_selection(2);
        assert!(matches!(model.selected_item(), Some(RunnerItem::File(_))));
    }
}
