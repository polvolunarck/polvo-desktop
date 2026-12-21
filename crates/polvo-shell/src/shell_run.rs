use std::os::fd::BorrowedFd;

use polvo_core::{Error, Result};
use polvo_renderer::{Renderer, Scene};
use polvo_renderer_gles::GlesRenderer;
use polvo_renderer_software::SoftwareRenderer;
use polvo_session::require_wayland;
use polvo_wayland::{Client, InputEvent, KeyboardMode, LayerConfig, LayerKind};

use crate::keys::{Key, KeyTranslator};
use crate::overview::OverviewHit;
use crate::panel::PanelHit;
use crate::shell::{OverlayKind, Shell, BTN_LEFT, BTN_RIGHT};

// ---------------------------------------------------------------------
// Borda Wayland: superfícies layer-shell + loop de eventos.
// ---------------------------------------------------------------------

/// Backend de uma superfície (GLES quando possível, software + shm
/// como fallback obrigatório).
enum SurfaceRenderer {
    Gles(Box<GlesRenderer>),
    Software(Box<SoftwareRenderer>),
}

impl SurfaceRenderer {
    fn as_renderer(&mut self) -> &mut dyn Renderer {
        match self {
            SurfaceRenderer::Gles(g) => &mut **g,
            SurfaceRenderer::Software(s) => &mut **s,
        }
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        self.as_renderer().resize(width, height)
    }

    fn set_scale_factor(&mut self, scale: f32) {
        self.as_renderer().set_scale_factor(scale)
    }
}

/// Uma superfície layer-shell com seu renderizador.
struct Surface {
    client: Client,
    renderer: SurfaceRenderer,
    width: u32,
    height: u32,
    scale: f32,
}

impl Surface {
    /// Conecta, cria a layer-surface e o renderizador (GLES
    /// primeiro; software + shm se o GLES falhar). `fallback_w/h`
    /// são usados quando o compositor não confirma tamanho.
    fn create(config: &LayerConfig, fallback_w: u32, fallback_h: u32) -> Result<Self> {
        let mut client = Client::connect()?;
        client.create_layer_surface(config)?;
        // Escala efetiva (Fase 7): fracionária preferida do
        // compositor quando o caminho fracionário está ativo,
        // senão a inteira da primeira saída, senão 1.0.
        let scale = client.effective_scale();
        let outputs = client.outputs();
        let (lw, lh) = client.layer_size().unwrap_or((0, 0));
        let logical_w = if lw > 0 {
            lw
        } else {
            outputs.first().map(|o| o.width).unwrap_or(fallback_w)
        };
        let logical_h = if lh > 0 {
            lh
        } else if config.height > 0 {
            config.height
        } else {
            outputs.first().map(|o| o.height).unwrap_or(fallback_h)
        };
        let width = ((logical_w as f32) * scale).round() as u32;
        let height = ((logical_h as f32) * scale).round() as u32;
        let width = width.max(1);
        let height = height.max(1);
        let renderer = make_renderer(&client, width, height, scale);
        Ok(Self {
            client,
            renderer,
            width,
            height,
            scale,
        })
    }

    /// Configuração do overlay (tela cheia, teclado exclusivo).
    fn overlay_config() -> LayerConfig {
        LayerConfig {
            namespace: "polvo-overlay".to_string(),
            layer: LayerKind::Overlay,
            anchor_top: true,
            anchor_bottom: true,
            anchor_left: true,
            anchor_right: true,
            width: 0,
            height: 0,
            exclusive_zone: -1,
            keyboard: KeyboardMode::Exclusive,
        }
    }

    /// Desenha a cena e apresenta (swap GLES ou shm).
    fn draw(&mut self, scene: &Scene) -> Result<()> {
        match &mut self.renderer {
            SurfaceRenderer::Gles(g) => {
                g.draw(scene)?;
                g.present()?;
            }
            SurfaceRenderer::Software(s) => {
                s.draw(scene)?;
                let (w, h) = s.size();
                let pixels = s.pixels();
                self.client.present_shm(w, h, pixels)?;
            }
        }
        Ok(())
    }

    /// Redimensiona o renderizador se o compositor mudou o tamanho
    /// da superfície (`configure`) ou a escala dela (ex.: a
    /// superfície mudou de saída, ou o `preferred_scale`
    /// fracionário chegou depois da criação). Retorna `true` se
    /// mudou (tamanho ou escala) — o chamador redesenha.
    fn resize_if_needed(&mut self) -> Result<bool> {
        let Some((lw, lh)) = self.client.layer_size() else {
            return Ok(false);
        };
        if lw == 0 || lh == 0 {
            return Ok(false);
        }
        // Escala pode mudar sem o tamanho lógico mudar (Fase 7).
        let scale = self.client.effective_scale();
        let scale_changed = (scale - self.scale).abs() > f32::EPSILON;
        if scale_changed {
            self.renderer.set_scale_factor(scale);
            self.scale = scale;
        }
        let w = ((lw as f32) * self.scale).round() as u32;
        let h = ((lh as f32) * self.scale).round() as u32;
        if (w, h) == (self.width, self.height) {
            return Ok(scale_changed);
        }
        self.renderer.resize(w, h)?;
        self.width = w;
        self.height = h;
        Ok(true)
    }

    fn dispatch(&mut self) -> Result<()> {
        self.client.dispatch_pending()?;
        Ok(())
    }

    fn take_input(&mut self) -> Vec<InputEvent> {
        self.client.take_input_events()
    }

    fn closed(&self) -> bool {
        self.client.layer_closed()
    }

    fn close(mut self) {
        self.client.close_layer_surface();
    }
}

/// Tenta GLES na superfície Wayland; sem EGL/GPU/ponteiros, usa o
/// software (fallback obrigatório do projeto).
fn make_renderer(client: &Client, width: u32, height: u32, scale: f32) -> SurfaceRenderer {
    let display = client.raw_display_ptr();
    if !display.is_null() {
        if let Some(surface) = client.raw_surface_ptr() {
            if !surface.is_null() {
                match unsafe {
                    GlesRenderer::new_from_wayland(display, surface, width, height, scale)
                } {
                    Ok(g) => {
                        log::info!("renderizador GLES2 na superfície Wayland");
                        return SurfaceRenderer::Gles(Box::new(g));
                    }
                    Err(e) => {
                        log::warn!("GLES indisponível ({e}); usando software");
                    }
                }
            }
        }
    }
    let mut software = SoftwareRenderer::new(width, height)
        .expect("Surface::create só chama com dimensões válidas");
    software.set_scale_factor(scale);
    log::info!("renderizador por software ({width}x{height}, escala {scale})");
    SurfaceRenderer::Software(Box::new(software))
}

/// Ponto de entrada do shell (Fase 4, loop por poll na Fase 5).
pub fn run() -> Result<()> {
    require_wayland()?;
    let mut shell = Shell::new()?;
    // Compositor próprio (ADR 0050): com o socket IPC dele
    // no ambiente, o shell fala com ele (overview/painel/
    // dock com o estado real); senão, Niri (1ª geração).
    if polvo_ipc::polvo_available() {
        shell.set_window_manager(Box::new(polvo_ipc::IpcClient::polvo()));
        log::info!("shell sobre o compositor próprio (IPC)");
    }
    shell.connect_niri();
    shell.start_system_watcher();
    shell.start_notification_server();

    let panel_cfg = {
        let mut cfg = LayerConfig::panel("polvo-panel");
        cfg.height = shell.config.panel_height;
        cfg.exclusive_zone = shell.config.panel_height as i32;
        cfg
    };
    let mut panel = Surface::create(&panel_cfg, 1920, shell.config.panel_height)?;
    let (out_w, out_h) = panel
        .client
        .outputs()
        .first()
        .map(|o| (o.width.max(1), o.height.max(1)))
        .unwrap_or((1920, 1080));
    shell.resize_outputs(out_w, out_h);

    // Dock flutuante na camada Top: sempre acima das janelas
    // (na Bottom ele ficava atrás de snap/maximizada — defeito
    // da prova na VM). Sem zona exclusiva: flutua sobre a área
    // útil, como no mockup; a região de entrada é só a pílula.
    let dock_h = crate::dock::dock_surface_height();
    let dock_cfg = LayerConfig {
        namespace: "polvo-dock".to_string(),
        layer: LayerKind::Top,
        anchor_top: false,
        anchor_bottom: true,
        anchor_left: true,
        anchor_right: true,
        width: 0,
        height: dock_h,
        exclusive_zone: 0,
        keyboard: KeyboardMode::None,
    };
    let mut dock = Surface::create(&dock_cfg, out_w, dock_h)?;
    let mut overlay: Option<(OverlayKind, Surface)> = None;
    let mut banner: Option<Surface> = None;
    let mut overlay_button_down = false;
    let mut keys = KeyTranslator::new();
    let mut panel_pos = (0.0f64, 0.0f64);
    let mut dock_pos = (0.0f64, 0.0f64);
    let mut overlay_pos = (0.0f64, 0.0f64);

    log::info!(
        "Polvo Desktop {} — painel {}x{} + dock, saída {}x{}",
        polvo_core::VERSION,
        out_w,
        shell.config.panel_height,
        out_w,
        out_h
    );

    loop {
        // --- Preparar a leitura dos sockets Wayland ANTES do
        // poll (obrigatório: o guard sincroniza com o dispatch;
        // ver ADR 0010). Guard `None` = há eventos enfileirados
        // — aí não se bloqueia no poll.
        let panel_guard = panel.client.prepare_read();
        let dock_guard = dock.client.prepare_read();
        let overlay_guard = overlay
            .as_ref()
            .map(|(_, surface)| surface.client.prepare_read());
        let mut timeout_ms: i32 = 1000; // no máximo 1 s (relógio do painel)
        if panel_guard.is_none()
            || dock_guard.is_none()
            || overlay_guard.as_ref().is_some_and(|g| g.is_none())
        {
            timeout_ms = 0;
        }
        // --- Poll dos fds: sockets Wayland + self-pipe do watcher.
        let mut fds = vec![
            pollfd(panel.client.poll_fd()),
            pollfd(dock.client.poll_fd()),
        ];
        if let Some((_, surface)) = overlay.as_ref() {
            fds.push(pollfd(surface.client.poll_fd()));
        }
        if let Some(surface) = banner.as_ref() {
            fds.push(pollfd(surface.client.poll_fd()));
        }
        if let Some(fd) = shell.watcher_wake_fd() {
            fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        }
        // IPC do compositor: acordar na hora do evento (o
        // toque em Super abre o overview sem esperar 1 s).
        if let Some(fd) = shell.ipc_poll_fd() {
            fds.push(libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            });
        }
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                log::warn!("poll falhou ({err}); seguindo sem bloquear");
            }
        }
        // --- Ler os sockets (o guard é consumido aqui).
        if let Some(guard) = panel_guard {
            if let Err(e) = Client::read_events(guard) {
                return Err(Error::Wayland(format!(
                    "compositor fechou a conexão do painel ({e})"
                )));
            }
        }
        if let Some(guard) = dock_guard {
            if let Err(e) = Client::read_events(guard) {
                return Err(Error::Wayland(format!(
                    "compositor fechou a conexão do dock ({e})"
                )));
            }
        }
        let overlay_guard = overlay_guard.flatten();
        if overlay.is_some() {
            if let Some(guard) = overlay_guard {
                if let Err(e) = Client::read_events(guard) {
                    log::warn!("compositor fechou a conexão do overlay ({e})");
                    shell.close_overlay();
                }
            }
        }
        // --- Keymap do compositor (uma vez por teclado).
        drain_keymap(&mut panel.client, &mut keys);
        drain_keymap(&mut dock.client, &mut keys);
        if let Some((_, surface)) = overlay.as_mut() {
            drain_keymap(&mut surface.client, &mut keys);
        }
        // --- Eventos do watcher D-Bus (rede/Bluetooth/energia).
        if shell.drain_system_events() {
            shell.refresh_system();
        }
        // --- Painel: dispatch + entrada.
        if panel.dispatch().is_err() {
            return Err(Error::Wayland(
                "compositor fechou a conexão do painel".to_string(),
            ));
        }
        for event in panel.take_input() {
            match event {
                InputEvent::PointerEnter { x, y } | InputEvent::PointerMotion { x, y } => {
                    panel_pos = (x, y);
                }
                InputEvent::PointerButton { button, pressed } if pressed && button == BTN_LEFT => {
                    let hit = shell.panel.hit_test(
                        panel_pos.0 as i32,
                        panel_pos.1 as i32,
                        panel.renderer.as_renderer(),
                    );
                    let toggle = |shell: &mut Shell, kind: OverlayKind| {
                        if shell.overlay == Some(kind) {
                            shell.close_overlay();
                        } else {
                            shell.open_overlay(kind);
                        }
                    };
                    match hit {
                        PanelHit::Activities => toggle(&mut shell, OverlayKind::Overview),
                        PanelHit::QuickSettings => toggle(&mut shell, OverlayKind::QuickSettings),
                        PanelHit::DateMenu => toggle(&mut shell, OverlayKind::DateMenu),
                        PanelHit::None => {}
                    }
                }
                _ => {}
            }
        }
        // --- Dock: dispatch + entrada.
        if dock.dispatch().is_err() {
            return Err(Error::Wayland(
                "compositor fechou a conexão do dock".to_string(),
            ));
        }
        for event in dock.take_input() {
            match event {
                InputEvent::PointerEnter { x, y } | InputEvent::PointerMotion { x, y } => {
                    dock_pos = (x, y);
                }
                InputEvent::PointerButton { button, pressed } if pressed => {
                    let idx = shell.dock.hit_test(dock_pos.0 as i32, dock_pos.1 as i32);
                    if button == BTN_LEFT {
                        if let Some(i) = idx {
                            handle_dock_click(&mut shell, i);
                        }
                    } else if button == BTN_RIGHT {
                        if let Some(i) = idx {
                            let id = shell.dock.items[i].desktop_id.clone();
                            if !id.is_empty() {
                                shell.toggle_favorite(&id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // --- Overlay: dispatch + entrada.
        if let Some((kind, surface)) = overlay.as_mut() {
            if surface.dispatch().is_err() {
                log::warn!("compositor fechou a conexão do overlay");
                shell.close_overlay();
            } else {
                for event in surface.take_input() {
                    match event {
                        InputEvent::PointerEnter { x, y } | InputEvent::PointerMotion { x, y } => {
                            overlay_pos = (x, y);
                            // Arrastar slider das configurações
                            // rápidas: prévia local, valor real
                            // ao soltar.
                            if overlay_button_down && *kind == OverlayKind::QuickSettings {
                                match shell.quick_settings_hit(x as i32, y as i32) {
                                    Some(crate::quick_settings::QuickAction::SetVolume(f)) => {
                                        shell.preview_volume(f);
                                    }
                                    Some(crate::quick_settings::QuickAction::SetBrightness(f)) => {
                                        shell.preview_brightness(f);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        InputEvent::KeyboardModifiers {
                            depressed,
                            latched,
                            locked,
                            group,
                        } => {
                            keys.update_modifiers(depressed, latched, locked, group);
                        }
                        InputEvent::PointerButton { button, pressed } if button == BTN_LEFT => {
                            overlay_button_down = pressed;
                            if pressed {
                                handle_overlay_click(
                                    &mut shell,
                                    *kind,
                                    overlay_pos.0 as i32,
                                    overlay_pos.1 as i32,
                                    surface.renderer.as_renderer(),
                                );
                            } else if *kind == OverlayKind::QuickSettings {
                                // Soltou o slider: aplica o valor real.
                                match shell
                                    .quick_settings_hit(overlay_pos.0 as i32, overlay_pos.1 as i32)
                                {
                                    Some(a @ crate::quick_settings::QuickAction::SetVolume(_))
                                    | Some(
                                        a @ crate::quick_settings::QuickAction::SetBrightness(_),
                                    ) => shell.apply_quick_action(a),
                                    _ => {}
                                }
                            }
                        }
                        InputEvent::Key {
                            key, pressed: true, ..
                        } => {
                            if let Some(k) = keys.feed(key, true) {
                                handle_overlay_key(&mut shell, *kind, k);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        // --- Lógica do shell (IPC, relógio, indicadores, catálogo).
        let dirty = shell.tick();
        // --- Trava pedida (botão Bloquear): standalone sobre
        // o Niri, quem trava de verdade é o swaylock
        // (ext-session-lock + PAM, fundo preto). Sem ele, o
        // erro aparece — nada de overlay falso (ADR 0052).
        if shell.take_lock_request() {
            match std::process::Command::new("swaylock")
                .args(["-c", "000000"])
                .spawn()
            {
                Ok(_) => log::info!("tela travada (swaylock)"),
                Err(e) => {
                    log::warn!("swaylock não lançou ({e})");
                    shell.lock_failed(&format!("swaylock indisponível: {e}"));
                }
            }
        }
        // --- Abrir/fechar overlay.
        if let Some(kind) = shell.take_overlay_request() {
            if overlay.as_ref().map(|(k, _)| *k) != Some(kind) {
                if let Some((_, old)) = overlay.take() {
                    old.close();
                }
                match Surface::create(&Surface::overlay_config(), out_w, out_h) {
                    Ok(surface) => {
                        overlay = Some((kind, surface));
                    }
                    Err(e) => {
                        log::error!("não criou o overlay ({e})");
                        shell.close_overlay();
                    }
                }
            }
        }
        if shell.take_overlay_close() {
            if let Some((_, old)) = overlay.take() {
                old.close();
            }
        }
        // --- Redesenho.
        if dirty.panel || panel.resize_if_needed().unwrap_or(false) {
            let scene = shell.panel_scene(panel.renderer.as_renderer());
            if let Err(e) = panel.draw(&scene) {
                log::warn!("não desenhou o painel ({e})");
            }
        }
        if dirty.dock || dock.resize_if_needed().unwrap_or(false) {
            // Região de entrada só na pílula: o resto da faixa
            // transparente não rouba clique da janela embaixo.
            let pill = shell.dock.pill_rect();
            dock.client.set_input_region(Some((
                pill.x,
                pill.y,
                pill.width as i32,
                pill.height as i32,
            )));
            let scene = shell.dock_scene(dock.renderer.as_renderer());
            if let Err(e) = dock.draw(&scene) {
                log::warn!("não desenhou o dock ({e})");
            }
        }
        if let Some((kind, surface)) = overlay.as_mut() {
            let resized = surface.resize_if_needed().unwrap_or(false);
            if dirty.overlay || resized {
                if resized {
                    if let Some((w, h)) = surface.client.layer_size() {
                        if w > 0 && h > 0 {
                            shell.resize_outputs(w, h);
                        }
                    }
                }
                let scene = shell.overlay_scene(surface.renderer.as_renderer());
                if let Err(e) = surface.draw(&scene) {
                    log::warn!("não desenhou o overlay {kind:?} ({e})");
                }
            }
            if surface.closed() {
                log::info!("overlay fechado pelo compositor");
                shell.close_overlay();
                if let Some((_, old)) = overlay.take() {
                    old.close();
                }
            }
        }
        // --- Banner de notificação (superfície própria no
        // topo, sem entrada: clique passa para baixo).
        if shell.banner_visible() && banner.is_none() {
            let cfg = LayerConfig {
                namespace: "polvo-banner".to_string(),
                layer: LayerKind::Overlay,
                anchor_top: true,
                anchor_bottom: false,
                anchor_left: false,
                anchor_right: false,
                width: 420,
                height: 76,
                exclusive_zone: -1,
                keyboard: KeyboardMode::None,
            };
            match Surface::create(&cfg, 420, 76) {
                Ok(mut surface) => {
                    surface.client.set_input_region(Some((0, 0, 0, 0)));
                    banner = Some(surface);
                }
                Err(e) => log::warn!("não criou o banner ({e})"),
            }
        }
        if let Some(surface) = banner.as_mut() {
            let _ = surface.dispatch();
            let _ = surface.take_input();
            if dirty.banner || surface.resize_if_needed().unwrap_or(false) {
                let scene = shell.banner_scene(surface.renderer.as_renderer());
                if let Err(e) = surface.draw(&scene) {
                    log::warn!("não desenhou o banner ({e})");
                }
            }
            if surface.closed() || !shell.banner_visible() {
                if let Some(old) = banner.take() {
                    old.close();
                }
            }
        }
        // --- Superfícies principais fechadas = fim do shell.
        if panel.closed() {
            return Err(Error::Wayland("painel fechado pelo compositor".to_string()));
        }
        if dock.closed() {
            return Err(Error::Wayland("dock fechado pelo compositor".to_string()));
        }
    }
}

/// Um `pollfd` de leitura para o `poll()` do loop principal.
fn pollfd(fd: BorrowedFd<'_>) -> libc::pollfd {
    use std::os::fd::AsRawFd;
    libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    }
}

/// Consome o keymap enviado pelo compositor numa superfície e o
/// instala no tradutor (uma vez por teclado, na prática).
fn drain_keymap(client: &mut Client, keys: &mut KeyTranslator) {
    if let Some(keymap) = client.take_keymap() {
        if keys.set_keymap(&keymap) {
            log::info!("keymap do compositor instalado");
        } else {
            log::warn!("keymap do compositor inválido; usando tabela US");
        }
    }
}

/// Clique esquerdo num item do dock.
fn handle_dock_click(shell: &mut Shell, index: usize) {
    let item = match shell.dock.items.get(index) {
        Some(item) => item.clone(),
        None => return,
    };
    if item.is_launcher {
        shell.open_overlay(OverlayKind::Grid);
        return;
    }
    if item.running {
        // Foca a primeira janela; se já focada e há mais de uma,
        // foca a próxima (ciclo).
        let target = if item.focused && item.window_ids.len() > 1 {
            let pos = item
                .window_ids
                .iter()
                .position(|&id| Some(id) == shell.focused_window_id)
                .unwrap_or(0);
            item.window_ids[(pos + 1) % item.window_ids.len()]
        } else {
            item.window_ids[0]
        };
        if let Err(e) = shell.focus_window(target) {
            log::warn!("não focou a janela {target} ({e})");
        }
        return;
    }
    if !item.desktop_id.is_empty() {
        if let Some(entry) = shell.catalog.get(&item.desktop_id).cloned() {
            if let Err(e) = shell.launch_app(&entry) {
                log::warn!("não lançou {} ({e})", entry.id);
            }
        }
    }
}

/// Clique esquerdo no overlay aberto.
fn handle_overlay_click(
    shell: &mut Shell,
    kind: OverlayKind,
    x: i32,
    y: i32,
    renderer: &mut dyn Renderer,
) {
    match kind {
        OverlayKind::Overview => {
            match shell.overview.hit_test(x, y) {
                OverviewHit::Workspace(i) => {
                    // Troca de workspace e o overview FICA
                    // aberto mostrando o estado novo (Esc ou
                    // clique numa janela fecha — ADR 0050).
                    let idx = shell.overview.workspaces.get(i).map(|w| w.idx);
                    if let Some(idx) = idx {
                        if let Err(e) = shell.focus_workspace(idx) {
                            log::warn!("não focou o workspace {idx} ({e})");
                        }
                    }
                    shell.request_overlay_redraw();
                }
                OverviewHit::Window(i) => {
                    let id = shell.overview.filtered_windows().get(i).map(|w| w.id);
                    if let Some(id) = id {
                        if let Err(e) = shell.focus_window(id) {
                            log::warn!("não focou a janela {id} ({e})");
                        }
                    }
                    shell.close_overlay();
                }
                OverviewHit::SearchField => {
                    // A busca da overview abre o lançador
                    // (apps + arquivos recentes); digitar com
                    // a overview aberta segue filtrando janelas.
                    shell.open_overlay(OverlayKind::Runner);
                }
                OverviewHit::None => {
                    shell.close_overlay();
                }
            }
        }
        OverlayKind::Grid => {
            if let Some(page) = shell.grid.hit_page(x, y) {
                shell.grid.set_page(page);
                shell.request_overlay_redraw();
            } else if let Some(i) = shell.grid.hit_test(x, y) {
                let entry = shell.grid.results.get(i).map(|r| r.entry.clone());
                if let Some(entry) = entry {
                    if let Err(e) = shell.launch_app(&entry) {
                        log::warn!("não lançou {} ({e})", entry.id);
                    }
                    shell.close_overlay();
                }
            } else if shell.grid.search_rect().contains(x, y) {
                shell.request_overlay_redraw();
            } else if let Some(i) = dock_replica_hit(shell, x, y) {
                // Dock visível na grade: clique funciona
                // (launcher fecha a grade).
                if shell.dock.items.get(i).is_some_and(|it| it.is_launcher) {
                    shell.close_overlay();
                } else {
                    handle_dock_click(shell, i);
                    shell.close_overlay();
                }
            } else {
                shell.close_overlay();
            }
        }
        OverlayKind::QuickSettings => match shell.quick_settings_hit(x, y) {
            Some(action) => shell.apply_quick_action(action),
            None => {
                if !shell.quick_settings_contains(x, y) {
                    shell.close_overlay();
                }
            }
        },
        OverlayKind::DateMenu => {
            let hit = shell.date_menu_hit(x, y, renderer);
            if hit == crate::date_menu::DateMenuHit::None {
                if !shell.date_menu_contains(x, y) {
                    shell.close_overlay();
                }
            } else {
                shell.apply_date_menu_hit(hit);
            }
        }
        OverlayKind::Runner => {
            let (w, h) = (shell.overview.width, shell.overview.height);
            if let Some(i) = shell.runner.hit_test(x, y, w, h) {
                shell.runner.selected = i;
                shell.runner_activate();
            } else if !shell.runner.card_rect(w, h).contains(x, y) {
                shell.close_overlay();
            }
        }
        OverlayKind::About => {
            shell.close_overlay();
        }
    }
}

/// Item do dock réplica (grade/overview) em coordenadas de
/// tela cheia, se houver.
fn dock_replica_hit(shell: &Shell, x: i32, y: i32) -> Option<usize> {
    let dy = shell.grid.height as i32 - shell.dock.height as i32;
    shell.dock.hit_test(x, y - dy)
}

/// Tecla no overlay aberto (teclado exclusivo).
fn handle_overlay_key(shell: &mut Shell, kind: OverlayKind, key: Key) {
    match key {
        Key::Escape => shell.close_overlay(),
        Key::Enter => match kind {
            OverlayKind::Overview => {
                if let Some(win) = shell.overview.selected_window() {
                    let id = win.id;
                    if let Err(e) = shell.focus_window(id) {
                        log::warn!("não focou a janela {id} ({e})");
                    }
                    shell.close_overlay();
                }
            }
            OverlayKind::Grid => {
                if let Some(entry) = shell.grid.selected().map(|r| r.entry.clone()) {
                    if let Err(e) = shell.launch_app(&entry) {
                        log::warn!("não lançou {} ({e})", entry.id);
                    }
                    shell.close_overlay();
                }
            }
            OverlayKind::Runner => shell.runner_activate(),
            OverlayKind::QuickSettings | OverlayKind::DateMenu | OverlayKind::About => {
                shell.close_overlay()
            }
        },
        Key::Up => {
            shell.overview.move_selection_by_column(-1);
            shell.grid.move_selection_by_row(-1);
            shell.runner.move_selection(-1);
            shell.request_overlay_redraw();
        }
        Key::Down => {
            shell.overview.move_selection_by_column(1);
            shell.grid.move_selection_by_row(1);
            shell.runner.move_selection(1);
            shell.request_overlay_redraw();
        }
        Key::Left => {
            shell.overview.move_selection(-1);
            shell.grid.move_selection(-1);
            if kind == OverlayKind::DateMenu {
                shell.date_menu.prev_month();
            }
            shell.request_overlay_redraw();
        }
        Key::Right => {
            shell.overview.move_selection(1);
            shell.grid.move_selection(1);
            if kind == OverlayKind::DateMenu {
                shell.date_menu.next_month();
            }
            shell.request_overlay_redraw();
        }
        Key::PageUp => {
            if kind == OverlayKind::Grid {
                let page = shell.grid.page.saturating_sub(1);
                shell.grid.set_page(page);
            }
            shell.request_overlay_redraw();
        }
        Key::PageDown => {
            if kind == OverlayKind::Grid {
                let page = shell.grid.page + 1;
                shell.grid.set_page(page);
            }
            shell.request_overlay_redraw();
        }
        Key::Backspace => {
            match kind {
                OverlayKind::Overview => {
                    shell.overview.query.pop();
                    shell.overview.selected = 0;
                }
                OverlayKind::Grid => {
                    shell.grid.query.pop();
                    shell.grid.rebuild(&shell.catalog, &shell.config.favorites);
                }
                OverlayKind::Runner => {
                    shell.runner.query.pop();
                    let recents = shell.recents.clone();
                    shell.runner.rebuild(&shell.catalog, &recents);
                }
                _ => {}
            }
            shell.request_overlay_redraw();
        }
        Key::Delete => {
            if kind == OverlayKind::Overview {
                if let Some(win) = shell.overview.selected_window() {
                    let id = win.id;
                    if let Err(e) = shell.close_window(id) {
                        log::warn!("não fechou a janela {id} ({e})");
                    }
                }
            }
        }
        Key::Char(c) => {
            match kind {
                OverlayKind::Overview => {
                    shell.overview.query.push(c);
                    shell.overview.selected = 0;
                }
                OverlayKind::Grid => {
                    shell.grid.query.push(c);
                    shell.grid.rebuild(&shell.catalog, &shell.config.favorites);
                }
                OverlayKind::Runner => {
                    shell.runner.query.push(c);
                    let recents = shell.recents.clone();
                    shell.runner.rebuild(&shell.catalog, &recents);
                }
                _ => {}
            }
            shell.request_overlay_redraw();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_settings::QuickAction;
    use crate::theme::Theme;
    use polvo_ipc::{Event as IpcEvent, Window, Workspace};

    /// Um único lock para os testes que tocam o ambiente (Fase 10:
    /// havia dois `static ENV_LOCK` separados — um por teste — que
    /// NÃO se excluem mutuamente, e o teste sem Niri podia roubar
    /// a conexão do servidor falso do teste da Fase 8, que então
    /// falhava de forma intermitente).
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn window(id: u64, app_id: &str, ws: u64, focused: bool) -> Window {
        Window {
            id,
            title: Some(format!("Janela {id}")),
            app_id: Some(app_id.to_string()),
            pid: None,
            workspace_id: Some(ws),
            is_focused: focused,
            is_floating: false,
            is_minimized: false,
        }
    }

    fn workspace(id: u64, idx: u8, focused: bool) -> Workspace {
        Workspace {
            id,
            idx,
            name: None,
            output: Some("HDMI-A-1".to_string()),
            is_active: focused,
            is_focused: focused,
            active_window_id: None,
        }
    }

    #[test]
    fn system_snapshots_stay_unavailable_without_services() {
        let mut shell = Shell::new().unwrap();
        shell.start_system_watcher();
        assert!(!shell.drain_system_events());
        shell.refresh_system();
        assert!(!shell.network.available);
        assert!(!shell.bluetooth.available);
        assert!(!shell.power.available);
        assert_eq!(shell.audio.backend, polvo_system::audio::AudioBackend::None);
    }

    /// Gerenciador de janelas falso (Fase 10, ADR 0019): registra
    /// as ações que o `Shell` envia e devolve eventos enfileirados.
    /// Prova que o shell fala o trait, não o Niri — a ação chega
    /// ao backend instalado, nunca ao socket.
    struct FakeWindowManager {
        connected: bool,
        actions: std::sync::Arc<std::sync::Mutex<Vec<polvo_ipc::Action>>>,
        queued: Vec<IpcEvent>,
    }

    impl polvo_ipc::WindowManager for FakeWindowManager {
        fn backend_name(&self) -> &'static str {
            "fake"
        }

        fn connect_event_stream(&mut self) -> polvo_core::Result<()> {
            self.connected = true;
            Ok(())
        }

        fn is_connected(&self) -> bool {
            self.connected
        }

        fn poll_events(&mut self) -> polvo_core::Result<Vec<IpcEvent>> {
            Ok(std::mem::take(&mut self.queued))
        }

        fn reconnect(&mut self) -> polvo_core::Result<()> {
            self.connected = true;
            Ok(())
        }

        fn send_action(&mut self, action: &polvo_ipc::Action) -> polvo_core::Result<()> {
            self.actions.lock().unwrap().push(action.clone());
            Ok(())
        }
    }

    #[test]
    fn shell_routes_actions_through_installed_window_manager() {
        let mut shell = Shell::new().unwrap();
        assert_eq!(shell.window_manager_name(), "niri");
        // Sem Niri aqui, a ação falharia no socket; com o falso,
        // ela é registrada — e o evento enfileirado chega via `tick`.
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let fake = FakeWindowManager {
            connected: false,
            actions: seen.clone(),
            queued: vec![IpcEvent::WindowClosed { id: 7 }],
        };
        shell.set_window_manager(Box::new(fake));
        assert_eq!(shell.window_manager_name(), "fake");
        shell.connect_niri();
        assert!(shell.niri_connected());
        shell.focus_window(5).unwrap();
        shell.close_window(6).unwrap();
        shell.focus_workspace(2).unwrap();
        shell.move_window_to_workspace(5, 1).unwrap();
        let actions = seen.lock().unwrap();
        assert_eq!(actions.len(), 4);
        assert!(matches!(
            actions[0],
            polvo_ipc::Action::FocusWindow { id: 5 }
        ));
        assert!(matches!(
            actions[1],
            polvo_ipc::Action::CloseWindow { id: Some(6) }
        ));
        assert!(matches!(
            actions[2],
            polvo_ipc::Action::FocusWorkspace {
                reference: polvo_ipc::WorkspaceReference::Index(2)
            }
        ));
        assert!(matches!(
            actions[3],
            polvo_ipc::Action::MoveWindowToWorkspace {
                window_id: Some(5),
                reference: polvo_ipc::WorkspaceReference::Index(1)
            }
        ));
        drop(actions);
        // O `tick` drena o evento enfileirado sem derrubar a
        // conexão do falso (o evento é só um fechamento de
        // janela inexistente — sem efeito no estado).
        shell.tick();
        assert!(shell.niri_connected());
    }

    /// O mecanismo de poll do loop principal: acorda com escrita
    /// no pipe e expira com timeout sem escrita. Não prova o
    /// socket Wayland (sem sessão aqui) — prova o `poll()` em si,
    /// o self-pipe do watcher e o timeout de 1 s do relógio.
    #[test]
    fn poll_wakes_on_pipe_write() {
        let mut fds = [0; 2];
        assert_eq!(
            unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) },
            0
        );
        let (read_fd, write_fd) = (fds[0], fds[1]);
        // Sem escrita: poll expira (timeout 50 ms, sem bloquear o teste).
        let mut pfd = libc::pollfd {
            fd: read_fd,
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut pfd, 1, 50) }, 0);
        assert_eq!(pfd.revents, 0);
        // Com escrita: poll acorda com POLLIN.
        let byte = b"x";
        assert_eq!(unsafe { libc::write(write_fd, byte.as_ptr().cast(), 1) }, 1);
        assert_eq!(unsafe { libc::poll(&mut pfd, 1, 50) }, 1);
        assert_ne!(pfd.revents & libc::POLLIN, 0);
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        // O watcher expõe um wake fd mesmo sem barramento.
        let mut shell = Shell::new().unwrap();
        shell.start_system_watcher();
        assert!(shell.watcher_wake_fd().is_some());
    }

    #[test]
    fn shell_applies_ipc_events() {
        let mut shell = Shell::new().unwrap();
        shell.apply_event(IpcEvent::WorkspacesChanged {
            workspaces: vec![workspace(1, 1, true), workspace(2, 2, false)],
        });
        shell.apply_event(IpcEvent::WindowsChanged {
            windows: vec![window(1, "foot", 1, true), window(2, "foot", 1, false)],
        });
        assert_eq!(shell.workspaces.len(), 2);
        assert_eq!(shell.windows.len(), 2);
        assert_eq!(shell.focused_window_id, Some(1));
        assert_eq!(shell.panel.workspace_count, 2);
        assert_eq!(shell.panel.workspace_active, 0);
        assert_eq!(shell.overview.windows.len(), 2);
        // Dock agrupa as duas janelas do foot num item.
        let foot = shell
            .dock
            .items
            .iter()
            .find(|i| i.app_id == "foot")
            .unwrap();
        assert_eq!(foot.window_ids, vec![1, 2]);
    }

    #[test]
    fn shell_handles_window_open_close_focus() {
        let mut shell = Shell::new().unwrap();
        shell.apply_event(IpcEvent::WindowOpenedOrChanged {
            window: window(5, "foot", 1, false),
        });
        assert_eq!(shell.windows.len(), 1);
        shell.apply_event(IpcEvent::WindowOpenedOrChanged {
            window: window(5, "foot", 1, true),
        });
        assert_eq!(shell.windows.len(), 1); // atualizou, não duplicou
        assert_eq!(shell.focused_window_id, Some(5));
        shell.apply_event(IpcEvent::WindowFocusChanged { id: None });
        assert_eq!(shell.focused_window_id, None);

        shell.apply_event(IpcEvent::WindowClosed { id: 5 });
        assert!(shell.windows.is_empty());
    }

    #[test]
    fn shell_handles_workspace_activation() {
        let mut shell = Shell::new().unwrap();
        shell.apply_event(IpcEvent::WorkspacesChanged {
            workspaces: vec![workspace(1, 1, true), workspace(2, 2, false)],
        });
        shell.apply_event(IpcEvent::WorkspaceActivated {
            id: 2,
            focused: true,
        });
        let ws2 = shell.workspaces.iter().find(|w| w.id == 2).unwrap();
        assert!(ws2.is_focused);
        let ws1 = shell.workspaces.iter().find(|w| w.id == 1).unwrap();
        assert!(!ws1.is_focused);
    }

    #[test]
    fn shell_tick_without_niri_is_stable() {
        // Sem NIRI_SOCKET (removido sob o lock — o teste da Fase 8
        // pode tê-lo definido em paralelo), o tick tenta reconectar
        // e falha sem pânico.
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("NIRI_SOCKET");
        let mut shell = Shell::new().unwrap();
        let dirty = shell.tick();
        let _ = dirty;
        let dirty2 = shell.tick();
        let _ = dirty2;
    }

    #[test]
    fn shell_tick_marks_ipc_dead_when_server_drops() {
        // Fase 8: servidor Niri falso num socket Unix real. O shell
        // conecta, recebe o estado (WindowsChanged), o servidor
        // fecha junto com o último evento — o tick aplica o evento
        // e mesmo assim marca o IPC como caído (o `poll_events`
        // devolve os eventos e o estado Failed; sem a checagem no
        // tick, o painel seguiria "conectado" para sempre).
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::time::Duration;

        let _guard = ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("polvo-shell-ipc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("niri.sock");
        let listener = UnixListener::bind(&path).unwrap();
        std::env::set_var("NIRI_SOCKET", &path);

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "\"EventStream\"");
            stream.write_all(b"{\"Ok\":\"Handled\"}\n").unwrap();
            stream
                .write_all(
                    b"{\"WindowsChanged\":{\"windows\":[{\"id\":5,\"title\":\"Terminal\",\"app_id\":\"foot\",\"pid\":123,\"workspace_id\":1,\"is_focused\":true,\"is_floating\":false}]}}\n",
                )
                .unwrap();
            stream.flush().unwrap();
            // Fecha logo em seguida: o evento e o EOF chegam juntos.
            std::thread::sleep(Duration::from_millis(200));
            drop(stream);
        });

        let mut shell = Shell::new().unwrap();
        shell.connect_niri();
        assert!(shell.panel.ipc_connected);
        // Drena até o evento chegar (ou o servidor cair).
        for _ in 0..50 {
            let _ = shell.tick();
            if !shell.windows.is_empty() || !shell.panel.ipc_connected {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(shell.windows.len(), 1, "o evento chegou ao shell");
        assert_eq!(shell.windows[0].id, 5);
        // Depois do EOF, o tick marca o IPC como caído.
        for _ in 0..50 {
            let _ = shell.tick();
            if !shell.panel.ipc_connected {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !shell.panel.ipc_connected,
            "o painel devia mostrar IPC caído após o EOF"
        );
        assert!(!shell.niri_connected());
        server.join().unwrap();
        std::env::remove_var("NIRI_SOCKET");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlay_open_close_requests() {
        let mut shell = Shell::new().unwrap();
        assert!(shell.overlay.is_none());
        shell.open_overlay(OverlayKind::Grid);
        assert_eq!(shell.overlay, Some(OverlayKind::Grid));
        assert_eq!(shell.take_overlay_request(), Some(OverlayKind::Grid));
        assert!(shell.take_overlay_request().is_none());
        shell.close_overlay();
        assert!(shell.overlay.is_none());
        assert!(shell.take_overlay_close());
        assert!(!shell.take_overlay_close());
    }

    #[test]
    fn overview_toggle_event_opens_and_closes() {
        // Toque em Super no compositor próprio (ADR 0050):
        // o evento IPC alterna o overview do shell.
        let mut shell = Shell::new().unwrap();
        shell.apply_event(IpcEvent::OverviewToggle);
        assert_eq!(shell.overlay, Some(OverlayKind::Overview));
        assert_eq!(shell.take_overlay_request(), Some(OverlayKind::Overview));
        shell.apply_event(IpcEvent::OverviewToggle);
        assert!(shell.overlay.is_none());
        assert!(shell.take_overlay_close());
    }

    #[test]
    fn scenes_build_without_wayland() {
        use polvo_renderer_software::SoftwareRenderer;
        let mut shell = Shell::new().unwrap();
        shell.apply_event(IpcEvent::WorkspacesChanged {
            workspaces: vec![workspace(1, 1, true)],
        });
        shell.apply_event(IpcEvent::WindowsChanged {
            windows: vec![window(1, "foot", 1, true)],
        });
        let mut r = SoftwareRenderer::new(1920, 1080).unwrap();
        let panel = shell.panel_scene(&mut r);
        assert!(!panel.commands.is_empty());
        let dock = shell.dock_scene(&mut r);
        assert!(!dock.commands.is_empty());
        shell.open_overlay(OverlayKind::Overview);
        let ov = shell.overlay_scene(&mut r);
        assert!(!ov.commands.is_empty());
        shell.open_overlay(OverlayKind::Grid);
        let grid = shell.overlay_scene(&mut r);
        assert!(!grid.commands.is_empty());
        shell.open_overlay(OverlayKind::QuickSettings);
        let qs = shell.overlay_scene(&mut r);
        let texts: Vec<String> = qs
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        // Sem serviços neste host, as linhas mostram valores
        // reais do estado indisponível (nunca placeholder).
        assert!(texts.iter().any(|t| t == "Wi-Fi"));
        assert!(texts.iter().any(|t| t == "Bluetooth"));
        assert!(texts.iter().any(|t| t == "Tema escuro"));
        assert!(texts.iter().any(|t| t.contains("Indisponível")));
        assert!(!texts.iter().any(|t| t.contains("Fase 5")));
        assert!(!texts.iter().any(|t| t.contains("Fase 6")));
        // Toggles sem serviço não disparam ação (hit-test vazio).
        assert!(shell.quick_settings_hit(500, 100).is_none());
        // Calendário/notificações vazio. (Tela de bloqueio
        // NÃO é overlay do shell — ADR 0052.)
        shell.open_overlay(OverlayKind::DateMenu);
        let center_scene = shell.overlay_scene(&mut r);
        assert!(!center_scene.commands.is_empty());
        shell.open_overlay(OverlayKind::About);
        let about = shell.overlay_scene(&mut r);
        assert!(!about.commands.is_empty());
    }

    #[test]
    fn resize_outputs_updates_models() {
        let mut shell = Shell::new().unwrap();
        shell.resize_outputs(1366, 768);
        assert_eq!(shell.panel.width, 1366);
        assert_eq!(shell.dock.width, 1366);
        assert_eq!(shell.overview.width, 1366);
        assert_eq!(shell.overview.height, 768);
        assert_eq!(shell.grid.height, 768);
    }

    #[test]
    fn quick_actions_fail_cleanly_without_services() {
        let mut shell = Shell::new().unwrap();
        shell.refresh_system();
        assert!(!shell.network.available);
        shell.apply_quick_action(QuickAction::ToggleWifi);
        assert!(shell.quick_status.as_deref().unwrap().contains("falhou"));
        shell.apply_quick_action(QuickAction::ToggleBluetooth);
        assert!(shell.quick_status.as_deref().unwrap().contains("falhou"));
        shell.apply_quick_action(QuickAction::VolumeUp);
        assert!(shell.quick_status.as_deref().unwrap().contains("sem sink"));
        shell.apply_quick_action(QuickAction::BrightnessUp);
        assert!(shell
            .quick_status
            .as_deref()
            .unwrap()
            .contains("indisponível"));
        shell.apply_quick_action(QuickAction::CyclePowerProfile);
        assert!(shell.quick_status.as_deref().unwrap().contains("falhou"));
        // Bloqueio: vira pedido de trava real (compositor ou
        // swaylock consomem), sem overlay nenhum.
        shell.apply_quick_action(QuickAction::Lock);
        assert!(shell.overlay.is_none());
        assert!(shell.take_lock_request());
        assert!(!shell.take_lock_request());
        // Logout sem Niri: registra o erro, não encerra nada.
        shell.apply_quick_action(QuickAction::Logout);
        assert!(shell
            .quick_status
            .as_deref()
            .unwrap()
            .contains("não foi possível sair"));
    }

    #[test]
    fn config_reload_applies_theme_live() {
        let mut shell = Shell::new().unwrap();
        assert!(shell
            .apply_config_text("theme = \"light\"\naccent = \"purple\"\nshow_seconds = true\n"));
        assert_eq!(shell.config.theme, "light");
        assert!(shell.panel.show_seconds);
        assert_eq!(shell.theme, Theme::from_config("light", "purple"));
        // TOML inválido não muda nada.
        assert!(!shell.apply_config_text("theme = ["));
        assert_eq!(shell.config.theme, "light");
        assert!(!shell.apply_config_text("theme = \"rosa\"\n"));
        assert_eq!(shell.config.theme, "light");
    }

    #[test]
    fn dark_mode_toggle_persists_in_temp_config() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("polvo-shell-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        let mut shell = Shell::new().unwrap();
        assert_eq!(shell.config.theme, "dark");
        shell.apply_quick_action(QuickAction::ToggleDarkMode);
        assert_eq!(shell.config.theme, "light");
        let saved = std::fs::read_to_string(dir.join("polvo/config.toml")).unwrap();
        assert!(saved.contains("theme = \"light\""));
        // O reload ao vivo vê a mesma mudança vinda do arquivo.
        assert!(shell.apply_config_text(&saved));
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notification_center_flows_through_shell() {
        let mut shell = Shell::new().unwrap();
        assert_eq!(shell.notification_count(), 0);
        {
            let center = shell.notifications.center();
            let mut center = center.lock().unwrap();
            center.add(
                "app-teste".to_string(),
                0,
                String::new(),
                "Olá".to_string(),
                String::new(),
                Vec::new(),
                polvo_system::notifications::Urgency::Normal,
                -1,
            );
        }
        assert_eq!(shell.notification_count(), 1);
        shell.open_overlay(OverlayKind::DateMenu);
        // O clique no cartão dispensa a notificação.
        let mut r = SoftwareRenderer::new(1920, 1080).unwrap();
        let hit = shell.date_menu_hit(700, 140, &mut r);
        assert_eq!(hit, crate::date_menu::DateMenuHit::Close(1));
        shell.close_notification(1);
        assert_eq!(shell.notification_count(), 0);
    }
}
