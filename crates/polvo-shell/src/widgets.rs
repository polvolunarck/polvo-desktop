//! Componentes reutilizáveis do tema (etapa visual 2,
//! ADR 0054): botão pílula/circular/primário/secundário,
//! tile das configurações rápidas, slider, interruptor,
//! segmentado, cartão/banner de notificação e campo de
//! busca. Todas as cores vêm de `theme.rs` e as medidas de
//! `metrics.rs`; os glifos são os de traço de `icons.rs`
//! (cache — nada é rasterizado por quadro).

use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, Shadow, TextStyle};

use crate::icons::{app_tile, Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;
use crate::util::truncate_text;

/// Sombra padrão de popup/janela focada (0 10 34, 50%).
pub fn popup_shadow(scene: &mut Scene, rect: Rect, radius: u32) {
    let (dy, blur, alpha) = metrics::POPUP_SHADOW;
    scene.shadow(
        rect,
        Shadow::new(0, dy, blur, Color::rgba(0, 0, 0, alpha)),
        radius,
    );
}

/// Texto centrado num retângulo (mede no peso desenhado).
pub fn centered_text(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    rect: Rect,
    text: &str,
    size: f32,
    weight: FontWeight,
    color: Color,
) {
    let (w, _) = renderer.measure_text_styled(text, size, weight);
    scene.text(
        text,
        rect.x + (rect.width as i32 - w as i32) / 2,
        rect.y + (rect.height as i32 - size as i32) / 2,
        TextStyle::new(size, color).weight(weight),
        None,
    );
}

/// Estilo de botão pílula.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Pílula translúcida do painel (24 px, 13/500).
    Panel,
    /// Secundário de diálogo (40 px, translúcido, 14/500).
    Secondary,
    /// Primário de diálogo (40 px, destaque, 14/600).
    Primary,
}

/// Botão pílula com rótulo centrado. A largura é de quem
/// chama (mede com `pill_button_width` ou fixa no layout).
pub fn pill_button(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    theme: &Theme,
    rect: Rect,
    label: &str,
    style: ButtonStyle,
) {
    let (bg, fg, size, weight) = match style {
        ButtonStyle::Panel => (
            theme.panel_pill_bg,
            theme.panel_text,
            metrics::FONT_LABEL,
            FontWeight::Medium,
        ),
        ButtonStyle::Secondary => (
            theme.panel_pill_bg,
            theme.card_text,
            metrics::FONT_BODY,
            FontWeight::Medium,
        ),
        ButtonStyle::Primary => (
            theme.accent,
            theme.accent_text,
            metrics::FONT_BODY,
            FontWeight::Semibold,
        ),
    };
    scene.fill_rect(rect, bg, rect.height / 2);
    centered_text(scene, renderer, rect, label, size, weight, fg);
}

/// Largura de um botão pílula para o rótulo (padding do
/// mockup: 12 px no painel, 20/24 nos diálogos).
pub fn pill_button_width(renderer: &mut dyn Renderer, label: &str, style: ButtonStyle) -> u32 {
    let (size, weight, pad) = match style {
        ButtonStyle::Panel => (metrics::FONT_LABEL, FontWeight::Medium, 24),
        ButtonStyle::Secondary => (metrics::FONT_BODY, FontWeight::Medium, 40),
        ButtonStyle::Primary => (metrics::FONT_BODY, FontWeight::Semibold, 48),
    };
    let (w, _) = renderer.measure_text_styled(label, size, weight);
    w as u32 + pad
}

/// Botão circular de 36 px com glifo de traço (18 px).
pub fn circular_button(
    scene: &mut Scene,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    rect: Rect,
    glyph: Glyph,
) {
    scene.fill_rect(rect, theme.off_bg, rect.width / 2);
    let icon = 18;
    let img = glyphs.glyph(glyph, theme.card_text, icon);
    scene.image(
        Rect::new(
            rect.x + (rect.width as i32 - icon as i32) / 2,
            rect.y + (rect.height as i32 - icon as i32) / 2,
            icon,
            icon,
        ),
        img,
        1.0,
    );
}

/// Tile das configurações rápidas: 52 px, raio 26, ícone de
/// 20, título 13/600 e estado 12/400. Ligado = fundo de
/// destaque + texto escuro; desligado = 10% + branco.
#[allow(clippy::too_many_arguments)]
pub fn qs_tile(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    rect: Rect,
    glyph: Glyph,
    title: &str,
    state: &str,
    on: bool,
) {
    let (bg, fg, sub) = if on {
        (
            theme.accent,
            theme.accent_text,
            Color::rgba(
                theme.accent_text.r,
                theme.accent_text.g,
                theme.accent_text.b,
                204,
            ),
        )
    } else {
        (theme.off_bg, theme.card_text, theme.card_text_dim)
    };
    scene.fill_rect(rect, bg, metrics::RADIUS_TILE);
    let icon = metrics::QS_TILE_ICON;
    let img = glyphs.glyph(glyph, fg, icon);
    scene.image(
        Rect::new(
            rect.x + 14,
            rect.y + (rect.height as i32 - icon as i32) / 2,
            icon,
            icon,
        ),
        img,
        1.0,
    );
    let text_x = rect.x + 14 + icon as i32 + 10;
    let max_w = (rect.x + rect.width as i32 - 12 - text_x).max(0) as f32;
    let title = truncate_text(title, max_w, metrics::FONT_LABEL, renderer);
    let state = truncate_text(state, max_w, metrics::FONT_SECONDARY, renderer);
    scene.text(
        &title,
        text_x,
        rect.y + 10,
        TextStyle::new(metrics::FONT_LABEL, fg).weight(FontWeight::Semibold),
        None,
    );
    scene.text(
        &state,
        text_x,
        rect.y + 28,
        TextStyle::new(metrics::FONT_SECONDARY, sub),
        None,
    );
}

/// Slider de 36 px: trilha translúcida, preenchimento de
/// destaque com o ícone escuro à esquerda, sem bolinha.
/// `fraction` é o valor real (0–1); indisponível desenha a
/// trilha vazia com o ícone secundário (nunca um valor falso).
pub fn slider(
    scene: &mut Scene,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    rect: Rect,
    glyph: Glyph,
    fraction: Option<f32>,
) {
    let track = if theme.light {
        theme.off_bg
    } else {
        Color::rgba(0xff, 0xff, 0xff, 31)
    };
    scene.fill_rect(rect, track, metrics::RADIUS_SLIDER);
    let icon = metrics::SLIDER_ICON;
    match fraction {
        Some(f) => {
            let f = f.clamp(0.0, 1.0);
            // Preenchimento mínimo abriga o ícone (mockup).
            let fill_w = ((rect.width as f32 * f).round() as i32).max(36);
            scene.fill_rect(
                Rect::new(rect.x, rect.y, fill_w as u32, rect.height),
                theme.accent,
                metrics::RADIUS_SLIDER,
            );
            let img = glyphs.glyph(glyph, theme.accent_text, icon);
            scene.image(
                Rect::new(
                    rect.x + 10,
                    rect.y + (rect.height as i32 - icon as i32) / 2,
                    icon,
                    icon,
                ),
                img,
                1.0,
            );
        }
        None => {
            let img = glyphs.glyph(glyph, theme.card_text_dim, icon);
            scene.image(
                Rect::new(
                    rect.x + 10,
                    rect.y + (rect.height as i32 - icon as i32) / 2,
                    icon,
                    icon,
                ),
                img,
                1.0,
            );
        }
    }
}

/// Fração de um clique no slider (para arrastar/clicar).
pub fn slider_fraction(rect: Rect, x: i32) -> f32 {
    if rect.width == 0 {
        return 0.0;
    }
    ((x - rect.x) as f32 / rect.width as f32).clamp(0.0, 1.0)
}

/// Interruptor 44×24: ligado destaque, desligado 20%,
/// bolinha branca de 20.
pub fn switch(scene: &mut Scene, theme: &Theme, rect: Rect, on: bool) {
    let bg = if on {
        theme.accent
    } else if theme.light {
        Color::rgba(0x1d, 0x1d, 0x23, 51)
    } else {
        Color::rgba(0xff, 0xff, 0xff, 51)
    };
    scene.fill_rect(rect, bg, metrics::SWITCH_H / 2);
    let knob = metrics::SWITCH_KNOB as i32;
    let kx = if on {
        rect.x + rect.width as i32 - knob - 2
    } else {
        rect.x + 2
    };
    scene.fill_rect(
        Rect::new(kx, rect.y + 2, knob as u32, knob as u32),
        Color::rgb(0xff, 0xff, 0xff),
        metrics::SWITCH_KNOB / 2,
    );
}

/// Segmentado: trilho arredondado com o segmento escolhido
/// destacado. Devolve os retângulos dos segmentos (hit-test
/// de quem chama usa os mesmos).
pub fn segmented(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    theme: &Theme,
    rect: Rect,
    labels: &[&str],
    selected: usize,
    light_surface: bool,
) -> Vec<Rect> {
    let track = if light_surface {
        theme.window_bar_bg
    } else {
        theme.off_bg
    };
    scene.fill_rect(rect, track, 8);
    if labels.is_empty() {
        return Vec::new();
    }
    let inner_w = rect.width as i32 - 6;
    let seg_w = inner_w / labels.len() as i32;
    let mut rects = Vec::with_capacity(labels.len());
    for (i, label) in labels.iter().enumerate() {
        let seg = Rect::new(
            rect.x + 3 + i as i32 * seg_w,
            rect.y + 3,
            seg_w as u32,
            rect.height - 6,
        );
        rects.push(seg);
        let (fg, weight) = if i == selected {
            let bg = if light_surface {
                theme.settings_card_bg
            } else {
                Color::rgba(0xff, 0xff, 0xff, 51)
            };
            scene.fill_rect(seg, bg, 6);
            (
                if light_surface {
                    theme.settings_text
                } else {
                    theme.card_text
                },
                FontWeight::Semibold,
            )
        } else {
            (
                if light_surface {
                    theme.settings_text_dim
                } else {
                    theme.card_text_dim
                },
                FontWeight::Medium,
            )
        };
        centered_text(
            scene,
            renderer,
            seg,
            label,
            metrics::FONT_SECONDARY,
            weight,
            fg,
        );
    }
    rects
}

/// Cartão de notificação (raio 14, ícone circular de 36,
/// título 13/600, corpo 12/400, hora secundária à direita).
/// Devolve a altura usada.
#[allow(clippy::too_many_arguments)]
pub fn notification_card(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    rect: Rect,
    app_id: &str,
    app_name: &str,
    title: &str,
    body: &str,
    time: &str,
) -> i32 {
    scene.fill_rect(rect, theme.card_bg, metrics::RADIUS_NOTIFICATION);
    let (bg, glyph) = app_tile(app_id, app_name);
    let icon = metrics::NOTIFICATION_ICON;
    let img = glyphs.tile_radius(glyph, bg, icon, icon / 2);
    scene.image(Rect::new(rect.x + 12, rect.y + 12, icon, icon), img, 1.0);
    let text_x = rect.x + 12 + icon as i32 + 12;
    let (time_w, _) = renderer.measure_text(time, metrics::FONT_SECONDARY);
    let max_w = (rect.x + rect.width as i32 - 12 - time_w as i32 - 8 - text_x).max(0) as f32;
    let title = truncate_text(title, max_w, metrics::FONT_LABEL, renderer);
    scene.text(
        &title,
        text_x,
        rect.y + 12,
        TextStyle::new(metrics::FONT_LABEL, theme.card_text).weight(FontWeight::Semibold),
        None,
    );
    if !body.is_empty() {
        let body = truncate_text(body, max_w, metrics::FONT_SECONDARY, renderer);
        scene.text(
            &body,
            text_x,
            rect.y + 30,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
    }
    if !time.is_empty() {
        scene.text(
            time,
            rect.x + rect.width as i32 - 12 - time_w as i32,
            rect.y + 12,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
    }
    rect.height as i32
}

/// Banner de notificação (raio 20, sombra, ícone circular
/// de 40, título 14/600, corpo 12/400) — o toast do topo.
#[allow(clippy::too_many_arguments)]
pub fn notification_banner(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    rect: Rect,
    app_id: &str,
    app_name: &str,
    title: &str,
    body: &str,
) {
    popup_shadow(scene, rect, metrics::RADIUS_POPUP);
    scene.fill_rect(rect, theme.banner_bg, metrics::RADIUS_POPUP);
    let (bg, glyph) = app_tile(app_id, app_name);
    let icon = metrics::BANNER_ICON;
    let img = glyphs.tile_radius(glyph, bg, icon, icon / 2);
    scene.image(
        Rect::new(
            rect.x + 16,
            rect.y + (rect.height as i32 - icon as i32) / 2,
            icon,
            icon,
        ),
        img,
        1.0,
    );
    let text_x = rect.x + 16 + icon as i32 + 12;
    let max_w = (rect.x + rect.width as i32 - 16 - text_x).max(0) as f32;
    let title = truncate_text(title, max_w, metrics::FONT_BODY, renderer);
    scene.text(
        &title,
        text_x,
        rect.y + 14,
        TextStyle::new(metrics::FONT_BODY, theme.card_text).weight(FontWeight::Semibold),
        None,
    );
    if !body.is_empty() {
        let body = truncate_text(body, max_w, metrics::FONT_SECONDARY, renderer);
        scene.text(
            &body,
            text_x,
            rect.y + 36,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
    }
}

/// Campo de busca pílula com lupa: consulta ou placeholder
/// ("Digite para pesquisar"), chip opcional à direita
/// (ex.: "Esc" no lançador).
#[allow(clippy::too_many_arguments)]
pub fn search_field(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    rect: Rect,
    query: &str,
    placeholder: &str,
    chip: Option<&str>,
    font_size: f32,
) {
    let bg = if theme.light {
        theme.off_bg
    } else {
        Color::rgba(0xff, 0xff, 0xff, 36)
    };
    scene.fill_rect(rect, bg, rect.height / 2);
    let icon = if rect.height >= 52 { 20 } else { 16 };
    let img = glyphs.glyph(Glyph::Search, theme.card_text, icon);
    scene.image(
        Rect::new(
            rect.x + 16,
            rect.y + (rect.height as i32 - icon as i32) / 2,
            icon,
            icon,
        ),
        img,
        1.0,
    );
    let text_x = rect.x + 16 + icon as i32 + 10;
    let (text, color) = if query.is_empty() {
        (
            placeholder.to_string(),
            Color::rgba(theme.card_text.r, theme.card_text.g, theme.card_text.b, 204),
        )
    } else {
        (query.to_string(), theme.card_text)
    };
    let chip_w = chip.map(|c| {
        let (w, _) = renderer.measure_text_styled(c, 11.0, FontWeight::Medium);
        w as i32 + 16
    });
    let max_w = (rect.x + rect.width as i32 - 16 - chip_w.unwrap_or(0) - text_x).max(0) as f32;
    let text = truncate_text(&text, max_w, font_size, renderer);
    scene.text(
        &text,
        text_x,
        rect.y + (rect.height as i32 - font_size as i32) / 2,
        TextStyle::new(font_size, color),
        None,
    );
    if let (Some(chip), Some(w)) = (chip, chip_w) {
        let chip_rect = Rect::new(
            rect.x + rect.width as i32 - 16 - w,
            rect.y + (rect.height as i32 - 22) / 2,
            w as u32,
            22,
        );
        scene.fill_rect(chip_rect, theme.off_bg, 6);
        centered_text(
            scene,
            renderer,
            chip_rect,
            chip,
            metrics::FONT_SECONDARY,
            FontWeight::Medium,
            theme.card_text_dim,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer::DrawCommand;
    use polvo_renderer_software::SoftwareRenderer;

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .commands
            .iter()
            .filter_map(|c| match c {
                DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tile_on_is_accent_off_is_translucent() {
        let theme = Theme::dark();
        let mut r = SoftwareRenderer::new(400, 200).unwrap();
        let mut glyphs = GlyphCache::new();
        let mut scene = Scene::new();
        qs_tile(
            &mut scene,
            &mut r,
            &mut glyphs,
            &theme,
            Rect::new(0, 0, 169, 52),
            Glyph::Wifi,
            "Wi-Fi",
            "Casa-5G",
            true,
        );
        qs_tile(
            &mut scene,
            &mut r,
            &mut glyphs,
            &theme,
            Rect::new(0, 60, 169, 52),
            Glyph::Bluetooth,
            "Bluetooth",
            "Desligado",
            false,
        );
        let fills: Vec<(Rect, Color, u32)> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                DrawCommand::FillRect {
                    rect,
                    color,
                    radius,
                } => Some((*rect, *color, *radius)),
                _ => None,
            })
            .collect();
        assert_eq!(fills[0], (Rect::new(0, 0, 169, 52), theme.accent, 26));
        assert_eq!(fills[1].1, theme.off_bg);
        assert!(texts(&scene).iter().any(|t| t == "Casa-5G"));
    }

    #[test]
    fn slider_fill_and_switch_knob() {
        let theme = Theme::dark();
        let mut glyphs = GlyphCache::new();
        let mut scene = Scene::new();
        slider(
            &mut scene,
            &mut glyphs,
            &theme,
            Rect::new(0, 0, 348, 36),
            Glyph::Volume,
            Some(0.62),
        );
        let fill = scene.commands.iter().find_map(|c| match c {
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } if *color == theme.accent => Some((*rect, *radius)),
            _ => None,
        });
        assert_eq!(fill, Some((Rect::new(0, 0, 216, 36), 18)));
        assert_eq!(slider_fraction(Rect::new(10, 0, 200, 36), 110), 0.5);

        let mut scene = Scene::new();
        switch(&mut scene, &theme, Rect::new(0, 0, 44, 24), true);
        switch(&mut scene, &theme, Rect::new(0, 30, 44, 24), false);
        let knobs: Vec<Rect> = scene
            .commands
            .iter()
            .filter_map(|c| match c {
                DrawCommand::FillRect { rect, .. } if rect.width == 20 => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(knobs[0].x, 22, "ligado: bolinha à direita");
        assert_eq!(knobs[1].x, 2, "desligado: à esquerda");
    }

    #[test]
    fn banner_and_card_have_mockup_radii() {
        let theme = Theme::dark();
        let mut r = SoftwareRenderer::new(500, 300).unwrap();
        let mut glyphs = GlyphCache::new();
        let mut scene = Scene::new();
        notification_banner(
            &mut scene,
            &mut r,
            &mut glyphs,
            &theme,
            Rect::new(0, 0, 420, 68),
            "org.gnome.Nautilus",
            "Arquivos",
            "Wi-Fi conectado",
            "Rede Casa-5G",
        );
        assert!(scene
            .commands
            .iter()
            .any(|c| matches!(c, DrawCommand::Shadow { radius: 20, .. })));
        assert!(scene.commands.iter().any(|c| matches!(
            c,
            DrawCommand::FillRect { color, radius: 20, .. } if *color == theme.banner_bg
        )));
        let mut scene = Scene::new();
        notification_card(
            &mut scene,
            &mut r,
            &mut glyphs,
            &theme,
            Rect::new(0, 0, 340, 60),
            "loja",
            "Loja",
            "Atualizações disponíveis",
            "12 pacotes podem ser atualizados.",
            "20:31",
        );
        assert!(scene
            .commands
            .iter()
            .any(|c| matches!(c, DrawCommand::FillRect { radius: 14, .. })));
        assert!(texts(&scene).iter().any(|t| t == "20:31"));
    }
}
