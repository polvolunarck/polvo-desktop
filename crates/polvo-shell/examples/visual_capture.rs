//! Capturas do tema visual (ADR 0053) pelo backend de
//! software, para comparar com o mockup do usuário:
//! `cargo run -p polvo-shell --example visual_capture -- <dir>`
//! gera `desktop.png`, `overview.png` e `bloqueio.png`
//! (1280×720, a resolução da especificação). As janelas do
//! desktop são cartões SSD simulados com as medidas/cores
//! do compositor — o que se prova aqui é o shell + tema no
//! renderer de software, não um quadro da GPU.

use std::io::Write;

use polvo_apps::icons::IconCache;
use polvo_apps::Catalog;
use polvo_ipc::{Window, Workspace};
use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, Shadow, TextStyle};
use polvo_renderer_software::SoftwareRenderer;
use polvo_shell::clock::LocalTime;
use polvo_shell::dock::{dock_surface_height, DockItem, DockModel};
use polvo_shell::overview::OverviewModel;
use polvo_shell::panel::PanelModel;
use polvo_shell::theme::{draw_wallpaper, Theme};
use polvo_system::indicators::{AudioState, BatteryState, Indicators, NetworkState};

const W: u32 = 1280;
const H: u32 = 720;

fn indicators() -> Indicators {
    Indicators {
        battery: BatteryState::Present {
            level_pct: 87,
            charging: false,
        },
        network: NetworkState::Connected {
            interface: "wlan0".to_string(),
        },
        audio: AudioState::ServerPresent,
    }
}

fn panel(renderer: &mut SoftwareRenderer, theme: &Theme) -> Scene {
    let mut panel = PanelModel::new(W, 32);
    panel.workspace_count = 2;
    panel.workspace_active = 0;
    panel.ipc_connected = true;
    panel.tick(
        LocalTime {
            year: 2026,
            month: 12,
            day: 20,
            weekday: 0,
            hour: 8,
            minute: 52,
            second: 0,
        },
        indicators(),
    );
    panel.build_scene(theme, renderer)
}

fn dock_items() -> Vec<DockItem> {
    let item = |app_id: &str, name: &str, running: bool, focused: bool| DockItem {
        desktop_id: app_id.to_string(),
        name: name.to_string(),
        icon: None,
        app_id: app_id.to_string(),
        running,
        window_ids: if running { vec![1] } else { Vec::new() },
        focused,
        is_launcher: false,
    };
    vec![
        item("org.gnome.Nautilus", "Arquivos", false, false),
        item("org.mozilla.firefox", "Navegador", false, false),
        item("foot", "Terminal", true, false),
        item("org.gnome.Settings", "Configurações", true, true),
    ]
}

fn dock(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let mut dock = DockModel::new(W, dock_surface_height());
    let mut items = dock_items();
    items.push(dock.items.remove(0)); // lançador por último
    dock.items = items;
    dock.build_scene(theme, icons, renderer)
}

/// Janela SSD simulada: sombra, barra com título centrado
/// e só fechar, corpo — medidas do compositor (raio 12,
/// barra 44, fechar 26).
fn window_card(
    scene: &mut Scene,
    rect: Rect,
    title: &str,
    light: bool,
    focused: bool,
    lines: &[&str],
) {
    let (blur, alpha, dy) = if focused { (34, 128, 10) } else { (22, 89, 6) };
    scene.shadow(
        rect,
        Shadow::new(0, dy, blur, Color::rgba(0, 0, 0, alpha)),
        12,
    );
    let body = if light {
        Color::rgb(0xfa, 0xfa, 0xfa)
    } else {
        Color::rgb(0x1d, 0x1d, 0x23)
    };
    let bar = if light {
        Color::rgb(0xeb, 0xeb, 0xeb)
    } else {
        Color::rgb(0x2a, 0x2a, 0x32)
    };
    let text = if light {
        Color::rgb(0x1d, 0x1d, 0x23)
    } else {
        Color::rgb(0xff, 0xff, 0xff)
    };
    scene.fill_rect(rect, body, 12);
    scene.fill_rect(Rect::new(rect.x, rect.y, rect.width, 44), bar, 12);
    scene.fill_rect(Rect::new(rect.x, rect.y + 32, rect.width, 12), bar, 0);
    let close_bg = if light {
        Color::rgba(0x1d, 0x1d, 0x23, 0x14)
    } else {
        Color::rgba(0xff, 0xff, 0xff, 0x1a)
    };
    let cx = rect.x + rect.width as i32 - 12 - 26;
    scene.fill_rect(Rect::new(cx, rect.y + 9, 26, 26), close_bg, 13);
    scene.text(
        "✕",
        cx + 7,
        rect.y + 13,
        TextStyle::new(13.0, text).weight(FontWeight::Medium),
        None,
    );
    // Título centrado (largura aproximada p/ a captura).
    let title_w = title.chars().count() as i32 * 8;
    scene.text(
        title,
        rect.x + (rect.width as i32 - title_w) / 2,
        rect.y + 14,
        TextStyle::new(14.0, text).weight(FontWeight::Semibold),
        None,
    );
    for (i, line) in lines.iter().enumerate() {
        let color = if light {
            Color::rgb(0x3a, 0x3a, 0x42)
        } else {
            Color::rgb(0xc8, 0xc8, 0xd2)
        };
        scene.text(
            line,
            rect.x + 20,
            rect.y + 64 + i as i32 * 24,
            TextStyle::new(13.0, color),
            None,
        );
    }
}

fn desktop(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let mut scene = Scene::new();
    draw_wallpaper(&mut scene, theme, Rect::new(0, 0, W, H));
    window_card(
        &mut scene,
        Rect::new(90, 110, 520, 360),
        "Terminal",
        false,
        false,
        &["polvo@polvo-os:~$ ls", "documentos  imagens  projetos"],
    );
    window_card(
        &mut scene,
        Rect::new(560, 190, 540, 380),
        "Configurações",
        true,
        true,
        &["Wi-Fi", "Bluetooth", "Aparência", "Sobre"],
    );
    scene.extend_translated(&panel(renderer, theme), 0, 0);
    let dock_scene = dock(renderer, theme, icons);
    scene.extend_translated(&dock_scene, 0, H as i32 - dock_surface_height() as i32);
    scene
}

fn overview(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let mut model = OverviewModel::new(W, H);
    model.open = true;
    model.clock_text = "dom 20 dez  08:52".to_string();
    model.workspaces = vec![
        Workspace {
            id: 1,
            idx: 1,
            name: None,
            output: Some("HDMI-A-1".to_string()),
            is_active: true,
            is_focused: true,
            active_window_id: Some(2),
        },
        Workspace {
            id: 2,
            idx: 2,
            name: None,
            output: Some("HDMI-A-1".to_string()),
            is_active: false,
            is_focused: false,
            active_window_id: None,
        },
    ];
    let window = |id: u64, app_id: &str, title: &str, focused: bool| Window {
        id,
        title: Some(title.to_string()),
        app_id: Some(app_id.to_string()),
        pid: None,
        workspace_id: Some(1),
        is_focused: focused,
        is_floating: true,
        is_minimized: false,
    };
    model.windows = vec![
        window(1, "foot", "Terminal", false),
        window(2, "org.gnome.Settings", "Configurações", true),
    ];
    model.selected = 1;
    let catalog = Catalog::scan();
    let mut scene = model.build_scene(theme, &catalog, icons, renderer);
    let dock_scene = dock(renderer, theme, icons);
    scene.extend_translated(&dock_scene, 0, H as i32 - dock_surface_height() as i32);
    scene
}

fn lock(renderer: &mut SoftwareRenderer, theme: &Theme) -> Scene {
    let mut scene = Scene::new();
    // Fundo preto sólido, como a trava real.
    scene.fill_rect(Rect::new(0, 0, W, H), theme.lock_bg, 0);
    // Relógio grande como o da trava (HH/MM branco quente,
    // SS cinza, dois-pontos coral) — composição da captura;
    // a trava real pinta o dela no compositor.
    let warm = Color::rgb(0xf5, 0xef, 0xe6);
    let dim = Color::rgb(0x5a, 0x5a, 0x62);
    let coral = Color::rgb(0xff, 0x6b, 0x5e);
    let size = 190.0;
    let parts = [("08", warm), ("52", warm), ("37", dim)];
    let pair_w = parts
        .iter()
        .map(|(text, _)| {
            renderer
                .measure_text_styled(text, size, FontWeight::Semibold)
                .0 as i32
        })
        .max()
        .unwrap_or(215);
    let colon_w = 46;
    let total = pair_w * 3 + colon_w * 2;
    let mut x = (W as i32 - total) / 2;
    for (i, (text, color)) in parts.iter().enumerate() {
        scene.text(
            text,
            x,
            250,
            TextStyle::new(size, *color).weight(FontWeight::Semibold),
            None,
        );
        x += pair_w;
        if i < 2 {
            // Quadradinhos coral como os da trava real.
            for dy in [48, 108] {
                scene.fill_rect(Rect::new(x + 14, 250 + dy, 18, 18), coral, 4);
            }
            x += colon_w;
        }
    }
    scene
}

/// PNG mínimo (zlib stored, sem crate nova): RGB8.
fn write_png(path: &std::path::Path, pixels: &[u32], w: u32, h: u32) {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_data = kind.to_vec();
        crc_data.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        for x in 0..w as usize {
            let p = pixels[y * w as usize + x];
            raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    let mut adler = (1u32, 0u32);
    for &b in &raw {
        adler.0 = (adler.0 + b as u32) % 65521;
        adler.1 = (adler.1 + adler.0) % 65521;
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        zlib.push(if i + 1 == blocks.len() { 1 } else { 0 });
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&((adler.1 << 16) | adler.0).to_be_bytes());
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    std::fs::File::create(path)
        .and_then(|mut f| f.write_all(&png))
        .expect("escrever PNG");
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "docs/evidence/visual".to_string());
    std::fs::create_dir_all(&dir).expect("criar diretório");
    let theme = Theme::dark();
    let mut icons = IconCache::new();
    for (name, scene) in [
        ("desktop", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            desktop(&mut r, &theme, &mut icons)
        }),
        ("overview", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            overview(&mut r, &theme, &mut icons)
        }),
        ("bloqueio", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            lock(&mut r, &theme)
        }),
    ] {
        let mut renderer = SoftwareRenderer::new(W, H).unwrap();
        renderer.draw(&scene).expect("desenhar cena");
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        write_png(&path, renderer.pixels(), W, H);
        println!("{}", path.display());
    }
}
