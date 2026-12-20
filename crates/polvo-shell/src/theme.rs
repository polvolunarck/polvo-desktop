//! Tema do shell: paleta do mockup do usuário (ADR 0053).
//!
//! Escuro (padrão): painel sólido `#0a0a0e`, dock translúcido
//! `rgba(16,16,24,0.74)`, seleção azul `#7ea2ff` (o `accent` da
//! config; azul é o padrão), papel de parede em gradiente 160°
//! `#2a2352 → #1e3a63 (55%) → #17606a` com círculos suaves.
//! Claro derivado: mesmas formas, superfícies claras e texto
//! escuro. Janela escura `#1d1d23`/barra `#2a2a32`, clara
//! `#fafafa`/barra `#ebebeb` (quem desenha a barra é o
//! compositor; as cores vivem aqui para o shell e são
//! espelhadas lá).

use polvo_renderer::{Color, Gradient, Rect, Scene};

/// Paleta de uma cena do shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub panel_bg: Color,
    pub panel_text: Color,
    pub panel_text_dim: Color,
    /// Fundo das pílulas do painel.
    pub panel_pill_bg: Color,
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
    /// Fundo da tela de bloqueio: preto sólido (pedido do
    /// usuário), nos dois temas — o relógio é branco/cinza/coral.
    pub lock_bg: Color,
    /// Fundo/corpo da janela e da barra SSD.
    pub window_bg: Color,
    pub window_bar_bg: Color,
    /// Botão fechar da barra.
    pub window_close_bg: Color,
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
            panel_text_dim: Color::rgba(0xff, 0xff, 0xff, 0xa6),
            panel_pill_bg: Color::rgba(0xff, 0xff, 0xff, 0x24),
            dock_bg: Color::rgba(16, 16, 24, 189),
            dock_icon_bg: Color::rgba(0xff, 0xff, 0xff, 0x1a),
            accent: Color::rgb(0x7e, 0xa2, 0xff),
            accent_text: Color::rgb(0x0a, 0x0a, 0x0e),
            overlay_bg: Color::rgb(0x15, 0x2a, 0x49),
            card_bg: Color::rgba(0xff, 0xff, 0xff, 0x14),
            card_bg_selected: Color::rgba(0x7e, 0xa2, 0xff, 0x33),
            card_text: Color::rgb(0xff, 0xff, 0xff),
            card_text_dim: Color::rgba(0xff, 0xff, 0xff, 0xa6),
            danger: Color::rgb(0xff, 0x5a, 0x4e),
            lock_bg: Color::rgb(0x00, 0x00, 0x00),
            window_bg: Color::rgb(0x1d, 0x1d, 0x23),
            window_bar_bg: Color::rgb(0x2a, 0x2a, 0x32),
            window_close_bg: Color::rgba(0xff, 0xff, 0xff, 0x1a),
            light: false,
        }
    }

    pub fn light() -> Self {
        Self {
            panel_bg: Color::rgb(0xf2, 0xf2, 0xf5),
            panel_text: Color::rgb(0x1d, 0x1d, 0x23),
            panel_text_dim: Color::rgba(0x1d, 0x1d, 0x23, 0xa6),
            panel_pill_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            dock_bg: Color::rgba(242, 242, 247, 199),
            dock_icon_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            accent: Color::rgb(0x3b, 0x6f, 0xe0),
            accent_text: Color::rgb(0xff, 0xff, 0xff),
            overlay_bg: Color::rgb(0xe8, 0xec, 0xf5),
            card_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x0f),
            card_bg_selected: Color::rgba(0x3b, 0x6f, 0xe0, 0x2e),
            card_text: Color::rgb(0x1d, 0x1d, 0x23),
            card_text_dim: Color::rgba(0x1d, 0x1d, 0x23, 0xa6),
            danger: Color::rgb(0xc2, 0x3a, 0x33),
            lock_bg: Color::rgb(0x00, 0x00, 0x00),
            window_bg: Color::rgb(0xfa, 0xfa, 0xfa),
            window_bar_bg: Color::rgb(0xeb, 0xeb, 0xeb),
            window_close_bg: Color::rgba(0x1d, 0x1d, 0x23, 0x14),
            light: true,
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "light" => Self::light(),
            _ => Self::dark(),
        }
    }

    /// Tema a partir da configuração: modo escuro/claro + cor de
    /// destaque (`accent`: blue padrão, teal, purple, orange;
    /// desconhecido cai para o azul do tema).
    pub fn from_config(theme: &str, accent: &str) -> Self {
        let light = theme == "light";
        let mut t = if light { Self::light() } else { Self::dark() };
        let accent = accent_color(accent, light);
        t.accent = accent;
        t.card_bg_selected = Color::rgba(accent.r, accent.g, accent.b, 0x33);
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

    /// Gradiente de fundo da overview (mais escuro que o papel
    /// de parede, como no mockup).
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
/// círculos suaves grandes do mockup (um embaixo à esquerda,
/// outro à direita, translúcidos). Círculo = retângulo com raio
/// = metade do lado, recortado pela tela — sem custo extra nos
/// backends (mesmo SDF dos cantos arredondados).
pub fn draw_wallpaper(scene: &mut Scene, theme: &Theme, rect: Rect) {
    scene.gradient(rect, theme.wallpaper_gradient(), 0);
    draw_soft_circles(scene, theme, rect);
}

/// Só os círculos suaves (a overview usa o gradiente dela com
/// os mesmos círculos, mais discretos).
pub fn draw_soft_circles(scene: &mut Scene, theme: &Theme, rect: Rect) {
    let (w, h) = (rect.width as i32, rect.height as i32);
    if w <= 0 || h <= 0 {
        return;
    }
    let circle = if theme.light {
        Color::rgba(0xff, 0xff, 0xff, 0x2e)
    } else {
        Color::rgba(0x8f, 0xc8, 0xd8, 0x1f)
    };
    // Círculo inferior esquerdo: centro fora da tela, arco
    // subindo pela esquerda (como na referência).
    let d1 = (w.max(h) * 3 / 4).max(1);
    scene.fill_rect(
        Rect::new(
            rect.x - d1 / 3,
            rect.y + h - d1 * 2 / 3,
            d1 as u32,
            d1 as u32,
        ),
        circle,
        (d1 / 2) as u32,
    );
    // Círculo da direita, centro além da borda.
    let d2 = (w.max(h) * 2 / 3).max(1);
    scene.fill_rect(
        Rect::new(rect.x + w - d2 / 3, rect.y + h / 3, d2 as u32, d2 as u32),
        circle,
        (d2 / 2) as u32,
    );
}

/// Cor de destaque por nome. O claro usa a variante mais escura
/// da cor para manter contraste.
pub fn accent_color(name: &str, light: bool) -> Color {
    match (name, light) {
        ("teal", false) => Color::rgb(0x2d, 0xd4, 0xbf),
        ("teal", true) => Color::rgb(0x0d, 0x94, 0x88),
        ("purple", false) => Color::rgb(0xa7, 0x8b, 0xfa),
        ("purple", true) => Color::rgb(0x7c, 0x3a, 0xed),
        ("orange", false) => Color::rgb(0xfb, 0x92, 0x3c),
        ("orange", true) => Color::rgb(0xea, 0x58, 0x0c),
        // "blue" e qualquer desconhecido: o azul do tema.
        (_, true) => Color::rgb(0x3b, 0x6f, 0xe0),
        (_, false) => Color::rgb(0x7e, 0xa2, 0xff),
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

    #[test]
    fn mockup_palette_is_exact() {
        let t = Theme::dark();
        assert_eq!(t.panel_bg, Color::rgb(0x0a, 0x0a, 0x0e));
        assert_eq!(t.panel_bg.a, 255, "painel sólido (sem fantasma)");
        assert_eq!(t.dock_bg, Color::rgba(16, 16, 24, 189));
        assert_eq!(t.accent, Color::rgb(0x7e, 0xa2, 0xff));
        assert_eq!(t.window_bg, Color::rgb(0x1d, 0x1d, 0x23));
        assert_eq!(t.window_bar_bg, Color::rgb(0x2a, 0x2a, 0x32));
        let l = Theme::light();
        assert_eq!(l.window_bg, Color::rgb(0xfa, 0xfa, 0xfa));
        assert_eq!(l.window_bar_bg, Color::rgb(0xeb, 0xeb, 0xeb));
        let g = t.wallpaper_gradient();
        assert_eq!(g.start, Color::rgb(0x2a, 0x23, 0x52));
        assert_eq!(g.mid, Some((Color::rgb(0x1e, 0x3a, 0x63), 0.55)));
        assert_eq!(g.end, Color::rgb(0x17, 0x60, 0x6a));
        assert_eq!(g.angle_deg, 160.0);
        // Accent da config troca a seleção; padrão é o azul.
        assert_eq!(
            Theme::from_config("dark", "blue").accent,
            Color::rgb(0x7e, 0xa2, 0xff)
        );
        assert_eq!(
            Theme::from_config("dark", "teal").accent,
            Color::rgb(0x2d, 0xd4, 0xbf)
        );
    }
}
