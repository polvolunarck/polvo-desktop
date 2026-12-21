//! Ícones de traço do tema, rasterizados uma vez e em cache.
//!
//! O mockup usa glifos de traço branco (2 px) sobre azulejos
//! coloridos arredondados no dock e ícones de traço no painel.
//! Não há primitiva de linha nos backends; em vez de inventar
//! uma, cada ícone é rasterizado por SDF (distância a segmentos/
//! círculos) num `Image` pequeno e guardado em cache — o custo
//! é uma vez por (ícone, cor, tamanho), nunca por quadro, e os
//! dois backends já desenham `Image` com cache de textura.
//! Supersample 2× para o traço não serrilhar.

use std::collections::HashMap;
use std::sync::Arc;

use polvo_renderer::{Color, Image};

/// Glifos do tema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Glyph {
    Folder,
    Globe,
    Terminal,
    Settings,
    Grid,
    Search,
    Wifi,
    WifiOff,
    Volume,
    VolumeOff,
    /// Bateria com nível 0–100 (preenchimento proporcional).
    Battery(u8),
    Bluetooth,
    /// Raio (energia).
    Bolt,
    Bell,
    BellOff,
    Moon,
    Plane,
    /// Cantos de captura de tela.
    Capture,
    Lock,
    /// Sair da sessão (seta para fora da caixa).
    Logout,
    Power,
    Sun,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    Eye,
    User,
    Check,
    Document,
    Calendar,
    Store,
    Camera,
    Calculator,
    Contacts,
    Mail,
    Image,
    Music,
    Video,
    Clock,
    Monitor,
    Help,
    Note,
    Minus,
    Square,
    Close,
    Keyboard,
    Mouse,
    Generic,
}

/// Azulejo do dock para um app: cor de fundo + glifo, pela
/// identidade do app (como na referência: pasta azul, navegador
/// laranja, terminal escuro, configurações roxo). App
/// desconhecido ganha cor estável derivada do id e glifo
/// genérico — nunca um ícone fingido de outro app.
pub fn app_tile(app_id: &str, name: &str) -> (Color, Glyph) {
    let id = app_id.to_ascii_lowercase();
    let name_l = name.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| id.contains(n) || name_l.contains(n));
    // Cores/glifos da grade do mockup (AppGrid).
    if has(&["help", "ajuda", "yelp"]) {
        (Color::rgb(0x4f, 0x6b, 0xb5), Glyph::Help)
    } else if has(&[
        "files", "nautilus", "thunar", "dolphin", "pcmanfm", "nemo", "caja", "arquivos",
    ]) {
        (Color::rgb(0x3a, 0x6e, 0xa5), Glyph::Folder)
    } else if has(&["calculator", "calculadora", "calc"]) {
        (Color::rgb(0x2f, 0x7d, 0x6d), Glyph::Calculator)
    } else if has(&["calendar", "calendário", "calendario"]) {
        (Color::rgb(0xb3, 0x40, 0x2f), Glyph::Calendar)
    } else if has(&["camera", "câmera", "cheese"]) {
        (Color::rgb(0x4a, 0x55, 0x68), Glyph::Camera)
    } else if has(&[
        "settings",
        "config",
        "control-center",
        "gnome-control",
        "preferencias",
        "preferências",
    ]) {
        (Color::rgb(0x5b, 0x4f, 0xb5), Glyph::Settings)
    } else if has(&["contacts", "contatos", "addressbook"]) {
        (Color::rgb(0x4d, 0x7a, 0x4d), Glyph::Contacts)
    } else if has(&["mail", "e-mail", "thunderbird", "evolution", "geary"]) {
        (Color::rgb(0x3d, 0x5a, 0x99), Glyph::Mail)
    } else if has(&[
        "text-editor",
        "editor de texto",
        "gedit",
        "mousepad",
        "kate",
        "code",
        "writer",
        "document",
    ]) {
        (Color::rgb(0x59, 0x62, 0x73), Glyph::Document)
    } else if has(&[
        "image", "imagens", "photo", "eog", "loupe", "gimp", "shotwell",
    ]) {
        (Color::rgb(0xa8, 0x44, 0x6b), Glyph::Image)
    } else if has(&["software", "loja", "store", "discover"]) {
        (Color::rgb(0x1f, 0x7a, 0x8c), Glyph::Store)
    } else if has(&["monitor", "system-monitor", "htop"]) {
        (Color::rgb(0x3f, 0x7d, 0x3f), Glyph::Monitor)
    } else if has(&["music", "música", "rhythmbox", "spotify", "audio-player"]) {
        (Color::rgb(0xb5, 0x48, 0x3b), Glyph::Music)
    } else if has(&[
        "firefox",
        "chromium",
        "chrome",
        "epiphany",
        "browser",
        "navegador",
        "brave",
        "webkit",
    ]) {
        (Color::rgb(0xc0, 0x61, 0x2b), Glyph::Globe)
    } else if has(&["notes", "notas", "note", "bijiben"]) {
        (Color::rgb(0x9a, 0x6f, 0x12), Glyph::Note)
    } else if has(&["clock", "relógio", "relogio"]) {
        (Color::rgb(0x2f, 0x6f, 0x9f), Glyph::Clock)
    } else if has(&[
        "terminal",
        "foot",
        "kitty",
        "alacritty",
        "console",
        "wezterm",
        "xterm",
        "gnome-terminal",
        "konsole",
    ]) {
        (Color::rgb(0x3b, 0x3b, 0x47), Glyph::Terminal)
    } else if has(&["video", "vídeos", "totem", "vlc", "mpv", "celluloid"]) {
        (Color::rgb(0x8a, 0x4f, 0xa8), Glyph::Video)
    } else {
        // Cor estável por hash do id, paleta fechada do tema.
        const PALETTE: [(u8, u8, u8); 6] = [
            (0x3a, 0x6e, 0xa5),
            (0x1f, 0x7a, 0x8c),
            (0x5b, 0x4f, 0xb5),
            (0xa8, 0x44, 0x6b),
            (0x4d, 0x7a, 0x4d),
            (0x59, 0x62, 0x73),
        ];
        let mut h: u32 = 0x811c_9dc5;
        for b in app_id.bytes().chain(name.bytes()) {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        let (r, g, b) = PALETTE[(h as usize) % PALETTE.len()];
        (Color::rgb(r, g, b), Glyph::Generic)
    }
}

/// Cache de ícones rasterizados.
#[derive(Default)]
pub struct GlyphCache {
    tiles: HashMap<(Glyph, u32, u32), Arc<Image>>,
    glyphs: HashMap<(Glyph, u32, u32), Arc<Image>>,
}

impl GlyphCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Azulejo colorido arredondado com glifo branco centrado
    /// (glifo = 24/44 do azulejo, como na referência).
    pub fn tile(&mut self, glyph: Glyph, bg: Color, size: u32) -> Arc<Image> {
        self.tile_radius(glyph, bg, size, crate::metrics::DOCK_ICON_RADIUS)
    }

    /// Azulejo com raio próprio (grade: 72 px, raio 18,
    /// glifo de 34 — o glifo escala com o azulejo).
    pub fn tile_radius(&mut self, glyph: Glyph, bg: Color, size: u32, radius: u32) -> Arc<Image> {
        let key = (glyph, bg.as_argb_u32(), size * 1024 + radius);
        if let Some(img) = self.tiles.get(&key) {
            return Arc::clone(img);
        }
        let img = Arc::new(raster_tile(glyph, bg, size, radius));
        self.tiles.insert(key, Arc::clone(&img));
        img
    }

    /// Glifo de traço solto (painel/busca), fundo transparente.
    pub fn glyph(&mut self, glyph: Glyph, color: Color, size: u32) -> Arc<Image> {
        let key = (glyph, color.as_argb_u32(), size);
        if let Some(img) = self.glyphs.get(&key) {
            return Arc::clone(img);
        }
        let img = Arc::new(raster_glyph(glyph, color, size));
        self.glyphs.insert(key, Arc::clone(&img));
        img
    }
}

// ---- SDF mínimo (coordenadas normalizadas 0..1) ----

fn dist_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (ax + dx * t, ay + dy * t);
    ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt()
}

fn dist_circle(px: f32, py: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt() - r
}

/// Distância assinada a caixa arredondada centrada em (cx, cy).
fn dist_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let ax = qx.max(0.0);
    let ay = qy.max(0.0);
    (ax * ax + ay * ay).sqrt() + qx.max(qy).min(0.0) - r
}

/// Cobertura do traço: 1 dentro da meia-largura, AA de ~1 px
/// (em coordenadas normalizadas, `aa` = 1/tamanho).
fn stroke(dist: f32, half_width: f32, aa: f32) -> f32 {
    (1.0 - (dist.abs() - half_width) / aa).clamp(0.0, 1.0)
}

fn fill(dist: f32, aa: f32) -> f32 {
    (1.0 - dist / aa).clamp(0.0, 1.0)
}

/// Alfa do glifo em (x, y) normalizados (0..1), traço de
/// meia-largura `hw` (normalizado).
fn glyph_alpha(glyph: Glyph, x: f32, y: f32, hw: f32, aa: f32) -> f32 {
    let mut a = 0.0f32;
    let mut add = |v: f32| a = a.max(v);
    match glyph {
        Glyph::Folder => {
            // Corpo + aba da pasta.
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.56, 0.38, 0.27, 0.07),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.14, 0.36, 0.14, 0.28), hw, aa));
            add(stroke(dist_segment(x, y, 0.14, 0.28, 0.42, 0.28), hw, aa));
            add(stroke(dist_segment(x, y, 0.42, 0.28, 0.50, 0.36), hw, aa));
        }
        Glyph::Globe => {
            add(stroke(dist_circle(x, y, 0.5, 0.5, 0.38), hw, aa));
            // Meridiano (elipse aproximada por dois arcos) e equador.
            let e = ((x - 0.5) / 0.17).powi(2) + ((y - 0.5) / 0.38).powi(2);
            add(stroke((e.sqrt() - 1.0) * 0.17, hw, aa));
            add(stroke(dist_segment(x, y, 0.13, 0.5, 0.87, 0.5), hw, aa));
        }
        Glyph::Terminal => {
            add(stroke(dist_segment(x, y, 0.24, 0.32, 0.44, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.44, 0.5, 0.24, 0.68), hw, aa));
            add(stroke(dist_segment(x, y, 0.52, 0.68, 0.76, 0.68), hw, aa));
        }
        Glyph::Settings => {
            // Sol/engrenagem da referência: círculo + raios.
            add(stroke(dist_circle(x, y, 0.5, 0.5, 0.17), hw, aa));
            for i in 0..8 {
                let ang = i as f32 * std::f32::consts::FRAC_PI_4;
                let (dx, dy) = (ang.cos(), ang.sin());
                add(stroke(
                    dist_segment(
                        x,
                        y,
                        0.5 + dx * 0.27,
                        0.5 + dy * 0.27,
                        0.5 + dx * 0.40,
                        0.5 + dy * 0.40,
                    ),
                    hw,
                    aa,
                ));
            }
        }
        Glyph::Grid => {
            for row in 0..3 {
                for col in 0..3 {
                    let cx = 0.24 + col as f32 * 0.26;
                    let cy = 0.24 + row as f32 * 0.26;
                    add(fill(dist_circle(x, y, cx, cy, 0.055), aa));
                }
            }
        }
        Glyph::Search => {
            add(stroke(dist_circle(x, y, 0.42, 0.42, 0.27), hw, aa));
            add(stroke(dist_segment(x, y, 0.62, 0.62, 0.85, 0.85), hw, aa));
        }
        Glyph::Wifi | Glyph::WifiOff => {
            // Arcos concêntricos sobre o ponto.
            for r in [0.18f32, 0.32, 0.46] {
                if y < 0.78 {
                    add(stroke(dist_circle(x, y, 0.5, 0.78, r), hw, aa));
                }
            }
            add(fill(dist_circle(x, y, 0.5, 0.80, 0.055), aa));
            if glyph == Glyph::WifiOff {
                add(stroke(dist_segment(x, y, 0.16, 0.84, 0.84, 0.16), hw, aa));
            }
        }
        Glyph::Volume | Glyph::VolumeOff => {
            // Alto-falante: caixa + cone.
            add(stroke(
                dist_rounded_box(x, y, 0.24, 0.5, 0.09, 0.13, 0.02),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.33, 0.38, 0.52, 0.22), hw, aa));
            add(stroke(dist_segment(x, y, 0.52, 0.22, 0.52, 0.78), hw, aa));
            add(stroke(dist_segment(x, y, 0.52, 0.78, 0.33, 0.62), hw, aa));
            if glyph == Glyph::Volume {
                for r in [0.16f32, 0.27] {
                    if x > 0.56 {
                        add(stroke(dist_circle(x, y, 0.52, 0.5, r), hw, aa));
                    }
                }
            } else {
                add(stroke(dist_segment(x, y, 0.62, 0.38, 0.84, 0.62), hw, aa));
                add(stroke(dist_segment(x, y, 0.84, 0.38, 0.62, 0.62), hw, aa));
            }
        }
        Glyph::Battery(level) => {
            add(stroke(
                dist_rounded_box(x, y, 0.46, 0.5, 0.36, 0.22, 0.06),
                hw,
                aa,
            ));
            // Terminal da bateria.
            add(fill(
                dist_rounded_box(x, y, 0.88, 0.5, 0.045, 0.11, 0.03),
                aa,
            ));
            // Preenchimento proporcional ao nível real.
            let frac = (level.min(100) as f32) / 100.0;
            let inner_w = 0.62 * frac;
            if inner_w > 0.02 {
                add(fill(
                    dist_rounded_box(x, y, 0.16 + inner_w / 2.0, 0.5, inner_w / 2.0, 0.13, 0.04),
                    aa,
                ));
            }
        }
        Glyph::Bluetooth => {
            // Runa do mockup: M7 7l10 10-5 5V2l5 5L7 17 (grade 24).
            let seg = |a: &mut dyn FnMut(f32), x1: f32, y1: f32, x2: f32, y2: f32| {
                a(stroke(
                    dist_segment(x, y, x1 / 24.0, y1 / 24.0, x2 / 24.0, y2 / 24.0),
                    hw,
                    aa,
                ))
            };
            seg(&mut add, 7.0, 7.0, 17.0, 17.0);
            seg(&mut add, 17.0, 17.0, 12.0, 22.0);
            seg(&mut add, 12.0, 22.0, 12.0, 2.0);
            seg(&mut add, 12.0, 2.0, 17.0, 7.0);
            seg(&mut add, 17.0, 7.0, 7.0, 17.0);
        }
        Glyph::Bolt => {
            // M13 2 4 14h7l-1 8 9-12h-7z
            for (x1, y1, x2, y2) in [
                (13.0, 2.0, 4.0, 14.0),
                (4.0, 14.0, 11.0, 14.0),
                (11.0, 14.0, 10.0, 22.0),
                (10.0, 22.0, 19.0, 10.0),
                (19.0, 10.0, 12.0, 10.0),
                (12.0, 10.0, 13.0, 2.0),
            ] {
                add(stroke(
                    dist_segment(x, y, x1 / 24.0, y1 / 24.0, x2 / 24.0, y2 / 24.0),
                    hw,
                    aa,
                ));
            }
        }
        Glyph::Bell | Glyph::BellOff => {
            add(stroke(dist_circle(x, y, 0.5, 0.46, 0.25), hw, aa));
            add(stroke(dist_segment(x, y, 0.25, 0.46, 0.25, 0.67), hw, aa));
            add(stroke(dist_segment(x, y, 0.75, 0.46, 0.75, 0.67), hw, aa));
            add(stroke(dist_segment(x, y, 0.17, 0.75, 0.83, 0.75), hw, aa));
            add(stroke(dist_segment(x, y, 0.42, 0.88, 0.58, 0.88), hw, aa));
            if glyph == Glyph::BellOff {
                add(stroke(dist_segment(x, y, 0.16, 0.84, 0.84, 0.16), hw, aa));
            }
        }
        Glyph::Moon => {
            // Crescente: círculo menos círculo deslocado.
            let outer = dist_circle(x, y, 0.46, 0.54, 0.36);
            let inner = dist_circle(x, y, 0.64, 0.36, 0.30);
            if inner > 0.0 {
                add(stroke(outer, hw, aa));
            }
            if outer < 0.0 {
                add(stroke(inner, hw, aa));
            }
        }
        Glyph::Plane => {
            // Silhueta simplificada do avião do mockup.
            for (x1, y1, x2, y2) in [
                (21.0, 3.0, 10.0, 14.0),
                (10.0, 14.0, 4.0, 12.0),
                (4.0, 12.0, 3.0, 15.0),
                (3.0, 15.0, 10.0, 17.0),
                (10.0, 17.0, 12.0, 21.0),
                (12.0, 21.0, 15.0, 20.0),
                (15.0, 20.0, 14.0, 14.0),
                (14.0, 14.0, 21.0, 3.0),
            ] {
                add(stroke(
                    dist_segment(x, y, x1 / 24.0, y1 / 24.0, x2 / 24.0, y2 / 24.0),
                    hw,
                    aa,
                ));
            }
        }
        Glyph::Capture => {
            for (x1, y1, x2, y2) in [
                (4.0, 8.0, 4.0, 4.0),
                (4.0, 4.0, 8.0, 4.0),
                (16.0, 4.0, 20.0, 4.0),
                (20.0, 4.0, 20.0, 8.0),
                (20.0, 16.0, 20.0, 20.0),
                (20.0, 20.0, 16.0, 20.0),
                (8.0, 20.0, 4.0, 20.0),
                (4.0, 20.0, 4.0, 16.0),
            ] {
                add(stroke(
                    dist_segment(x, y, x1 / 24.0, y1 / 24.0, x2 / 24.0, y2 / 24.0),
                    hw,
                    aa,
                ));
            }
        }
        Glyph::Lock => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.65, 0.25, 0.19, 0.03),
                hw,
                aa,
            ));
            add(stroke(dist_circle(x, y, 0.5, 0.46, 0.17), hw, aa));
        }
        Glyph::Logout => {
            // Caixa aberta à direita + seta saindo.
            add(stroke(dist_segment(x, y, 0.62, 0.16, 0.24, 0.16), hw, aa));
            add(stroke(dist_segment(x, y, 0.24, 0.16, 0.24, 0.84), hw, aa));
            add(stroke(dist_segment(x, y, 0.24, 0.84, 0.62, 0.84), hw, aa));
            add(stroke(dist_segment(x, y, 0.42, 0.5, 0.86, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.68, 0.32, 0.86, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.68, 0.68, 0.86, 0.5), hw, aa));
        }
        Glyph::Power => {
            add(stroke(dist_segment(x, y, 0.5, 0.12, 0.5, 0.5), hw, aa));
            let d = dist_circle(x, y, 0.5, 0.55, 0.33);
            if y > 0.30 {
                add(stroke(d, hw, aa));
            }
        }
        Glyph::Sun => {
            add(stroke(dist_circle(x, y, 0.5, 0.5, 0.17), hw, aa));
            for i in 0..8 {
                let ang = i as f32 * std::f32::consts::FRAC_PI_4;
                let (dx, dy) = (ang.cos(), ang.sin());
                add(stroke(
                    dist_segment(
                        x,
                        y,
                        0.5 + dx * 0.27,
                        0.5 + dy * 0.27,
                        0.5 + dx * 0.40,
                        0.5 + dy * 0.40,
                    ),
                    hw,
                    aa,
                ));
            }
        }
        Glyph::ChevronLeft => {
            add(stroke(dist_segment(x, y, 0.62, 0.21, 0.33, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.33, 0.5, 0.62, 0.79), hw, aa));
        }
        Glyph::ChevronRight => {
            add(stroke(dist_segment(x, y, 0.38, 0.21, 0.67, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.67, 0.5, 0.38, 0.79), hw, aa));
        }
        Glyph::ChevronUp => {
            add(stroke(dist_segment(x, y, 0.25, 0.62, 0.5, 0.38), hw, aa));
            add(stroke(dist_segment(x, y, 0.5, 0.38, 0.75, 0.62), hw, aa));
        }
        Glyph::Eye => {
            let e = ((x - 0.5) / 0.38).powi(2) + ((y - 0.5) / 0.24).powi(2);
            add(stroke((e.sqrt() - 1.0) * 0.24, hw, aa));
            add(stroke(dist_circle(x, y, 0.5, 0.5, 0.13), hw, aa));
        }
        Glyph::User | Glyph::Contacts => {
            add(stroke(dist_circle(x, y, 0.5, 0.33, 0.17), hw, aa));
            let d = dist_circle(x, y, 0.5, 0.92, 0.34);
            if y < 0.92 {
                add(stroke(d, hw, aa));
            }
        }
        Glyph::Check => {
            add(stroke(dist_segment(x, y, 0.21, 0.5, 0.42, 0.71), hw, aa));
            add(stroke(dist_segment(x, y, 0.42, 0.71, 0.79, 0.29), hw, aa));
        }
        Glyph::Document | Glyph::Note => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.27, 0.38, 0.03),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.38, 0.54, 0.62, 0.54), hw, aa));
            add(stroke(dist_segment(x, y, 0.38, 0.71, 0.62, 0.71), hw, aa));
        }
        Glyph::Calendar => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.54, 0.33, 0.29, 0.03),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.17, 0.42, 0.83, 0.42), hw, aa));
            add(stroke(dist_segment(x, y, 0.33, 0.12, 0.33, 0.29), hw, aa));
            add(stroke(dist_segment(x, y, 0.67, 0.12, 0.67, 0.29), hw, aa));
        }
        Glyph::Store => {
            add(stroke(dist_segment(x, y, 0.21, 0.33, 0.79, 0.33), hw, aa));
            add(stroke(dist_segment(x, y, 0.79, 0.33, 0.75, 0.83), hw, aa));
            add(stroke(dist_segment(x, y, 0.75, 0.83, 0.25, 0.83), hw, aa));
            add(stroke(dist_segment(x, y, 0.25, 0.83, 0.21, 0.33), hw, aa));
            let d = dist_circle(x, y, 0.5, 0.33, 0.13);
            if y > 0.33 {
                add(stroke(d, hw, aa));
            }
        }
        Glyph::Camera => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.58, 0.33, 0.23, 0.04),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.29, 0.35, 0.38, 0.21), hw, aa));
            add(stroke(dist_segment(x, y, 0.38, 0.21, 0.62, 0.21), hw, aa));
            add(stroke(dist_segment(x, y, 0.62, 0.21, 0.71, 0.35), hw, aa));
            add(stroke(dist_circle(x, y, 0.5, 0.58, 0.15), hw, aa));
        }
        Glyph::Calculator => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.25, 0.38, 0.04),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.33, 0.29, 0.67, 0.29), hw, aa));
            for (cx, cy) in [(0.42, 0.5), (0.58, 0.5), (0.42, 0.67), (0.58, 0.67)] {
                add(fill(dist_circle(x, y, cx, cy, 0.035), aa));
            }
        }
        Glyph::Mail => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.38, 0.25, 0.03),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.13, 0.29, 0.5, 0.58), hw, aa));
            add(stroke(dist_segment(x, y, 0.5, 0.58, 0.87, 0.29), hw, aa));
        }
        Glyph::Image => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.33, 0.29, 0.03),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.17, 0.67, 0.38, 0.46), hw, aa));
            add(stroke(dist_segment(x, y, 0.38, 0.46, 0.54, 0.62), hw, aa));
            add(stroke(dist_segment(x, y, 0.54, 0.62, 0.67, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.67, 0.5, 0.83, 0.67), hw, aa));
            add(fill(dist_circle(x, y, 0.38, 0.38, 0.04), aa));
        }
        Glyph::Music => {
            add(stroke(dist_segment(x, y, 0.38, 0.75, 0.38, 0.25), hw, aa));
            add(stroke(dist_segment(x, y, 0.83, 0.67, 0.83, 0.17), hw, aa));
            add(stroke(dist_segment(x, y, 0.38, 0.25, 0.83, 0.17), hw, aa));
            add(stroke(dist_circle(x, y, 0.29, 0.75, 0.11), hw, aa));
            add(stroke(dist_circle(x, y, 0.75, 0.67, 0.11), hw, aa));
        }
        Glyph::Video => {
            add(stroke(
                dist_rounded_box(x, y, 0.38, 0.5, 0.25, 0.25, 0.03),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.62, 0.42, 0.88, 0.29), hw, aa));
            add(stroke(dist_segment(x, y, 0.88, 0.29, 0.88, 0.71), hw, aa));
            add(stroke(dist_segment(x, y, 0.88, 0.71, 0.62, 0.58), hw, aa));
        }
        Glyph::Clock => {
            add(stroke(dist_circle(x, y, 0.5, 0.5, 0.38), hw, aa));
            add(stroke(dist_segment(x, y, 0.5, 0.29, 0.5, 0.5), hw, aa));
            add(stroke(dist_segment(x, y, 0.5, 0.5, 0.62, 0.58), hw, aa));
        }
        Glyph::Monitor => {
            for (x1, y1, x2, y2) in [
                (3.0, 12.0, 7.0, 12.0),
                (7.0, 12.0, 10.0, 4.0),
                (10.0, 4.0, 14.0, 20.0),
                (14.0, 20.0, 17.0, 12.0),
                (17.0, 12.0, 21.0, 12.0),
            ] {
                add(stroke(
                    dist_segment(x, y, x1 / 24.0, y1 / 24.0, x2 / 24.0, y2 / 24.0),
                    hw,
                    aa,
                ));
            }
        }
        Glyph::Help => {
            add(stroke(dist_circle(x, y, 0.5, 0.5, 0.38), hw, aa));
            let d = dist_circle(x, y, 0.5, 0.42, 0.13);
            if y < 0.52 {
                add(stroke(d, hw, aa));
            }
            add(stroke(dist_segment(x, y, 0.5, 0.54, 0.5, 0.62), hw, aa));
            add(fill(dist_circle(x, y, 0.5, 0.73, 0.04), aa));
        }

        Glyph::Minus => {
            add(stroke(dist_segment(x, y, 0.21, 0.5, 0.79, 0.5), hw, aa));
        }
        Glyph::Square => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.29, 0.29, 0.04),
                hw,
                aa,
            ));
        }
        Glyph::Close => {
            add(stroke(dist_segment(x, y, 0.25, 0.25, 0.75, 0.75), hw, aa));
            add(stroke(dist_segment(x, y, 0.75, 0.25, 0.25, 0.75), hw, aa));
        }
        Glyph::Keyboard => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.38, 0.25, 0.04),
                hw,
                aa,
            ));
            for kx in [0.29, 0.5, 0.71] {
                add(fill(dist_circle(x, y, kx, 0.42, 0.035), aa));
            }
            add(stroke(dist_segment(x, y, 0.33, 0.62, 0.67, 0.62), hw, aa));
        }
        Glyph::Mouse => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.21, 0.38, 0.21),
                hw,
                aa,
            ));
            add(stroke(dist_segment(x, y, 0.5, 0.29, 0.5, 0.42), hw, aa));
        }
        Glyph::Generic => {
            add(stroke(
                dist_rounded_box(x, y, 0.5, 0.5, 0.34, 0.34, 0.10),
                hw,
                aa,
            ));
            add(fill(dist_circle(x, y, 0.5, 0.5, 0.07), aa));
        }
    }
    a
}

fn raster_glyph(glyph: Glyph, color: Color, size: u32) -> Image {
    let size = size.max(1);
    let ss = 2u32;
    let big = size * ss;
    // Traço de 2 px no tamanho final (1,6 em ícones pequenos).
    let stroke_px = if size <= 20 { 1.7 } else { 2.0 };
    let hw = (stroke_px / 2.0) / size as f32;
    let aa = 1.0 / big as f32;
    let mut pixels = vec![0u32; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut acc = 0.0f32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let nx = (x * ss + sx) as f32 / big as f32 + 0.5 / big as f32;
                    let ny = (y * ss + sy) as f32 / big as f32 + 0.5 / big as f32;
                    acc += glyph_alpha(glyph, nx, ny, hw, aa);
                }
            }
            let alpha = (acc / (ss * ss) as f32 * color.a as f32).round() as u32;
            pixels[(y * size + x) as usize] =
                (alpha << 24) | ((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32;
        }
    }
    Image::new(size, size, pixels).expect("tamanho válido")
}

fn raster_tile(glyph: Glyph, bg: Color, size: u32, radius_px: u32) -> Image {
    let size = size.max(1);
    let ss = 2u32;
    let big = size * ss;
    let radius = radius_px as f32 / size as f32;
    let glyph_frac = 24.0 / 44.0;
    let glyph_off = (1.0 - glyph_frac) / 2.0;
    let hw = 1.0 / size as f32; // traço de 2 px
    let aa = 1.0 / big as f32;
    let mut pixels = vec![0u32; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let (mut r_acc, mut g_acc, mut b_acc, mut a_acc) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..ss {
                for sx in 0..ss {
                    let nx = (x * ss + sx) as f32 / big as f32 + 0.5 / big as f32;
                    let ny = (y * ss + sy) as f32 / big as f32 + 0.5 / big as f32;
                    let tile_a = fill(dist_rounded_box(nx, ny, 0.5, 0.5, 0.5, 0.5, radius), aa);
                    if tile_a <= 0.0 {
                        continue;
                    }
                    let gx = (nx - glyph_off) / glyph_frac;
                    let gy = (ny - glyph_off) / glyph_frac;
                    let ga = if (0.0..=1.0).contains(&gx) && (0.0..=1.0).contains(&gy) {
                        glyph_alpha(glyph, gx, gy, hw / glyph_frac, aa / glyph_frac)
                    } else {
                        0.0
                    };
                    let mix = |c: u8| c as f32 + (255.0 - c as f32) * ga;
                    r_acc += mix(bg.r) * tile_a;
                    g_acc += mix(bg.g) * tile_a;
                    b_acc += mix(bg.b) * tile_a;
                    a_acc += tile_a * (bg.a as f32 / 255.0);
                }
            }
            let n = (ss * ss) as f32;
            let alpha = (a_acc / n * 255.0).round() as u32;
            let chan = |v: f32| {
                if a_acc <= 0.0 {
                    0
                } else {
                    (v / a_acc).round().clamp(0.0, 255.0) as u32
                }
            };
            pixels[(y * size + x) as usize] =
                (alpha << 24) | (chan(r_acc) << 16) | (chan(g_acc) << 8) | chan(b_acc);
        }
    }
    Image::new(size, size, pixels).expect("tamanho válido")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_tiles_match_reference() {
        assert_eq!(app_tile("org.gnome.Nautilus", "Arquivos").1, Glyph::Folder);
        assert_eq!(app_tile("org.mozilla.firefox", "Firefox").1, Glyph::Globe);
        assert_eq!(app_tile("foot", "Terminal").1, Glyph::Terminal);
        assert_eq!(
            app_tile("org.gnome.Settings", "Configurações").1,
            Glyph::Settings
        );
        // Desconhecido: cor estável entre chamadas.
        assert_eq!(
            app_tile("org.example.X", "X"),
            app_tile("org.example.X", "X")
        );
    }

    #[test]
    fn tile_and_glyph_rasterize_with_cache() {
        let mut cache = GlyphCache::new();
        let a = cache.tile(Glyph::Folder, Color::rgb(0x3d, 0x6b, 0xd6), 44);
        let b = cache.tile(Glyph::Folder, Color::rgb(0x3d, 0x6b, 0xd6), 44);
        assert!(Arc::ptr_eq(&a, &b), "cache devolve a mesma imagem");
        // Canto do azulejo é transparente (raio), centro é opaco.
        assert_eq!(a.pixel(0, 0).unwrap() >> 24, 0);
        assert_eq!(a.pixel(22, 22).unwrap() >> 24, 255);
        let wifi = cache.glyph(Glyph::Wifi, Color::rgb(255, 255, 255), 16);
        assert!(wifi.pixels.iter().any(|p| p >> 24 > 200));
        let bat = cache.glyph(Glyph::Battery(87), Color::rgb(255, 255, 255), 16);
        let empty = cache.glyph(Glyph::Battery(0), Color::rgb(255, 255, 255), 16);
        let filled = bat.pixels.iter().filter(|p| **p >> 24 > 128).count();
        let unfilled = empty.pixels.iter().filter(|p| **p >> 24 > 128).count();
        assert!(filled > unfilled, "nível preenche a bateria");
    }
}
