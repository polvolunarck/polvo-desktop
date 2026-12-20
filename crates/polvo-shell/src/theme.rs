//! Tema do shell: paleta escura (padrão) e clara.
//!
//! Cores em hex, as mesmas do Polvo OS (fundo #0a1929, destaque
//! teal #2dd4bf — ver o tema GTK do Polvo OS).

use polvo_renderer::Color;

/// Paleta de uma cena do shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub panel_bg: Color,
    pub panel_text: Color,
    pub panel_text_dim: Color,
    pub dock_bg: Color,
    pub dock_icon_bg: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub overlay_bg: Color,
    pub card_bg: Color,
    pub card_bg_selected: Color,
    pub card_text: Color,
    pub card_text_dim: Color,
    pub danger: Color,
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            panel_bg: Color::rgba(0x0a, 0x19, 0x29, 0xe0),
            panel_text: Color::rgb(0xe6, 0xed, 0xf3),
            panel_text_dim: Color::rgb(0x8b, 0x9b, 0xad),
            dock_bg: Color::rgba(0x0a, 0x19, 0x29, 0xd9),
            dock_icon_bg: Color::rgba(0xff, 0xff, 0xff, 0x14),
            accent: Color::rgb(0x2d, 0xd4, 0xbf),
            accent_text: Color::rgb(0x0a, 0x19, 0x29),
            overlay_bg: Color::rgba(0x0a, 0x19, 0x29, 0xe8),
            card_bg: Color::rgba(0xff, 0xff, 0xff, 0x0a),
            card_bg_selected: Color::rgba(0x2d, 0xd4, 0xbf, 0x33),
            card_text: Color::rgb(0xe6, 0xed, 0xf3),
            card_text_dim: Color::rgb(0x8b, 0x9b, 0xad),
            danger: Color::rgb(0xf4, 0x70, 0x67),
        }
    }

    pub fn light() -> Self {
        Self {
            panel_bg: Color::rgba(0xf0, 0xf4, 0xf8, 0xe0),
            panel_text: Color::rgb(0x0a, 0x19, 0x29),
            panel_text_dim: Color::rgb(0x5a, 0x6b, 0x7d),
            dock_bg: Color::rgba(0xf0, 0xf4, 0xf8, 0xd9),
            dock_icon_bg: Color::rgba(0x0a, 0x19, 0x29, 0x14),
            accent: Color::rgb(0x0d, 0x94, 0x88),
            accent_text: Color::rgb(0xff, 0xff, 0xff),
            overlay_bg: Color::rgba(0xf0, 0xf4, 0xf8, 0xe8),
            card_bg: Color::rgba(0x0a, 0x19, 0x29, 0x0a),
            card_bg_selected: Color::rgba(0x0d, 0x94, 0x88, 0x33),
            card_text: Color::rgb(0x0a, 0x19, 0x29),
            card_text_dim: Color::rgb(0x5a, 0x6b, 0x7d),
            danger: Color::rgb(0xc2, 0x3a, 0x33),
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "light" => Self::light(),
            _ => Self::dark(),
        }
    }

    /// Tema a partir da configuração (Fase 6): modo escuro/claro
    /// + cor de destaque (`accent`: teal, purple, orange, blue;
    ///   desconhecido cai para teal).
    pub fn from_config(theme: &str, accent: &str) -> Self {
        let light = theme == "light";
        let mut t = if light { Self::light() } else { Self::dark() };
        let accent = accent_color(accent, light);
        t.accent = accent;
        t.card_bg_selected = Color::rgba(accent.r, accent.g, accent.b, 0x33);
        t
    }
}

/// Cor de destaque por nome (Fase 6). O claro usa a variante
/// mais escura da cor para manter contraste com texto claro.
pub fn accent_color(name: &str, light: bool) -> Color {
    match (name, light) {
        ("purple", false) => Color::rgb(0xa7, 0x8b, 0xfa),
        ("purple", true) => Color::rgb(0x7c, 0x3a, 0xed),
        ("orange", false) => Color::rgb(0xfb, 0x92, 0x3c),
        ("orange", true) => Color::rgb(0xea, 0x58, 0x0c),
        ("blue", false) => Color::rgb(0x60, 0xa5, 0xfa),
        ("blue", true) => Color::rgb(0x25, 0x63, 0xeb),
        (_, true) => Color::rgb(0x0d, 0x94, 0x88),
        (_, false) => Color::rgb(0x2d, 0xd4, 0xbf),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_differ() {
        assert_ne!(Theme::dark(), Theme::light());
        assert_eq!(Theme::from_name("light"), Theme::light());
        assert_eq!(Theme::from_name("dark"), Theme::dark());
        assert_eq!(Theme::from_name("rosa"), Theme::dark());
    }
}
