//! Cliente Wayland — FASE 2.
//!
//! Conexão real ao servidor Wayland (`wayland-client` 0.31 +
//! `wayland-protocols-wlr` 0.3), enumeração de saídas, superfície
//! layer-shell e eventos de entrada. Sem `smithay-client-toolkit`
//! nesta fase (ver `docs/decisions/0005-wayland-client-fase2.md`).
//!
//! Limite honesto: neste host não há GPU, sessão Wayland nem Niri,
//! então `Client::connect` falha aqui com `Error::Wayland` e a
//! superfície real só será provada na ISO do Polvo OS / máquina com
//! sessão Wayland. Tudo o que é testável sem sessão (falha limpa de
//! conexão, máquina de estado de saídas, validação de `LayerConfig`,
//! fila de entrada) tem teste.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::io::Read;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use polvo_core::{Error, Result};
use wayland_client::{
    backend::ReadEventsGuard,
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry,
        wl_seat, wl_shm, wl_shm_pool, wl_surface,
    },
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::{self, WpFractionalScaleManagerV1},
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::{self, WpViewport},
    wp_viewporter::{self, WpViewporter},
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, ZwlrLayerSurfaceV1},
};

/// Uma saída de vídeo, como o compositor a descreve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputInfo {
    /// Nome dado pelo compositor (`wl_output.name`, ex. "HDMI-A-1").
    pub name: String,
    pub make: String,
    pub model: String,
    pub width: u32,
    pub height: u32,
    /// Fator de escala (1 = 100%).
    pub scale: u32,
    /// Taxa de atualização em mHz (60000 = 60 Hz); 0 = desconhecida.
    pub refresh: i32,
}

/// Um global anunciado pelo compositor no `wl_registry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalInfo {
    pub name: u32,
    pub interface: String,
    pub version: u32,
}

/// Classificação dos globais que o Polvo conhece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalKind {
    Compositor,
    Shm,
    Output,
    Seat,
    LayerShell,
    XdgWmBase,
    /// `wp_fractional_scale_manager_v1` (staging): escala
    /// fracionária por superfície (Fase 7, ver ADR 0014).
    FractionalScaleManager,
    /// `wp_viewporter` (estável): mapeia o buffer para o
    /// tamanho lógico da superfície (Fase 7).
    Viewporter,
    Other(String),
}

impl GlobalKind {
    pub fn from_interface(interface: &str) -> Self {
        match interface {
            "wl_compositor" => Self::Compositor,
            "wl_shm" => Self::Shm,
            "wl_output" => Self::Output,
            "wl_seat" => Self::Seat,
            "zwlr_layer_shell_v1" => Self::LayerShell,
            "xdg_wm_base" => Self::XdgWmBase,
            "wp_fractional_scale_manager_v1" => Self::FractionalScaleManager,
            "wp_viewporter" => Self::Viewporter,
            other => Self::Other(other.to_string()),
        }
    }
}

/// Camada da layer-shell (painel = Top, dock = Bottom, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    Background,
    Bottom,
    Top,
    Overlay,
}

impl From<LayerKind> for zwlr_layer_shell_v1::Layer {
    fn from(kind: LayerKind) -> Self {
        match kind {
            LayerKind::Background => Self::Background,
            LayerKind::Bottom => Self::Bottom,
            LayerKind::Top => Self::Top,
            LayerKind::Overlay => Self::Overlay,
        }
    }
}

/// Interatividade de teclado da superfície.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardMode {
    None,
    Exclusive,
    OnDemand,
}

impl From<KeyboardMode> for zwlr_layer_surface_v1::KeyboardInteractivity {
    fn from(mode: KeyboardMode) -> Self {
        match mode {
            KeyboardMode::None => Self::None,
            KeyboardMode::Exclusive => Self::Exclusive,
            KeyboardMode::OnDemand => Self::OnDemand,
        }
    }
}

/// Configuração de uma superfície layer-shell (painel, dock, overlay).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerConfig {
    /// Namespace (ex. "polvo-panel"); identifica a superfície.
    pub namespace: String,
    pub layer: LayerKind,
    pub anchor_top: bool,
    pub anchor_bottom: bool,
    pub anchor_left: bool,
    pub anchor_right: bool,
    /// Largura pedida; 0 = o compositor decide (ex. largura total
    /// quando ancorado à esquerda e à direita).
    pub width: u32,
    /// Altura pedida; 0 = o compositor decide.
    pub height: u32,
    /// Zona exclusiva (reserva espaço para outros clientes); -1 = ignorar.
    pub exclusive_zone: i32,
    pub keyboard: KeyboardMode,
}

impl LayerConfig {
    /// Padrão de painel superior: camada Top, ancorado em cima,
    /// esquerda e direita, altura 32, sem teclado.
    pub fn panel(namespace: &str) -> Self {
        Self {
            namespace: namespace.to_string(),
            layer: LayerKind::Top,
            anchor_top: true,
            anchor_bottom: false,
            anchor_left: true,
            anchor_right: true,
            width: 0,
            height: 32,
            exclusive_zone: 32,
            keyboard: KeyboardMode::None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.namespace.trim().is_empty() {
            return Err(Error::Wayland("LayerConfig: namespace vazio".to_string()));
        }
        if self.namespace.contains('\0') {
            return Err(Error::Wayland(
                "LayerConfig: namespace não pode conter NUL".to_string(),
            ));
        }
        Ok(())
    }

    fn anchor(&self) -> zwlr_layer_surface_v1::Anchor {
        let mut anchor = zwlr_layer_surface_v1::Anchor::empty();
        if self.anchor_top {
            anchor |= zwlr_layer_surface_v1::Anchor::Top;
        }
        if self.anchor_bottom {
            anchor |= zwlr_layer_surface_v1::Anchor::Bottom;
        }
        if self.anchor_left {
            anchor |= zwlr_layer_surface_v1::Anchor::Left;
        }
        if self.anchor_right {
            anchor |= zwlr_layer_surface_v1::Anchor::Right;
        }
        anchor
    }
}

/// Evento de entrada vindo do compositor, já traduzido para o
/// vocabulário do Polvo. Teclas chegam como keycode evdev (a
/// tradução para keysym é do `polvo-shell::keys`, por xkbcommon —
/// Fase 5; sem keymap, cai na tabela US da Fase 4).
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    PointerEnter {
        x: f64,
        y: f64,
    },
    PointerLeave,
    PointerMotion {
        x: f64,
        y: f64,
    },
    PointerButton {
        button: u32,
        pressed: bool,
    },
    Key {
        key: u32,
        pressed: bool,
        time: u32,
    },
    /// Máscaras de modificadores do `wl_keyboard` (para o estado
    /// xkb: depressed/latched/locked + grupo de layout).
    KeyboardModifiers {
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    },
    SeatCapabilities {
        pointer: bool,
        keyboard: bool,
    },
}

/// Estado interno do cliente: o que os `Dispatch` preenchem.
/// Os métodos `register_*`/`set_*`/`finish_*` são a máquina de
/// estado testável sem sessão; os `Dispatch` só os alimentam com
/// eventos do fio.
#[derive(Default)]
struct WaylandState {
    globals: Vec<GlobalInfo>,
    outputs: HashMap<u32, OutputInfo>,
    output_order: Vec<u32>,
    /// Último modo visto por saída (fallback do `Done`).
    last_mode: HashMap<u32, (u32, u32, i32)>,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layer_shell: Option<ZwlrLayerShellV1>,
    /// `xdg_wm_base` para janelas comuns (Configurações).
    xdg_wm_base: Option<XdgWmBase>,
    /// Tamanho confirmado do toplevel (0 = compositor decide).
    toplevel_size: Option<(u32, u32)>,
    toplevel_closed: bool,
    seat: Option<wl_seat::WlSeat>,
    output_proxies: HashMap<u32, wl_output::WlOutput>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    /// `wp_fractional_scale_manager_v1`, quando o compositor
    /// anuncia (Niri anuncia desde 0.1.7).
    fractional_scale_manager: Option<WpFractionalScaleManagerV1>,
    /// `wp_viewporter`, quando o compositor anuncia.
    viewporter: Option<WpViewporter>,
    /// Objeto de escala fracionária da superfície atual
    /// (`None` sem superfície ou sem o manager).
    fractional_scale: Option<WpFractionalScaleV1>,
    /// Viewport da superfície atual (`None` sem superfície
    /// ou sem o viewporter).
    viewport: Option<WpViewport>,
    /// Última escala preferida do compositor (evento
    /// `preferred_scale`, em unidades de 1/120). `None` =
    /// o compositor ainda não informou.
    preferred_scale: Option<f32>,
    input_events: VecDeque<InputEvent>,
    layer_size: Option<(u32, u32)>,
    layer_closed: bool,
    /// Ids de buffers shm que o compositor já liberou (`release`).
    released_buffers: Vec<u32>,
    /// String do keymap (formato XKB v1) enviada pelo compositor
    /// no evento `Keymap` do `wl_keyboard`. O `Client::take_keymap`
    /// a consome; sem ela, o shell usa a tabela US (Fase 4).
    keymap: Option<String>,
}

impl WaylandState {
    fn note_global(&mut self, name: u32, interface: String, version: u32) {
        if let Some(g) = self.globals.iter_mut().find(|g| g.name == name) {
            g.interface = interface;
            g.version = version;
        } else {
            self.globals.push(GlobalInfo {
                name,
                interface,
                version,
            });
        }
    }

    fn register_output(&mut self, id: u32) {
        self.outputs.entry(id).or_insert_with(|| OutputInfo {
            name: format!("output-{id}"),
            make: String::new(),
            model: String::new(),
            width: 0,
            height: 0,
            scale: 1,
            refresh: 0,
        });
        if !self.output_order.contains(&id) {
            self.output_order.push(id);
        }
    }

    fn set_output_name(&mut self, id: u32, name: String) {
        self.register_output(id);
        if let Some(o) = self.outputs.get_mut(&id) {
            o.name = name;
        }
    }

    fn set_output_geometry(&mut self, id: u32, make: String, model: String) {
        self.register_output(id);
        if let Some(o) = self.outputs.get_mut(&id) {
            o.make = make;
            o.model = model;
        }
    }

    fn set_output_mode(&mut self, id: u32, width: u32, height: u32, refresh: i32, current: bool) {
        self.register_output(id);
        self.last_mode.insert(id, (width, height, refresh));
        if current {
            if let Some(o) = self.outputs.get_mut(&id) {
                o.width = width;
                o.height = height;
                o.refresh = refresh;
            }
        }
    }

    fn set_output_scale(&mut self, id: u32, scale: u32) {
        self.register_output(id);
        if let Some(o) = self.outputs.get_mut(&id) {
            o.scale = scale.max(1);
        }
    }

    /// `wl_output.done`: se nenhum modo corrente foi visto, usa o
    /// último modo anunciado (o compositor nem sempre marca `current`
    /// antes do `done`).
    fn finish_output(&mut self, id: u32) {
        self.register_output(id);
        let needs_fallback = self.outputs.get(&id).map(|o| o.width == 0).unwrap_or(false);
        if needs_fallback {
            if let Some(&(w, h, r)) = self.last_mode.get(&id) {
                if let Some(o) = self.outputs.get_mut(&id) {
                    o.width = w;
                    o.height = h;
                    o.refresh = r;
                }
            }
        }
    }

    fn outputs_sorted(&self) -> Vec<OutputInfo> {
        let mut ids = self.output_order.clone();
        ids.sort_unstable();
        ids.iter()
            .filter_map(|id| self.outputs.get(id).cloned())
            .collect()
    }

    /// Id da saída primária (menor nome de registry), ou `None`
    /// sem saídas. É a saída que a layer-surface usa quando o
    /// compositor não escolhe outra — antes, `create_layer_surface`
    /// pegava `output_proxies.values().next()`, ordem arbitrária
    /// do `HashMap` que podia divergir da saída usada para escala
    /// e tamanho. Fase 7.
    fn primary_output_id(&self) -> Option<u32> {
        self.output_order.iter().min().copied()
    }

    /// Proxy da saída primária, para `get_layer_surface`.
    fn primary_output_proxy(&self) -> Option<wl_output::WlOutput> {
        self.primary_output_id()
            .and_then(|id| self.output_proxies.get(&id).cloned())
    }

    /// Registra a escala preferida do compositor (`preferred_scale`,
    /// numerador sobre 120: 120 = 1.0, 180 = 1.5). Zero é inválido
    /// e ignorado; valores absurdos são limitados a [0.25, 8.0].
    fn note_preferred_scale(&mut self, scale_120: u32) {
        if scale_120 == 0 {
            return;
        }
        self.preferred_scale = Some((scale_120 as f32 / 120.0).clamp(0.25, 8.0));
    }

    /// Escala efetiva desta superfície: a fracionária preferida
    /// quando o caminho fracionário está ativo (objetos de escala
    /// fracionária **e** viewport criados — sem viewporter o buffer
    /// não pode ser mapeado para o tamanho lógico e a escala
    /// fracionária seria exibida errada); senão a escala inteira
    /// da primeira saída; senão 1.0.
    fn effective_scale(&self) -> f32 {
        let fractional_active = self.fractional_scale.is_some() && self.viewport.is_some();
        let output_scale = self.outputs_sorted().first().map(|o| o.scale).unwrap_or(1);
        pick_effective_scale(self.preferred_scale, fractional_active, output_scale)
    }

    fn record_input(&mut self, event: InputEvent) {
        self.input_events.push_back(event);
    }

    fn take_input_events(&mut self) -> Vec<InputEvent> {
        self.input_events.drain(..).collect()
    }

    /// Registra que o compositor liberou um buffer shm.
    fn note_buffer_released(&mut self, id: u32) {
        if !self.released_buffers.contains(&id) {
            self.released_buffers.push(id);
        }
    }

    /// Ids liberados desde a última drenagem (limpa a lista).
    fn take_released_buffers(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.released_buffers)
    }

    /// Guarda a string do keymap do compositor (lida do fd).
    fn set_keymap(&mut self, keymap: String) {
        self.keymap = Some(keymap);
    }

    /// Consome o keymap guardado (ou `None` se o compositor não
    /// enviou nenhum).
    fn take_keymap(&mut self) -> Option<String> {
        self.keymap.take()
    }
}

/// Decisão pura da escala efetiva (Fase 7): a fracionária
/// preferida só vale com o caminho fracionário ativo; sem ele, a
/// escala inteira da saída. Separada para ser testável sem
/// compositor (os objetos de protocolo não existem sem conexão).
fn pick_effective_scale(preferred: Option<f32>, fractional_active: bool, output_scale: u32) -> f32 {
    if fractional_active {
        if let Some(s) = preferred {
            return s;
        }
    }
    output_scale.max(1) as f32
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                state.note_global(name, interface.clone(), version);
                match GlobalKind::from_interface(&interface) {
                    GlobalKind::Compositor => {
                        state.compositor =
                            Some(registry.bind::<wl_compositor::WlCompositor, _, _>(
                                name,
                                version,
                                qh,
                                (),
                            ));
                    }
                    GlobalKind::Shm => {
                        state.shm =
                            Some(registry.bind::<wl_shm::WlShm, _, _>(name, version, qh, ()));
                    }
                    GlobalKind::Output => {
                        state.register_output(name);
                        let o = registry.bind::<wl_output::WlOutput, _, _>(name, version, qh, name);
                        state.output_proxies.insert(name, o);
                    }
                    GlobalKind::Seat => {
                        state.seat =
                            Some(registry.bind::<wl_seat::WlSeat, _, _>(name, version, qh, ()));
                    }
                    GlobalKind::LayerShell => {
                        // zwlr_layer_shell_v1 v5 existe no fio; o
                        // código gerado aqui cobre até v4.
                        state.layer_shell = Some(registry.bind::<ZwlrLayerShellV1, _, _>(
                            name,
                            version.min(4),
                            qh,
                            (),
                        ));
                    }
                    GlobalKind::FractionalScaleManager => {
                        state.fractional_scale_manager =
                            Some(registry.bind::<WpFractionalScaleManagerV1, _, _>(
                                name,
                                version.min(1),
                                qh,
                                (),
                            ));
                    }
                    GlobalKind::Viewporter => {
                        state.viewporter =
                            Some(registry.bind::<WpViewporter, _, _>(name, version.min(1), qh, ()));
                    }
                    GlobalKind::XdgWmBase => {
                        state.xdg_wm_base =
                            Some(registry.bind::<XdgWmBase, _, _>(name, version.min(6), qh, ()));
                    }
                    GlobalKind::Other(_) => {}
                }
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.globals.retain(|g| g.name != name);
                state.outputs.remove(&name);
                state.output_order.retain(|&id| id != name);
                state.output_proxies.remove(&name);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = *id;
        match event {
            wl_output::Event::Geometry { make, model, .. } => {
                state.set_output_geometry(id, make, model);
            }
            wl_output::Event::Mode {
                flags,
                width,
                height,
                refresh,
            } => {
                let current =
                    matches!(flags, WEnum::Value(m) if m.contains(wl_output::Mode::Current));
                state.set_output_mode(id, width as u32, height as u32, refresh, current);
            }
            wl_output::Event::Scale { factor } => {
                state.set_output_scale(id, factor as u32);
            }
            wl_output::Event::Name { name } => {
                state.set_output_name(id, name);
            }
            wl_output::Event::Description { .. } => {}
            wl_output::Event::Done => {
                state.finish_output(id);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_seat::Event::Capabilities { capabilities } => {
                let pointer = matches!(capabilities, WEnum::Value(c) if c.contains(wl_seat::Capability::Pointer));
                let keyboard = matches!(capabilities, WEnum::Value(c) if c.contains(wl_seat::Capability::Keyboard));
                state.record_input(InputEvent::SeatCapabilities { pointer, keyboard });
                if pointer && state.pointer.is_none() {
                    if let Some(seat) = state.seat.clone() {
                        state.pointer = Some(seat.get_pointer(qh, ()));
                    }
                }
                if keyboard && state.keyboard.is_none() {
                    if let Some(seat) = state.seat.clone() {
                        state.keyboard = Some(seat.get_keyboard(qh, ()));
                    }
                }
            }
            wl_seat::Event::Name { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x,
                surface_y,
                ..
            } => state.record_input(InputEvent::PointerEnter {
                x: surface_x,
                y: surface_y,
            }),
            wl_pointer::Event::Leave { .. } => {
                state.record_input(InputEvent::PointerLeave);
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.record_input(InputEvent::PointerMotion {
                x: surface_x,
                y: surface_y,
            }),
            wl_pointer::Event::Button {
                button,
                state: btn_state,
                ..
            } => state.record_input(InputEvent::PointerButton {
                button,
                pressed: matches!(btn_state, WEnum::Value(wl_pointer::ButtonState::Pressed)),
            }),
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                // Só o formato XKB v1 interessa; o fd é lido aqui
                // (string pequena, uma vez por sessão) e guardado
                // para o `Client::take_keymap`.
                if matches!(format, WEnum::Value(wl_keyboard::KeymapFormat::XkbV1)) {
                    if let Some(keymap) = read_keymap_fd(fd, size) {
                        state.set_keymap(keymap);
                    }
                }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                state.record_input(InputEvent::KeyboardModifiers {
                    depressed: mods_depressed,
                    latched: mods_latched,
                    locked: mods_locked,
                    group,
                });
            }
            wl_keyboard::Event::Key {
                key,
                state: key_state,
                time,
                ..
            } => {
                state.record_input(InputEvent::Key {
                    key,
                    pressed: matches!(key_state, WEnum::Value(wl_keyboard::KeyState::Pressed)),
                    time,
                });
            }
            _ => {}
        }
    }
}

/// Lê a string do keymap do fd do evento `Keymap` (limitada a
/// 1 MiB; keymaps reais têm dezenas de KiB). `None` se o fd não
/// puder ser lido ou não for UTF-8 válido (o shell usa o
/// fallback US).
fn read_keymap_fd(fd: OwnedFd, size: u32) -> Option<String> {
    let cap = (size as usize).min(1 << 20);
    let file = std::fs::File::from(fd);
    let mut buf = Vec::with_capacity(cap);
    // `take` limita a leitura ao tamanho anunciado.
    file.take(cap as u64).read_to_end(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

impl Dispatch<wl_buffer::WlBuffer, u32> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            state.note_buffer_released(*id);
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        layer_surface: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                layer_surface.ack_configure(serial);
                state.layer_size = Some((width, height));
                // Caminho fracionário: o viewport mapeia o buffer
                // (em px físicos) para o tamanho lógico que o
                // compositor configurou. Sem isto, o buffer seria
                // exibido no tamanho físico (grande demais).
                if width > 0 && height > 0 {
                    if let Some(viewport) = &state.viewport {
                        viewport.set_destination(width as i32, height as i32);
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                state.layer_closed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.note_preferred_scale(scale);
        }
    }
}

impl Dispatch<WpFractionalScaleManagerV1, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: wp_fractional_scale_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewporter, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &WpViewporter,
        _: wp_viewporter::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &WpViewport,
        _: wp_viewport::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// Interfaces sem eventos que o Polvo precisa vincular: o `Dispatch`
// existe só porque criar o objeto exige a implementação.
impl Dispatch<wl_compositor::WlCompositor, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_region::WlRegion, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgWmBase, ()> for WaylandState {
    fn event(
        _: &mut Self,
        wm_base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Ping do compositor: responder pong ou ele mata o cliente.
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for WaylandState {
    fn event(
        _: &mut Self,
        surface: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if width > 0 && height > 0 {
                    state.toplevel_size = Some((width as u32, height as u32));
                }
            }
            xdg_toplevel::Event::Close => {
                state.toplevel_closed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrLayerShellV1, ()> for WaylandState {
    fn event(
        _state: &mut Self,
        _: &ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Há uma sessão Wayland neste processo?
/// Verdadeiro só se `WAYLAND_DISPLAY` estiver definido e não vazio.
pub fn wayland_display() -> Option<String> {
    std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

/// Cliente Wayland conectado a um compositor.
pub struct Client {
    conn: Connection,
    queue: EventQueue<WaylandState>,
    state: WaylandState,
    surface: Option<wl_surface::WlSurface>,
    layer_surface: Option<ZwlrLayerSurfaceV1>,
    xdg_surface: Option<XdgSurface>,
    xdg_toplevel: Option<XdgToplevel>,
    /// Buffers shm vivos, em ordem de criação (id, buffer).
    shm_buffers: VecDeque<(u32, wl_buffer::WlBuffer)>,
    next_buffer_id: u32,
}

impl Client {
    /// Conecta ao compositor indicado pelo ambiente e enumera os
    /// globais e as saídas (dois roundtrips: o segundo traz os
    /// eventos de `wl_output`/`wl_seat` após o bind).
    pub fn connect() -> Result<Self> {
        let display = wayland_display().ok_or_else(|| {
            Error::Wayland(
                "WAYLAND_DISPLAY não definido: nenhuma sessão Wayland neste ambiente".to_string(),
            )
        })?;
        let conn = Connection::connect_to_env().map_err(|e| {
            Error::Wayland(format!(
                "não foi possível conectar ao display {display}: {e}"
            ))
        })?;
        let mut queue: EventQueue<WaylandState> = conn.new_event_queue();
        let qh = queue.handle();
        let _registry = conn.display().get_registry(&qh, ());
        let mut state = WaylandState::default();
        queue
            .roundtrip(&mut state)
            .map_err(|e| Error::Wayland(format!("falha no roundtrip inicial: {e}")))?;
        queue
            .roundtrip(&mut state)
            .map_err(|e| Error::Wayland(format!("falha no roundtrip de saídas: {e}")))?;
        Ok(Self {
            conn,
            queue,
            state,
            surface: None,
            layer_surface: None,
            xdg_surface: None,
            xdg_toplevel: None,
            shm_buffers: VecDeque::new(),
            next_buffer_id: 0,
        })
    }

    /// Saídas conhecidas, em ordem de anúncio.
    pub fn outputs(&self) -> Vec<OutputInfo> {
        self.state.outputs_sorted()
    }

    pub fn globals(&self) -> &[GlobalInfo] {
        &self.state.globals
    }

    pub fn has_compositor(&self) -> bool {
        self.state.compositor.is_some()
    }

    pub fn has_layer_shell(&self) -> bool {
        self.state.layer_shell.is_some()
    }

    /// Escala preferida do compositor (`preferred_scale`), se o
    /// caminho fracionário estiver ativo e o evento já chegou.
    pub fn preferred_scale(&self) -> Option<f32> {
        self.state.preferred_scale
    }

    /// Escala efetiva da superfície (fracionária preferida quando
    /// ativa, senão a inteira da primeira saída, senão 1.0).
    pub fn effective_scale(&self) -> f32 {
        self.state.effective_scale()
    }

    /// O compositor anuncia escala fracionária + viewporter?
    pub fn has_fractional_scale(&self) -> bool {
        self.state.fractional_scale_manager.is_some() && self.state.viewporter.is_some()
    }

    /// Tamanho confirmado pelo compositor no último `configure`
    /// da layer-surface (0,0 = ainda sem configure).
    pub fn layer_size(&self) -> Option<(u32, u32)> {
        self.state.layer_size
    }

    pub fn layer_closed(&self) -> bool {
        self.state.layer_closed
    }

    /// Drena os eventos de entrada acumulados, em ordem.
    pub fn take_input_events(&mut self) -> Vec<InputEvent> {
        self.state.take_input_events()
    }

    /// Despacha os eventos já lidos do socket.
    ///
    /// Atenção: isto **não lê** o socket (ver ADR 0010) — o loop
    /// precisa de `prepare_read` + `poll` + `read_events` para
    /// receber eventos novos. A Fase 4 chamava só este método e,
    /// numa sessão real, nunca receberia entrada.
    pub fn dispatch_pending(&mut self) -> Result<usize> {
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| Error::Wayland(format!("dispatch_pending falhou: {e}")))
    }

    /// Prepara a leitura do socket Wayland (guarda de sincronização
    /// do `wayland-client`). Criar o guard **antes** do `poll` é
    /// obrigatório (ver docs do `ReadEventsGuard`). Retorna `None`
    /// quando a fila interna precisa ser despachada primeiro — aí
    /// o chamador chama `dispatch_pending()` e tenta de novo.
    pub fn prepare_read(&self) -> Option<ReadEventsGuard> {
        self.conn.prepare_read()
    }

    /// Fd do socket Wayland, para `poll()` (via `AsFd`).
    pub fn poll_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }

    /// Lê os eventos do socket (após o `poll` indicar leitura) e
    /// os enfileira para `dispatch_pending()`. `WouldBlock` (nada
    /// para ler) vira `Ok(0)`.
    ///
    /// Função associada (sem `&self`): o guard já toma o
    /// `&Client` emprestado, e pedir `&mut self` aqui impediria
    /// o chamador de passar o guard.
    pub fn read_events(guard: ReadEventsGuard) -> Result<usize> {
        use wayland_client::backend::WaylandError;
        match guard.read() {
            Ok(n) => Ok(n),
            Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(Error::Wayland(format!("read_events falhou: {e}"))),
        }
    }

    /// Consome a string do keymap enviada pelo compositor (evento
    /// `Keymap`), se houver. Uma vez por sessão, na prática.
    pub fn take_keymap(&mut self) -> Option<String> {
        self.state.take_keymap()
    }

    /// Envia o que está pendente, espera a resposta do compositor
    /// e despacha os eventos recebidos.
    pub fn roundtrip(&mut self) -> Result<usize> {
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|e| Error::Wayland(format!("roundtrip falhou: {e}")))
    }

    /// Cria uma superfície layer-shell (`wl_surface` + layer-surface)
    /// segundo `config` e espera o `configure` inicial. A saída usada
    /// é a primária (menor nome de registry); sem saída, a superfície
    /// fica sem `output` (o compositor escolhe). Escala (Fase 7):
    /// com `wp_fractional_scale_manager_v1` + `wp_viewporter`, a
    /// escala exata vem por `preferred_scale`; sem eles, a escala
    /// inteira da saída via `set_buffer_scale`.
    pub fn create_layer_surface(&mut self, config: &LayerConfig) -> Result<()> {
        config.validate()?;
        if self.layer_surface.is_some() {
            return Err(Error::Wayland(
                "já existe uma layer-surface neste cliente".to_string(),
            ));
        }
        let compositor = self.state.compositor.clone().ok_or_else(|| {
            Error::Wayland("wl_compositor não anunciado pelo compositor".to_string())
        })?;
        let layer_shell = self.state.layer_shell.clone().ok_or_else(|| {
            Error::Wayland(
                "zwlr_layer_shell_v1 não anunciado: o compositor não oferece layer-shell"
                    .to_string(),
            )
        })?;
        let qh = self.queue.handle();
        let surface = compositor.create_surface(&qh, ());
        // Saída primária determinística (menor nome de registry) —
        // a mesma usada para escala e tamanho (Fase 7).
        let output = self.state.primary_output_proxy();
        let layer_surface = layer_shell.get_layer_surface(
            &surface,
            output.as_ref(),
            config.layer.into(),
            config.namespace.clone(),
            &qh,
            (),
        );
        layer_surface.set_anchor(config.anchor());
        layer_surface.set_size(config.width, config.height);
        layer_surface.set_exclusive_zone(config.exclusive_zone);
        layer_surface.set_keyboard_interactivity(config.keyboard.into());
        // Escala (Fase 7, ver ADR 0014): com manager fracionário
        // E viewporter, o compositor informa a escala exata por
        // `preferred_scale` e o viewport mapeia o buffer para o
        // tamanho lógico. Sem os dois, vale a escala inteira da
        // saída via `set_buffer_scale` — sem ela, o buffer em px
        // físicos seria exibido no tamanho físico (grande demais
        // em saídas HiDPI inteiras).
        if let (Some(manager), Some(viewporter)) = (
            self.state.fractional_scale_manager.clone(),
            self.state.viewporter.clone(),
        ) {
            self.state.fractional_scale = Some(manager.get_fractional_scale(&surface, &qh, ()));
            self.state.viewport = Some(viewporter.get_viewport(&surface, &qh, ()));
        } else {
            let int_scale = self
                .state
                .outputs_sorted()
                .first()
                .map(|o| o.scale.max(1) as i32)
                .unwrap_or(1);
            surface.set_buffer_scale(int_scale);
        }
        surface.commit();
        self.surface = Some(surface);
        self.layer_surface = Some(layer_surface);
        // O `configure` inicial chega aqui (e é confirmado no handler).
        self.roundtrip()?;
        Ok(())
    }

    /// Cria uma janela comum (`xdg_toplevel`) com título e
    /// app_id, tamanho inicial pedido ao compositor. A
    /// entrada chega pelos mesmos `InputEvent` e o quadro
    /// vai por `present_shm` — é a janela do
    /// `polvo-settings`. Sem `xdg_wm_base`, erro claro.
    pub fn create_toplevel(&mut self, title: &str, app_id: &str) -> Result<()> {
        if self.surface.is_some() {
            return Err(Error::Wayland(
                "já existe uma superfície neste cliente".to_string(),
            ));
        }
        let compositor = self.state.compositor.clone().ok_or_else(|| {
            Error::Wayland("wl_compositor não anunciado pelo compositor".to_string())
        })?;
        let wm_base = self.state.xdg_wm_base.clone().ok_or_else(|| {
            Error::Wayland("xdg_wm_base não anunciado pelo compositor".to_string())
        })?;
        let qh = self.queue.handle();
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title(title.to_string());
        toplevel.set_app_id(app_id.to_string());
        if let (Some(manager), Some(viewporter)) = (
            self.state.fractional_scale_manager.clone(),
            self.state.viewporter.clone(),
        ) {
            self.state.fractional_scale = Some(manager.get_fractional_scale(&surface, &qh, ()));
            self.state.viewport = Some(viewporter.get_viewport(&surface, &qh, ()));
        } else {
            let int_scale = self
                .state
                .outputs_sorted()
                .first()
                .map(|o| o.scale.max(1) as i32)
                .unwrap_or(1);
            surface.set_buffer_scale(int_scale);
        }
        surface.commit();
        self.surface = Some(surface);
        self.xdg_surface = Some(xdg_surface);
        self.xdg_toplevel = Some(toplevel);
        self.roundtrip()?;
        Ok(())
    }

    /// Tamanho confirmado do toplevel, se o compositor mandou.
    pub fn toplevel_size(&self) -> Option<(u32, u32)> {
        self.state.toplevel_size
    }

    /// O compositor pediu para fechar o toplevel?
    pub fn toplevel_closed(&self) -> bool {
        self.state.toplevel_closed
    }

    pub fn has_xdg_wm_base(&self) -> bool {
        self.state.xdg_wm_base.is_some()
    }

    /// Destrói o toplevel e a superfície, se existirem.
    pub fn close_toplevel(&mut self) {
        for (_, buffer) in self.shm_buffers.drain(..) {
            buffer.destroy();
        }
        self.state.fractional_scale.take();
        self.state.viewport.take();
        if let Some(toplevel) = self.xdg_toplevel.take() {
            toplevel.destroy();
        }
        if let Some(xdg_surface) = self.xdg_surface.take() {
            xdg_surface.destroy();
        }
        if let Some(surface) = self.surface.take() {
            surface.destroy();
        }
        let _ = self.roundtrip();
        let _ = self.conn.flush();
    }

    /// Define a região de entrada da superfície (px lógicos):
    /// só esse retângulo recebe ponteiro; o resto atravessa
    /// para a janela embaixo. `None` volta à superfície
    /// inteira. É o que faz o dock flutuante não roubar clique
    /// da faixa transparente ao redor da pílula.
    pub fn set_input_region(&mut self, rect: Option<(i32, i32, i32, i32)>) {
        let (Some(surface), Some(compositor)) =
            (self.surface.clone(), self.state.compositor.clone())
        else {
            return;
        };
        let qh = self.queue.handle();
        match rect {
            Some((x, y, w, h)) => {
                let region = compositor.create_region(&qh, ());
                region.add(x, y, w, h);
                surface.set_input_region(Some(&region));
                region.destroy();
            }
            None => surface.set_input_region(None),
        }
        surface.commit();
        let _ = self.conn.flush();
    }

    /// Destrói a layer-surface e a superfície, se existirem.
    pub fn close_layer_surface(&mut self) {
        for (_, buffer) in self.shm_buffers.drain(..) {
            buffer.destroy();
        }
        // Objetos de escala/viewport morrem antes da superfície.
        self.state.fractional_scale.take();
        self.state.viewport.take();
        if let Some(layer_surface) = self.layer_surface.take() {
            layer_surface.destroy();
        }
        if let Some(surface) = self.surface.take() {
            surface.destroy();
        }
        // Best-effort: envia os destroys; sem sessão, ignora o erro.
        let _ = self.roundtrip();
        let _ = self.conn.flush();
    }

    /// Há uma layer-surface criada neste cliente?
    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    /// Ponteiro bruto do `wl_display` desta conexão, para EGL
    /// (`GlesRenderer::new_from_wayland`). Válido enquanto o
    /// cliente viver. Exige a feature `system` do wayland-client.
    pub fn raw_display_ptr(&self) -> *mut c_void {
        self.conn.backend().display_ptr() as *mut c_void
    }

    /// Ponteiro bruto do `wl_surface` da layer-surface, para EGL.
    /// `None` sem superfície criada.
    pub fn raw_surface_ptr(&self) -> Option<*mut c_void> {
        self.surface
            .as_ref()
            .map(|s| s.id().as_ptr() as *mut c_void)
    }

    /// Apresenta um quadro do renderizador por software via shm.
    ///
    /// Cria um arquivo temporário com os pixels ARGB (ordem nativa
    /// little-endian — a mesma do framebuffer de software), um
    /// `wl_shm_pool`, um `wl_buffer` (`Argb8888`), anexa à
    /// superfície, danifica tudo e confirma. Buffers liberados pelo
    /// compositor (`release`) são destruídos; no máximo 3 buffers
    /// vivos por superfície (o mais antigo é destruído se o
    /// compositor não liberar — risco de 1 quadro rasgado sob
    /// compositor travado, em troca de memória limitada).
    ///
    /// O fd do pool vive até depois do `flush` (o backend guarda
    /// o número cru até o envio) — soltá-lo antes é pedir o fd
    /// errado no servidor (ver o teste do backend abaixo).
    pub fn present_shm(&mut self, width: u32, height: u32, pixels: &[u32]) -> Result<()> {
        let surface = self.surface.clone().ok_or_else(|| {
            Error::Wayland("present_shm sem superfície: crie a layer-surface primeiro".to_string())
        })?;
        let shm =
            self.state.shm.clone().ok_or_else(|| {
                Error::Wayland("wl_shm não anunciado pelo compositor".to_string())
            })?;
        if width == 0 || height == 0 {
            return Err(Error::Wayland("present_shm: dimensão zero".to_string()));
        }
        let count = width
            .checked_mul(height)
            .ok_or_else(|| Error::Wayland("present_shm: dimensões grandes demais".to_string()))?;
        if pixels.len() as u64 != count as u64 {
            return Err(Error::Wayland(format!(
                "present_shm: pixels tem {}, esperado {count}",
                pixels.len()
            )));
        }
        let stride = width
            .checked_mul(4)
            .and_then(|s| i32::try_from(s).ok())
            .ok_or_else(|| Error::Wayland("present_shm: stride grande demais".to_string()))?;
        let size = stride
            .checked_mul(height as i32)
            .ok_or_else(|| Error::Wayland("present_shm: buffer grande demais".to_string()))?;

        let id = self.next_buffer_id;
        self.next_buffer_id = self.next_buffer_id.wrapping_add(1);
        // ARGB8888 do wl_shm é little-endian nativo no alvo
        // (x86_64/aarch64); os u32 do framebuffer já estão
        // nessa ordem.
        #[cfg(target_endian = "little")]
        let bytes: &[u8] =
            unsafe { std::slice::from_raw_parts(pixels.as_ptr() as *const u8, pixels.len() * 4) };
        #[cfg(target_endian = "big")]
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        #[cfg(target_endian = "big")]
        let bytes: &[u8] = &bytes;
        let fd = create_pool_file(id, bytes)?;
        let qh = self.queue.handle();
        let pool = shm.create_pool(fd.as_fd(), size, &qh, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            stride,
            wl_shm::Format::Argb8888,
            &qh,
            id,
        );
        pool.destroy();
        // Destrói os buffers que o compositor já liberou.
        let released = self.state.take_released_buffers();
        self.shm_buffers.retain(|(bid, buf)| {
            if released.contains(bid) {
                buf.destroy();
                false
            } else {
                true
            }
        });
        // Limite de buffers vivos.
        while self.shm_buffers.len() >= 3 {
            if let Some((_, old)) = self.shm_buffers.pop_front() {
                old.destroy();
            }
        }
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width as i32, height as i32);
        surface.commit();
        self.shm_buffers.push_back((id, buffer));
        self.conn
            .flush()
            .map_err(|e| Error::Wayland(format!("present_shm: flush falhou: {e}")))?;
        // Só agora o fd pode fechar: o pedido já foi enviado.
        drop(fd);
        Ok(())
    }
}

/// Cria o arquivo do pool shm com os pixels e devolve o fd.
///
/// O arquivo PRECISA abrir leitura+escrita (`O_RDWR`): o
/// compositor mapeia o pool com `PROT_READ|PROT_WRITE` e um fd
/// só-escrita falha o `mmap` com EACCES. O `File::create` abre
/// `O_WRONLY` — foi a causa do `wl_shm: error 2: Failed to
/// mmap fd` do Ciclo 6 (Fase 19), que matava o polvo-shell em
/// toda sessão gráfica sem GLES (o software nunca apresentou um
/// quadro). O unlink imediato mantém o fd válido (o pool usa o
/// fd); o `id` desambigua painel/dock (mesmo pid, contadores
/// separados).
fn create_pool_file(id: u32, bytes: &[u8]) -> Result<OwnedFd> {
    use std::io::Write;
    let path = std::env::temp_dir().join(format!("polvo-shm-{}-{id}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .map_err(|e| Error::Wayland(format!("present_shm: não criou arquivo temporário: {e}")))?;
    file.write_all(bytes)
        .map_err(|e| Error::Wayland(format!("present_shm: não escreveu pixels: {e}")))?;
    let fd = OwnedFd::from(file);
    let _ = std::fs::remove_file(&path);
    Ok(fd)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Testes que mexem em variável de ambiente rodam em paralelo por
    // padrão no mesmo binário de teste; o lock serializa para não
    // haver corrida entre eles.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn no_display_means_no_wayland() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("WAYLAND_DISPLAY");
        assert_eq!(wayland_display(), None);
        assert!(matches!(Client::connect(), Err(Error::Wayland(_))));
    }

    #[test]
    fn empty_display_counts_as_no_wayland() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("WAYLAND_DISPLAY", "   ");
        assert_eq!(wayland_display(), None);
        std::env::remove_var("WAYLAND_DISPLAY");
    }

    #[test]
    fn bogus_display_fails_cleanly() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("WAYLAND_DISPLAY", "wayland-inexistente-polvo");
        // Sem socket: erro tratado, nunca pânico.
        assert!(matches!(Client::connect(), Err(Error::Wayland(_))));
        std::env::remove_var("WAYLAND_DISPLAY");
    }

    #[test]
    fn output_info_holds_data() {
        let o = OutputInfo {
            name: "eDP-1".to_string(),
            make: "ACME".to_string(),
            model: "Panel".to_string(),
            width: 1366,
            height: 768,
            scale: 1,
            refresh: 60000,
        };
        assert_eq!(o.name, "eDP-1");
        assert_eq!(o.refresh, 60000);
    }

    #[test]
    fn global_kind_classification() {
        assert_eq!(
            GlobalKind::from_interface("zwlr_layer_shell_v1"),
            GlobalKind::LayerShell
        );
        assert_eq!(
            GlobalKind::from_interface("xdg_wm_base"),
            GlobalKind::XdgWmBase
        );
        assert_eq!(
            GlobalKind::from_interface("wl_drm"),
            GlobalKind::Other("wl_drm".to_string())
        );
    }

    #[test]
    fn layer_config_panel_defaults() {
        let cfg = LayerConfig::panel("polvo-panel");
        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.layer, LayerKind::Top);
        assert_eq!(cfg.height, 32);
        assert_eq!(cfg.exclusive_zone, 32);
        assert_eq!(cfg.keyboard, KeyboardMode::None);
    }

    #[test]
    fn layer_config_rejects_empty_namespace() {
        let mut cfg = LayerConfig::panel("polvo-panel");
        cfg.namespace = "  ".to_string();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn layer_kind_conversions() {
        assert_eq!(
            zwlr_layer_shell_v1::Layer::Top,
            zwlr_layer_shell_v1::Layer::from(LayerKind::Top)
        );
        assert_eq!(
            zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive,
            zwlr_layer_surface_v1::KeyboardInteractivity::from(KeyboardMode::Exclusive)
        );
    }

    #[test]
    fn output_state_machine_current_mode_wins() {
        let mut state = WaylandState::default();
        state.register_output(7);
        state.set_output_name(7, "HDMI-A-1".to_string());
        state.set_output_geometry(7, "ACME".to_string(), "Panel".to_string());
        // Modo não-corrente primeiro, depois o corrente.
        state.set_output_mode(7, 1024, 768, 60000, false);
        state.set_output_mode(7, 1920, 1080, 60000, true);
        state.set_output_scale(7, 2);
        state.finish_output(7);
        let outputs = state.outputs_sorted();
        assert_eq!(outputs.len(), 1);
        assert_eq!(outputs[0].name, "HDMI-A-1");
        assert_eq!(outputs[0].width, 1920);
        assert_eq!(outputs[0].height, 1080);
        assert_eq!(outputs[0].scale, 2);
    }

    #[test]
    fn output_state_machine_done_falls_back_to_last_mode() {
        let mut state = WaylandState::default();
        state.register_output(3);
        // Nenhum modo marcado como corrente: o Done usa o último.
        state.set_output_mode(3, 1366, 768, 60000, false);
        state.finish_output(3);
        let outputs = state.outputs_sorted();
        assert_eq!(outputs[0].width, 1366);
        assert_eq!(outputs[0].height, 768);
    }

    #[test]
    fn global_kind_classifies_fractional_scale_and_viewporter() {
        assert_eq!(
            GlobalKind::from_interface("wp_fractional_scale_manager_v1"),
            GlobalKind::FractionalScaleManager
        );
        assert_eq!(
            GlobalKind::from_interface("wp_viewporter"),
            GlobalKind::Viewporter
        );
    }

    #[test]
    fn preferred_scale_converts_120ths() {
        let mut state = WaylandState::default();
        assert!(state.preferred_scale.is_none());
        state.note_preferred_scale(120);
        assert_eq!(state.preferred_scale, Some(1.0));
        state.note_preferred_scale(180);
        assert_eq!(state.preferred_scale, Some(1.5));
        state.note_preferred_scale(150);
        assert_eq!(state.preferred_scale, Some(1.25));
        state.note_preferred_scale(240);
        assert_eq!(state.preferred_scale, Some(2.0));
        // Zero é inválido e não apaga a última válida.
        state.note_preferred_scale(0);
        assert_eq!(state.preferred_scale, Some(2.0));
        // Absurdo é limitado a 8.0.
        state.note_preferred_scale(120 * 100);
        assert_eq!(state.preferred_scale, Some(8.0));
    }

    #[test]
    fn primary_output_is_smallest_registry_id() {
        let mut state = WaylandState::default();
        assert_eq!(state.primary_output_id(), None);
        state.register_output(9);
        state.register_output(4);
        state.register_output(7);
        assert_eq!(state.primary_output_id(), Some(4));
        // A ordem de anúncio não importa; a ordenação é por id.
        let outputs = state.outputs_sorted();
        assert_eq!(outputs[0].name, "output-4");
    }

    #[test]
    fn pick_effective_scale_branches() {
        // Sem nada: 1.0.
        assert_eq!(pick_effective_scale(None, false, 1), 1.0);
        // Saída inteira 2x sem caminho fracionário: 2.0.
        assert_eq!(pick_effective_scale(None, false, 2), 2.0);
        // Preferida 1.5 sem caminho ativo: NÃO vale (sem viewporter
        // o buffer não seria mapeado) — segue a inteira.
        assert_eq!(pick_effective_scale(Some(1.5), false, 2), 2.0);
        // Caminho ativo + preferida: a fracionária vence.
        assert_eq!(pick_effective_scale(Some(1.5), true, 2), 1.5);
        // Caminho ativo sem preferida ainda: cai para a inteira.
        assert_eq!(pick_effective_scale(None, true, 2), 2.0);
        // Escala de saída 0 (nunca deveria acontecer): 1.0.
        assert_eq!(pick_effective_scale(None, false, 0), 1.0);
    }

    #[test]
    fn effective_scale_state_falls_back_to_output() {
        let mut state = WaylandState::default();
        assert_eq!(state.effective_scale(), 1.0);
        state.register_output(3);
        state.set_output_scale(3, 2);
        assert_eq!(state.effective_scale(), 2.0);
        // Preferida registrada, mas sem objetos de protocolo: a
        // fracionária não vale (o `pick_effective_scale` cobre o
        // ramo ativo; aqui só o fallback é exercitável).
        state.note_preferred_scale(180);
        assert_eq!(state.effective_scale(), 2.0);
    }

    #[test]
    fn input_events_drain_in_order() {
        let mut state = WaylandState::default();
        state.record_input(InputEvent::PointerMotion { x: 10.0, y: 20.0 });
        state.record_input(InputEvent::Key {
            key: 30,
            pressed: true,
            time: 123,
        });
        let events = state.take_input_events();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[0],
            InputEvent::PointerMotion { x: 10.0, y: 20.0 }
        ));
        assert!(state.take_input_events().is_empty());
    }

    #[test]
    fn buffer_release_tracking() {
        let mut state = WaylandState::default();
        assert!(state.take_released_buffers().is_empty());
        state.note_buffer_released(3);
        state.note_buffer_released(3); // duplicata não duplica
        state.note_buffer_released(5);
        assert_eq!(state.take_released_buffers(), vec![3, 5]);
        assert!(state.take_released_buffers().is_empty());
    }

    #[test]
    fn global_remove_cleans_output() {
        let mut state = WaylandState::default();
        state.note_global(9, "wl_output".to_string(), 4);
        state.register_output(9);
        state.set_output_name(9, "DP-1".to_string());
        state.globals.retain(|g| g.name != 9);
        state.outputs.remove(&9);
        state.output_order.retain(|&id| id != 9);
        assert!(state.outputs_sorted().is_empty());
    }

    #[test]
    fn keymap_stored_and_taken() {
        let mut state = WaylandState::default();
        assert!(state.take_keymap().is_none());
        state.set_keymap("xkb_keymap {}".to_string());
        assert_eq!(state.take_keymap().as_deref(), Some("xkb_keymap {}"));
        assert!(state.take_keymap().is_none());
    }

    #[test]
    fn read_keymap_fd_reads_file() {
        let dir = std::env::temp_dir().join(format!("polvo-keymap-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keymap.xkb");
        std::fs::write(&path, "xkb_keymap {\n};").unwrap();
        let size = std::fs::metadata(&path).unwrap().len() as u32;
        let file = std::fs::File::open(&path).unwrap();
        let fd = OwnedFd::from(file);
        assert_eq!(
            read_keymap_fd(fd, size).as_deref(),
            Some("xkb_keymap {\n};")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn modifiers_event_is_queued() {
        let mut state = WaylandState::default();
        state.record_input(InputEvent::KeyboardModifiers {
            depressed: 1,
            latched: 0,
            locked: 0,
            group: 0,
        });
        let events = state.take_input_events();
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            InputEvent::KeyboardModifiers { depressed: 1, .. }
        ));
    }

    /// O arquivo do pool criado pelo `present_shm`
    /// (`create_pool_file`) tem que aceitar `mmap` com as flags
    /// do Smithay (`PROT_READ|PROT_WRITE`, `MAP_SHARED`).
    /// FALHA sem o fix (o `File::create` abre `O_WRONLY` e o
    /// `mmap` morre com EACCES — o `Failed to mmap fd` do
    /// Ciclo 6) e PASSA com ele.
    #[test]
    fn present_shm_file_mmaps_with_smithay_flags() {
        use std::os::fd::AsRawFd;
        let width = 1920u32;
        let height = 32u32;
        let pixels = vec![0u32; (width * height) as usize];
        let stride = (width * 4) as i32;
        let size = stride * height as i32;
        let bytes: &[u8] =
            unsafe { std::slice::from_raw_parts(pixels.as_ptr() as *const u8, pixels.len() * 4) };
        let fd = create_pool_file(0, bytes).expect("não criou o arquivo do pool");
        assert_eq!(
            std::fs::metadata(format!("/proc/self/fd/{}", fd.as_raw_fd()))
                .unwrap()
                .len(),
            size as u64,
            "o arquivo do pool não tem o tamanho do pool"
        );
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        assert_ne!(
            ptr,
            libc::MAP_FAILED,
            "mmap do pool falhou: {}",
            std::io::Error::last_os_error()
        );
        unsafe { libc::munmap(ptr, size as usize) };
    }

    /// Estado mínimo para o experimento do fd do pool shm: só
    /// precisa existir para o `Dispatch` dos proxies usados.
    #[derive(Default)]
    struct ProbeState;

    impl Dispatch<wl_registry::WlRegistry, ()> for ProbeState {
        fn event(
            _state: &mut Self,
            _proxy: &wl_registry::WlRegistry,
            _event: wl_registry::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_shm::WlShm, ()> for ProbeState {
        fn event(
            _state: &mut Self,
            _proxy: &wl_shm::WlShm,
            _event: wl_shm::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_shm_pool::WlShmPool, ()> for ProbeState {
        fn event(
            _state: &mut Self,
            _proxy: &wl_shm_pool::WlShmPool,
            _event: wl_shm_pool::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_buffer::WlBuffer, ()> for ProbeState {
        fn event(
            _state: &mut Self,
            _proxy: &wl_buffer::WlBuffer,
            _event: wl_buffer::Event,
            _data: &(),
            _conn: &Connection,
            _qh: &QueueHandle<Self>,
        ) {
        }
    }

    /// Servidor falso mínimo: lê bytes + fds do socket com
    /// `recvmsg` (SCM_RIGHTS) e devolve, para cada fd recebido,
    /// o alvo do link `/proc/self/fd/<n>` — o que identifica o
    /// arquivo de origem. Não fala Wayland: basta para observar
    /// QUAL fd chega ao outro lado do socket.
    fn recv_fd_targets(stream: std::os::unix::net::UnixStream) -> Vec<String> {
        use std::os::fd::AsRawFd;
        let raw = stream.as_raw_fd();
        let tv = libc::timeval {
            tv_sec: 10,
            tv_usec: 0,
        };
        unsafe {
            libc::setsockopt(
                raw,
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                &tv as *const _ as *const libc::c_void,
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            );
        }
        let mut targets = Vec::new();
        let mut buf = [0u8; 4096];
        let mut ctrl = [0u8; 64];
        loop {
            let mut iov = libc::iovec {
                iov_base: buf.as_mut_ptr() as *mut libc::c_void,
                iov_len: buf.len(),
            };
            let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
            hdr.msg_iov = &mut iov;
            hdr.msg_iovlen = 1;
            hdr.msg_control = ctrl.as_mut_ptr() as *mut libc::c_void;
            hdr.msg_controllen = ctrl.len();
            let n = unsafe { libc::recvmsg(raw, &mut hdr, 0) };
            if n <= 0 {
                break;
            }
            let mut cmsg = unsafe { libc::CMSG_FIRSTHDR(&hdr) };
            while !cmsg.is_null() {
                let (level, ty, len) = unsafe {
                    (
                        (*cmsg).cmsg_level,
                        (*cmsg).cmsg_type,
                        (*cmsg).cmsg_len as usize,
                    )
                };
                if level == libc::SOL_SOCKET && ty == libc::SCM_RIGHTS {
                    let nfd = len.saturating_sub(unsafe { libc::CMSG_LEN(0) } as usize)
                        / std::mem::size_of::<std::os::fd::RawFd>();
                    let data = unsafe { libc::CMSG_DATA(cmsg) } as *const std::os::fd::RawFd;
                    for i in 0..nfd {
                        let rfd = unsafe { *data.add(i) };
                        let target = std::fs::read_link(format!("/proc/self/fd/{rfd}"))
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_else(|_| format!("(fd {rfd} sem link)"));
                        targets.push(target);
                        unsafe { libc::close(rfd) };
                    }
                }
                cmsg = unsafe { libc::CMSG_NXTHDR(&hdr, cmsg) };
            }
        }
        targets
    }

    /// O backend `system` (libwayland) do `wayland-client`
    /// preserva o fd do pool mesmo que ele feche antes do
    /// `flush` e o número seja reusado: o servidor recebe o
    /// arquivo do pool, não o decoy. Este teste é a falsificação
    /// da primeira hipótese do Ciclo 6 (fd fechado antes do
    /// flush → fd errado no servidor): o experimento mostrou o
    /// pool chegando intacto, então a causa real era outra — o
    /// `File::create` (`O_WRONLY`) e o `mmap` com EACCES (ver
    /// `present_shm_file_mmaps_with_smithay_flags`). O
    /// `present_shm` segura o fd até depois do flush de qualquer
    /// forma (o backend guarda o número cru até o envio, e outro
    /// backend pode não preservar — ver o comentário do
    /// `shm_buffer` no `test_client.rs` do compositor).
    #[test]
    fn wayland_client_preserves_pool_fd_across_close_before_flush() {
        use std::os::fd::{AsFd, AsRawFd};
        use std::os::unix::net::UnixStream;

        let (client_stream, server_stream) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || recv_fd_targets(server_stream));

        let conn = Connection::from_socket(client_stream).unwrap();
        let queue = conn.new_event_queue::<ProbeState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        // Global falso (nome 1, versão 1): o cliente não valida;
        // basta para enfileirar o `create_pool`.
        let shm = registry.bind::<wl_shm::WlShm, (), ProbeState>(1, 1, &qh, ());

        let width = 1280u32;
        let height = 32u32;
        let stride = (width * 4) as i32;
        let size = stride * height as i32;
        let pixels = vec![0u32; (width * height) as usize];

        // Réplica do `present_shm` ANTES do fix: o fd do pool
        // fecha no fim do bloco, ANTES do `flush()`.
        let pool_fd_no;
        {
            use std::io::Write;
            let path = std::env::temp_dir().join(format!("polvo-shm-probe-{}", std::process::id()));
            let mut file = std::fs::File::create(&path).unwrap();
            let bytes: &[u8] = unsafe {
                std::slice::from_raw_parts(pixels.as_ptr() as *const u8, pixels.len() * 4)
            };
            file.write_all(bytes).unwrap();
            let fd = OwnedFd::from(file);
            pool_fd_no = fd.as_raw_fd();
            let _ = std::fs::remove_file(&path);
            let pool = shm.create_pool(fd.as_fd(), size, &qh, ());
            let _buffer = pool.create_buffer(
                0,
                width as i32,
                height as i32,
                stride,
                wl_shm::Format::Argb8888,
                &qh,
                (),
            );
            pool.destroy();
        }
        // Reuso determinístico do número: abre arquivos até um
        // deles pegar o número do pool (o menor fd livre).
        let mut decoys = Vec::new();
        for i in 0..64 {
            let f = std::fs::File::create(
                std::env::temp_dir().join(format!("polvo-decoy-{}-{i}", std::process::id())),
            )
            .unwrap();
            let same = f.as_raw_fd() == pool_fd_no;
            decoys.push(f);
            if same {
                break;
            }
        }
        assert!(
            decoys.iter().any(|f| f.as_raw_fd() == pool_fd_no),
            "o decoy não reusou o fd {pool_fd_no} do pool"
        );
        queue.flush().unwrap();
        drop(queue);
        drop(conn);
        drop(decoys);
        let received = server.join().unwrap();
        // O servidor recebeu o POOL (o backend preservou o fd
        // apesar do close + reuso do número antes do flush) —
        // não o decoy.
        assert!(
            received.iter().any(|t| t.contains("polvo-shm-probe")),
            "esperava o fd do pool no servidor; recebido: {received:?}"
        );
        assert!(
            !received.iter().any(|t| t.contains("polvo-decoy")),
            "o servidor não devia receber o decoy; recebido: {received:?}"
        );
        for i in 0..64 {
            let _ = std::fs::remove_file(
                std::env::temp_dir().join(format!("polvo-decoy-{}-{i}", std::process::id())),
            );
        }
    }
}
