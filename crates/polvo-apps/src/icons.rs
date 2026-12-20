//! Resolução de ícones: nome → caminho de arquivo.
//!
//! Procura no tema hicolor (o tema de fallback da especificação
//! freedesktop) e em `/usr/share/pixmaps`. Caminho absoluto é usado
//! direto. Extensões: png, svg, xpm. SVG **não** é decodificado
//! nesta fase (o shell usa o azulejo com a inicial); PNG é
//! decodificado para `polvo_renderer::Image` (crate `png`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use polvo_renderer::Image;

const ICON_SIZES: [&str; 6] = ["48x48", "32x32", "64x64", "128x128", "256x256", "scalable"];
const ICON_EXTS: [&str; 3] = ["png", "svg", "xpm"];

/// Resolve o nome/caminho de ícone de um `.desktop` para um arquivo
/// existente. `None` quando não há arquivo (o shell usa fallback).
pub fn resolve_icon(icon: &str) -> Option<PathBuf> {
    let icon = icon.trim();
    if icon.is_empty() {
        return None;
    }
    if icon.contains('/') {
        let p = Path::new(icon);
        return if p.exists() {
            Some(p.to_path_buf())
        } else {
            None
        };
    }
    for dir in icon_base_dirs() {
        for size in ICON_SIZES {
            for ext in ICON_EXTS {
                let p = dir.join(size).join("apps").join(format!("{icon}.{ext}"));
                if p.exists() {
                    return Some(p);
                }
            }
        }
        // /usr/share/pixmaps não tem subdiretório por tamanho.
        for ext in ICON_EXTS {
            let p = dir.join(format!("{icon}.{ext}"));
            if p.exists() {
                return Some(p);
            }
        }
    }
    // pixmaps direto (fora do loop de temas).
    for ext in ICON_EXTS {
        let p = PathBuf::from("/usr/share/pixmaps").join(format!("{icon}.{ext}"));
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn icon_base_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var("HOME").ok().filter(|v| !v.trim().is_empty()) {
        dirs.push(PathBuf::from(&home).join(".local/share/icons/hicolor"));
        dirs.push(PathBuf::from(&home).join(".icons/hicolor"));
    }
    dirs.push(PathBuf::from("/usr/share/icons/hicolor"));
    dirs.push(PathBuf::from("/usr/local/share/icons/hicolor"));
    dirs
}

/// Decodifica um PNG para `Image` (RGBA8). Outros formatos e PNGs
/// inválidos retornam `None` (fallback do shell).
pub fn decode_png(path: &Path) -> Option<Image> {
    let file = std::fs::File::open(path).ok()?;
    let decoder = png::Decoder::new(file);
    let mut reader = decoder.read_info().ok()?;
    let (width, height, color_type) = {
        let info = reader.info();
        (info.width, info.height, info.color_type)
    };
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..frame.buffer_size()];
    match color_type {
        png::ColorType::Rgba => Image::from_rgba8(width, height, bytes),
        png::ColorType::Rgb => {
            let rgba: Vec<u8> = bytes
                .chunks_exact(3)
                .flat_map(|c| [c[0], c[1], c[2], 255u8])
                .collect();
            Image::from_rgba8(width, height, &rgba)
        }
        _ => None,
    }
}

/// Decodifica um SVG para `Image` (RGBA8, alfa reto) no tamanho
/// pedido, preservando a proporção (centralizado num quadrado
/// transparente). `None` quando o arquivo não é SVG válido, não
/// tem tamanho ou o tamanho pedido é inválido.
///
/// O tiny-skia entrega pixels **pré-multiplicados**; o `Image`
/// do Polvo usa alfa reto (ver `polvo_renderer::Image`), então
/// cada pixel é des-multiplicado aqui (com arredondamento; erro
/// ≤ 1 LSB). SVG animado/script é renderizado estático (o resvg
/// não anima nem executa script).
pub fn decode_svg(path: &Path, size: u32) -> Option<Image> {
    if size == 0 || size > 512 {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let mut opt = resvg::usvg::Options::default();
    // Ícones com <text> precisam das fontes do sistema.
    opt.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
    let tree_size = tree.size();
    if tree_size.width() <= 0.0 || tree_size.height() <= 0.0 {
        return None;
    }
    let scale = size as f32 / tree_size.width().max(tree_size.height());
    let w = (tree_size.width() * scale).round().max(1.0);
    let h = (tree_size.height() * scale).round().max(1.0);
    let tx = ((size as f32 - w) / 2.0).round();
    let ty = ((size as f32 - h) / 2.0).round();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let transform = resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let straight = unpremultiply(pixmap.data());
    Image::from_rgba8(size, size, &straight)
}

/// Converte RGBA pré-multiplicado (tiny-skia) para alfa reto.
fn unpremultiply(px: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(px.len());
    for c in px.chunks_exact(4) {
        let (r, g, b, a) = (c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32);
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            out.extend_from_slice(&[c[0], c[1], c[2], 255]);
        } else {
            // r = r_prem * 255 / a, com arredondamento.
            out.push(((r * 255 + a / 2) / a) as u8);
            out.push(((g * 255 + a / 2) / a) as u8);
            out.push(((b * 255 + a / 2) / a) as u8);
            out.push(c[3]);
        }
    }
    out
}

/// Decodifica um ícone pelo formato (PNG ou SVG). XPM e outros
/// formatos retornam `None` (fallback do shell).
pub fn decode_icon(path: &Path) -> Option<Image> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("png") => decode_png(path),
        Some("svg") => decode_svg(path, 48),
        _ => None,
    }
}

/// Cache de ícones decodificados (por caminho). Entradas `None`
/// também são guardadas (não tenta decodificar de novo).
pub struct IconCache {
    cache: HashMap<PathBuf, Option<Arc<Image>>>,
    cap: usize,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            cap: 128,
        }
    }

    /// Ícone decodificado para o nome (resolve + decodifica PNG/SVG).
    /// XPM e arquivos ausentes retornam `None`.
    pub fn get(&mut self, icon: &str) -> Option<Arc<Image>> {
        let path = resolve_icon(icon)?;
        if let Some(hit) = self.cache.get(&path) {
            return hit.clone();
        }
        let decoded = decode_icon(&path).map(Arc::new);
        if self.cache.len() >= self.cap {
            self.cache.clear();
        }
        self.cache.insert(path, decoded.clone());
        decoded
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_real_libreoffice_icon() {
        let p = resolve_icon("libreoffice-startcenter")
            .expect("ícone do LibreOffice existe neste host");
        assert!(p.exists());
        assert_eq!(p.extension().and_then(|e| e.to_str()), Some("png"));
    }

    #[test]
    fn resolves_gvim_icon_for_vim() {
        let p = resolve_icon("gvim").expect("ícone gvim existe neste host");
        assert!(p.exists());
    }

    #[test]
    fn absolute_path_used_directly() {
        let p = resolve_icon("/usr/share/pixmaps/debian-logo.png");
        assert_eq!(
            p.as_deref(),
            Some(Path::new("/usr/share/pixmaps/debian-logo.png"))
        );
        assert_eq!(resolve_icon("/definitivamente/inexistente.png"), None);
    }

    #[test]
    fn unknown_icon_is_none() {
        assert_eq!(resolve_icon("definitivamente-inexistente-polvo"), None);
        assert_eq!(resolve_icon(""), None);
    }

    #[test]
    fn decode_png_of_real_icon() {
        let p = resolve_icon("libreoffice-startcenter").unwrap();
        let img = decode_png(&p).expect("PNG do LibreOffice decodifica");
        assert_eq!((img.width, img.height), (48, 48));
        // Pixel do canto: imagem real, não sólida inventada.
        assert!(img.pixel(0, 0).is_some());
    }

    #[test]
    fn decode_svg_of_real_icon() {
        let p = Path::new("/usr/share/icons/hicolor/scalable/apps/libreoffice-startcenter.svg");
        assert!(p.exists());
        let img = decode_svg(p, 48).expect("SVG do LibreOffice decodifica");
        assert_eq!((img.width, img.height), (48, 48));
        // A imagem real tem pixels opacos e transparentes.
        let mut opaque = 0;
        let mut transparent = 0;
        for y in 0..48 {
            for x in 0..48 {
                if let Some(px) = img.pixel(x, y) {
                    if (px >> 24) & 0xff == 0xff {
                        opaque += 1;
                    } else if (px >> 24) & 0xff == 0 {
                        transparent += 1;
                    }
                }
            }
        }
        assert!(opaque > 100, "SVG tem conteúdo opaco (opaque={opaque})");
        assert!(transparent > 100, "SVG tem fundo transparente");
    }

    #[test]
    fn decode_svg_rejects_invalid_and_bad_size() {
        let dir = std::env::temp_dir().join(format!("polvo-svg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("ruim.svg");
        std::fs::write(&bad, "<svg><não-fechado>").unwrap();
        assert!(decode_svg(&bad, 48).is_none());
        let good = Path::new("/usr/share/icons/hicolor/scalable/apps/gvim.svg");
        assert!(decode_svg(good, 0).is_none());
        assert!(decode_svg(good, 513).is_none());
        assert!(decode_svg(Path::new("/definitivamente/inexistente.svg"), 48).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn icon_cache_decodes_svg_by_absolute_path() {
        let mut cache = IconCache::new();
        let img = cache
            .get("/usr/share/icons/hicolor/scalable/apps/libreoffice-startcenter.svg")
            .expect("SVG via caminho absoluto");
        assert_eq!((img.width, img.height), (48, 48));
    }

    #[test]
    fn unpremultiply_roundtrip() {
        // (128, 64, 32, 128) pré-multiplicado = (255, 128, 64, 128) reto.
        let px = [128u8, 64, 32, 128];
        let out = unpremultiply(&px);
        assert_eq!(out, vec![255, 128, 64, 128]);
        assert_eq!(unpremultiply(&[10, 20, 30, 0]), vec![0, 0, 0, 0]);
        assert_eq!(unpremultiply(&[10, 20, 30, 255]), vec![10, 20, 30, 255]);
    }

    #[test]
    fn icon_cache_caches_and_reports_len() {
        let mut cache = IconCache::new();
        assert!(cache.is_empty());
        let first = cache.get("libreoffice-startcenter");
        assert!(first.is_some());
        assert_eq!(cache.len(), 1);
        let second = cache.get("libreoffice-startcenter");
        assert_eq!(first.unwrap().id(), second.unwrap().id());
        assert_eq!(cache.len(), 1);
        assert!(cache.get("definitivamente-inexistente-polvo").is_none());
    }
}
