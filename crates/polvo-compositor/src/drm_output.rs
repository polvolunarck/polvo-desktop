//! `DrmCompositor` por saída com apresentação de quadros.
//!
//! Fase 11 (ADR 0020): cada saída do modelo tem um
//! `OutputCompositor`, que guarda a máquina de estados do
//! quadro (ocioso → enfileirado → apresentado), o dano
//! acumulado e, quando há GPU, o `DrmCompositor` real do
//! Smithay (GBM + EGL + GLES).
//!
//! Fase 12 (ADR 0022): `present_frame` compõe os elementos
//! das superfícies de verdade (toplevel/layer/popup, ver
//! `server::render_elements`) em vez de só limpar a tela; o
//! `DrmDeviceNotifier` (vblank/page-flip) sai daqui para o
//! loop (`take_notifier`), que avança a máquina de quadros
//! (`frame_presented`); o dano acumulado é consumido a cada
//! quadro apresentado (o dano final por quadro continua sendo
//! do `OutputDamageTracker` interno do Smithay).
//!
//! Sem GPU neste host, o caminho real compila e linka, mas
//! falha limpo (`try_create` devolve `Unavailable` com o
//! motivo) — nenhum quadro é apresentado aqui. O que os
//! testes provam é a lógica: transições da máquina de
//! quadros, acúmulo e teto do dano, e a falha limpa.
//!
//! Limites honestos desta fase (ver STATUS.md):
//!
//! - Um `DrmDevice` por saída (cada `create_drm_compositor`
//!   abre o dispositivo): com várias saídas no mesmo card,
//!   há um dispositivo por saída em vez de um compartilhado
//!   — funciona para o alvo de uma saída; o compartilhamento
//!   é trabalho futuro.
//! - O `DrmCompositor` é criado por saída a partir do modo
//!   corrente; trocar de modo em tempo de execução não é
//!   suportado (a saída teria de ser recriada).
//! - O dano final por quadro é do `OutputDamageTracker`
//!   interno do Smithay, não do nosso `FrameDamage` (o nosso
//!   só decide SE há quadro para apresentar).

use std::fs::OpenOptions;
use std::os::fd::OwnedFd;
use std::time::Instant;

use drm::control::{connector, crtc, Device as ControlDevice, Mode as DrmMode, ModeTypeFlags};
use drm_fourcc::DrmFourcc;
use polvo_core::{Error, Result};
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmDeviceNotifier};
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::ImportDma;
use smithay::output::{Mode as SmithayMode, Output, PhysicalProperties, Subpixel};
use smithay::utils::Size;

use crate::output::OutputState;

/// O `DrmCompositor` concreto do Polvo (GBM + GLES, dado de
/// usuário `()`).
pub type GbmDrmCompositor =
    DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

/// Cor de fundo da sessão (Fase 28): o fundo do tema do
/// shell, `#0a1929` (ver `polvo-shell/src/theme.rs`) — NÃO
/// preto. Com modeset OK e nenhum cliente, a tela mostra
/// esta cor: é a diferença visível entre "compositor de pé
/// sem clientes" e "tela preta morta" no hardware real.
pub const BACKGROUND_COLOR: [f32; 4] = [10.0 / 255.0, 25.0 / 255.0, 41.0 / 255.0, 1.0];

/// Estado de apresentação de uma saída.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameState {
    /// Sem quadro pendente (ocioso).
    Idle,
    /// Quadro renderizado e enfileirado, aguardando o vsync.
    Queued,
    /// Quadro apresentado (o vsync chegou).
    Presented,
}

/// Dano acumulado de uma saída, em px físicos.
///
/// Retângulos `(x, y, largura, altura)`. Acima do teto, vira
/// dano total (o quadro inteiro é redesenhado) — o mesmo
/// princípio do `merge_damage` do `polvo-renderer`.
#[derive(Debug, Default, Clone)]
pub struct FrameDamage {
    rects: Vec<(i32, i32, i32, i32)>,
    full: bool,
}

impl FrameDamage {
    /// Teto de retângulos antes de virar dano total.
    pub const MAX_RECTS: usize = 32;

    /// Acumula um retângulo de dano.
    pub fn add(&mut self, rect: (i32, i32, i32, i32)) {
        if self.full {
            return;
        }
        if self.rects.len() >= Self::MAX_RECTS {
            self.full = true;
            self.rects.clear();
            return;
        }
        self.rects.push(rect);
    }

    /// Dano total?
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Quantos retângulos acumulados.
    pub fn len(&self) -> usize {
        self.rects.len()
    }

    /// Sem dano?
    pub fn is_empty(&self) -> bool {
        !self.full && self.rects.is_empty()
    }

    /// Marca dano total: o próximo quadro redesenha tudo.
    pub fn mark_full(&mut self) {
        self.full = true;
        self.rects.clear();
    }

    /// Consome o dano acumulado (para o próximo quadro).
    pub fn take(&mut self) -> (Vec<(i32, i32, i32, i32)>, bool) {
        let rects = std::mem::take(&mut self.rects);
        let full = std::mem::replace(&mut self.full, false);
        (rects, full)
    }
}

/// Estado de construção do compositor de uma saída.
#[derive(Debug)]
pub enum OutputCompositorState {
    /// Sem dispositivo (ainda não tentado, ou a criação
    /// falhou — o motivo está registrado, não escondido).
    Unavailable {
        /// Por que não há compositor (ex.: sem `/dev/dri`).
        reason: String,
    },
    /// Dispositivo existe no modelo, compositor ainda não criado.
    Pending {
        /// Caminho do dispositivo DRM (ex.: `/dev/dri/card0`).
        device_path: String,
        /// Saída do modelo.
        output: OutputState,
    },
    /// Compositor criado e pronto para apresentar.
    Active {
        /// O `DrmCompositor` real do Smithay, em caixa: ele é
        /// ordens de magnitude maior que as outras variantes
        /// e o clippy (`large_enum_variant`) exige o `Box`.
        compositor: Box<GbmDrmCompositor>,
        /// A saída Wayland do Smithay.
        output: Output,
        /// O notificador de vblank/page-flip do dispositivo
        /// (fonte do loop — ver `take_notifier`). `None` depois
        /// de retirado para o loop.
        notifier: Option<DrmDeviceNotifier>,
        /// O CRTC desta saída (o `DrmEvent::VBlank` do loop
        /// chega com ele — é assim que o loop sabe qual saída
        /// apresentou o quadro).
        crtc: crtc::Handle,
    },
}

/// Um `DrmCompositor` por saída, com a sua máquina de quadros.
pub struct OutputCompositor {
    state: OutputCompositorState,
    frame: FrameState,
    damage: FrameDamage,
    frames_presented: u64,
    frames_queued: u64,
    last_present: Option<Instant>,
}

impl OutputCompositor {
    /// Compositor pendente: dispositivo e saída conhecidos,
    /// nada criado ainda (a criação é `try_create`).
    pub fn new_pending(device_path: &str, output: OutputState) -> Self {
        Self {
            state: OutputCompositorState::Pending {
                device_path: device_path.to_string(),
                output,
            },
            frame: FrameState::Idle,
            damage: FrameDamage::default(),
            frames_presented: 0,
            frames_queued: 0,
            last_present: None,
        }
    }

    /// Compositor indisponível, com o motivo registrado.
    pub fn new_unavailable(reason: &str) -> Self {
        Self {
            state: OutputCompositorState::Unavailable {
                reason: reason.to_string(),
            },
            frame: FrameState::Idle,
            damage: FrameDamage::default(),
            frames_presented: 0,
            frames_queued: 0,
            last_present: None,
        }
    }

    /// O estado de construção.
    pub fn state(&self) -> &OutputCompositorState {
        &self.state
    }

    /// Está ativo (compositor real criado)?
    pub fn is_active(&self) -> bool {
        matches!(self.state, OutputCompositorState::Active { .. })
    }

    /// Estado do quadro.
    pub fn frame_state(&self) -> FrameState {
        self.frame
    }

    /// Dano acumulado.
    pub fn damage(&self) -> &FrameDamage {
        &self.damage
    }

    /// Quadros apresentados desde a criação.
    pub fn frames_presented(&self) -> u64 {
        self.frames_presented
    }

    /// Quadros enfileirados desde a criação.
    pub fn frames_queued(&self) -> u64 {
        self.frames_queued
    }

    /// Instante do último quadro apresentado, se houver.
    pub fn last_present(&self) -> Option<Instant> {
        self.last_present
    }

    /// Marca dano num retângulo (x, y, largura, altura).
    pub fn damage_rect(&mut self, rect: (i32, i32, i32, i32)) {
        self.damage.add(rect);
    }

    /// Marca dano total (o próximo quadro redesenha tudo).
    /// Usado na retomada da sessão (o conteúdo do front buffer
    /// pode ter sido perdido enquanto o seat estava pausado).
    pub fn force_full_damage(&mut self) {
        self.damage.mark_full();
    }

    /// O CRTC desta saída, se o compositor está ativo.
    pub fn crtc(&self) -> Option<crtc::Handle> {
        match &self.state {
            OutputCompositorState::Active { crtc, .. } => Some(*crtc),
            _ => None,
        }
    }

    /// Retira o notificador de vblank para o loop (o loop é quem
    /// o detém enquanto a sessão roda). `None` sem compositor
    /// ativo ou se já foi retirado.
    pub fn take_notifier(&mut self) -> Option<DrmDeviceNotifier> {
        match &mut self.state {
            OutputCompositorState::Active { notifier, .. } => notifier.take(),
            _ => None,
        }
    }

    /// Pede um quadro: `Idle` → `Queued`. Só vale com o
    /// compositor ativo; sem ele, erro `Compositor` (a sessão
    /// não deve pedir quadros sem saída real).
    pub fn request_frame(&mut self) -> Result<()> {
        if !self.is_active() {
            return Err(Error::Compositor(
                "quadro pedido sem compositor ativo".to_string(),
            ));
        }
        if self.frame != FrameState::Idle {
            return Err(Error::Compositor(
                "quadro já pendente (não é Idle)".to_string(),
            ));
        }
        self.frame = FrameState::Queued;
        Ok(())
    }

    /// Marca o quadro como apresentado (o vsync chegou):
    /// `Queued` → `Presented`, e o contador soma. Sem quadro
    /// enfileirado, erro. Com o compositor ativo, avisa o
    /// `DrmCompositor` (`frame_submitted`).
    pub fn frame_presented(&mut self) -> Result<()> {
        if self.frame != FrameState::Queued {
            return Err(Error::Compositor(
                "nenhum quadro enfileirado para apresentar".to_string(),
            ));
        }
        if let OutputCompositorState::Active { compositor, .. } = &mut self.state {
            compositor
                .frame_submitted()
                .map_err(|e| Error::Compositor(format!("frame_submitted: {e}")))?;
        }
        self.frame = FrameState::Presented;
        self.frames_presented += 1;
        self.last_present = Some(Instant::now());
        Ok(())
    }

    /// Volta para `Idle` após o quadro apresentado ter sido
    /// consumido pela sessão (o próximo `request_frame` vale).
    pub fn acknowledge_presented(&mut self) {
        if self.frame == FrameState::Presented {
            self.frame = FrameState::Idle;
        }
    }

    /// Tenta criar o `DrmCompositor` real: abre o dispositivo
    /// DRM, escolhe conector + CRTC + modo, cria a superfície
    /// DRM, o GBM, o EGL + GLES e o compositor. Sem GPU (ou
    /// sem permissão, ou sem modo), o estado vira
    /// `Unavailable` com o motivo — falha limpa, nunca pânico.
    pub fn try_create(&mut self) -> Result<()> {
        let OutputCompositorState::Pending {
            device_path,
            output,
        } = &self.state
        else {
            return Err(Error::Compositor(
                "try_create só vale para um compositor pendente".to_string(),
            ));
        };
        let device_path = device_path.clone();
        let output = output.clone();
        let result = create_drm_compositor(&device_path, &output);
        self.finish_create(result)
    }

    /// Tenta criar o `DrmCompositor` real com o dispositivo
    /// aberto pela sessão libseat (`TakeDevice` — ver
    /// `backend::open_drm_via_session`), em vez de abrir
    /// `/dev/dri/card*` diretamente. É o caminho da Fase 15
    /// (ADR 0028): o seatd/logind abre o nó para a sessão
    /// ativa. Sem sessão, sem dispositivo ou sem master, o
    /// estado vira `Unavailable` com o motivo — falha limpa.
    pub fn try_create_via_session(
        &mut self,
        session: &mut smithay::backend::session::libseat::LibSeatSession,
    ) -> Result<()> {
        let OutputCompositorState::Pending {
            device_path,
            output,
        } = &self.state
        else {
            return Err(Error::Compositor(
                "try_create_via_session só vale para um compositor pendente".to_string(),
            ));
        };
        let device_path = device_path.clone();
        let output = output.clone();
        let fd = match crate::backend::open_drm_via_session(session, &device_path) {
            Ok(fd) => fd,
            Err(e) => {
                let reason = e.to_string();
                self.state = OutputCompositorState::Unavailable { reason };
                return Err(e);
            }
        };
        let result = create_drm_compositor_from_fd(fd, &device_path, &output);
        self.finish_create(result)
    }

    /// Cria o `DrmCompositor` a partir de um fd já aberto
    /// (o da sessão, compartilhado com o EGL — ver
    /// `ServerState::init_graphics_with_session`). É o caminho
    /// que o compositor usa: o fd vem de UMA abertura via
    /// `TakeDevice` e é clonado (`dup`) para o EGL e para cá
    /// — a 2ª abertura concorrente do mesmo nó falhava com
    /// EAGAIN (Ciclo 1 da Fase 15, ADR 0029). Sem sessão, use
    /// `try_create` (abre direto).
    pub fn try_create_from_fd(&mut self, fd: OwnedFd) -> Result<()> {
        let OutputCompositorState::Pending {
            device_path,
            output,
        } = &self.state
        else {
            return Err(Error::Compositor(
                "try_create_from_fd só vale para um compositor pendente".to_string(),
            ));
        };
        let device_path = device_path.clone();
        let output = output.clone();
        let result = create_drm_compositor_from_fd(fd, &device_path, &output);
        self.finish_create(result)
    }

    /// Aplica o resultado de uma criação: sucesso vira `Active`,
    /// erro vira `Unavailable` com o motivo. Núcleo comum de
    /// `try_create` e `try_create_via_session`.
    fn finish_create(
        &mut self,
        result: Result<(GbmDrmCompositor, Output, DrmDeviceNotifier, crtc::Handle)>,
    ) -> Result<()> {
        match result {
            Ok((compositor, smithay_output, notifier, crtc)) => {
                // Fase 28: dano inicial forçado. Sem isto, o
                // primeiro quadro só saía com dano de cliente
                // — modeset OK sem cliente = tela preta eterna
                // (a sessão nua no hardware real). Com o dano
                // total, o primeiro tick apresenta o fundo do
                // tema + cursor mesmo sem nenhum cliente.
                self.damage.mark_full();
                self.state = OutputCompositorState::Active {
                    compositor: Box::new(compositor),
                    output: smithay_output,
                    notifier: Some(notifier),
                    crtc,
                };
                Ok(())
            }
            Err(e) => {
                let reason = e.to_string();
                self.state = OutputCompositorState::Unavailable { reason };
                Err(e)
            }
        }
    }

    /// Renderiza e enfileira um quadro com os elementos das
    /// superfícies desta saída (toplevel/layer/popup, na ordem
    /// de empilhamento — ver `server::render_elements`): o
    /// caminho real de apresentação. O dano acumulado é
    /// consumido (o `DrmCompositor` decide o dano final por
    /// quadro com o `OutputDamageTracker` interno); o estado
    /// vai para `Queued` e o contador de enfileirados soma.
    /// Sem compositor ativo, erro. Sem dano acumulado, o quadro
    /// é pulado (`Ok(false)` — nada para apresentar).
    pub fn present_frame<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        elements: &[E],
    ) -> Result<bool> {
        let OutputCompositorState::Active { compositor, .. } = &mut self.state else {
            return Err(Error::Compositor(
                "apresentação sem compositor ativo".to_string(),
            ));
        };
        if self.damage.is_empty() {
            return Ok(false);
        }
        let result = compositor
            .render_frame(renderer, elements, BACKGROUND_COLOR, FrameFlags::DEFAULT)
            .map_err(|e| Error::Compositor(format!("render_frame: {e}")))?;
        if result.is_empty {
            // Nada mudou no quadro (o tracker não viu dano):
            // o dano acumulado era de algo já apresentado.
            self.damage.take();
            return Ok(false);
        }
        compositor
            .queue_frame(())
            .map_err(|e| Error::Compositor(format!("queue_frame: {e}")))?;
        self.damage.take();
        self.frame = FrameState::Queued;
        self.frames_queued += 1;
        Ok(true)
    }

    /// Renderiza e enfileira um quadro vazio (só a cor de
    /// fundo opaca): o caminho real de apresentação, sem
    /// elementos de superfície (só para forçar um quadro, ex.:
    /// na retomada da sessão). Delega para `present_frame`
    /// com a lista vazia. Sem compositor ativo, erro.
    pub fn present_empty_frame(&mut self, renderer: &mut GlesRenderer) -> Result<()> {
        let presented = self
            .present_frame::<smithay::backend::renderer::element::solid::SolidColorRenderElement>(
                renderer,
                &[],
            )?;
        if !presented {
            return Err(Error::Compositor(
                "quadro vazio (nada para apresentar)".to_string(),
            ));
        }
        Ok(())
    }
}

/// A cadeia real de criação do `DrmCompositor` (DRM → GBM →
/// EGL → GLES). Cada passo pode falhar com `Error::Compositor`.
/// Devolve também o notificador de vblank (para o loop) e o
/// CRTC da saída (para casar o `DrmEvent::VBlank` com a saída).
/// Abre o dispositivo diretamente (caminho sem sessão — ver
/// `create_drm_compositor_from_fd` para o caminho da sessão).
fn create_drm_compositor(
    device_path: &str,
    output_state: &OutputState,
) -> Result<(GbmDrmCompositor, Output, DrmDeviceNotifier, crtc::Handle)> {
    // O_RDWR, não `File::open` (só-leitura): os ioctls de
    // modeset (SET_MASTER, atomic commit) exigem o fd aberto
    // para escrita. Com fd só-leitura, o `DrmDeviceFd::new`
    // falha em "Unable to become drm master" e o teste de
    // estado atômico falha com EACCES — exatamente o que os
    // Ciclos 2–4 da Fase 14 mostraram (e a Fase 13 não viu,
    // sem logger e com a contagem contando falhas como sucesso).
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(device_path)
        .map_err(|e| Error::Compositor(format!("DRM {device_path}: {e}")))?;
    let owned_fd: OwnedFd = file.into();
    create_drm_compositor_from_fd(owned_fd, device_path, output_state)
}

/// A cadeia real de criação do `DrmCompositor` a partir de um
/// fd já aberto (o da sessão, via `TakeDevice` — Fase 15 —, ou
/// o direto). Núcleo de `create_drm_compositor`.
fn create_drm_compositor_from_fd(
    owned_fd: OwnedFd,
    device_path: &str,
    output_state: &OutputState,
) -> Result<(GbmDrmCompositor, Output, DrmDeviceNotifier, crtc::Handle)> {
    let fd = DrmDeviceFd::new(owned_fd.into());
    let (mut device, notifier) = DrmDevice::new(fd.clone(), false)
        .map_err(|e| Error::Compositor(format!("DrmDevice {device_path}: {e}")))?;
    let (connector_handle, crtc_handle, mode) =
        pick_connector_crtc(&fd, device_path, &output_state.name)?;
    let surface = device
        .create_surface(crtc_handle, mode, &[connector_handle])
        .map_err(|e| Error::Compositor(format!("DrmSurface {device_path}: {e}")))?;
    let gbm = GbmDevice::new(fd.clone())
        .map_err(|e| Error::Compositor(format!("GBM {device_path}: {e}")))?;
    let allocator = GbmAllocator::new(
        gbm.clone(),
        GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
    );
    let exporter = GbmFramebufferExporter::new(gbm.clone(), None);
    let egl_display = unsafe { EGLDisplay::new(gbm.clone()) }
        .map_err(|e| Error::Compositor(format!("EGLDisplay {device_path}: {e}")))?;
    let context = EGLContext::new(&egl_display)
        .map_err(|e| Error::Compositor(format!("EGLContext {device_path}: {e}")))?;
    let renderer = unsafe { GlesRenderer::new(context) }
        .map_err(|e| Error::Compositor(format!("GlesRenderer {device_path}: {e}")))?;
    let formats = renderer.dmabuf_formats();
    let smithay_mode = SmithayMode::from(mode);
    let smithay_output = Output::new(
        output_state.name.clone(),
        PhysicalProperties {
            size: Size::from((0, 0)),
            make: if output_state.make.is_empty() {
                "desconhecido".to_string()
            } else {
                output_state.make.clone()
            },
            model: if output_state.model.is_empty() {
                "desconhecido".to_string()
            } else {
                output_state.model.clone()
            },
            subpixel: Subpixel::Unknown,
        },
    );
    smithay_output.set_preferred(smithay_mode);
    smithay_output.change_current_state(Some(smithay_mode), None, None, None);
    let compositor = DrmCompositor::new(
        &smithay_output,
        surface,
        None,
        allocator,
        exporter,
        [DrmFourcc::Argb8888],
        formats,
        device.cursor_size(),
        Some(gbm),
    )
    .map_err(|e| Error::Compositor(format!("DrmCompositor {device_path}: {e}")))?;
    Ok((compositor, smithay_output, notifier, crtc_handle))
}

/// Um conector candidato à saída (Fase 28): o que a escolha
/// precisa saber, sem tocar o DRM — testável no host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorCandidate {
    /// Nome no formato da sonda (`HDMI-A-1`, `Virtual-1`...).
    pub name: String,
    /// Há um monitor ligado neste conector?
    pub connected: bool,
    /// Tem modos e um encoder com CRTC (dá para modeset)?
    pub eligible: bool,
}

/// Escolhe o conector de uma saída (Fase 28). Antes, o
/// primeiro conector com modos+CRTC ganhava — mesmo
/// desligado, mesmo sendo o conector de outra saída (com
/// vários `OutputCompositor`s, todos caíam no mesmo
/// conector). Agora, entre os elegíveis: conectado com o
/// nome da saída > conectado > nome da saída > qualquer um;
/// empate fica com o primeiro. `None` sem elegível.
pub fn choose_connector(candidates: &[ConnectorCandidate], wanted_name: &str) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.eligible)
        .max_by_key(|(index, c)| {
            // `max_by_key` devolve o ÚLTIMO máximo em empate;
            // o índice invertido faz o primeiro ganhar.
            (
                c.connected,
                c.name == wanted_name,
                std::cmp::Reverse(*index),
            )
        })
        .map(|(index, _)| index)
}

/// Escolhe conector + CRTC + modo para a saída `wanted_name`
/// (Fase 28, ver `choose_connector`), com o modo preferido
/// (ou o primeiro). Todos os candidatos e a escolha vão
/// para o log — no hardware real, "qual conector/modo/CRTC"
/// era invisível e a tela preta não tinha diagnóstico. Sem
/// nenhum conector conectado, o fallback é o elegível que
/// houver, com aviso explícito.
fn pick_connector_crtc(
    fd: &DrmDeviceFd,
    device_path: &str,
    wanted_name: &str,
) -> Result<(connector::Handle, crtc::Handle, DrmMode)> {
    let handles = fd
        .resource_handles()
        .map_err(|e| Error::Compositor(format!("{device_path}: recursos DRM: {e}")))?;
    struct Found {
        handle: connector::Handle,
        crtc: Option<crtc::Handle>,
        mode: Option<DrmMode>,
    }
    let mut candidates = Vec::new();
    let mut found = Vec::new();
    for handle in handles.connectors() {
        let info = match fd.get_connector(*handle, false) {
            Ok(info) => info,
            Err(e) => {
                log::warn!("{device_path}: conector {handle:?} ilegível ({e})");
                continue;
            }
        };
        let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
        let connected = info.state() == connector::State::Connected;
        let mode = if info.modes().is_empty() {
            None
        } else {
            let preferred = info
                .modes()
                .iter()
                .position(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
                .unwrap_or(0);
            Some(info.modes()[preferred])
        };
        // CRTC ligado ao encoder, ou o primeiro CRTC possível
        // dele: um conector válido ainda sem modeset (encoder
        // não ligado) era descartado pela escolha antiga.
        let crtc_handle = info.encoders().iter().find_map(|encoder_handle| {
            let encoder = fd.get_encoder(*encoder_handle).ok()?;
            encoder.crtc().or_else(|| {
                handles
                    .filter_crtcs(encoder.possible_crtcs())
                    .first()
                    .copied()
            })
        });
        let eligible = mode.is_some() && crtc_handle.is_some();
        log::info!(
            "{device_path}: conector {name} conectado={connected} modos={} crtc={crtc_handle:?} elegível={eligible}",
            info.modes().len()
        );
        candidates.push(ConnectorCandidate {
            name,
            connected,
            eligible,
        });
        found.push(Found {
            handle: *handle,
            crtc: crtc_handle,
            mode,
        });
    }
    let Some(index) = choose_connector(&candidates, wanted_name) else {
        return Err(Error::Compositor(format!(
            "{device_path}: nenhum conector elegível (com modos e CRTC) para a saída {wanted_name}"
        )));
    };
    let chosen = &candidates[index];
    let found = &found[index];
    let (Some(crtc_handle), Some(mode)) = (found.crtc, found.mode) else {
        return Err(Error::Compositor(format!(
            "{device_path}: conector {} escolhido sem CRTC/modo",
            chosen.name
        )));
    };
    if !chosen.connected {
        log::warn!(
            "{device_path}: NENHUM conector conectado elegível; usando {} (desligado) para a saída {wanted_name} — a imagem pode não aparecer em monitor nenhum",
            chosen.name
        );
    }
    let (width, height) = mode.size();
    log::info!(
        "{device_path}: saída {wanted_name} -> conector {} conectado={} modo {}x{}@{}Hz crtc={crtc_handle:?}",
        chosen.name,
        chosen.connected,
        width,
        height,
        mode.vrefresh()
    );
    Ok((found.handle, crtc_handle, mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::OutputMode;

    fn test_output() -> OutputState {
        let mut output = OutputState::new("HDMI-A-1");
        output.modes = vec![OutputMode {
            width: 1920,
            height: 1080,
            refresh_millihz: 60000,
        }];
        output.current_mode = Some(0);
        output
    }

    #[test]
    fn frame_state_machine() {
        let mut output = OutputCompositor::new_unavailable("sem GPU");
        // Sem compositor ativo, nada de quadro.
        assert!(output.request_frame().is_err());
        assert!(output.frame_presented().is_err());
        assert_eq!(output.frame_state(), FrameState::Idle);
        // Pendente também não apresenta (ainda não criado).
        let mut pending = OutputCompositor::new_pending("/dev/dri/card0", test_output());
        assert!(pending.request_frame().is_err());
        // Sem GPU, a criação falha limpo e registra o motivo.
        assert!(pending.try_create().is_err());
        assert!(matches!(
            pending.state(),
            OutputCompositorState::Unavailable { .. }
        ));
        assert!(!pending.is_active());
    }

    #[test]
    fn damage_accumulates_and_caps_to_full() {
        let mut output = OutputCompositor::new_unavailable("sem GPU");
        output.damage_rect((0, 0, 100, 100));
        output.damage_rect((50, 50, 100, 100));
        assert_eq!(output.damage().len(), 2);
        assert!(!output.damage().is_full());
        for i in 0..40 {
            output.damage_rect((i, 0, 10, 10));
        }
        assert!(output.damage().is_full());
        assert!(!output.damage().is_empty());
        let (rects, full) = output.damage.take();
        assert!(full);
        assert!(rects.is_empty());
        assert!(output.damage().is_empty());
    }

    #[test]
    fn acknowledge_only_clears_presented() {
        let mut output = OutputCompositor::new_unavailable("sem GPU");
        output.acknowledge_presented();
        assert_eq!(output.frame_state(), FrameState::Idle);
    }

    #[test]
    fn notifier_and_crtc_absent_without_gpu() {
        let mut output = OutputCompositor::new_unavailable("sem GPU");
        assert!(output.take_notifier().is_none());
        assert!(output.crtc().is_none());
        assert!(!output.is_active());
        // A chamada real de `present_frame` exige um
        // `GlesRenderer` (só existe com EGL/GPU) — sem GPU
        // ela não é testável aqui; o estado acima é o que
        // este teste prova (ver STATUS.md).
    }

    #[test]
    fn try_create_via_session_fails_cleanly_without_device() {
        // Com sessão libseat (disponível neste host, ver o
        // probe da Fase 10), a abertura via TakeDevice falha
        // limpo sem /dev/dri/card0 e o estado vira
        // `Unavailable` com o motivo — nunca pânico.
        use smithay::backend::session::libseat::LibSeatSession;
        let mut pending = OutputCompositor::new_pending("/dev/dri/card0", test_output());
        match LibSeatSession::new() {
            Ok((mut session, _notifier)) => {
                assert!(pending.try_create_via_session(&mut session).is_err());
                assert!(matches!(
                    pending.state(),
                    OutputCompositorState::Unavailable { .. }
                ));
                assert!(!pending.is_active());
            }
            Err(_) => {
                // Sem sessão neste ambiente: o caminho da
                // sessão nem é tentável; a falha limpa com
                // sessão é o que o braço acima prova.
            }
        }
    }

    #[test]
    fn try_create_from_fd_fails_cleanly_with_bad_fd() {
        // Um fd que não é DRM (/dev/null) falha limpo e o
        // estado vira `Unavailable` — nunca pânico. É o
        // caminho do fd compartilhado (Ciclo 1 da Fase 15).
        let file = std::fs::File::open("/dev/null").expect("/dev/null existe");
        let fd: OwnedFd = file.into();
        let mut pending = OutputCompositor::new_pending("/dev/dri/card0", test_output());
        assert!(pending.try_create_from_fd(fd).is_err());
        assert!(matches!(
            pending.state(),
            OutputCompositorState::Unavailable { .. }
        ));
        assert!(!pending.is_active());
    }

    fn candidate(name: &str, connected: bool, eligible: bool) -> ConnectorCandidate {
        ConnectorCandidate {
            name: name.to_string(),
            connected,
            eligible,
        }
    }

    #[test]
    fn choose_connector_prefers_connected_and_name() {
        // O caso da tela preta: primeiro conector desligado,
        // monitor no segundo — o desligado NÃO ganha.
        let candidates = vec![
            candidate("HDMI-A-1", false, true),
            candidate("eDP-1", true, true),
        ];
        assert_eq!(choose_connector(&candidates, "eDP-1"), Some(1));
        // Nome da saída casa entre conectados (multi-monitor:
        // cada saída no seu conector, não todos no mesmo).
        let candidates = vec![
            candidate("HDMI-A-1", true, true),
            candidate("eDP-1", true, true),
        ];
        assert_eq!(choose_connector(&candidates, "eDP-1"), Some(1));
        assert_eq!(choose_connector(&candidates, "HDMI-A-1"), Some(0));
        // Conectado vence nome desligado.
        let candidates = vec![
            candidate("HDMI-A-1", false, true),
            candidate("eDP-1", true, true),
        ];
        assert_eq!(choose_connector(&candidates, "HDMI-A-1"), Some(1));
    }

    #[test]
    fn choose_connector_fallback_and_ineligible() {
        // Nenhum conectado: fallback para o elegível (o
        // chamador avisa alto).
        let candidates = vec![
            candidate("HDMI-A-1", false, true),
            candidate("DP-1", false, true),
        ];
        assert_eq!(choose_connector(&candidates, "DP-1"), Some(1));
        assert_eq!(choose_connector(&candidates, "Virtual-1"), Some(0));
        // Inelegível nunca ganha, mesmo conectado com o nome.
        let candidates = vec![
            candidate("eDP-1", true, false),
            candidate("HDMI-A-1", false, true),
        ];
        assert_eq!(choose_connector(&candidates, "eDP-1"), Some(1));
        assert_eq!(choose_connector(&[], "eDP-1"), None);
    }

    #[test]
    fn background_color_is_theme_not_black() {
        assert_ne!(BACKGROUND_COLOR, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(BACKGROUND_COLOR[3], 1.0);
    }

    #[test]
    fn force_full_damage_marks_full() {
        let mut output = OutputCompositor::new_unavailable("sem GPU");
        assert!(output.damage().is_empty());
        output.force_full_damage();
        assert!(output.damage().is_full());
    }
}
