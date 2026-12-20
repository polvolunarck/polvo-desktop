//! Simulação de sessão longa sem compositor (Fase 8).
//!
//! Mede o que é mensurável sem GPU/sessão Wayland/Niri: o custo do
//! `Shell::tick()` (lógica pura, com reconexão IPC sem socket e
//! refresh de sistema a cada 5 s), o redesenho do painel e dos
//! overlays (grade/overview) com o backend por software, e o RSS ao
//! longo de ~12 s simulados com janelas abrindo/fechando. NÃO mede
//! CPU em repouso na sessão real, latência tecla→quadro nem quadros
//! no compositor — isso só existe no alvo (ver
//! `docs/benchmarks/fase8.md`).
//!
//! Rodar em release:
//! `cargo run --release -p polvo-shell --example long-session`

use std::time::{Duration, Instant};

use polvo_ipc::{Event, Window};
use polvo_renderer::Renderer;
use polvo_renderer_software::SoftwareRenderer;
use polvo_shell::{OverlayKind, Shell};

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

fn percentile(mut xs: Vec<Duration>, p: f64) -> Duration {
    if xs.is_empty() {
        return Duration::ZERO;
    }
    xs.sort_unstable();
    let idx = ((xs.len() as f64 * p) as usize).min(xs.len() - 1);
    xs[idx]
}

fn window(id: u64, title: &str, app_id: &str, focused: bool) -> Window {
    Window {
        id,
        title: Some(title.to_string()),
        app_id: Some(app_id.to_string()),
        pid: Some(1000 + id as i32),
        workspace_id: Some(1),
        is_focused: focused,
        is_floating: false,
        is_minimized: false,
    }
}

fn main() {
    println!("polvo-shell — sessão longa simulada (Fase 8)");
    println!("sem Wayland/Niri/serviços: IPC e sistema indisponíveis");
    let rss_start = rss_kib();
    let mut shell = Shell::new().expect("Shell::new sem sessão");
    let mut panel = SoftwareRenderer::new(1920, 32).unwrap();
    let mut overlay = SoftwareRenderer::new(1920, 1080).unwrap();

    // Aquecimento (caches de texto, catálogo, ícones).
    for _ in 0..10 {
        let _ = shell.tick();
        let scene = shell.panel_scene(&mut panel);
        panel.draw(&scene).unwrap();
    }
    let rss_warm = rss_kib();

    // Fase A — "repouso" simulado: ticks a ~60 Hz, com janelas
    // sintéticas abrindo/fechando (eventos do Niri) e o IPC
    // tentando reconectar a cada 5 s (sem socket: falha limpo).
    // Duração por `POLVO_LONG_SESSION_TICKS` (padrão 720 ≈ 11,5 s).
    let ticks: u32 = std::env::var("POLVO_LONG_SESSION_TICKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(720);
    let mut tick_times: Vec<Duration> = Vec::with_capacity(ticks as usize);
    let mut panel_redraws = 0u32;
    let mut panel_draw_total = Duration::ZERO;
    for i in 0..ticks {
        let frame_start = Instant::now();
        match i {
            120 => shell.apply_event(Event::WindowOpenedOrChanged {
                window: window(1, "Terminal", "foot", true),
            }),
            240 => shell.apply_event(Event::WindowOpenedOrChanged {
                window: window(2, "Navegador", "epiphany", false),
            }),
            360 => shell.apply_event(Event::WindowFocusChanged { id: Some(2) }),
            480 => shell.apply_event(Event::WindowClosed { id: 1 }),
            600 => shell.apply_event(Event::WindowClosed { id: 2 }),
            _ => {}
        }
        let t0 = Instant::now();
        let dirty = shell.tick();
        tick_times.push(t0.elapsed());
        if dirty.panel {
            panel_redraws += 1;
            let scene = shell.panel_scene(&mut panel);
            let d0 = Instant::now();
            panel.draw(&scene).unwrap();
            panel_draw_total += d0.elapsed();
        }
        let elapsed = frame_start.elapsed();
        if elapsed < Duration::from_millis(16) {
            std::thread::sleep(Duration::from_millis(16) - elapsed);
        }
    }
    let rss_after_idle = rss_kib();
    let tick_sum: Duration = tick_times.iter().sum();
    println!();
    println!(
        "repouso simulado ({ticks} ticks, ~{} s, 5 eventos de janela):",
        ticks * 16 / 1000
    );
    println!(
        "  tick: média {:>7.1} µs  p95 {:>7.1} µs  máx {:>7.1} µs",
        tick_sum.as_secs_f64() * 1e6 / ticks as f64,
        percentile(tick_times.clone(), 0.95).as_secs_f64() * 1e6,
        percentile(tick_times, 1.0).as_secs_f64() * 1e6,
    );
    println!(
        "  painel redesenhado {panel_redraws}x, desenho médio {:>7.3} ms",
        if panel_redraws > 0 {
            panel_draw_total.as_secs_f64() * 1000.0 / panel_redraws as f64
        } else {
            0.0
        }
    );
    println!(
        "  IPC conectado ao fim: {} (sem socket: reconexão com backoff de 5 s, falha limpa)",
        shell.panel.ipc_connected
    );
    println!(
        "  janelas ao fim: {} (abriram 2, fecharam 2)",
        shell.windows.len()
    );
    println!(
        "  RSS: {rss_warm} KiB -> {rss_after_idle} KiB (delta {} KiB)",
        rss_after_idle as i64 - rss_warm as i64
    );

    // Fase B — grade aberta por 60 quadros (1 s).
    shell.open_overlay(OverlayKind::Grid);
    let t0 = Instant::now();
    for _ in 0..60 {
        let scene = shell.overlay_scene(&mut overlay);
        overlay.draw(&scene).unwrap();
    }
    let grid_ms = t0.elapsed().as_secs_f64() * 1000.0 / 60.0;
    println!("grade aberta (60 quadros, cena real do shell): {grid_ms:>7.3} ms/quadro");

    // Fase C — overview aberto por 60 quadros (1 s).
    shell.open_overlay(OverlayKind::Overview);
    let t0 = Instant::now();
    for _ in 0..60 {
        let scene = shell.overlay_scene(&mut overlay);
        overlay.draw(&scene).unwrap();
    }
    let overview_ms = t0.elapsed().as_secs_f64() * 1000.0 / 60.0;
    println!("overview aberto (60 quadros, cena real do shell): {overview_ms:>7.3} ms/quadro");

    let rss_end = rss_kib();
    println!();
    println!(
        "RSS total: {rss_start} KiB -> {rss_end} KiB (delta {} KiB, inclui fontes + catálogo + 3 framebuffers)",
        rss_end as i64 - rss_start as i64
    );
}
