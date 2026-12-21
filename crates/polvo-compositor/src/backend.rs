//! Backend Smithay — a base mínima e real (DRM/KMS + GBM + EGL +
//! libinput + libseat + udev).
//!
//! Fase 10 (ADR 0018): cada função tenta de verdade e devolve
//! `Error::Compositor` quando o hardware ou o serviço não existe.
//! Sem GPU, sem `/dev/dri` e sem seat, tudo falha limpo — nada
//! aqui simula um dispositivo nem um quadro.
//!
//! O loop de eventos (calloop), o display Wayland servidor e o
//! `DrmCompositor` por saída NÃO existem nesta fase (Fase 11).

use std::fs::{File, OpenOptions};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use drm::control::{Device as ControlDevice, ModeTypeFlags};
use polvo_core::{Error, Result};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::Session;

use crate::output::{OutputMode, OutputState};

/// Status de um subsistema no relatório de sonda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeStatus {
    /// Disponível (detalhe).
    Available(String),
    /// Indisponível (motivo).
    Unavailable(String),
}

impl ProbeStatus {
    /// Está disponível?
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available(_))
    }
}

/// Relatório da sonda de backend (`--probe` do binário).
#[derive(Debug, Clone)]
pub struct ProbeReport {
    /// DRM/KMS: dispositivos e saídas encontradas.
    pub drm: ProbeStatus,
    /// GBM: alocador criado.
    pub gbm: ProbeStatus,
    /// EGL + GLES: display, contexto e renderer criados.
    pub egl: ProbeStatus,
    /// Sessão libseat.
    pub session: ProbeStatus,
    /// Enumeração udev de GPUs por seat.
    pub udev: ProbeStatus,
    /// Contexto libinput.
    pub libinput: ProbeStatus,
}

impl ProbeReport {
    /// Uma linha por subsistema, para o `--probe`.
    pub fn lines(&self) -> Vec<String> {
        let line = |name: &str, status: &ProbeStatus| match status {
            ProbeStatus::Available(detail) => format!("{name}: disponível ({detail})"),
            ProbeStatus::Unavailable(reason) => format!("{name}: indisponível ({reason})"),
        };
        vec![
            line("drm", &self.drm),
            line("gbm", &self.gbm),
            line("egl", &self.egl),
            line("sessão", &self.session),
            line("udev", &self.udev),
            line("libinput", &self.libinput),
        ]
    }
}

/// Dispositivo DRM aberto (só o fd; os métodos vêm do trait
/// `drm::Device`, com os defaults que usam ioctl).
struct Card(File);

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl drm::Device for Card {}

impl ControlDevice for Card {}

/// Candidatos a dispositivo DRM, na ordem de tentativa.
pub fn drm_candidates() -> Vec<String> {
    (0..4).map(|i| format!("/dev/dri/card{i}")).collect()
}

/// Sonda o DRM/KMS: abre o primeiro `card` com conectores que
/// têm modos e devolve as saídas. Sem `/dev/dri`, sem conector
/// com modos ou sem permissão, erro `Compositor`.
///
/// O modo corrente de cada saída é o preferido do conector (ou
/// o primeiro); fabricante/modelo (EDID) ainda não são lidos —
/// o parse de EDID é trabalho da fase do `DrmCompositor`.
pub fn probe_drm() -> Result<Vec<OutputState>> {
    if !drm_candidates()
        .iter()
        .any(|p| std::path::Path::new(p).exists())
    {
        return Err(Error::Compositor(
            "DRM indisponível (sem /dev/dri/card*)".to_string(),
        ));
    }
    let mut last_error = String::from("nenhum dispositivo DRM abriu");
    for path in drm_candidates() {
        // O_RDWR: a sonda testa o acesso que o compositor real
        // precisa (modeset/renderização exigem escrita; um fd
        // só-leitura falha em SET_MASTER e no commit atômico
        // com EACCES — ver `drm_output::create_drm_compositor`).
        let file = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(e) => {
                last_error = format!("{path}: {e}");
                continue;
            }
        };
        match probe_card(&path, file) {
            Ok(outputs) if !outputs.is_empty() => return Ok(outputs),
            Ok(_) => {
                last_error = format!("{path}: sem conectores com modos");
            }
            Err(e) => {
                last_error = format!("{path}: {e}");
            }
        }
    }
    Err(Error::Compositor(format!(
        "DRM indisponível ({last_error})"
    )))
}

fn probe_card(path: &str, file: File) -> Result<Vec<OutputState>> {
    let card = Card(file);
    let handles = card
        .resource_handles()
        .map_err(|e| Error::Compositor(format!("{path}: recursos DRM: {e}")))?;
    let mut outputs: Vec<(OutputState, bool)> = Vec::new();
    for handle in handles.connectors() {
        let info = match card.get_connector(*handle, false) {
            Ok(info) => info,
            Err(e) => {
                log::debug!("{path}: conector ignorado ({e})");
                continue;
            }
        };
        if info.modes().is_empty() {
            continue;
        }
        let connected = info.state() == drm::control::connector::State::Connected;
        let modes: Vec<OutputMode> = info
            .modes()
            .iter()
            .map(|mode| {
                let (width, height) = mode.size();
                OutputMode {
                    width: u32::from(width),
                    height: u32::from(height),
                    refresh_millihz: mode.vrefresh(),
                }
            })
            .collect();
        let preferred = info
            .modes()
            .iter()
            .position(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
            .unwrap_or(0);
        let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
        let mut output = OutputState::new(&name);
        output.modes = modes;
        output.current_mode = Some(preferred);
        log::info!("{path}: sonda: saída {name} conectado={connected}");
        outputs.push((output, connected));
    }
    // Fase 28: conector desligado com modos (EDID em cache)
    // entrava no modelo como saída fantasma e podia ganhar o
    // modeset. Havendo conectado, só os conectados são
    // saídas; sem nenhum, mantém todos (fallback avisado —
    // a escolha do conector avisa de novo).
    if outputs.iter().any(|(_, connected)| *connected) {
        outputs.retain(|(output, connected)| {
            if !connected {
                log::info!("{path}: sonda: {} desligado, fora do modelo", output.name);
            }
            *connected
        });
    } else if !outputs.is_empty() {
        log::warn!("{path}: sonda: nenhum conector conectado; mantendo todos como fallback");
    }
    Ok(outputs.into_iter().map(|(output, _)| output).collect())
}

/// Abre o GBM num dispositivo DRM e cria o alocador do Smithay
/// (buffers `RENDERING | SCANOUT` — o que o `DrmCompositor`
/// vai pedir por quadro).
pub fn open_gbm(path: &str) -> Result<smithay::backend::allocator::gbm::GbmAllocator<File>> {
    // O_RDWR: alocação de buffers (CREATE_DUMB) exige escrita
    // — ver `drm_output::create_drm_compositor`.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| Error::Compositor(format!("GBM {path}: {e}")))?;
    open_gbm_from_fd(file.into())
}

/// Abre o GBM a partir de um fd já aberto (o da sessão, via
/// `open_device_via_session`, ou o direto). Núcleo de `open_gbm`.
pub fn open_gbm_from_fd(
    fd: OwnedFd,
) -> Result<smithay::backend::allocator::gbm::GbmAllocator<File>> {
    use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
    let device =
        GbmDevice::new(File::from(fd)).map_err(|e| Error::Compositor(format!("GBM: {e}")))?;
    Ok(GbmAllocator::new(
        device,
        GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
    ))
}

/// Abre um dispositivo pela sessão libseat (`TakeDevice` —
/// DRM `/dev/dri/card*` ou o VT `/dev/ttyN` da sessão —
/// o `Session::open` do Smithay, o mesmo que o anvil usa): é o
/// seatd/logind quem abre o `/dev/dri/card*` para a sessão
/// ativa, com as permissões certas, em vez de abrir o nó
/// diretamente. Sem sessão ativa, o seat nega e o erro é
/// limpo. (Fase 15, ADR 0028.)
pub fn open_device_via_session(session: &mut LibSeatSession, path: &str) -> Result<OwnedFd> {
    use smithay::reexports::rustix::fs::OFlags;
    session
        .open(std::path::Path::new(path), OFlags::RDWR)
        .map_err(|e| Error::Compositor(format!("sessão: abrir {path}: {e}")))
}

/// Backend EGL: display + renderer GLES do Smithay.
pub struct EglBackend {
    /// Display EGL (precisa viver enquanto o contexto existir).
    pub display: smithay::backend::egl::EGLDisplay,
    /// Renderer GLES (dono do contexto EGL).
    pub renderer: smithay::backend::renderer::gles::GlesRenderer,
}

/// Inicializa o EGL sobre um dispositivo GBM e cria o renderer
/// GLES do Smithay. Sem GPU, falha limpo. Delega para
/// `init_egl_from_fd` (que carrega a nota de segurança).
pub fn init_egl(path: &str) -> Result<EglBackend> {
    // O_RDWR: ver `drm_output::create_drm_compositor`.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| Error::Compositor(format!("EGL {path}: {e}")))?;
    init_egl_from_fd(file.into(), path)
}

/// Inicializa o EGL sobre um dispositivo GBM e cria o renderer
/// GLES a partir de um fd já aberto. Núcleo de `init_egl`.
///
/// O caminho da sessão NÃO usa esta função via uma segunda
/// abertura: `init_graphics_with_session` abre o DRM uma só
/// vez e clona o fd para cá (a 2ª abertura via `TakeDevice`
/// falhava com EAGAIN — Ciclo 1 da Fase 15, ADR 0029).
///
/// # Safety
///
/// `EGLDisplay::new` e `GlesRenderer::new` são `unsafe` por
/// exigirem que nenhum outro contexto EGL esteja ativo nesta
/// thread — aqui o display acabou de ser criado e o contexto é
/// novo, então a exigência vale.
pub fn init_egl_from_fd(fd: OwnedFd, path: &str) -> Result<EglBackend> {
    use smithay::backend::allocator::gbm::GbmDevice;
    use smithay::backend::egl::{EGLContext, EGLDisplay};
    use smithay::backend::renderer::gles::GlesRenderer;
    let device = GbmDevice::new(File::from(fd))
        .map_err(|e| Error::Compositor(format!("EGL {path}: {e}")))?;
    let display = unsafe { EGLDisplay::new(device) }
        .map_err(|e| Error::Compositor(format!("EGLDisplay: {e}")))?;
    let context =
        EGLContext::new(&display).map_err(|e| Error::Compositor(format!("EGLContext: {e}")))?;
    let renderer = unsafe { GlesRenderer::new(context) }
        .map_err(|e| Error::Compositor(format!("GlesRenderer: {e}")))?;
    // Fase 28: o renderer no log. No hardware real (Ironlake,
    // OpenGL 2.1/llvmpipe) saber EGL/dano é o primeiro dado
    // do diagnóstico; o Smithay não expõe a string do vendor
    // GL aqui, então vai o que é acessível sem fingir.
    let (egl_major, egl_minor) = display.get_egl_version();
    log::info!(
        "EGL {path}: versão {egl_major}.{egl_minor}, dano suportado={}, extensões={}",
        display.supports_damage(),
        display.extensions().len()
    );
    Ok(EglBackend { display, renderer })
}

/// Abre uma sessão via libseat (o caminho do Smithay para
/// adquirir dispositivos). Sem seat (sem logind/elogind com
/// sessão ativa), erro `Compositor`.
pub fn open_session() -> Result<(
    smithay::backend::session::libseat::LibSeatSession,
    smithay::backend::session::libseat::LibSeatSessionNotifier,
)> {
    smithay::backend::session::libseat::LibSeatSession::new()
        .map_err(|e| Error::Compositor(format!("libseat: {e}")))
}

/// Enumera as GPUs do seat via udev (o que o `UdevBackend` do
/// Smithay faz no início do loop). Sem udev/dispositivo, erro.
pub fn open_udev(seat: &str) -> Result<smithay::backend::udev::UdevBackend> {
    smithay::backend::udev::UdevBackend::new(seat)
        .map_err(|e| Error::Compositor(format!("udev (seat {seat}): {e}")))
}

/// Cria o contexto libinput sobre uma sessão libseat e o backend
/// de entrada do Smithay. Sem sessão, erro `Compositor`.
///
/// Fase 15 (ADR 0028): o `udev_assign_seat` é obrigatório —
/// o `Libinput::new_with_udev` só cria o contexto; sem
/// atribuir o seat, o udev nunca entrega os dispositivos do
/// seat ao libinput. As Fases 13/14 nunca chamaram isto (o
/// anvil chama) — é por isso que nenhum dispositivo de entrada
/// chegou ao compositor até aqui, mesmo com a sessão aberta.
pub fn open_libinput(
    session: smithay::backend::session::libseat::LibSeatSession,
    seat: &str,
) -> Result<smithay::backend::libinput::LibinputInputBackend> {
    use smithay::backend::libinput::LibinputSessionInterface;
    use smithay::reexports::input::Libinput;
    let interface = LibinputSessionInterface::from(session);
    let mut context = Libinput::new_with_udev(interface);
    context
        .udev_assign_seat(seat)
        .map_err(|_| Error::Compositor(format!("libinput: udev_assign_seat({seat}) falhou")))?;
    Ok(smithay::backend::libinput::LibinputInputBackend::new(
        context,
    ))
}

/// Sonda todos os subsistemas, sem falhar: cada um relata
/// disponível/indisponível. A cadeia é respeitada — sem DRM não
/// há GBM nem EGL; sem sessão não há libinput.
pub fn probe_all(seat: &str) -> ProbeReport {
    let drm_path = drm_candidates()
        .into_iter()
        .find(|p| std::path::Path::new(p).exists());
    let drm = match drm_path.as_deref() {
        Some(path) => match probe_drm() {
            Ok(outputs) => ProbeStatus::Available(format!("{} saída(s) em {path}", outputs.len())),
            Err(e) => ProbeStatus::Unavailable(e.to_string()),
        },
        None => ProbeStatus::Unavailable("sem /dev/dri/card*".to_string()),
    };
    let gbm = match drm_path.as_deref() {
        Some(path) => match open_gbm(path) {
            Ok(_) => ProbeStatus::Available(format!("alocador em {path}")),
            Err(e) => ProbeStatus::Unavailable(e.to_string()),
        },
        None => ProbeStatus::Unavailable("sem DRM".to_string()),
    };
    let egl = match drm_path.as_deref() {
        Some(path) => match init_egl(path) {
            Ok(_) => ProbeStatus::Available(format!("display+renderer em {path}")),
            Err(e) => ProbeStatus::Unavailable(e.to_string()),
        },
        None => ProbeStatus::Unavailable("sem DRM".to_string()),
    };
    let session = open_session();
    let session_status = match &session {
        // A abertura OK não prova seat concedido/ativo: a ativação
        // vem pelo evento Enable do notifier, só com seat real.
        Ok(_) => ProbeStatus::Available("sessão libseat criada".to_string()),
        Err(e) => ProbeStatus::Unavailable(e.to_string()),
    };
    let udev = match open_udev(seat) {
        // `UdevBackend::new` OK com zero GPUs não é "GPU
        // encontrada": o número de dispositivos é o dado honesto.
        Ok(backend) => {
            let count = backend.device_list().count();
            ProbeStatus::Available(format!("{count} GPU(s) no seat {seat}"))
        }
        Err(e) => ProbeStatus::Unavailable(e.to_string()),
    };
    // O libinput usa a mesma sessão: se ela falhou, o libinput
    // nem é tentado (a causa é a sessão, não o libinput).
    let libinput = match session {
        Ok((session, _notifier)) => match open_libinput(session, seat) {
            Ok(_) => ProbeStatus::Available("contexto libinput criado".to_string()),
            Err(e) => ProbeStatus::Unavailable(e.to_string()),
        },
        Err(e) => ProbeStatus::Unavailable(format!("sem sessão: {e}")),
    };
    ProbeReport {
        drm,
        gbm,
        egl,
        session: session_status,
        udev,
        libinput,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_drm_devices_here() {
        // Sem GPU neste host: nenhum candidato existe.
        assert!(drm_candidates()
            .iter()
            .all(|p| !std::path::Path::new(p).exists()));
        assert!(matches!(probe_drm(), Err(Error::Compositor(_))));
    }

    #[test]
    fn probe_all_reports_unavailable_without_gpu() {
        let report = probe_all("seat0");
        // Sem /dev/dri, DRM/GBM/EGL são indisponíveis — o relatório
        // diz isso, em vez de falhar. (Sessão/udev/libinput podem
        // variar com o ambiente; só se afirma o que depende de GPU.)
        assert!(!report.drm.is_available());
        assert!(!report.gbm.is_available());
        assert!(!report.egl.is_available());
        assert_eq!(report.lines().len(), 6);
        assert!(report.lines()[0].starts_with("drm: indisponível"));
    }

    #[test]
    fn open_gbm_and_egl_fail_cleanly_without_device() {
        assert!(matches!(
            open_gbm("/dev/dri/card0"),
            Err(Error::Compositor(_))
        ));
        assert!(matches!(
            init_egl("/dev/dri/card0"),
            Err(Error::Compositor(_))
        ));
    }
}
