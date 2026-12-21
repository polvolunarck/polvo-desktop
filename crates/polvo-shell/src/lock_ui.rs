//! Telas de bloqueio e desbloquear (mockups Lock/Unlock,
//! etapa visual 2).
//!
//! **Troca registrada:** a especificação Visual 2 substitui
//! o fundo preto sólido anterior por papel de parede
//! escurecido (0,38 no bloqueio, 0,62 no desbloquear) e
//! dois-pontos de duas cores (cima `#f47067`, baixo branco
//! a 55%). Ver ADR 0054.
//!
//! A cena é pura e compartilhada: o compositor desenha com
//! ela na trava interna (senha/PAM continuam lá) e a
//! captura de evidência desenha a mesma cena. A senha em
//! texto só entra na cena quando "mostrar senha" está
//! ligado — quem chama decide e zera depois.

use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, TextStyle};

use crate::clock::LocalTime;
use crate::icons::{Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;
use crate::widgets;

/// Modo da tela de bloqueio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    /// Relógio gigante + data + dica.
    Clock,
    /// Avatar + nome + campo de senha + botões.
    Password,
}

/// Estado exibido (o compositor preenche com valores reais).
#[derive(Debug, Clone)]
pub struct LockUiState {
    pub mode: LockMode,
    pub user_name: String,
    /// Quantidade de caracteres digitados (pontinhos).
    pub password_len: usize,
    /// Senha em texto, só com "mostrar senha" ligado.
    pub password_text: Option<String>,
    pub show_password: bool,
    pub error: bool,
    pub verifying: bool,
    pub caps_lock: bool,
    /// Rede conectada (pílula do canto).
    pub network_connected: bool,
    /// Bateria real, se houver.
    pub battery_pct: Option<u8>,
    /// Mensagem honesta (ex.: troca de usuário indisponível).
    pub status: Option<String>,
}

impl Default for LockUiState {
    fn default() -> Self {
        Self {
            mode: LockMode::Clock,
            user_name: String::new(),
            password_len: 0,
            password_text: None,
            show_password: false,
            error: false,
            verifying: false,
            caps_lock: false,
            network_connected: false,
            battery_pct: None,
            status: None,
        }
    }
}

/// Clique na tela de desbloquear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockHit {
    ToggleShowPassword,
    Cancel,
    Unlock,
    SwitchUser,
    Field,
    None,
}

/// Geometria do modo senha (cena e hit-test compartilham).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnlockLayout {
    pub avatar: Rect,
    pub field: Rect,
    pub eye: Rect,
    pub cancel: Rect,
    pub unlock: Rect,
    pub switch_user: Rect,
}

pub fn unlock_layout(width: u32, height: u32) -> UnlockLayout {
    let cx = width as i32 / 2;
    let avatar = metrics::LOCK_AVATAR as i32;
    let field_w = metrics::LOCK_PASSWORD_W as i32;
    let field_h = metrics::LOCK_PASSWORD_H as i32;
    // Bloco centrado: avatar, nome, campo, botões.
    let block_h = avatar + 16 + 32 + 24 + field_h + 20 + 40;
    let top = ((height as i32 - block_h) / 2).max(24);
    let field = Rect::new(
        cx - field_w / 2,
        top + avatar + 16 + 32 + 24,
        field_w as u32,
        field_h as u32,
    );
    let eye = Rect::new(field.x + field_w - 42, field.y + (field_h - 34) / 2, 34, 34);
    let btn_w = (field_w - 16) / 2;
    let buttons_y = field.y + field_h + 20;
    UnlockLayout {
        avatar: Rect::new(cx - avatar / 2, top, avatar as u32, avatar as u32),
        field,
        eye,
        cancel: Rect::new(field.x, buttons_y, btn_w as u32, 40),
        unlock: Rect::new(field.x + btn_w + 16, buttons_y, btn_w as u32, 40),
        switch_user: Rect::new(cx - 110, height as i32 - 76, 220, 36),
    }
}

pub fn hit_test(width: u32, height: u32, x: i32, y: i32) -> LockHit {
    let l = unlock_layout(width, height);
    if l.eye.contains(x, y) {
        LockHit::ToggleShowPassword
    } else if l.cancel.contains(x, y) {
        LockHit::Cancel
    } else if l.unlock.contains(x, y) {
        LockHit::Unlock
    } else if l.switch_user.contains(x, y) {
        LockHit::SwitchUser
    } else if l.field.contains(x, y) {
        LockHit::Field
    } else {
        LockHit::None
    }
}

/// Tamanho da fonte do relógio: 150/600 no máximo,
/// encolhendo para caber na largura/altura — nunca corta.
pub fn clock_font_size(renderer: &mut dyn Renderer, width: u32, height: u32) -> f32 {
    let base = metrics::FONT_LOCK_CLOCK;
    let (text_w, _) = renderer.measure_text_styled("00:00:00", base, FontWeight::Semibold);
    // Dois-pontos desenhados: coluna um pouco mais larga que
    // o caractere ':' da fonte; margem de segurança de 8%.
    let needed = text_w * 1.08;
    let by_width = if needed > 0.0 {
        base * ((width as f32 - 64.0).max(80.0) / needed)
    } else {
        base
    };
    let by_height = height as f32 * 0.34;
    base.min(by_width).min(by_height).max(24.0)
}

fn draw_status_pill(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    state: &LockUiState,
    width: u32,
) {
    let label = state.battery_pct.map(|pct| format!("{pct}%"));
    let label_w = label
        .as_ref()
        .map(|t| renderer.measure_text(t, metrics::FONT_LABEL).0 as i32 + 6)
        .unwrap_or(0);
    let pill_w = 16 + 16 + 10 + 16 + label_w + 16;
    let pill = Rect::new(width as i32 - 16 - pill_w, 12, pill_w as u32, 36);
    scene.fill_rect(pill, theme.panel_pill_bg, metrics::RADIUS_SLIDER);
    let network = if state.network_connected {
        Glyph::Wifi
    } else {
        Glyph::WifiOff
    };
    let img = glyphs.glyph(network, theme.card_text, 16);
    scene.image(Rect::new(pill.x + 16, pill.y + 10, 16, 16), img, 1.0);
    let img = glyphs.glyph(
        Glyph::Battery(state.battery_pct.unwrap_or(0)),
        theme.card_text,
        16,
    );
    scene.image(Rect::new(pill.x + 42, pill.y + 10, 16, 16), img, 1.0);
    if let Some(label) = label {
        scene.text(
            &label,
            pill.x + 64,
            pill.y + (36 - metrics::FONT_LABEL as i32) / 2,
            TextStyle::new(metrics::FONT_LABEL, theme.card_text).weight(FontWeight::Medium),
            None,
        );
    }
}

/// Cena completa da tela de bloqueio/desbloquear.
pub fn scene(
    state: &LockUiState,
    theme: &Theme,
    time: LocalTime,
    width: u32,
    height: u32,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
) -> Scene {
    let mut scene = Scene::new();
    let full = Rect::new(0, 0, width, height);
    scene.clear(theme.overlay_bg);
    crate::theme::draw_wallpaper(&mut scene, theme, full);
    let dim = match state.mode {
        LockMode::Clock => theme.lock_dim,
        LockMode::Password => theme.unlock_dim,
    };
    scene.fill_rect(full, dim, 0);
    draw_status_pill(&mut scene, renderer, glyphs, theme, state, width);
    match state.mode {
        LockMode::Clock => draw_clock(&mut scene, renderer, glyphs, theme, time, width, height),
        LockMode::Password => {
            draw_unlock(&mut scene, renderer, glyphs, theme, state, width, height)
        }
    }
    scene
}

fn draw_clock(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    time: LocalTime,
    width: u32,
    height: u32,
) {
    let font = clock_font_size(renderer, width, height);
    let pairs = [
        format!("{:02}", time.hour),
        format!("{:02}", time.minute),
        format!("{:02}", time.second),
    ];
    let pair_widths: Vec<i32> = pairs
        .iter()
        .map(|p| {
            renderer
                .measure_text_styled(p, font, FontWeight::Semibold)
                .0 as i32
        })
        .collect();
    // Dois-pontos do mockup a 150px: círculos de 14, respiro
    // horizontal de 22 de cada lado.
    let scale = font / metrics::FONT_LOCK_CLOCK;
    let circle = (14.0 * scale).max(4.0);
    let colon_w = (circle + 44.0 * scale) as i32;
    let total: i32 = pair_widths.iter().sum::<i32>() + colon_w * 2;
    let mut x = (width as i32 - total) / 2;
    let clock_y = (height as f32 * 0.28) as i32;
    for (i, pair) in pairs.iter().enumerate() {
        scene.text(
            pair,
            x,
            clock_y,
            TextStyle::new(font, theme.card_text).weight(FontWeight::Semibold),
            None,
        );
        x += pair_widths[i];
        if i < 2 {
            let cx = x + colon_w / 2;
            // Cima perigo, baixo branco a 55% (duas cores).
            let top_cy = clock_y as f32 + font * 0.34;
            let bottom_cy = clock_y as f32 + font * 0.34 + 30.0 * scale + circle;
            for (cy, color) in [
                (top_cy, theme.lock_colon_top),
                (bottom_cy, theme.lock_colon_bottom),
            ] {
                scene.fill_rect(
                    Rect::new(
                        cx - (circle / 2.0) as i32,
                        (cy - circle / 2.0) as i32,
                        circle as u32,
                        circle as u32,
                    ),
                    color,
                    (circle / 2.0) as u32,
                );
            }
            x += colon_w;
        }
    }
    // Data por extenso.
    let date = time.format_long_date();
    let (dw, _) = renderer.measure_text_styled(&date, 26.0, FontWeight::Medium);
    scene.text(
        &date,
        (width as i32 - dw as i32) / 2,
        clock_y + font as i32 + 28,
        TextStyle::new(26.0, theme.card_text).weight(FontWeight::Medium),
        None,
    );
    // Dica exata do mockup, com chevron acima.
    let hint = "Pressione Enter ou arraste para cima para desbloquear";
    let (hw, _) = renderer.measure_text(hint, metrics::FONT_BODY);
    let hint_y = height as i32 - 48;
    let img = glyphs.glyph(Glyph::ChevronUp, theme.card_text_dim, 20);
    scene.image(
        Rect::new((width as i32 - 20) / 2, hint_y - 28, 20, 20),
        img,
        1.0,
    );
    scene.text(
        hint,
        (width as i32 - hw as i32) / 2,
        hint_y,
        TextStyle::new(metrics::FONT_BODY, theme.card_text_dim),
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_unlock(
    scene: &mut Scene,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
    theme: &Theme,
    state: &LockUiState,
    width: u32,
    height: u32,
) {
    let l = unlock_layout(width, height);
    // Avatar circular com glifo de usuário.
    scene.fill_rect(
        l.avatar,
        Color::rgb(0x5b, 0x4f, 0xb5),
        metrics::LOCK_AVATAR / 2,
    );
    let img = glyphs.glyph(Glyph::User, theme.card_text, 48);
    scene.image(
        Rect::new(l.avatar.x + 24, l.avatar.y + 24, 48, 48),
        img,
        1.0,
    );
    // Nome.
    let (nw, _) =
        renderer.measure_text_styled(&state.user_name, metrics::FONT_PAGE, FontWeight::Semibold);
    scene.text(
        &state.user_name,
        (width as i32 - nw as i32) / 2,
        l.avatar.y + metrics::LOCK_AVATAR as i32 + 16,
        TextStyle::new(metrics::FONT_PAGE, theme.card_text).weight(FontWeight::Semibold),
        None,
    );
    // Campo de senha pílula; erro acende o contorno.
    if state.error {
        scene.fill_rect(l.field.inflate(2, 2), theme.danger, 26);
    } else if state.caps_lock {
        scene.fill_rect(l.field.inflate(2, 2), theme.card_text, 26);
    }
    scene.fill_rect(l.field, theme.panel_pill_bg, metrics::LOCK_PASSWORD_H / 2);
    if state.password_len == 0 {
        scene.text(
            "Senha",
            l.field.x + 20,
            l.field.y + (metrics::LOCK_PASSWORD_H as i32 - metrics::FONT_BODY as i32) / 2,
            TextStyle::new(metrics::FONT_BODY, theme.card_text_dim),
            None,
        );
    } else if state.show_password {
        if let Some(text) = &state.password_text {
            scene.text(
                text,
                l.field.x + 20,
                l.field.y + (metrics::LOCK_PASSWORD_H as i32 - metrics::FONT_BODY as i32) / 2,
                TextStyle::new(metrics::FONT_BODY, theme.card_text),
                None,
            );
        }
    } else {
        let dots = "•".repeat(state.password_len.min(24));
        scene.text(
            &dots,
            l.field.x + 20,
            l.field.y + (metrics::LOCK_PASSWORD_H as i32 - 20) / 2,
            TextStyle::new(20.0, theme.card_text).weight(FontWeight::Semibold),
            None,
        );
    }
    // Mostrar/ocultar senha.
    scene.fill_rect(l.eye, theme.off_bg, 17);
    let img = glyphs.glyph(Glyph::Eye, theme.card_text, 18);
    scene.image(Rect::new(l.eye.x + 8, l.eye.y + 8, 18, 18), img, 1.0);
    // Estado (verificando / caps / erro / mensagem).
    let status = if state.verifying {
        Some("Verificando…".to_string())
    } else if state.error {
        Some("Senha incorreta".to_string())
    } else if state.caps_lock {
        Some("Caps Lock ligado".to_string())
    } else {
        state.status.clone()
    };
    if let Some(status) = status {
        let (sw, _) = renderer.measure_text(&status, metrics::FONT_SECONDARY);
        scene.text(
            &status,
            (width as i32 - sw as i32) / 2,
            l.field.y + metrics::LOCK_PASSWORD_H as i32 + 6,
            TextStyle::new(
                metrics::FONT_SECONDARY,
                if state.error {
                    theme.danger
                } else {
                    theme.card_text_dim
                },
            ),
            None,
        );
    }
    // Cancelar (translúcido) / Desbloquear (destaque).
    widgets::pill_button(
        scene,
        renderer,
        theme,
        l.cancel,
        "Cancelar",
        widgets::ButtonStyle::Secondary,
    );
    widgets::pill_button(
        scene,
        renderer,
        theme,
        l.unlock,
        "Desbloquear",
        widgets::ButtonStyle::Primary,
    );
    // Trocar de usuário embaixo.
    widgets::centered_text(
        scene,
        renderer,
        l.switch_user,
        "Trocar de usuário",
        metrics::FONT_BODY,
        FontWeight::Medium,
        theme.card_text_dim,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    fn time() -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 20,
            weekday: 0,
            hour: 20,
            minute: 45,
            second: 32,
        }
    }

    fn texts(scene: &Scene) -> Vec<String> {
        scene
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn clock_scene_has_date_hint_and_two_color_colons() {
        let theme = Theme::dark();
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        let mut glyphs = GlyphCache::new();
        let state = LockUiState {
            battery_pct: Some(87),
            network_connected: true,
            ..Default::default()
        };
        let s = scene(&state, &theme, time(), 1280, 720, &mut r, &mut glyphs);
        let texts = texts(&s);
        assert!(texts.iter().any(|t| t == "domingo, 20 de dezembro"));
        assert!(texts
            .iter()
            .any(|t| t == "Pressione Enter ou arraste para cima para desbloquear"));
        assert!(texts.iter().any(|t| t == "87%"));
        // Escurecimento 0,38 sobre o papel de parede.
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { color, rect, .. }
                if *color == theme.lock_dim && rect.width == 1280
        )));
        // Dois-pontos: cima perigo, baixo branco 55%.
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { color, rect, .. }
                if *color == theme.lock_colon_top && rect.width == 14
        )));
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { color, rect, .. }
                if *color == theme.lock_colon_bottom && rect.width == 14
        )));
    }

    #[test]
    fn clock_never_clips_at_small_sizes() {
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        for (w, h) in [
            (1280, 720),
            (800, 600),
            (640, 480),
            (1920, 1080),
            (1024, 400),
        ] {
            let font = clock_font_size(&mut r, w, h);
            assert!(font <= 150.0);
            let (text_w, _) = r.measure_text_styled("00:00:00", font, FontWeight::Semibold);
            assert!(
                text_w * 1.08 <= w as f32 - 32.0,
                "{w}x{h}: fonte {font} largura {text_w}"
            );
        }
        assert_eq!(clock_font_size(&mut r, 1920, 1080), 150.0);
    }

    #[test]
    fn unlock_scene_and_hit_test() {
        let theme = Theme::dark();
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        let mut glyphs = GlyphCache::new();
        let state = LockUiState {
            mode: LockMode::Password,
            user_name: "teste".to_string(),
            password_len: 5,
            ..Default::default()
        };
        let s = scene(&state, &theme, time(), 1280, 720, &mut r, &mut glyphs);
        let texts = texts(&s);
        for expected in ["teste", "Cancelar", "Desbloquear", "Trocar de usuário"] {
            assert!(texts.iter().any(|t| t == expected), "faltou {expected}");
        }
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { color, rect, .. }
                if *color == theme.unlock_dim && rect.width == 1280
        )));
        let l = unlock_layout(1280, 720);
        assert_eq!(l.field.width, 320);
        assert_eq!(l.field.height, 48);
        assert_eq!(l.avatar.width, 96);
        assert_eq!(
            hit_test(1280, 720, l.eye.x + 5, l.eye.y + 5),
            LockHit::ToggleShowPassword
        );
        assert_eq!(
            hit_test(1280, 720, l.cancel.x + 5, l.cancel.y + 5),
            LockHit::Cancel
        );
        assert_eq!(
            hit_test(1280, 720, l.unlock.x + 5, l.unlock.y + 5),
            LockHit::Unlock
        );
        assert_eq!(
            hit_test(1280, 720, l.switch_user.x + 5, l.switch_user.y + 5),
            LockHit::SwitchUser
        );
    }
}
