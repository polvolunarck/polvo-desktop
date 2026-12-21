//! Orquestrador do shell: estado, eventos do Niri, loop de desenho.
//!
//! `Shell` é a lógica pura (testável sem sessão): aplica eventos
//! do IPC, mantém painel/dock/overview/grade e decide o que
//! redesenhar. `run()` é a borda Wayland: conecta, cria as
//! superfícies layer-shell, escolhe o backend (GLES com fallback
//! para software + shm) e roda o loop de eventos.

use std::time::{Duration, Instant};

use polvo_apps::{launch, Catalog, DesktopEntry, IconCache};
use polvo_config::Config;
use polvo_core::Result;
use polvo_ipc::{Action, Event, NiriClient, Window, WindowManager, Workspace, WorkspaceReference};
use polvo_renderer::{Renderer, Scene};
use polvo_system::audio::{Audio, AudioSnapshot};
use polvo_system::bluetooth::{BlueZ, BluetoothSnapshot};
use polvo_system::brightness::{self, BrightnessSnapshot};
use polvo_system::dbus::SystemBus;
use polvo_system::indicators::Indicators;
use polvo_system::network::{NetworkManager, NetworkSnapshot};
use polvo_system::notifications::NotificationService;
use polvo_system::power::{Power, PowerSnapshot};
use polvo_system::watcher::SystemWatcher;

use crate::clock::Clock;
use crate::date_menu::{self, DateMenuHit, DateMenuModel};
use crate::dock::DockModel;
use crate::grid::GridModel;
use crate::icons::GlyphCache;
use crate::overview::OverviewModel;
use crate::panel::{PanelModel, PanelPopup};
use crate::quick_settings::{self, QuickAction, QuickSettingsInput};
use crate::runner::{self, RecentFile, RunnerItem, RunnerModel};
use crate::theme::Theme;
use crate::widgets;

/// Overlay aberto no momento (só um por vez).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    Overview,
    Grid,
    QuickSettings,
    About,
    /// Calendário + notificações (mockup DateMenu).
    DateMenu,
    /// Lançador/busca (mockup Runner).
    Runner,
    // NÃO há overlay de bloqueio: o da Fase 6 era falso
    // (só sinalizava o logind, sem senha nem trava — ver
    // DESENHO da Fase 35). Quem trava de verdade é o
    // compositor (relógio+PAM, ADR 0052) ou, na sessão
    // Niri, o swaylock lançado pelo `run()`.
}

/// O que precisa redesenhar nesta iteração.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dirty {
    pub panel: bool,
    pub dock: bool,
    pub overlay: bool,
    /// Banner de notificação (superfície própria no topo).
    pub banner: bool,
}

/// Banner de notificação visível (mockup Styleguide:
/// cartão raio 20 com sombra no topo, ~5 s).
pub struct BannerState {
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub until: Instant,
}

/// Botões do mouse (linux/input-event-codes.h).
pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;

/// Estado do shell.
pub struct Shell {
    pub config: Config,
    pub catalog: Catalog,
    pub icons: IconCache,
    pub theme: Theme,
    pub clock: Clock,
    pub indicators: Indicators,
    /// Estado do sistema (Fase 5): rede, Bluetooth, áudio e
    /// energia, atualizados por `tick()` (5 s) e por eventos do
    /// watcher. Começam indisponíveis; sem serviços, ficam assim.
    pub network: NetworkSnapshot,
    pub bluetooth: BluetoothSnapshot,
    pub audio: AudioSnapshot,
    pub power: PowerSnapshot,
    /// Brilho (Fase 6): lido do sysfs; indisponível sem backlight.
    pub brightness: BrightnessSnapshot,
    /// Central de notificações (Fase 6): centro compartilhado com
    /// o servidor D-Bus (`start_notification_server`).
    pub notifications: std::sync::Arc<NotificationService>,
    /// Resultado da última ação das configurações rápidas,
    /// exibido no rodapé do overlay.
    pub quick_status: Option<String>,
    /// Pedido de trava pendente (botão Bloquear): o
    /// compositor embutido consome no tick e trava com o
    /// relógio; o `run()` standalone lança o swaylock.
    lock_requested: bool,
    watcher: Option<SystemWatcher>,
    /// Último conteúdo lido do config.toml (recarrega ao vivo).
    config_text: Option<String>,
    last_config_check: Instant,
    /// Gerenciador de janelas (Fase 10, ADR 0019): o shell só fala
    /// com o compositor por este trait. Default: Niri (1ª geração);
    /// `set_window_manager` injeta outro backend (testes, futuro
    /// compositor próprio) sem mudar a lógica do `Shell`.
    niri: Box<dyn WindowManager>,
    pub windows: Vec<Window>,
    pub workspaces: Vec<Workspace>,
    pub focused_window_id: Option<u64>,
    pub panel: PanelModel,
    pub dock: DockModel,
    pub overview: OverviewModel,
    pub grid: GridModel,
    pub runner: RunnerModel,
    pub recents: Vec<RecentFile>,
    pub date_menu: DateMenuModel,
    glyphs: GlyphCache,
    pub banner: Option<BannerState>,
    last_notification_id: u32,
    /// Desligar pede dois cliques (o segundo confirma).
    poweroff_armed: bool,
    pub overlay: Option<OverlayKind>,
    overlay_request: Option<OverlayKind>,
    overlay_close_requested: bool,
    last_reconnect_try: Option<Instant>,
    last_indicators_read: Instant,
    last_system_read: Instant,
    dirty: Dirty,
}

impl Shell {
    /// Estado inicial (sem Wayland/Niri ainda; o `run()` conecta).
    pub fn new() -> Result<Self> {
        let config = Config::load_or_default().unwrap_or_else(|e| {
            log::warn!("config inválida ou ilegível ({e}); usando padrão");
            Config::default()
        });
        let theme = Theme::from_config(&config.theme, &config.accent);
        let catalog = Catalog::scan();
        let clock = Clock::system();
        let indicators = Indicators::read();
        let now = clock.now();
        let mut panel = PanelModel::new(1920, config.panel_height);
        panel.show_seconds = config.show_seconds;
        panel.tick(now, indicators.clone());
        let config_text = polvo_config::config_path().and_then(|p| std::fs::read_to_string(p).ok());
        let mut shell = Self {
            config,
            catalog,
            icons: IconCache::new(),
            theme,
            clock,
            indicators,
            network: NetworkSnapshot::unavailable(),
            bluetooth: BluetoothSnapshot::unavailable(),
            audio: AudioSnapshot::unavailable(),
            power: PowerSnapshot::unavailable(),
            brightness: BrightnessSnapshot::unavailable(),
            notifications: std::sync::Arc::new(NotificationService::new()),
            quick_status: None,
            lock_requested: false,
            watcher: None,
            config_text,
            last_config_check: Instant::now(),
            niri: Box::new(NiriClient::new()),
            windows: Vec::new(),
            workspaces: Vec::new(),
            focused_window_id: None,
            panel,
            dock: DockModel::new(1920, crate::dock::dock_surface_height()),
            overview: OverviewModel::new(1920, 1080),
            grid: GridModel::new(1920, 1080),
            runner: RunnerModel::new(),
            recents: Vec::new(),
            date_menu: DateMenuModel::new(now),
            glyphs: GlyphCache::new(),
            banner: None,
            last_notification_id: 0,
            poweroff_armed: false,
            overlay: None,
            overlay_request: None,
            overlay_close_requested: false,
            last_reconnect_try: None,
            last_indicators_read: Instant::now(),
            last_system_read: Instant::now(),
            dirty: Dirty {
                panel: true,
                dock: true,
                overlay: false,
                banner: false,
            },
        };
        shell.sync_dock();
        Ok(shell)
    }

    /// Inicia o servidor de notificações (Fase 6) numa thread:
    /// o `NotificationService::serve()` bloqueia emitindo sinais.
    /// Sem barramento da sessão, ou com o nome já ocupado (ex.:
    /// mako), só registra — a central fica local.
    pub fn start_notification_server(&self) {
        let svc = std::sync::Arc::clone(&self.notifications);
        std::thread::Builder::new()
            .name("polvo-notifications".to_string())
            .spawn(move || {
                if let Err(e) = svc.serve() {
                    log::warn!("servidor de notificações não subiu ({e})");
                }
            })
            .ok();
    }

    /// Inicia o watcher D-Bus (Fase 5): threads que observam
    /// NM/BlueZ/UPower e acordam o loop por self-pipe. Nunca
    /// falha (sem barramento, fica vazio). O `run()` o chama
    /// uma vez; `Shell::new()` não o cria (a lógica pura fica
    /// testável sem D-Bus).
    pub fn start_system_watcher(&mut self) {
        self.watcher = Some(SystemWatcher::start());
    }

    /// Drena os eventos do watcher (após o poll acordar).
    /// `true` quando chegou algum evento de sistema.
    pub fn drain_system_events(&mut self) -> bool {
        let Some(watcher) = self.watcher.as_ref() else {
            return false;
        };
        watcher.drain_wake();
        let mut any = false;
        while watcher.try_recv().is_some() {
            any = true;
        }
        any
    }

    /// Fd do self-pipe do watcher, para o `poll()` do loop
    /// principal. `None` sem watcher.
    pub fn watcher_wake_fd(&self) -> Option<std::os::fd::RawFd> {
        use std::os::fd::AsRawFd;
        self.watcher.as_ref().map(|w| w.wake_fd().as_raw_fd())
    }

    /// Re-lê os snapshots de sistema (rede/Bluetooth/áudio/
    /// energia/brilho). Sem barramento/serviço, cada um vira
    /// `unavailable()` — nunca pânico. Marca o overlay para
    /// redesenhar quando as configurações rápidas ou a central
    /// de notificações estão abertas.
    pub fn refresh_system(&mut self) {
        self.last_system_read = Instant::now();
        let bus = SystemBus::system().ok();
        if let Some(bus) = bus {
            self.network = NetworkManager::new(bus.clone()).snapshot();
            self.bluetooth = BlueZ::new(bus.clone()).snapshot();
            self.power = Power::new(bus).snapshot();
        } else {
            self.network = NetworkSnapshot::unavailable();
            self.bluetooth = BluetoothSnapshot::unavailable();
            self.power = PowerSnapshot::unavailable();
        }
        self.audio = Audio::snapshot();
        self.brightness = brightness::snapshot();
        if matches!(
            self.overlay,
            Some(OverlayKind::QuickSettings) | Some(OverlayKind::DateMenu)
        ) {
            self.dirty.overlay = true;
        }
    }

    /// Re-lê o `config.toml` quando o arquivo mudou (a cada 5 s):
    /// tema e segundos do relógio aplicam ao vivo; altura do
    /// painel/dock só vale no próximo início do shell (a
    /// superfície layer-shell já foi criada com o tamanho antigo).
    /// TOML inválido só registra — a config atual é mantida.
    pub fn maybe_reload_config(&mut self) {
        if self.last_config_check.elapsed() < Duration::from_secs(5) {
            return;
        }
        self.last_config_check = Instant::now();
        let Some(path) = polvo_config::config_path() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        if Some(&text) == self.config_text.as_ref() {
            return;
        }
        if self.apply_config_text(&text) {
            self.config_text = Some(text);
        }
    }

    /// Aplica um `config.toml` novo (texto). `true` quando
    /// aplicado. TOML inválido só registra — a config atual é
    /// mantida. `pub(crate)` para os testes do `shell_run`.
    pub(crate) fn apply_config_text(&mut self, text: &str) -> bool {
        match text.parse::<Config>() {
            Ok(cfg) => {
                if let Err(e) = cfg.validate() {
                    log::warn!("config.toml inválido após edição ({e}); mantendo a atual");
                    return false;
                }
                let size_changed = cfg.panel_height != self.config.panel_height;
                self.config = cfg;
                self.theme = Theme::from_config(&self.config.theme, &self.config.accent);
                self.panel.show_seconds = self.config.show_seconds;
                self.dirty.panel = true;
                self.dirty.dock = true;
                self.dirty.overlay = true;
                log::info!("config.toml recarregado (tema: {})", self.config.theme);
                if size_changed {
                    log::info!("altura do painel mudou; reinicie o shell para aplicar");
                }
                true
            }
            Err(e) => {
                log::warn!("config.toml inválido após edição ({e}); mantendo a atual");
                false
            }
        }
    }

    /// Redimensiona os modelos para a saída (px lógicos).
    pub fn resize_outputs(&mut self, width: u32, height: u32) {
        let panel_h = self.config.panel_height;
        self.panel.width = width;
        self.panel.height = panel_h;
        self.dock.width = width;
        self.dock.height = crate::dock::dock_surface_height();
        self.overview.width = width;
        self.overview.height = height;
        self.grid.width = width;
        self.grid.height = height;
        self.dirty.panel = true;
        self.dirty.dock = true;
        self.dirty.overlay = true;
    }

    /// Injeta outro gerenciador de janelas (Fase 10, ADR 0019):
    /// testes e o futuro compositor próprio. O `Shell` não sabe
    /// qual backend está instalado — só fala o trait.
    pub fn set_window_manager(&mut self, wm: Box<dyn WindowManager>) {
        self.niri = wm;
    }

    /// Nome do backend de janelas instalado (`"niri"` na 1ª geração).
    pub fn window_manager_name(&self) -> &'static str {
        self.niri.backend_name()
    }

    /// Tenta conectar o stream de eventos do Niri. Sem Niri, só
    /// registra (o shell sobe sem janelas/workspaces).
    pub fn connect_niri(&mut self) {
        match self.niri.connect_event_stream() {
            Ok(()) => {
                log::info!("IPC conectado ({}, event stream)", self.niri.backend_name());
                self.panel.ipc_connected = true;
                self.dirty.panel = true;
            }
            Err(e) => {
                log::warn!("sem IPC do compositor ({e}); shell continua sem janelas");
                self.panel.ipc_connected = false;
            }
        }
    }

    pub fn niri_connected(&self) -> bool {
        self.niri.is_connected()
    }

    /// Fd do IPC para o `poll()` do loop acordar quando um
    /// evento chega (toque em Super -> overview sem esperar
    /// o timeout de 1 s — ADR 0050).
    pub fn ipc_poll_fd(&self) -> Option<std::os::fd::RawFd> {
        self.niri.poll_fd()
    }

    /// Aplica um evento do Niri ao estado.
    pub fn apply_event(&mut self, event: Event) {
        match event {
            Event::WorkspacesChanged { workspaces } => {
                self.workspaces = workspaces;
                self.sync_overview();
                self.dirty.overlay = true;
            }
            Event::WorkspaceActivated { id, focused } => {
                // Ativação numa saída desativa os outros workspaces
                // da mesma saída; sem saber a saída aqui, o estado
                // exato vem no próximo WorkspacesChanged.
                for ws in &mut self.workspaces {
                    if ws.id == id {
                        ws.is_active = true;
                        if focused {
                            ws.is_focused = true;
                        }
                    } else if focused {
                        ws.is_focused = false;
                    }
                }
                self.sync_overview();
                self.dirty.overlay = true;
            }
            Event::WorkspaceActiveWindowChanged {
                workspace_id,
                active_window_id,
            } => {
                for ws in &mut self.workspaces {
                    if ws.id == workspace_id {
                        ws.active_window_id = active_window_id;
                    }
                }
                self.sync_overview();
            }
            Event::WindowsChanged { windows } => {
                self.windows = windows;
                self.refresh_focus();
                self.sync_dock();
                self.sync_overview();
                self.dirty.overlay = true;
            }
            Event::WindowOpenedOrChanged { window } => {
                match self.windows.iter_mut().find(|w| w.id == window.id) {
                    Some(slot) => *slot = window,
                    None => self.windows.push(window),
                }
                self.refresh_focus();
                self.sync_dock();
                self.sync_overview();
                self.dirty.overlay = true;
            }
            Event::WindowClosed { id } => {
                self.windows.retain(|w| w.id != id);
                self.refresh_focus();
                self.sync_dock();
                self.sync_overview();
                self.dirty.overlay = true;
            }
            Event::WindowFocusChanged { id } => {
                self.focused_window_id = id;
                for w in &mut self.windows {
                    w.is_focused = Some(w.id) == id;
                }
                self.sync_panel_title();
                self.sync_dock();
                self.sync_overview();
                self.dirty.overlay = true;
            }
            Event::OverviewToggle => {
                // Toque em Super no compositor próprio
                // (ADR 0050): alterna o overview. O estado
                // mostrado é o real — janelas/workspaces já
                // vieram pelos eventos do IPC.
                if self.overlay == Some(OverlayKind::Overview) {
                    self.close_overlay();
                } else {
                    self.open_overlay(OverlayKind::Overview);
                }
            }
            Event::KeyboardLayoutsChanged { .. }
            | Event::KeyboardLayoutSwitched { .. }
            | Event::Unknown(_) => {}
        }
    }

    pub fn apply_events(&mut self, events: Vec<Event>) {
        for event in events {
            self.apply_event(event);
        }
    }

    fn refresh_focus(&mut self) {
        self.focused_window_id = self.windows.iter().find(|w| w.is_focused).map(|w| w.id);
        self.sync_panel_title();
    }

    /// Indicador de workspaces do painel + relógio da overview
    /// acompanham o estado real (o painel do tema não mostra
    /// título de janela — mockup do usuário).
    fn sync_panel_title(&mut self) {
        let count = self.workspaces.len().max(1);
        let active = self
            .workspaces
            .iter()
            .position(|w| w.is_focused || w.is_active)
            .unwrap_or(0);
        if self.panel.workspace_count != count || self.panel.workspace_active != active {
            self.panel.workspace_count = count;
            self.panel.workspace_active = active;
            self.dirty.panel = true;
        }
        self.overview.clock_text = self.panel.clock_text();
    }

    fn sync_dock(&mut self) {
        self.dock
            .rebuild(&self.catalog, &self.windows, &self.config.favorites);
        self.dirty.dock = true;
    }

    fn sync_overview(&mut self) {
        self.overview.workspaces = self.workspaces.clone();
        self.overview.windows = self.windows.clone();
    }

    /// Uma iteração de lógica (sem Wayland): IPC, relógio,
    /// indicadores, catálogo. Retorna o que precisa redesenhar.
    pub fn tick(&mut self) -> Dirty {
        // IPC: drena eventos; reconecta com backoff de 5 s.
        if self.niri.is_connected() {
            match self.niri.poll_events() {
                Ok(events) => {
                    if !events.is_empty() {
                        self.apply_events(events);
                    }
                    // Fase 8: `poll_events` pode devolver eventos e
                    // a conexão já estar caída (EOF junto com o
                    // último evento). Sem isto, o painel seguiria
                    // mostrando "conectado" sem nunca reconectar.
                    if !self.niri.is_connected() {
                        log::warn!("IPC do compositor caiu; tentando reconectar");
                        self.panel.ipc_connected = false;
                        self.dirty.panel = true;
                        self.last_reconnect_try = Some(Instant::now());
                    }
                }
                Err(e) => {
                    log::warn!("IPC do compositor caiu ({e}); tentando reconectar");
                    self.panel.ipc_connected = false;
                    self.dirty.panel = true;
                    self.last_reconnect_try = Some(Instant::now());
                }
            }
        } else if self
            .last_reconnect_try
            .map(|t| t.elapsed() >= Duration::from_secs(5))
            .unwrap_or(true)
        {
            self.last_reconnect_try = Some(Instant::now());
            match self.niri.reconnect() {
                Ok(()) => {
                    log::info!("IPC reconectado ({})", self.niri.backend_name());
                    self.panel.ipc_connected = true;
                    self.dirty.panel = true;
                }
                Err(e) => {
                    log::debug!("reconexão ao IPC falhou ({e})");
                }
            }
        }
        // Relógio (todo tick) e indicadores (a cada 5 s).
        let now = self.clock.now();
        let indicators = if self.last_indicators_read.elapsed() >= Duration::from_secs(5) {
            self.last_indicators_read = Instant::now();
            Indicators::read()
        } else {
            self.indicators.clone()
        };
        if self.panel.tick(now, indicators.clone()) {
            self.dirty.panel = true;
        }
        self.indicators = indicators;
        // Sistema (Fase 5): snapshots a cada 5 s, na mesma
        // cadência dos indicadores.
        if self.last_system_read.elapsed() >= Duration::from_secs(5) {
            self.refresh_system();
        }
        // Config (Fase 6): recarrega o TOML quando ele muda.
        self.maybe_reload_config();
        // Catálogo mudou? Re-varre e reconstrói grade/dock.
        if self.catalog.needs_rescan() {
            log::info!("catálogo de apps mudou; re-varrendo");
            self.catalog.rescan();
            self.grid.rebuild(&self.catalog, &self.config.favorites);
            self.sync_dock();
            self.dirty.overlay = true;
        }
        self.check_notification_banner();
        std::mem::take(&mut self.dirty)
    }

    /// Nova notificação vira banner no topo por ~5 s —
    /// exceto com Não perturbe ligado ou o calendário aberto
    /// (a central guarda do mesmo jeito).
    fn check_notification_banner(&mut self) {
        if let Some(banner) = &self.banner {
            if Instant::now() >= banner.until {
                self.banner = None;
                self.dirty.banner = true;
            }
        }
        let newest = self.notifications.center().lock().ok().and_then(|c| {
            c.notifications()
                .last()
                .map(|n| (n.id, n.app_name.clone(), n.summary.clone(), n.body.clone()))
        });
        if let Some((id, app_name, summary, body)) = newest {
            if id > self.last_notification_id {
                self.last_notification_id = id;
                if !self.config.do_not_disturb && self.overlay != Some(OverlayKind::DateMenu) {
                    self.banner = Some(BannerState {
                        app_name,
                        summary,
                        body,
                        until: Instant::now() + Duration::from_secs(5),
                    });
                    self.dirty.banner = true;
                }
                if self.overlay == Some(OverlayKind::DateMenu) {
                    self.dirty.overlay = true;
                }
            }
        }
    }

    /// Cena do banner (superfície de 420×76 no topo).
    pub fn banner_scene(&mut self, renderer: &mut dyn Renderer) -> Scene {
        let mut scene = Scene::new();
        scene.clear(polvo_renderer::Color::rgba(0, 0, 0, 0));
        if let Some(banner) = &self.banner {
            let (app, summary, body) = (
                banner.app_name.clone(),
                banner.summary.clone(),
                banner.body.clone(),
            );
            let rect = polvo_renderer::Rect::new(0, 8, 420, 64);
            let theme = self.theme;
            widgets::notification_banner(
                &mut scene,
                renderer,
                &mut self.glyphs,
                &theme,
                rect,
                &app,
                &app,
                &summary,
                &body,
            );
        }
        scene
    }

    pub fn banner_visible(&self) -> bool {
        self.banner.is_some()
    }

    /// Abre um overlay (o `run()` cria a superfície).
    pub fn open_overlay(&mut self, kind: OverlayKind) {
        if kind == OverlayKind::Grid {
            self.grid.query.clear();
            self.grid.selected = 0;
            self.grid.rebuild(&self.catalog, &self.config.favorites);
        }
        if kind == OverlayKind::Runner {
            self.runner.query.clear();
            self.runner.selected = 0;
            self.recents = runner::load_recent_files();
            self.runner.rebuild(&self.catalog, &self.recents);
        }
        if kind == OverlayKind::DateMenu {
            self.date_menu = DateMenuModel::new(self.clock.now());
        }
        if kind == OverlayKind::Overview {
            self.overview.query.clear();
            // Seleção nasce na janela focada (anel do mockup).
            self.overview.selected = self
                .overview
                .filtered_windows()
                .iter()
                .position(|w| w.is_focused)
                .unwrap_or(0);
        }
        self.overlay = Some(kind);
        self.overlay_request = Some(kind);
        self.poweroff_armed = false;
        self.sync_panel_popup();
        self.dirty.overlay = true;
    }

    pub fn close_overlay(&mut self) {
        self.overlay = None;
        self.overlay_close_requested = true;
        self.poweroff_armed = false;
        self.sync_panel_popup();
        self.dirty.overlay = true;
    }

    /// Pílulas do painel/dock acompanham o overlay aberto
    /// (origem a 0,28; grade realça "Mostrar aplicativos"
    /// e esconde os pontinhos de workspace).
    fn sync_panel_popup(&mut self) {
        self.panel.open_popup = match self.overlay {
            Some(OverlayKind::QuickSettings) => PanelPopup::QuickSettings,
            Some(OverlayKind::DateMenu) => PanelPopup::DateMenu,
            _ => PanelPopup::None,
        };
        self.panel.activities_open = matches!(
            self.overlay,
            Some(OverlayKind::Overview) | Some(OverlayKind::Grid)
        );
        self.panel.workspaces_visible = self.overlay != Some(OverlayKind::Grid);
        self.dock.launcher_highlight = self.overlay == Some(OverlayKind::Grid);
        self.dirty.panel = true;
        self.dirty.dock = true;
    }

    /// Pedido de abertura pendente (o `run()` consome).
    pub fn take_overlay_request(&mut self) -> Option<OverlayKind> {
        self.overlay_request.take()
    }

    /// Pedido de fechamento pendente (o `run()` consome).
    pub fn take_overlay_close(&mut self) -> bool {
        std::mem::take(&mut self.overlay_close_requested)
    }

    /// Foca uma janela via IPC. Erro se o Niri recusar.
    pub fn focus_window(&mut self, id: u64) -> Result<()> {
        self.niri.send_action(&Action::FocusWindow { id })
    }

    /// Fecha uma janela via IPC.
    pub fn close_window(&mut self, id: u64) -> Result<()> {
        self.niri.send_action(&Action::CloseWindow { id: Some(id) })
    }

    /// Foca um workspace pelo índice no monitor.
    pub fn focus_workspace(&mut self, idx: u8) -> Result<()> {
        self.niri.send_action(&Action::FocusWorkspace {
            reference: WorkspaceReference::Index(idx),
        })
    }

    /// Move uma janela para um workspace (índice).
    pub fn move_window_to_workspace(&mut self, window_id: u64, idx: u8) -> Result<()> {
        self.niri.send_action(&Action::MoveWindowToWorkspace {
            window_id: Some(window_id),
            reference: WorkspaceReference::Index(idx),
        })
    }

    /// Lança um app do catálogo.
    pub fn launch_app(&mut self, entry: &DesktopEntry) -> Result<()> {
        launch(entry)?;
        log::info!("lançado: {}", entry.id);
        Ok(())
    }

    /// Alterna favorito e persiste no TOML.
    pub fn toggle_favorite(&mut self, desktop_id: &str) {
        let now_fav = self.dock.toggle_favorite(desktop_id);
        self.config.favorites = self.dock.favorites.clone();
        match self.config.save() {
            Ok(()) => log::info!(
                "favorito {}: {desktop_id}",
                if now_fav { "adicionado" } else { "removido" }
            ),
            Err(e) => log::warn!("não salvou favoritos ({e})"),
        }
        self.sync_dock();
    }

    /// Ações das configurações rápidas (Fase 6). Cada uma executa
    /// a ação real no serviço e registra o resultado em
    /// `quick_status` (sucesso ou o erro real). Nada aqui entra em
    /// pânico e nenhum toggle é falso: sem serviço, a ação falha
    /// com a mensagem do erro.
    pub fn apply_quick_action(&mut self, action: QuickAction) {
        match action {
            QuickAction::ToggleWifi => self.toggle_wifi(),
            QuickAction::ToggleBluetooth => self.toggle_bluetooth(),
            QuickAction::ToggleMute => self.toggle_mute(),
            QuickAction::VolumeDown => self.volume_step(-0.1),
            QuickAction::VolumeUp => self.volume_step(0.1),
            QuickAction::BrightnessDown => self.brightness_step(-0.1),
            QuickAction::BrightnessUp => self.brightness_step(0.1),
            QuickAction::SetVolume(level) => self.set_volume_level(level),
            QuickAction::SetBrightness(level) => self.set_brightness_level(level),
            QuickAction::ToggleDarkMode => self.toggle_dark_mode(),
            QuickAction::CyclePowerProfile => self.cycle_power_profile(),
            QuickAction::ToggleDoNotDisturb => self.toggle_do_not_disturb(),
            QuickAction::ToggleAirplaneMode => self.toggle_airplane_mode(),
            QuickAction::Screenshot => self.screenshot(),
            QuickAction::OpenSettings => self.open_settings(),
            QuickAction::Lock => self.lock_session(),
            QuickAction::Logout => self.logout(),
            QuickAction::PowerOff => self.power_off(),
            QuickAction::OpenNotifications => {
                self.open_overlay(OverlayKind::DateMenu);
            }
        }
    }

    fn quick_input(&self) -> QuickSettingsInput<'_> {
        QuickSettingsInput {
            network: &self.network,
            bluetooth: &self.bluetooth,
            audio: &self.audio,
            power: &self.power,
            brightness: &self.brightness,
            dark_mode: self.config.theme == "dark",
            do_not_disturb: self.config.do_not_disturb,
            airplane_mode: self.config.airplane_mode,
            notification_count: self.notification_count(),
        }
    }

    /// Ação clicada nas configurações rápidas, se houver.
    pub fn quick_settings_hit(&self, x: i32, y: i32) -> Option<QuickAction> {
        let input = self.quick_input();
        let tiles = quick_settings::build_tiles(&input);
        let fractions = quick_settings::slider_fractions(&input);
        quick_settings::hit_test(
            &tiles,
            fractions,
            x,
            y,
            self.width(),
            self.quick_status.is_some(),
        )
    }

    /// Clique dentro do popup de configurações rápidas
    /// (sem ação não fecha).
    pub fn quick_settings_contains(&self, x: i32, y: i32) -> bool {
        quick_settings::popup_rect(self.width(), self.quick_status.is_some()).contains(x, y)
    }

    /// Clique no calendário/notificações.
    pub fn date_menu_hit(&mut self, x: i32, y: i32, renderer: &mut dyn Renderer) -> DateMenuHit {
        match self.notifications.center().lock() {
            Ok(center) => date_menu::hit_test(
                &self.date_menu,
                &center,
                &self.clock,
                x,
                y,
                self.width(),
                renderer,
            ),
            Err(_) => DateMenuHit::None,
        }
    }

    pub fn date_menu_contains(&self, x: i32, y: i32) -> bool {
        match self.notifications.center().lock() {
            Ok(center) => {
                date_menu::popup_rect(&self.date_menu, self.clock.now(), &center, self.width())
                    .contains(x, y)
            }
            Err(_) => false,
        }
    }

    /// Aplica o clique do calendário/notificações.
    pub fn apply_date_menu_hit(&mut self, hit: DateMenuHit) {
        match hit {
            DateMenuHit::ClearAll => self.clear_notifications(),
            DateMenuHit::Close(id) => self.close_notification(id),
            DateMenuHit::Action(id, key) => self.invoke_notification_action(id, &key),
            DateMenuHit::ToggleDoNotDisturb => self.toggle_do_not_disturb(),
            DateMenuHit::PrevMonth => {
                self.date_menu.prev_month();
                self.dirty.overlay = true;
            }
            DateMenuHit::NextMonth => {
                self.date_menu.next_month();
                self.dirty.overlay = true;
            }
            DateMenuHit::None => {}
        }
    }

    /// Enter no lançador: lança o app ou abre o arquivo.
    pub fn runner_activate(&mut self) {
        match self.runner.selected_item() {
            Some(RunnerItem::App(entry)) => {
                if let Err(e) = self.launch_app(&entry) {
                    log::warn!("lançador: {e}");
                }
                self.close_overlay();
            }
            Some(RunnerItem::File(file)) => {
                if let Err(e) = runner::open_recent_file(&file.path) {
                    log::warn!("lançador: {e}");
                }
                self.close_overlay();
            }
            None => {}
        }
    }

    /// Quantas notificações há na central (0 se travada).
    pub fn notification_count(&self) -> usize {
        self.notifications
            .center()
            .lock()
            .map(|c| c.len())
            .unwrap_or(0)
    }

    /// Dispensa uma notificação da central.
    pub fn close_notification(&mut self, id: u32) {
        if let Ok(mut center) = self.notifications.center().lock() {
            center.close(id);
        }
        self.dirty.overlay = true;
    }

    /// Limpa o histórico da central.
    pub fn clear_notifications(&mut self) {
        if let Ok(mut center) = self.notifications.center().lock() {
            center.clear();
        }
        self.dirty.overlay = true;
    }

    /// Invoca uma ação de notificação (avisa o app de origem).
    /// Sem servidor no barramento, registra o erro em
    /// `quick_status` (a ação não foi entregue).
    pub fn invoke_notification_action(&mut self, id: u32, key: &str) {
        match self.notifications.invoke_action(id, key) {
            Ok(()) => {
                self.quick_status = Some(format!("ação '{key}' enviada ao app"));
            }
            Err(e) => {
                self.quick_status = Some(format!("ação não entregue ({e})"));
            }
        }
        self.dirty.overlay = true;
    }

    fn toggle_wifi(&mut self) {
        let target = !self.network.wifi_enabled;
        let r = SystemBus::system()
            .map(NetworkManager::new)
            .and_then(|nm| nm.set_wireless_enabled(target));
        match r {
            Ok(()) => {
                self.quick_status = Some(if target {
                    "Wi-Fi ligado".to_string()
                } else {
                    "Wi-Fi desligado".to_string()
                });
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Wi-Fi: falhou ({e})")),
        }
    }

    fn toggle_bluetooth(&mut self) {
        let target = !self.bluetooth.powered;
        let r = SystemBus::system()
            .map(BlueZ::new)
            .and_then(|bt| bt.set_powered(target));
        match r {
            Ok(()) => {
                self.quick_status = Some(if target {
                    "Bluetooth ligado".to_string()
                } else {
                    "Bluetooth desligado".to_string()
                });
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Bluetooth: falhou ({e})")),
        }
    }

    fn default_sink_name(&self) -> Option<String> {
        self.audio.default_sink.clone()
    }

    fn default_sink_muted(&self) -> Option<bool> {
        self.audio
            .default_sink
            .as_ref()
            .and_then(|name| self.audio.sinks.iter().find(|s| &s.name == name))
            .and_then(|s| s.muted)
    }

    fn toggle_mute(&mut self) {
        let Some(sink) = self.default_sink_name() else {
            self.quick_status = Some("Som: sem sink".to_string());
            return;
        };
        let Some(muted) = self.default_sink_muted() else {
            self.quick_status = Some("Som: sem leitura de mudo".to_string());
            return;
        };
        match Audio::set_mute(&sink, !muted) {
            Ok(()) => {
                self.quick_status = Some(if muted {
                    "Som ligado".to_string()
                } else {
                    "Som mudo".to_string()
                });
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Som: falhou ({e})")),
        }
    }

    fn volume_step(&mut self, delta: f32) {
        let Some(sink) = self.default_sink_name() else {
            self.quick_status = Some("Volume: sem sink".to_string());
            return;
        };
        let current = self.audio.default_volume().unwrap_or(0.0);
        let level = (current + delta).clamp(0.0, 1.0);
        match Audio::set_volume(&sink, level) {
            Ok(()) => {
                self.quick_status = Some(format!("Volume {:.0}%", level * 100.0));
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Volume: falhou ({e})")),
        }
    }

    fn brightness_step(&mut self, delta: f32) {
        let Some(level) = self.brightness.level else {
            self.quick_status = Some("Brilho: indisponível".to_string());
            return;
        };
        let target = (level + delta).clamp(0.0, 1.0);
        match brightness::set_level(target) {
            Ok(()) => {
                self.quick_status = Some(format!("Brilho {:.0}%", target * 100.0));
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Brilho: falhou ({e})")),
        }
    }

    fn toggle_dark_mode(&mut self) {
        self.config.theme = if self.config.theme == "dark" {
            "light".to_string()
        } else {
            "dark".to_string()
        };
        self.theme = Theme::from_config(&self.config.theme, &self.config.accent);
        match self.config.save() {
            Ok(()) => {
                self.quick_status = Some(if self.config.theme == "dark" {
                    "Modo escuro ligado".to_string()
                } else {
                    "Modo claro ligado".to_string()
                });
            }
            Err(e) => {
                self.quick_status = Some(format!("tema trocado, mas não salvou ({e})"));
            }
        }
        self.dirty.panel = true;
        self.dirty.dock = true;
        self.dirty.overlay = true;
    }

    fn cycle_power_profile(&mut self) {
        let next = quick_settings::next_power_profile(self.power.profile.as_deref());
        let r = SystemBus::system()
            .map(Power::new)
            .and_then(|p| p.set_profile(next));
        match r {
            Ok(()) => {
                self.quick_status = Some(format!("Perfil de energia: {next}"));
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Perfil de energia: falhou ({e})")),
        }
    }

    fn set_volume_level(&mut self, level: f32) {
        let Some(sink) = self.default_sink_name() else {
            self.quick_status = Some("Volume: sem sink".to_string());
            return;
        };
        let level = level.clamp(0.0, 1.0);
        match Audio::set_volume(&sink, level) {
            Ok(()) => {
                self.quick_status = Some(format!("Volume {:.0}%", level * 100.0));
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Volume: falhou ({e})")),
        }
        self.dirty.overlay = true;
    }

    /// Prévia ao arrastar o slider de volume: mexe só no
    /// snapshot local (sem D-Bus por movimento); o valor
    /// real é aplicado ao soltar (`SetVolume`).
    pub fn preview_volume(&mut self, level: f32) {
        if let Some(name) = self.audio.default_sink.clone() {
            if let Some(sink) = self.audio.sinks.iter_mut().find(|s| s.name == name) {
                sink.volume = Some(level.clamp(0.0, 1.0));
            }
        }
        self.dirty.overlay = true;
    }

    /// Prévia ao arrastar o slider de brilho (idem).
    pub fn preview_brightness(&mut self, level: f32) {
        if self.brightness.available {
            self.brightness.level = Some(level.clamp(0.0, 1.0));
        }
        self.dirty.overlay = true;
    }

    fn set_brightness_level(&mut self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        match brightness::set_level(level) {
            Ok(()) => {
                self.quick_status = Some(format!("Brilho {:.0}%", level * 100.0));
                self.refresh_system();
            }
            Err(e) => self.quick_status = Some(format!("Brilho: falhou ({e})")),
        }
        self.dirty.overlay = true;
    }

    /// Não perturbe: persiste no config; o banner é
    /// suprimido, a central guarda (ver tick).
    pub fn toggle_do_not_disturb(&mut self) {
        self.config.do_not_disturb = !self.config.do_not_disturb;
        match self.config.save() {
            Ok(()) => {
                self.quick_status = Some(if self.config.do_not_disturb {
                    "Não perturbe ativado".to_string()
                } else {
                    "Não perturbe desligado".to_string()
                });
            }
            Err(e) => {
                self.quick_status = Some(format!("não perturbe trocado, mas não salvou ({e})"));
            }
        }
        self.dirty.overlay = true;
    }

    /// Modo avião: persiste a flag e desliga Wi-Fi e
    /// Bluetooth de verdade (religa ao desligar). Erro de
    /// serviço aparece no status, sem fingir.
    fn toggle_airplane_mode(&mut self) {
        let target = !self.config.airplane_mode;
        self.config.airplane_mode = target;
        let mut errors: Vec<String> = Vec::new();
        if self.network.available {
            let r = SystemBus::system()
                .map(NetworkManager::new)
                .and_then(|nm| nm.set_wireless_enabled(!target));
            if let Err(e) = r {
                errors.push(format!("Wi-Fi: {e}"));
            }
        }
        if self.bluetooth.available {
            let r = SystemBus::system()
                .map(BlueZ::new)
                .and_then(|bt| bt.set_powered(!target));
            if let Err(e) = r {
                errors.push(format!("Bluetooth: {e}"));
            }
        }
        if let Err(e) = self.config.save() {
            errors.push(format!("não salvou ({e})"));
        }
        self.quick_status = Some(if errors.is_empty() {
            if target {
                "Modo avião ativado".to_string()
            } else {
                "Modo avião desligado".to_string()
            }
        } else {
            format!("Modo avião: {}", errors.join("; "))
        });
        self.refresh_system();
        self.dirty.overlay = true;
    }

    /// Captura de tela via `grim` (Wayland). Sem o grim
    /// instalado, o erro aparece — não fingimos captura.
    fn screenshot(&mut self) {
        let dir = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join("Imagens"))
            .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
        let _ = std::fs::create_dir_all(&dir);
        let stamp = self.clock.now();
        let file = dir.join(format!(
            "captura-{:04}{:02}{:02}-{:02}{:02}{:02}.png",
            stamp.year, stamp.month, stamp.day, stamp.hour, stamp.minute, stamp.second
        ));
        match std::process::Command::new("grim").arg(&file).spawn() {
            Ok(_) => {
                self.quick_status = Some(format!("Captura salva em {}", file.display()));
                self.close_overlay();
            }
            Err(e) => {
                self.quick_status = Some(format!("Captura falhou (grim: {e})"));
                self.dirty.overlay = true;
            }
        }
    }

    /// Abre o app de Configurações (janela própria).
    fn open_settings(&mut self) {
        match std::process::Command::new("polvo-settings").spawn() {
            Ok(_) => self.close_overlay(),
            Err(e) => {
                self.quick_status = Some(format!("Configurações: falhou ({e})"));
                self.dirty.overlay = true;
            }
        }
    }

    /// Desligar: primeiro clique arma (status pede
    /// confirmação), segundo desliga via logind.
    fn power_off(&mut self) {
        if !self.poweroff_armed {
            self.poweroff_armed = true;
            self.quick_status = Some("Clique em desligar de novo para confirmar".to_string());
            self.dirty.overlay = true;
            return;
        }
        self.poweroff_armed = false;
        let r = SystemBus::system()
            .map(Power::new)
            .and_then(|p| p.power_off());
        match r {
            Ok(()) => log::info!("desligamento pedido ao logind"),
            Err(e) => {
                self.quick_status = Some(format!("Desligar: falhou ({e})"));
                self.dirty.overlay = true;
            }
        }
    }

    /// Pede a trava real da tela (botão Bloquear). O shell
    /// NÃO desenha tela de bloqueio: quem trava é o
    /// compositor próprio (relógio + PAM, ADR 0052 — consome
    /// o pedido no tick da sessão local) ou, no `run()`
    /// standalone sobre o Niri, o swaylock (ext-session-lock
    /// com PAM). Sem nenhum dos dois, o pedido vira erro
    /// visível nas configurações rápidas, nunca um overlay
    /// que finge bloquear.
    pub fn lock_session(&mut self) {
        self.lock_requested = true;
        self.close_overlay();
    }

    /// Consome o pedido de trava pendente, se houver.
    pub fn take_lock_request(&mut self) -> bool {
        std::mem::take(&mut self.lock_requested)
    }

    /// Registra que a trava não pôde ser feita (o `run()`
    /// standalone sem swaylock disponível).
    pub fn lock_failed(&mut self, reason: &str) {
        self.quick_status = Some(format!("não foi possível bloquear ({reason})"));
        self.dirty.overlay = true;
    }

    /// Logout (botão Sair das QS, ADR 0055): pede `Quit` ao
    /// gestor de janelas — no compositor próprio vai pelo IPC
    /// (`shutdown_requested` → sequência de encerramento com
    /// KD_TEXT), no Niri é o `Quit` dele. Sem gestor,
    /// registra o erro — não encerra nada por conta própria.
    pub fn logout(&mut self) {
        match self.niri.send_action(&Action::Quit {
            skip_confirmation: false,
        }) {
            Ok(()) => log::info!("logout pedido ao gestor de janelas"),
            Err(e) => {
                self.quick_status = Some(format!("não foi possível sair ({e})"));
                self.dirty.overlay = true;
            }
        }
    }

    /// Marca o overlay para redesenhar (após entrada do usuário).
    pub fn request_overlay_redraw(&mut self) {
        self.dirty.overlay = true;
    }

    /// Cena do painel.
    pub fn panel_scene(&mut self, renderer: &mut dyn Renderer) -> Scene {
        self.panel.build_scene(&self.theme, renderer)
    }

    /// Cena do dock.
    pub fn dock_scene(&mut self, renderer: &mut dyn Renderer) -> Scene {
        self.dock
            .build_scene(&self.theme, &mut self.icons, renderer)
    }

    /// Cena do overlay aberto (ou cena vazia sem overlay).
    pub fn overlay_scene(&mut self, renderer: &mut dyn Renderer) -> Scene {
        match self.overlay {
            Some(OverlayKind::Overview) => {
                self.overview.clock_text = self.panel.clock_text();
                let mut scene = self.overview.build_scene(
                    &self.theme,
                    &self.catalog,
                    &mut self.icons,
                    renderer,
                );
                // Dock visível embaixo na overview (referência):
                // a mesma cena do dock, transladada para o
                // rodapé da tela cheia. Visual — o clique segue
                // sendo da overview (cartões/busca/workspaces).
                let dock_scene = self
                    .dock
                    .build_scene(&self.theme, &mut self.icons, renderer);
                let dy = self.overview.height as i32 - self.dock.height as i32;
                scene.extend_translated(&dock_scene, 0, dy);
                scene
            }
            Some(OverlayKind::Grid) => {
                // Grade com painel e dock visíveis (mockup
                // AppGrid): mesma cena do painel/dock por
                // cima, launcher realçado.
                let mut scene = self
                    .grid
                    .build_scene(&self.theme, &mut self.icons, renderer);
                let panel_scene = self.panel.build_scene(&self.theme, renderer);
                scene.extend_translated(&panel_scene, 0, 0);
                let dock_scene = self
                    .dock
                    .build_scene(&self.theme, &mut self.icons, renderer);
                let dy = self.grid.height as i32 - self.dock.height as i32;
                scene.extend_translated(&dock_scene, 0, dy);
                scene
            }
            Some(OverlayKind::QuickSettings) => self.quick_settings_scene(renderer),
            Some(OverlayKind::DateMenu) => self.date_menu_scene(renderer),
            Some(OverlayKind::Runner) => {
                let (w, h) = (self.width(), self.overview.height);
                self.runner
                    .build_scene(&self.theme, &mut self.icons, w, h, renderer)
            }
            Some(OverlayKind::About) => about_scene(&self.theme, self.width()),
            None => Scene::new(),
        }
    }

    fn width(&self) -> u32 {
        self.overview.width
    }

    /// Cena de configurações rápidas (Fase 6): linhas montadas a
    /// partir dos snapshots reais, com toggles funcionais e
    /// "indisponível" onde não há serviço/hardware.
    pub fn quick_settings_scene(&mut self, renderer: &mut dyn Renderer) -> Scene {
        let battery_pct = match &self.indicators.battery {
            polvo_system::indicators::BatteryState::Present { level_pct, .. } => Some(*level_pct),
            polvo_system::indicators::BatteryState::Unavailable => None,
        };
        let (network, bluetooth, audio, power, brightness) = (
            self.network.clone(),
            self.bluetooth.clone(),
            self.audio.clone(),
            self.power.clone(),
            self.brightness.clone(),
        );
        let input = QuickSettingsInput {
            network: &network,
            bluetooth: &bluetooth,
            audio: &audio,
            power: &power,
            brightness: &brightness,
            dark_mode: self.config.theme == "dark",
            do_not_disturb: self.config.do_not_disturb,
            airplane_mode: self.config.airplane_mode,
            notification_count: self.notification_count(),
        };
        let theme = self.theme;
        let width = self.width();
        let status = self.quick_status.clone();
        quick_settings::scene(
            &input,
            battery_pct,
            status.as_deref(),
            &theme,
            width,
            renderer,
            &mut self.glyphs,
        )
    }

    /// Cena do calendário/notificações (mockup DateMenu).
    pub fn date_menu_scene(&mut self, renderer: &mut dyn Renderer) -> Scene {
        use polvo_renderer::{Rect, TextStyle};
        match self.notifications.center().lock() {
            Ok(center) => {
                let theme = self.theme;
                let status = self.quick_status.clone();
                let width = self.width();
                date_menu::scene(
                    &self.date_menu,
                    &center,
                    &self.clock,
                    self.config.do_not_disturb,
                    status.as_deref(),
                    &theme,
                    width,
                    renderer,
                    &mut self.glyphs,
                )
            }
            Err(_) => {
                let mut scene = Scene::new();
                scene.fill_rect(Rect::new(0, 0, self.width(), 200), self.theme.overlay_bg, 0);
                scene.text(
                    "Central de notificações travada",
                    24,
                    24,
                    TextStyle::new(16.0, self.theme.danger),
                    None,
                );
                scene
            }
        }
    }
}

/// Cena "Sobre" — cartão popup com informação real do
/// binário (etapa visual 2: raio 20, sombra de popup).
pub fn about_scene(theme: &Theme, width: u32) -> Scene {
    use polvo_renderer::{FontWeight, Rect, TextStyle};
    let mut scene = Scene::new();
    scene.clear(polvo_renderer::Color::rgba(0, 0, 0, 0));
    let w = 420.min(width.saturating_sub(16));
    let card = Rect::new((width as i32 - w as i32) / 2, 40, w, 180);
    widgets::popup_shadow(&mut scene, card, crate::metrics::RADIUS_POPUP);
    scene.fill_rect(card, theme.popup_bg, crate::metrics::RADIUS_POPUP);
    scene.text(
        polvo_core::NAME,
        card.x + 20,
        card.y + 20,
        TextStyle::new(crate::metrics::FONT_PAGE, theme.card_text).weight(FontWeight::Semibold),
        None,
    );
    scene.text(
        &format!("Versão {}", polvo_core::VERSION),
        card.x + 20,
        card.y + 56,
        TextStyle::new(crate::metrics::FONT_BODY, theme.card_text),
        None,
    );
    scene.text(
        "Shell — painel, dock, overview, grade, busca,",
        card.x + 20,
        card.y + 88,
        TextStyle::new(crate::metrics::FONT_BODY, theme.card_text_dim),
        None,
    );
    scene.text(
        "configurações rápidas e notificações.",
        card.x + 20,
        card.y + 110,
        TextStyle::new(crate::metrics::FONT_BODY, theme.card_text_dim),
        None,
    );
    scene.text(
        "Esc fecha",
        card.x + 20,
        card.y + 144,
        TextStyle::new(crate::metrics::FONT_SECONDARY, theme.card_text_dim),
        None,
    );
    scene
}
