//! Capturas da etapa visual 2 pelo backend de software,
//! para comparar tela a tela com os mockups do usuário:
//! `cargo run -p polvo-shell --example visual_capture -- <dir>`
//! gera desktop/overview/grade/quick-settings/calendario/
//! lancador/bloqueio/desbloquear/configuracoes (1280×720).
//!
//! Os dados são de exemplo (catálogo com os 18 apps do
//! mockup, snapshots com Wi-Fi "Casa-5G", bateria 87%,
//! notificações de exemplo) — o que se prova é o desenho
//! das cenas reais no renderer de software, não serviços
//! nem GPU. Janelas do desktop são cartões SSD simulados
//! com as medidas/cores do compositor.

use std::io::Write;
use std::path::PathBuf;

use polvo_apps::icons::IconCache;
use polvo_apps::{Catalog, DesktopEntry};
use polvo_ipc::{Window, Workspace};
use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, Shadow, TextStyle};
use polvo_renderer_software::SoftwareRenderer;
use polvo_shell::clock::{Clock, LocalTime};
use polvo_shell::date_menu::{self, DateMenuModel};
use polvo_shell::dock::{dock_surface_height, DockItem, DockModel};
use polvo_shell::grid::GridModel;
use polvo_shell::icons::GlyphCache;
use polvo_shell::lock_ui::{self, LockMode, LockUiState};
use polvo_shell::overview::OverviewModel;
use polvo_shell::panel::{PanelModel, PanelPopup};
use polvo_shell::quick_settings::{self, QuickSettingsInput};
use polvo_shell::runner::{RecentFile, RunnerModel};
use polvo_shell::settings_ui::{self, SettingsState};
use polvo_shell::theme::{draw_wallpaper, Theme};
use polvo_system::audio::{AudioBackend, AudioSnapshot, SinkInfo};
use polvo_system::bluetooth::BluetoothSnapshot;
use polvo_system::brightness::BrightnessSnapshot;
use polvo_system::indicators::{AudioState, BatteryState, Indicators, NetworkState};
use polvo_system::network::{NetworkSnapshot, NmState};
use polvo_system::notifications::{NotificationCenter, Urgency};
use polvo_system::power::PowerSnapshot;

const W: u32 = 1280;
const H: u32 = 720;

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

fn panel_model(open: PanelPopup, activities_open: bool, workspaces_visible: bool) -> PanelModel {
    let mut panel = PanelModel::new(W, 32);
    panel.workspace_count = 2;
    panel.workspace_active = 0;
    panel.ipc_connected = true;
    panel.open_popup = open;
    panel.activities_open = activities_open;
    panel.workspaces_visible = workspaces_visible;
    panel.tick(time(), indicators());
    panel
}

fn panel(renderer: &mut SoftwareRenderer, theme: &Theme) -> Scene {
    panel_model(PanelPopup::None, false, true).build_scene(theme, renderer)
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

fn dock_model(highlight: bool) -> DockModel {
    let mut dock = DockModel::new(W, dock_surface_height());
    let mut items = dock_items();
    items.push(dock.items.remove(0)); // lançador por último
    dock.items = items;
    dock.launcher_highlight = highlight;
    dock
}

fn dock(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    dock_model(false).build_scene(theme, icons, renderer)
}

/// Catálogo de exemplo: os 18 apps do mockup da grade.
fn sample_catalog() -> Catalog {
    let apps = [
        ("org.gnome.Yelp", "Ajuda"),
        ("org.gnome.Nautilus", "Arquivos"),
        ("org.gnome.Calculator", "Calculadora"),
        ("org.gnome.Calendar", "Calendário"),
        ("org.gnome.Snapshot", "Câmera"),
        ("org.gnome.Settings", "Configurações"),
        ("org.gnome.Contacts", "Contatos"),
        ("org.gnome.Evolution", "E-mail"),
        ("org.gnome.TextEditor", "Editor"),
        ("org.gnome.eog", "Imagens"),
        ("org.gnome.Software", "Loja"),
        ("org.gnome.SystemMonitor", "Monitor"),
        ("org.gnome.Music", "Música"),
        ("org.mozilla.firefox", "Navegador"),
        ("org.gnome.Notes", "Notas"),
        ("org.gnome.clocks", "Relógio"),
        ("foot", "Terminal"),
        ("org.gnome.Totem", "Vídeos"),
    ];
    Catalog::from_entries(
        apps.iter()
            .map(|(id, name)| {
                let mut entry = DesktopEntry::new(id, name, id);
                entry.comment = Some("Aplicativo".to_string());
                entry
            })
            .collect(),
    )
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
    model.clock_text = "dom 20 dez  20:45".to_string();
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

fn grade(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let catalog = sample_catalog();
    let mut grid = GridModel::new(W, H);
    grid.rebuild(&catalog, &[]);
    let mut scene = grid.build_scene(theme, icons, renderer);
    let panel_scene = panel_model(PanelPopup::None, true, false).build_scene(theme, renderer);
    scene.extend_translated(&panel_scene, 0, 0);
    let dock_scene = dock_model(true).build_scene(theme, icons, renderer);
    scene.extend_translated(&dock_scene, 0, H as i32 - dock_surface_height() as i32);
    scene
}

fn quick_settings_capture(
    renderer: &mut SoftwareRenderer,
    theme: &Theme,
    icons: &mut IconCache,
) -> Scene {
    let mut scene = desktop(renderer, theme, icons);
    let panel_scene =
        panel_model(PanelPopup::QuickSettings, false, true).build_scene(theme, renderer);
    scene.extend_translated(&panel_scene, 0, 0);
    let network = NetworkSnapshot {
        available: true,
        state: NmState::ConnectedGlobal,
        wifi_enabled: true,
        active_ssid: Some("Casa-5G".to_string()),
        networks: Vec::new(),
    };
    let bluetooth = BluetoothSnapshot {
        available: true,
        powered: false,
        discovering: false,
        devices: Vec::new(),
    };
    let audio = AudioSnapshot {
        backend: AudioBackend::PipeWire,
        sinks: vec![SinkInfo {
            name: "sink0".to_string(),
            description: String::new(),
            volume: Some(0.62),
            muted: Some(false),
        }],
        default_sink: Some("sink0".to_string()),
    };
    let power = PowerSnapshot {
        available: true,
        on_battery: true,
        battery: None,
        profile: Some("balanced".to_string()),
    };
    let brightness = BrightnessSnapshot {
        available: true,
        level: Some(0.8),
        device: None,
    };
    let input = QuickSettingsInput {
        network: &network,
        bluetooth: &bluetooth,
        audio: &audio,
        power: &power,
        brightness: &brightness,
        dark_mode: true,
        do_not_disturb: false,
        airplane_mode: false,
        notification_count: 2,
    };
    let mut glyphs = GlyphCache::new();
    let popup = quick_settings::scene(&input, Some(87), None, theme, W, renderer, &mut glyphs);
    scene.extend_translated(&popup, 0, 0);
    scene
}

fn calendario(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let mut scene = desktop(renderer, theme, icons);
    let panel_scene = panel_model(PanelPopup::DateMenu, false, true).build_scene(theme, renderer);
    scene.extend_translated(&panel_scene, 0, 0);
    let mut center = NotificationCenter::new();
    center.add(
        "Loja".to_string(),
        0,
        String::new(),
        "Atualizações disponíveis".to_string(),
        "12 pacotes podem ser atualizados.".to_string(),
        Vec::new(),
        Urgency::Normal,
        -1,
    );
    center.add(
        "Música".to_string(),
        0,
        String::new(),
        "Agora tocando".to_string(),
        "Faixa de exemplo".to_string(),
        Vec::new(),
        Urgency::Normal,
        -1,
    );
    let clock = Clock::utc();
    let model = DateMenuModel::new(time());
    let mut glyphs = GlyphCache::new();
    let popup = date_menu::scene_at(
        &model,
        &center,
        &clock,
        time(),
        false,
        None,
        theme,
        W,
        renderer,
        &mut glyphs,
    );
    scene.extend_translated(&popup, 0, 0);
    scene
}

fn lancador(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let mut scene = desktop(renderer, theme, icons);
    let catalog = sample_catalog();
    let recents = vec![
        RecentFile {
            name: "relatório.pdf".to_string(),
            path: PathBuf::from("/home/teste/Documentos/relatório.pdf"),
        },
        RecentFile {
            name: "foto.png".to_string(),
            path: PathBuf::from("/home/teste/Imagens/foto.png"),
        },
    ];
    let mut runner = RunnerModel::new();
    runner.query = String::new();
    runner.rebuild(&catalog, &recents);
    let card = runner.build_scene(theme, icons, W, H, renderer);
    scene.extend_translated(&card, 0, 0);
    scene
}

fn bloqueio(renderer: &mut SoftwareRenderer, theme: &Theme) -> Scene {
    let mut glyphs = GlyphCache::new();
    let state = LockUiState {
        mode: LockMode::Clock,
        network_connected: true,
        battery_pct: Some(87),
        ..Default::default()
    };
    lock_ui::scene(&state, theme, time(), W, H, renderer, &mut glyphs)
}

fn desbloquear(renderer: &mut SoftwareRenderer, theme: &Theme) -> Scene {
    let mut glyphs = GlyphCache::new();
    let state = LockUiState {
        mode: LockMode::Password,
        user_name: "teste".to_string(),
        password_len: 5,
        network_connected: true,
        battery_pct: Some(87),
        ..Default::default()
    };
    lock_ui::scene(&state, theme, time(), W, H, renderer, &mut glyphs)
}

fn configuracoes(renderer: &mut SoftwareRenderer, theme: &Theme, icons: &mut IconCache) -> Scene {
    let mut scene = Scene::new();
    draw_wallpaper(&mut scene, theme, Rect::new(0, 0, W, H));
    let win = Rect::new(140, 48, 1000, 560);
    scene.shadow(win, Shadow::new(0, 10, 34, Color::rgba(0, 0, 0, 128)), 12);
    let mut glyphs = GlyphCache::new();
    let state = SettingsState::default();
    let window = settings_ui::scene(&state, 1000, 560, true, renderer, &mut glyphs);
    scene.extend_translated(&window, win.x, win.y);
    scene.extend_translated(&panel(renderer, theme), 0, 0);
    let dock_scene = dock(renderer, theme, icons);
    scene.extend_translated(&dock_scene, 0, H as i32 - dock_surface_height() as i32);
    scene
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "docs/evidence/visual2".to_string());
    std::fs::create_dir_all(&dir).expect("criar diretório");
    let theme = Theme::dark();
    let mut icons = IconCache::new();
    let screens: Vec<(&str, Scene)> = vec![
        ("desktop", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            desktop(&mut r, &theme, &mut icons)
        }),
        ("overview", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            overview(&mut r, &theme, &mut icons)
        }),
        ("grade", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            grade(&mut r, &theme, &mut icons)
        }),
        ("quick-settings", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            quick_settings_capture(&mut r, &theme, &mut icons)
        }),
        ("calendario", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            calendario(&mut r, &theme, &mut icons)
        }),
        ("lancador", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            lancador(&mut r, &theme, &mut icons)
        }),
        ("bloqueio", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            bloqueio(&mut r, &theme)
        }),
        ("desbloquear", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            desbloquear(&mut r, &theme)
        }),
        ("configuracoes", {
            let mut r = SoftwareRenderer::new(W, H).unwrap();
            configuracoes(&mut r, &theme, &mut icons)
        }),
    ];
    for (name, scene) in screens {
        let mut renderer = SoftwareRenderer::new(W, H).unwrap();
        renderer.draw(&scene).expect("desenhar cena");
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        write_png(&path, renderer.pixels(), W, H);
        println!("{}", path.display());
    }
}
