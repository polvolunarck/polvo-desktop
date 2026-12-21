//! Tema do shell: paleta fechada dos mockups do usuário
//! (etapa visual 2, ADR 0054; base na ADR 0053).
//!
//! Escuro (padrão): painel sólido `#0a0a0e`, popup `#1b1b22`,
//! janela `#1d1d23`/barra `#2a2a32`, destaque `#7ea2ff` (o
//! `accent` da config; azul é o padrão), perigo `#f47067`,
//! pílula `rgba(255,255,255,0.14)`, dock
//! `rgba(16,16,24,0.74)`, texto branco e secundário a 70%.
//! Papel de parede em gradiente 160°
//! `#2a2352 → #1e3a63 (55%) → #17606a`; overview/grade mais
//! escuros (`#1b1740 → #152a49 → #10454d`).
//!
//! Destaque único: ligado/selecionado é fundo de destaque com
//! texto `#0a0a0e`; desligado é `rgba(255,255,255,0.1)` com
//! texto branco; foco de lista é o destaque a 22%.
//!
//! Claro derivado: mesmas formas, superfícies claras
//! (`#fafafa`/barra `#ebebeb`, lateral `#f1f1f1`), texto
//! escuro e destaque `#3564d6` (contraste ≥ 4,5:1 sobre as
//! superfícies claras; o `#7ea2ff` do escuro não passa nelas).
//!
//! Bloqueio: papel de parede escurecido (0,38; desbloquear
//! 0,62) — instrução mais recente do usuário, que substitui
//! o fundo preto sólido da ADR 0053 (ver ADR 0054).

use polvo_renderer::{Color, Gradient, Rect, Scene};

/// Paleta de uma cena do shell. Todas as cores das telas
/// saem daqui (e as medidas de `metrics.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub panel_bg: Color,
    pub panel_text: Color,
    pub panel_text_dim: Color,
    /// Fundo das pílulas do painel: rgba(255,255,255,0.14).
    pub panel_pill_bg: Color,
    /// Pílula do painel com o popup dela aberto: 0,28.
    pub panel_pill_open_bg: Color,
    pub dock_bg: Color,
    pub dock_icon_bg: Color,
    /// Separador do dock: branco a 25%.
    pub dock_separator: Color,
    /// "Mostrar aplicativos" realçado (grade aberta): 0,30.
    pub dock_launcher_highlight: Color,
    pub accent: Color,
    /// Texto sobre o destaque (ligado/selecionado).
    pub accent_text: Color,
    /// Fundo de foco de lista: destaque a 22%.
    pub focus_bg: Color,
    /// Desligado: rgba(255,255,255,0.1) no escuro.
    pub off_bg: Color,
    /// Popup (configurações rápidas, calendário, lançador).
    pub popup_bg: Color,
    pub overlay_bg: Color,
    /// Cartão sobre popup (notificação, calendário): 0,08.
    pub card_bg: Color,
    pub card_bg_selected: Color,
    pub card_text: Color,
    pub card_text_dim: Color,
    /// Banner de notificação (um tom acima do popup).
    pub banner_bg: Color,
    pub danger: Color,
    /// Escurecimento do bloqueio/desbloqueio sobre o papel
    /// de parede: rgba(8,8,16,0.38) / (…,0.62).
    pub lock_dim: Color,
    pub unlock_dim: Color,
    /// Dois-pontos do relógio: cima perigo, baixo branco 55%.
    pub lock_colon_top: Color,
    pub lock_colon_bottom: Color,
    /// Fundo/corpo da janela e da barra SSD.
    pub window_bg: Color,
    pub window_bar_bg: Color,
    pub window_close_bg: Color,
    /// Configurações (janela clara): lateral, ativo, bordas.
    pub settings_sidebar_bg: Color,
    pub settings_active_bg: Color,
    pub settings_active_text: Color,
    pub settings_card_bg: Color,
    pub settings_border: Color,
    pub settings_text: Color,
    pub settings_text_dim: Color,
    /// `true` no tema claro (ícones/tiles ajustam o contraste).
    pub light: bool,
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            // Sólido de propósito: painel translúcido sobre o
            // quadro anterior era o "título fantasma" da prova
            // na VM (o texto velho aparecia atrás do novo).
            panel_bg: Color::rgb(0x0a, 0x0a, 0x0e),
            panel_text: Color::rgb(0xff, 0xff, 0xff),
            panel_text_dim: Color::rgba(0xff, 0xff, 0xff, 0xb3),
            panel_pill_bg: Color::rgba(0xff, 0xff, 0xff, 0x24),
            panel_pill_open_bg: Color::rgba(0xff, 0xff, 0xff, 0x47),
            dock_bg: Color::rgba(16, 16, 24, 189),
            dock_icon_bg: Color::rgba(0xff, 0xff, 0xff, 0x24),
            dock_separator: Color::rgba(0xff, 0xff, 0xff, 64),
            dock_launcher_highlight: Color::rgba(0xff, 0xff, 0xff, 77),
            accent: Color::rgb(0x7e, 0xa2, 0xff),
            accent_text: Color::rgb(0x0a, 0x0a, 0x0e),
            focus_bg: Color::rgba(0x7e, 0xa2, 0xff, 56),
            off_bg: Color::rgba(0xff, 0xff, 0xff, 0x1a),
            popup_bg: Color::rgb(0x1b, 0x1b, 0x22),
            overlay_bg: Color::rgb(0x15, 0x2a, 0x49),
            card_bg: Color::rgba(0xff, 0xff, 0xff, 0x14),
            card_bg_selected: Color::rgba(0x7e, 0xa2, 0xff, 56),
            card_text: Color::rgb(0xff, 0xff, 0xff),
            card_text_dim: Color::rgba(0xff, 0xff, 0xff, 0xb3),
            banner_bg: Color::rgb(0x24, 0x24, 0x2c),
            danger: Color::rgb(0xf4, 0x70, 0x67),
            lock_dim: Color::rgba(8, 8, 16, 97),
            unlock_dim: Color::rgba(8, 8, 16, 158),
            lock_colon_top: Color::rgb(0xf4, 0x70, 0x67),
            lock_colon_bottom: Color::rgba(0xff, 0xff, 0xff, 140),
            window_bg: Color::rgb(0x1d, 0x1d, 0x23),
            window_bar_bg: Color::rgb(0x2a, 0x2a, 0x32),
            window_close_bg: Color::rgba(0xff, 0xff, 0xff, 0x1a),
            settings_sidebar_bg: Color::rgb(0xf1, 0xf1, 0xf1),
            settings_active_bg: Color::rgba(53, 100, 214, 41),
            settings_active_text: Color::rgb(0x1f, 0x3f, 0x94),
            settings_card_bg: Color::rgb(0xff, 0xff, 0xff),
            settings_border: Color::rgb(0xdc, 0xdc, 0xdc),
            settings_text: Color::rgb(0x2e, 0x34, 0x36),
            settings_text_dim: Color::rgb(0x4a, 0x4f, 0x52),
            light: false,
        }
    }

    pub fn light() -> Self {
        Self {
            panel_bg: Color::rgb(0xf2, 0xf2, 0xf5),
            panel_text: Color::rgb(0x1d, 0x1d, 0x23),
            panel_text_dim: Color::rgba(0x1d, 0x1d, 0x23, 0xb3),
            panel_pill_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            panel_pill_open_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x2e),
            dock_bg: Color::rgba(242, 242, 247, 199),
            dock_icon_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            dock_separator: Color::rgba(0x1d, 0x1d, 0x23, 64),
            dock_launcher_highlight: Color::rgba(0x1d, 0x1d, 0x23, 51),
            accent: Color::rgb(0x35, 0x64, 0xd6),
            accent_text: Color::rgb(0xff, 0xff, 0xff),
            focus_bg: Color::rgba(0x35, 0x64, 0xd6, 41),
            off_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            popup_bg: Color::rgb(0xfa, 0xfa, 0xfa),
            overlay_bg: Color::rgb(0xe8, 0xec, 0xf5),
            card_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x0f),
            card_bg_selected: Color::rgba(0x35, 0x64, 0xd6, 41),
            card_text: Color::rgb(0x1d, 0x1d, 0x23),
            card_text_dim: Color::rgba(0x1d, 0x1d, 0x23, 0xb3),
            banner_bg: Color::rgb(0xff, 0xff, 0xff),
            danger: Color::rgb(0xc2, 0x3a, 0x33),
            lock_dim: Color::rgba(8, 8, 16, 97),
            unlock_dim: Color::rgba(8, 8, 16, 158),
            lock_colon_top: Color::rgb(0xf4, 0x70, 0x67),
            lock_colon_bottom: Color::rgba(0xff, 0xff, 0xff, 140),
            window_bg: Color::rgb(0xfa, 0xfa, 0xfa),
            window_bar_bg: Color::rgb(0xeb, 0xeb, 0xeb),
            window_close_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            settings_sidebar_bg: Color::rgb(0xf1, 0xf1, 0xf1),
            settings_active_bg: Color::rgba(53, 100, 214, 41),
            settings_active_text: Color::rgb(0x1f, 0x3f, 0x94),
            settings_card_bg: Color::rgb(0xff, 0xff, 0xff),
            settings_border: Color::rgb(0xdc, 0xdc, 0xdc),
            settings_text: Color::rgb(0x2e, 0x34, 0x36),
            settings_text_dim: Color::rgb(0x4a, 0x4f, 0x52),
            light: true,
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "light" => Self::light(),
            _ => Self::dark(),
        }
    }

    /// Tema a partir da configuração: modo escuro/claro + cor
    /// de destaque (`accent`: blue padrão, teal, purple,
    /// orange, pink; desconhecido cai para o azul do tema).
    /// O foco de lista acompanha o destaque (22% no escuro).
    pub fn from_config(theme: &str, accent: &str) -> Self {
        let light = theme == "light";
        let mut t = if light { Self::light() } else { Self::dark() };
        let accent = accent_color(accent, light);
        t.accent = accent;
        let focus_alpha = if light { 41 } else { 56 };
        t.focus_bg = Color::rgba(accent.r, accent.g, accent.b, focus_alpha);
        t.card_bg_selected = t.focus_bg;
        t
    }

    /// Gradiente do papel de parede (160°, três paradas).
    pub fn wallpaper_gradient(&self) -> Gradient {
        if self.light {
            Gradient::three(
                Color::rgb(0xcf, 0xc8, 0xef),
                Color::rgb(0xb9, 0xcf, 0xee),
                0.55,
                Color::rgb(0xa8, 0xdd, 0xe2),
                160.0,
            )
        } else {
            Gradient::three(
                Color::rgb(0x2a, 0x23, 0x52),
                Color::rgb(0x1e, 0x3a, 0x63),
                0.55,
                Color::rgb(0x17, 0x60, 0x6a),
                160.0,
            )
        }
    }

    /// Gradiente de fundo da overview e da grade (mais
    /// escuro que o papel de parede, como nos mockups).
    pub fn overview_gradient(&self) -> Gradient {
        if self.light {
            Gradient::three(
                Color::rgb(0xdd, 0xd8, 0xf2),
                Color::rgb(0xc9, 0xd8, 0xee),
                0.55,
                Color::rgb(0xb5, 0xe0, 0xe4),
                160.0,
            )
        } else {
            Gradient::three(
                Color::rgb(0x1b, 0x17, 0x40),
                Color::rgb(0x15, 0x2a, 0x49),
                0.55,
                Color::rgb(0x10, 0x45, 0x4d),
                160.0,
            )
        }
    }
}

/// Desenha o papel de parede numa cena: gradiente 160° + os
/// círculos suaves grandes dos mockups (um embaixo à
/// esquerda, outro à direita, translúcidos). Círculo =
/// retângulo com raio = metade do lado, recortado pela tela
/// — sem custo extra nos backends (mesmo SDF dos cantos).
pub fn draw_wallpaper(scene: &mut Scene, theme: &Theme, rect: Rect) {
    scene.gradient(rect, theme.wallpaper_gradient(), 0);
    draw_soft_circles(scene, theme, rect);
}

/// Fundo da overview/grade: gradiente escuro + círculos.
pub fn draw_overview_background(scene: &mut Scene, theme: &Theme, rect: Rect) {
    scene.gradient(rect, theme.overview_gradient(), 0);
    draw_soft_circles(scene, theme, rect);
}

/// Só os círculos suaves (posições dos mockups a 1280×720,
/// proporcionais: direita 620px em (760,330), esquerda 460px
/// em (-160,420), branco a 5%/4%).
pub fn draw_soft_circles(scene: &mut Scene, theme: &Theme, rect: Rect) {
    let (w, h) = (rect.width as i32, rect.height as i32);
    if w <= 0 || h <= 0 {
        return;
    }
    let (c1, c2) = if theme.light {
        (
            Color::rgba(0xff, 0xff, 0xff, 0x2e),
            Color::rgba(0xff, 0xff, 0xff, 0x24),
        )
    } else {
        (
            Color::rgba(0xff, 0xff, 0xff, 13),
            Color::rgba(0xff, 0xff, 0xff, 10),
        )
    };
    let scale = w as f32 / 1280.0;
    let d1 = (620.0 * scale).round().max(1.0) as i32;
    scene.fill_rect(
        Rect::new(
            rect.x + (760.0 * scale).round() as i32,
            rect.y + (330.0 * h as f32 / 720.0).round() as i32,
            d1 as u32,
            d1 as u32,
        ),
        c1,
        (d1 / 2) as u32,
    );
    let d2 = (460.0 * scale).round().max(1.0) as i32;
    scene.fill_rect(
        Rect::new(
            rect.x - (160.0 * scale).round() as i32,
            rect.y + (420.0 * h as f32 / 720.0).round() as i32,
            d2 as u32,
            d2 as u32,
        ),
        c2,
        (d2 / 2) as u32,
    );
}

/// Cor de destaque por nome. O claro usa a variante mais
/// escura da cor para manter contraste (mockup das
/// Configurações: azul #3564d6, verde-azulado #0d9488, roxo
/// #7c3aed, laranja #ea580c, rosa #db2777).
pub fn accent_color(name: &str, light: bool) -> Color {
    match (name, light) {
        ("teal", false) => Color::rgb(0x2d, 0xd4, 0xbf),
        ("teal", true) => Color::rgb(0x0d, 0x94, 0x88),
        ("purple", false) => Color::rgb(0xa7, 0x8b, 0xfa),
        ("purple", true) => Color::rgb(0x7c, 0x3a, 0xed),
        ("orange", false) => Color::rgb(0xfb, 0x92, 0x3c),
        ("orange", true) => Color::rgb(0xea, 0x58, 0x0c),
        ("pink", false) => Color::rgb(0xf4, 0x72, 0xb6),
        ("pink", true) => Color::rgb(0xdb, 0x27, 0x77),
        // "blue" e qualquer desconhecido: o azul do tema.
        (_, true) => Color::rgb(0x35, 0x64, 0xd6),
        (_, false) => Color::rgb(0x7e, 0xa2, 0xff),
    }
}

/// Nomes de destaque aceitos pela config, na ordem dos
/// círculos das Configurações.
pub const ACCENTS: [&str; 5] = ["blue", "teal", "purple", "orange", "pink"];

/// Razão de contraste WCAG entre duas cores opacas (para o
/// teste do mínimo 4,5:1 dos textos do tema).
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    fn luminance(c: Color) -> f32 {
        let chan = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * chan(c.r) + 0.7152 * chan(c.g) + 0.0722 * chan(c.b)
    }
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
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

    #[test]
    fn mockup_palette_is_exact() {
        let t = Theme::dark();
        assert_eq!(t.panel_bg, Color::rgb(0x0a, 0x0a, 0x0e));
        assert_eq!(t.panel_bg.a, 255, "painel sólido (sem fantasma)");
        assert_eq!(t.popup_bg, Color::rgb(0x1b, 0x1b, 0x22));
        assert_eq!(t.dock_bg, Color::rgba(16, 16, 24, 189));
        assert_eq!(t.panel_pill_bg.a, 36, "pílula 0,14");
        assert_eq!(t.panel_pill_open_bg.a, 71, "pílula aberta 0,28");
        assert_eq!(t.off_bg.a, 26, "desligado 0,10");
        assert_eq!(t.focus_bg, Color::rgba(126, 162, 255, 56));
        assert_eq!(t.accent, Color::rgb(0x7e, 0xa2, 0xff));
        assert_eq!(t.accent_text, Color::rgb(0x0a, 0x0a, 0x0e));
        assert_eq!(t.danger, Color::rgb(0xf4, 0x70, 0x67));
        assert_eq!(t.window_bg, Color::rgb(0x1d, 0x1d, 0x23));
        assert_eq!(t.window_bar_bg, Color::rgb(0x2a, 0x2a, 0x32));
        assert_eq!(t.lock_dim, Color::rgba(8, 8, 16, 97), "0,38");
        assert_eq!(t.unlock_dim, Color::rgba(8, 8, 16, 158), "0,62");
        let l = Theme::light();
        assert_eq!(l.accent, Color::rgb(0x35, 0x64, 0xd6));
        assert_eq!(l.window_bg, Color::rgb(0xfa, 0xfa, 0xfa));
        assert_eq!(l.window_bar_bg, Color::rgb(0xeb, 0xeb, 0xeb));
        assert_eq!(l.settings_sidebar_bg, Color::rgb(0xf1, 0xf1, 0xf1));
        assert_eq!(l.settings_active_text, Color::rgb(0x1f, 0x3f, 0x94));
        let g = t.wallpaper_gradient();
        assert_eq!(g.start, Color::rgb(0x2a, 0x23, 0x52));
        assert_eq!(g.mid, Some((Color::rgb(0x1e, 0x3a, 0x63), 0.55)));
        assert_eq!(g.end, Color::rgb(0x17, 0x60, 0x6a));
        assert_eq!(g.angle_deg, 160.0);
        let o = t.overview_gradient();
        assert_eq!(o.start, Color::rgb(0x1b, 0x17, 0x40));
        assert_eq!(o.mid, Some((Color::rgb(0x15, 0x2a, 0x49), 0.55)));
        assert_eq!(o.end, Color::rgb(0x10, 0x45, 0x4d));
        // Accent da config troca a seleção; padrão é o azul.
        assert_eq!(
            Theme::from_config("dark", "blue").accent,
            Color::rgb(0x7e, 0xa2, 0xff)
        );
        assert_eq!(
            Theme::from_config("light", "blue").accent,
            Color::rgb(0x35, 0x64, 0xd6)
        );
        assert_eq!(
            Theme::from_config("dark", "teal").accent,
            Color::rgb(0x2d, 0xd4, 0xbf)
        );
        assert_eq!(
            Theme::from_config("light", "pink").accent,
            Color::rgb(0xdb, 0x27, 0x77)
        );
    }

    #[test]
    fn text_contrast_at_least_4_5() {
        let d = Theme::dark();
        // Branco sobre painel/popup/janela; texto escuro
        // sobre o destaque; secundário composto sobre popup.
        assert!(contrast_ratio(d.panel_text, d.panel_bg) >= 4.5);
        assert!(contrast_ratio(d.card_text, d.popup_bg) >= 4.5);
        assert!(contrast_ratio(d.accent_text, d.accent) >= 4.5);
        let secondary = d.card_text_dim.blend_over(d.popup_bg);
        assert!(contrast_ratio(secondary, d.popup_bg) >= 4.5);
        let l = Theme::light();
        assert!(contrast_ratio(l.card_text, l.popup_bg) >= 4.5);
        assert!(contrast_ratio(l.accent_text, l.accent) >= 4.5);
        assert!(contrast_ratio(l.settings_text, l.settings_card_bg) >= 4.5);
        assert!(contrast_ratio(l.settings_active_text, l.settings_sidebar_bg) >= 4.5);
    }
}
