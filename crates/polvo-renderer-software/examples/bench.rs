//! Benchmark inicial do backend por software (Fase 3, estendido na
//! Fase 8 com sombras variadas, sessão longa e resize repetido).
//!
//! Mede o que é mensurável neste host, sem GPU: tempo de
//! renderização por software, alocações por quadro e RSS. NÃO mede
//! GPU, quadros por segundo no compositor nem vsync — isso só existe
//! no alvo (ver `docs/benchmarks/fase3.md`).
//!
//! Rodar em release:
//! `cargo run --release -p polvo-renderer-software --example bench`
//!
//! O alocador global conta alocações só durante a região medida
//! (depois do aquecimento), então o número é "alocações por quadro".

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use polvo_renderer::{Border, Color, Gradient, Image, Rect, Renderer, Scene, Shadow, TextStyle};
use polvo_renderer_software::SoftwareRenderer;
use std::sync::Arc;

struct Tracking;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);
static TRACKING: AtomicBool = AtomicBool::new(false);

unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() && TRACKING.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Tracking = Tracking;

/// RSS do processo em KiB (VmRSS de /proc/self/status).
fn rss_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let num: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            return num.parse().unwrap_or(0);
        }
    }
    0
}

fn bench_scene(name: &str, renderer: &mut SoftwareRenderer, scene: &Scene, iters: usize) {
    // Aquecimento (caches de texto/atlas, buffers de sombra).
    for _ in 0..10 {
        renderer.draw(scene).unwrap();
    }
    ALLOCS.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    TRACKING.store(true, Ordering::Relaxed);
    let start = Instant::now();
    for _ in 0..iters {
        renderer.draw(scene).unwrap();
    }
    let elapsed = start.elapsed();
    TRACKING.store(false, Ordering::Relaxed);
    let allocs = ALLOCS.load(Ordering::Relaxed) / iters;
    let bytes = ALLOC_BYTES.load(Ordering::Relaxed) / iters;
    let ms = elapsed.as_secs_f64() * 1000.0 / iters as f64;
    println!("{name:<28} {ms:>8.3} ms/quadro  {allocs:>5} alocações/quadro  {bytes:>6} B/quadro");
}

fn panel_scene() -> Scene {
    let mut s = Scene::new();
    s.clear(Color::rgb(10, 25, 41));
    s.fill_rect(Rect::new(0, 0, 1920, 32), Color::rgba(10, 25, 41, 230), 0);
    s.gradient(
        Rect::new(0, 30, 1920, 2),
        Gradient::linear(Color::rgb(45, 212, 191), Color::rgb(45, 212, 191), 0.0),
        0,
    );
    s.text(
        "Atividades",
        12,
        8,
        TextStyle::new(14.0, Color::rgb(255, 255, 255)),
        None,
    );
    s.text(
        "ter 8 dez  17:58",
        880,
        8,
        TextStyle::new(14.0, Color::rgb(200, 210, 220)),
        None,
    );
    s.text(
        "Rede  Wi-Fi  Bateria",
        1700,
        8,
        TextStyle::new(14.0, Color::rgb(200, 210, 220)),
        None,
    );
    s
}

fn grid_scene(icon: &Arc<Image>, shadows: bool) -> Scene {
    let mut s = Scene::new();
    s.clear(Color::rgba(10, 25, 41, 220));
    let labels = [
        "Arquivos",
        "Terminal",
        "Navegador",
        "Configurações",
        "Música",
        "Vídeos",
    ];
    for row in 0..4 {
        for col in 0..6 {
            let x = (100 + col * 300) as i32;
            let y = (80 + row * 240) as i32;
            let label = labels[(row * 6 + col) % labels.len()];
            if shadows {
                s.shadow(
                    Rect::new(x, y, 160, 160),
                    Shadow::new(0, 4, 8, Color::rgba(0, 0, 0, 120)),
                    16,
                );
            }
            s.fill_rect(Rect::new(x, y, 160, 160), Color::rgb(30, 50, 70), 16);
            s.border(
                Rect::new(x, y, 160, 160),
                Border::new(1, Color::rgba(255, 255, 255, 40)),
                16,
            );
            s.image(Rect::new(x + 48, y + 32, 64, 64), Arc::clone(icon), 1.0);
            s.text(
                label,
                x,
                y + 120,
                TextStyle::new(16.0, Color::rgb(255, 255, 255))
                    .align(polvo_renderer::TextAlign::Center),
                Some(160.0),
            );
        }
    }
    s
}

fn stress_scene() -> Scene {
    let mut s = Scene::new();
    s.clear(Color::rgb(20, 30, 40));
    for i in 0..20 {
        let x = 20 + (i % 5) * 160;
        let y = 20 + (i / 5) * 140;
        s.shadow(
            Rect::new(x, y, 140, 120),
            Shadow::new(2, 4, 12, Color::rgba(0, 0, 0, 150)),
            12,
        );
        s.gradient(
            Rect::new(x, y, 140, 120),
            Gradient::linear(Color::rgb(45, 120, 190), Color::rgb(20, 60, 110), 45.0),
            12,
        );
        s.border(
            Rect::new(x, y, 140, 120),
            Border::new(2, Color::rgba(255, 255, 255, 60)),
            12,
        );
        s.text(
            "Janela",
            x + 12,
            y + 12,
            TextStyle::new(15.0, Color::rgb(255, 255, 255)),
            None,
        );
    }
    s
}

/// Grade com 24 sombras de tamanhos TODOS distintos (Fase 8): o
/// cache de sombra não acerta nenhuma — mede o pior caso e prova
/// que formas variadas não regrediram em relação ao caminho antigo
/// (blur por quadro). Compare com "grade 1920x1080 (24 apps)".
fn grid_varied_shadows_scene(icon: &Arc<Image>) -> Scene {
    let mut s = Scene::new();
    s.clear(Color::rgba(10, 25, 41, 220));
    for row in 0..4 {
        for col in 0..6 {
            let i = row * 6 + col;
            let w = 120 + (i as u32) * 4;
            let h = 120 + (i as u32) * 3;
            let x = 60 + col * 300;
            let y = 60 + row * 240;
            s.shadow(
                Rect::new(x, y, w, h),
                Shadow::new(0, 4, 8, Color::rgba(0, 0, 0, 120)),
                16,
            );
            s.fill_rect(Rect::new(x, y, w, h), Color::rgb(30, 50, 70), 16);
            s.image(Rect::new(x + 28, y + 28, 64, 64), Arc::clone(icon), 1.0);
        }
    }
    s
}

fn main() {
    println!("polvo-renderer-software — bench (Fases 3 e 8)");
    println!(
        "host: {} / {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let rss_before = rss_kib();

    // Painel 1920x32.
    let mut panel = SoftwareRenderer::new(1920, 32).unwrap();
    let scene = panel_scene();
    bench_scene("painel 1920x32", &mut panel, &scene, 500);

    // Grade 1920x1080 com 24 apps, com e sem sombras (isola o custo
    // do box blur).
    let mut grid = SoftwareRenderer::new(1920, 1080).unwrap();
    let icon = Arc::new(Image::solid(64, 64, Color::rgb(45, 212, 191)).unwrap());
    let scene = grid_scene(&icon, true);
    bench_scene("grade 1920x1080 (24 apps)", &mut grid, &scene, 100);
    let scene = grid_scene(&icon, false);
    bench_scene("grade sem sombras", &mut grid, &scene, 100);

    // Grade com sombras variadas (pior caso do cache: 0 acertos).
    let scene = grid_varied_shadows_scene(&icon);
    bench_scene("grade sombras variadas", &mut grid, &scene, 100);

    // Estresse 800x600 (sombras + gradientes + bordas).
    let mut stress = SoftwareRenderer::new(800, 600).unwrap();
    let scene = stress_scene();
    bench_scene("estresse 800x600 (20 janelas)", &mut stress, &scene, 100);

    // Texto: 50 rótulos distintos, cache quente vs frio.
    let mut text_r = SoftwareRenderer::new(1920, 1080).unwrap();
    let mut text_scene = Scene::new();
    text_scene.clear(Color::rgb(0, 0, 0));
    for i in 0..50 {
        text_scene.text(
            &format!("Aplicativo número {i} — Configurações"),
            10,
            10 + i * 20,
            TextStyle::new(15.0, Color::rgb(255, 255, 255)),
            None,
        );
    }
    bench_scene(
        "texto 1920x1080 (50 rótulos)",
        &mut text_r,
        &text_scene,
        200,
    );

    // Dano parcial: redesenha só 100x100 do painel.
    let mut panel2 = SoftwareRenderer::new(1920, 32).unwrap();
    let scene = panel_scene();
    panel2.draw(&scene).unwrap();
    for _ in 0..10 {
        panel2
            .draw_damaged(&scene, &[Rect::new(0, 0, 100, 32)])
            .unwrap();
    }
    ALLOCS.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    TRACKING.store(true, Ordering::Relaxed);
    let start = Instant::now();
    let iters = 500;
    for _ in 0..iters {
        panel2
            .draw_damaged(&scene, &[Rect::new(0, 0, 100, 32)])
            .unwrap();
    }
    let elapsed = start.elapsed();
    TRACKING.store(false, Ordering::Relaxed);
    println!(
        "{:<28} {:>8.3} ms/quadro  {:>5} alocações/quadro  {:>6} B/quadro",
        "painel dano 100x32",
        elapsed.as_secs_f64() * 1000.0 / iters as f64,
        ALLOCS.load(Ordering::Relaxed) / iters,
        ALLOC_BYTES.load(Ordering::Relaxed) / iters
    );

    // Medição de texto (layout + cache).
    let mut engine = polvo_text::TextEngine::new().unwrap();
    let start = Instant::now();
    let n = 1000;
    for _ in 0..n {
        let _ = engine.measure("Configurações de rede sem fio", 16.0, false);
    }
    println!(
        "measure (cache quente)         {:>8.3} µs/chamada",
        start.elapsed().as_secs_f64() * 1e6 / n as f64
    );
    let start = Instant::now();
    for i in 0..n {
        let _ = engine.measure(&format!("Rótulo distinto número {i}"), 16.0, false);
    }
    println!(
        "measure (cache frio, 1000 ún.) {:>8.3} µs/chamada",
        start.elapsed().as_secs_f64() * 1e6 / n as f64
    );

    let rss_after = rss_kib();
    println!();
    println!(
        "RSS antes: {rss_before} KiB; RSS depois: {rss_after} KiB; delta: {} KiB",
        rss_after as i64 - rss_before as i64
    );
    println!("framebuffer 1920x1080 ARGB: {} KiB", 1920 * 1080 * 4 / 1024);
    println!("(tempos em debug seriam ~10x maiores; rode com --release)");
    let _ = Duration::from_secs(0);

    // --- Fase 8: sessão longa (vazamento) e resize repetido. ---
    // 1000 quadros da grade após o aquecimento: o RSS não deve
    // crescer (0 alocações/quadro + cache de sombra limitado).
    let rss_warm = rss_kib();
    let start = Instant::now();
    let iters = 1000;
    let long_scene = grid_scene(&icon, true);
    for _ in 0..iters {
        grid.draw(&long_scene).unwrap();
    }
    let elapsed = start.elapsed();
    let rss_long = rss_kib();
    println!();
    println!(
        "sessão longa (1000 quadros grade) {:>8.3} ms/quadro  RSS {} KiB -> {} KiB (delta {} KiB)",
        elapsed.as_secs_f64() * 1000.0 / iters as f64,
        rss_warm,
        rss_long,
        rss_long as i64 - rss_warm as i64
    );
    // Resize repetido (troca de saída/monitor): realoca o
    // framebuffer a cada chamada; o RSS deve estabilizar no pico.
    let rss_before_resize = rss_kib();
    let start = Instant::now();
    let cycles = 50;
    for _ in 0..cycles {
        grid.resize(800, 600).unwrap();
        grid.draw(&panel_scene()).unwrap();
        grid.resize(1920, 1080).unwrap();
        grid.draw(&panel_scene()).unwrap();
    }
    let elapsed = start.elapsed();
    let rss_after_resize = rss_kib();
    println!(
        "resize 100x (800x600 <-> 1920x1080)  {:>8.3} ms/ciclo  RSS {} KiB -> {} KiB (delta {} KiB)",
        elapsed.as_secs_f64() * 1000.0 / cycles as f64,
        rss_before_resize,
        rss_after_resize,
        rss_after_resize as i64 - rss_before_resize as i64
    );
}
