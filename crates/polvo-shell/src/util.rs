//! Utilidades de texto para as cenas do shell.

use polvo_renderer::{Renderer, TextStyle};

/// Trunca o texto para caber em `max_width` (px lógicos), com
/// "…" no fim. Retorna o texto original quando cabe.
pub fn truncate_text(
    text: &str,
    max_width: f32,
    size_px: f32,
    renderer: &mut dyn Renderer,
) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    let (w, _) = renderer.measure_text(text, size_px);
    if w <= max_width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        let candidate = format!("{out}{c}…");
        let (cw, _) = renderer.measure_text(&candidate, size_px);
        if cw > max_width {
            break;
        }
        out.push(c);
    }
    if out.is_empty() {
        return "…".to_string();
    }
    format!("{out}…")
}

/// Estilo de texto padrão do shell.
pub fn label_style(size_px: f32, color: polvo_renderer::Color) -> TextStyle {
    TextStyle::new(size_px, color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;

    #[test]
    fn truncate_keeps_short_text() {
        let mut r = SoftwareRenderer::new(200, 40).unwrap();
        assert_eq!(truncate_text("Oi", 100.0, 14.0, &mut r), "Oi");
    }

    #[test]
    fn truncate_cuts_long_text_with_ellipsis() {
        let mut r = SoftwareRenderer::new(200, 40).unwrap();
        let out = truncate_text("Um título bem comprido de janela", 40.0, 14.0, &mut r);
        assert!(out.ends_with('…'));
        assert!(out.len() < "Um título bem comprido de janela".len());
        let (w, _) = r.measure_text(&out, 14.0);
        assert!(w <= 40.0 + 14.0); // tolerância de 1 glifo
    }

    #[test]
    fn truncate_zero_width_is_empty() {
        let mut r = SoftwareRenderer::new(200, 40).unwrap();
        assert_eq!(truncate_text("Oi", 0.0, 14.0, &mut r), "");
    }
}
