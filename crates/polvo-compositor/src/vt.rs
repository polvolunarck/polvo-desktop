//! Assunção do VT da sessão — Fase 15 (ADR 0028).
//!
//! O bloqueio da Fase 14 era o DRM master: em 7 ciclos de VM o
//! `DrmCompositor` nunca foi criado (`Unable to become drm
//! master` + `Permission denied` no teste atômico, mesmo como
//! root). A hipótese restante, com a evidência acumulada, é que
//! o master está com o fbcon do kernel — e o kernel só o libera
//! quando o VT da sessão vai para modo gráfico (`KD_GRAPHICS`).
//! O compositor nunca fez gestão de VT: nenhum `change_vt` /
//! `KDSETMODE` no código até aqui.
//!
//! O Smithay 0.7.0 não faz gestão de modo de VT: o backend de
//! sessão libseat só abre a sessão, ativa/desativa via
//! `LibSeatSessionNotifier` e troca de VT via
//! `Session::change_vt` (que pede a troca ao seatd/logind).
//! O modo gráfico é trabalho do compositor — é o que o Weston,
//! o wlroots e o antigo `DirectSession` do Smithay fazem
//! (`ioctl(tty, KDSETMODE, KD_GRAPHICS)` no tty da sessão, e
//! `KD_TEXT` de volta ao sair). O anvil (referência) abre os
//! dispositivos pela sessão (`Session::open`, o `TakeDevice` —
//! ver `backend::open_drm_via_session`) e deixa a troca de VT
//! com o seat; o `KD_GRAPHICS` aqui é o complemento que falta
//! para o fbcon soltar o master.
//!
//! Ordem na sessão local (`local_session.rs`): abrir a sessão
//! libseat → assumir o VT (ativar o nosso VT se preciso +
//! `KD_GRAPHICS`) → abrir o DRM pela sessão. Sem tty de
//! sessão, `acquire` falha limpo e a sessão segue sem VT (o
//! DRM pode então ficar sem master — registrado, não escondido).
//!
//! O `VtHandle` guarda o modo anterior e o restaura (`KD_TEXT`)
//! no `Drop`, para o console voltar ao sair da sessão.

use std::fs::File;
use std::os::unix::io::AsRawFd;

use polvo_core::{Error, Result};

/// `KDSETMODE` (linux/kd.h): põe o VT em modo texto/gráfico.
pub const KDSETMODE: libc::c_ulong = 0x4B3A;
/// `KDGETMODE` (linux/kd.h): lê o modo corrente do VT.
pub const KDGETMODE: libc::c_ulong = 0x4B3B;
/// `VT_GETSTATE` (linux/vt.h): qual VT está ativo.
pub const VT_GETSTATE: libc::c_ulong = 0x5603;
/// `VT_ACTIVATE` (linux/vt.h): torna um VT o ativo.
pub const VT_ACTIVATE: libc::c_ulong = 0x5606;
/// `VT_WAITACTIVE` (linux/vt.h): espera o VT ficar ativo.
pub const VT_WAITACTIVE: libc::c_ulong = 0x5607;

/// Modo texto do console (`KD_TEXT`).
pub const KD_TEXT: i32 = 0x00;
/// Modo gráfico do console (`KD_GRAPHICS`).
pub const KD_GRAPHICS: i32 = 0x01;

/// Modo do VT (texto ou gráfico).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtMode {
    /// Console em modo texto (o fbcon desenha e detém o master).
    Text,
    /// Console em modo gráfico (o fbcon solta o master).
    Graphics,
}

impl VtMode {
    /// Do valor bruto do `KDGETMODE` (`0` = texto, `1` = gráfico).
    pub fn from_raw(value: i32) -> Option<Self> {
        match value {
            KD_TEXT => Some(Self::Text),
            KD_GRAPHICS => Some(Self::Graphics),
            _ => None,
        }
    }

    /// O valor bruto para o `KDSETMODE`.
    pub fn as_raw(self) -> i32 {
        match self {
            Self::Text => KD_TEXT,
            Self::Graphics => KD_GRAPHICS,
        }
    }
}

/// `struct vt_stat` (linux/vt.h) — só o VT ativo interessa.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct VtStat {
    v_active: u16,
    v_signal: u16,
    v_state: u16,
}

/// Número do VT do ambiente (`XDG_VTNR`, definido pelo
/// gerenciador de login / pam_systemd para a sessão). Puro,
/// para testes.
pub fn vt_number_from_env() -> Option<i32> {
    std::env::var("XDG_VTNR")
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .filter(|n| (1..=63).contains(n))
}

/// VT ativo no momento, via `VT_GETSTATE` no tty dado.
fn vt_active(tty: &File) -> Result<i32> {
    let mut stat = VtStat::default();
    // SAFETY: `VT_GETSTATE` escreve um `vt_stat` no ponteiro
    // dado; o `stat` local vive durante a chamada.
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), VT_GETSTATE, &mut stat as *mut VtStat) };
    if rc != 0 {
        return Err(Error::Compositor(format!(
            "VT_GETSTATE: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(i32::from(stat.v_active))
}

/// Ativa o VT dado (`VT_ACTIVATE` + `VT_WAITACTIVE`, que
/// bloqueia até a troca completar) no tty dado.
fn vt_activate(tty: &File, vt: i32) -> Result<()> {
    // SAFETY: os dois ioctls recebem o número do VT por valor.
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), VT_ACTIVATE, vt) };
    if rc != 0 {
        return Err(Error::Compositor(format!(
            "VT_ACTIVATE({vt}): {}",
            std::io::Error::last_os_error()
        )));
    }
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), VT_WAITACTIVE, vt) };
    if rc != 0 {
        return Err(Error::Compositor(format!(
            "VT_WAITACTIVE({vt}): {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// Modo corrente do VT (`KDGETMODE`) no tty dado.
fn vt_mode(tty: &File) -> Result<VtMode> {
    let mut raw: libc::c_int = -1;
    // SAFETY: `KDGETMODE` escreve um `int` no ponteiro dado;
    // o `raw` local vive durante a chamada.
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), KDGETMODE, &mut raw as *mut libc::c_int) };
    if rc != 0 {
        return Err(Error::Compositor(format!(
            "KDGETMODE: {}",
            std::io::Error::last_os_error()
        )));
    }
    VtMode::from_raw(raw)
        .ok_or_else(|| Error::Compositor(format!("modo de VT desconhecido: {raw}")))
}

/// Põe o VT no modo dado (`KDSETMODE`) no tty dado.
fn vt_set_mode(tty: &File, mode: VtMode) -> Result<()> {
    // SAFETY: `KDSETMODE` recebe o modo por valor.
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), KDSETMODE, mode.as_raw()) };
    if rc != 0 {
        return Err(Error::Compositor(format!(
            "KDSETMODE({mode:?}): {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// O VT da sessão, assumido em modo gráfico.
///
/// O handle vive enquanto a sessão vive: ao ser solto, o modo
/// anterior é restaurado (`KD_TEXT`), para o console voltar.
pub struct VtHandle {
    tty: File,
    vt: Option<i32>,
    previous_mode: VtMode,
}

impl VtHandle {
    /// Assume o VT da sessão: abre o tty de controle
    /// (`/dev/tty`, ou `/dev/tty{VTNR}` sem ele), ativa o
    /// nosso VT se ele não for o ativo e põe o VT em modo
    /// gráfico. Sem tty de sessão, erro limpo.
    pub fn acquire() -> Result<Self> {
        match File::open("/dev/tty") {
            Ok(tty) => Self::acquire_with(tty),
            Err(e) => {
                let Some(n) = vt_number_from_env() else {
                    return Err(Error::Compositor(format!(
                        "sem tty de sessão para assumir o VT (/dev/tty: {e}; sem XDG_VTNR)"
                    )));
                };
                let path = format!("/dev/tty{n}");
                match File::open(&path) {
                    Ok(tty) => Self::acquire_with(tty),
                    Err(e2) => Err(Error::Compositor(format!(
                        "sem tty de sessão para assumir o VT (/dev/tty: {e}; {path}: {e2})"
                    ))),
                }
            }
        }
    }

    /// Assume o VT a partir de um tty já aberto (para testes:
    /// um caminho que não é tty — ex.: `/dev/null` — falha
    /// limpo no `KDGETMODE`, sem tocar o console).
    pub fn acquire_from_path(path: &str) -> Result<Self> {
        let tty =
            File::open(path).map_err(|e| Error::Compositor(format!("VT: abrir {path}: {e}")))?;
        Self::acquire_with(tty)
    }

    /// Assume o VT no tty dado: ativa o nosso VT (se o número
    /// é conhecido e ele não é o ativo) e põe o modo gráfico,
    /// conferindo depois. O modo anterior é guardado para o
    /// `Drop`.
    fn acquire_with(tty: File) -> Result<Self> {
        let vt = vt_number_from_env();
        if let Some(n) = vt {
            match vt_active(&tty) {
                Ok(active) if active != n => {
                    log::info!("VT: ativando o VT {n} (ativo: {active})");
                    vt_activate(&tty, n)?;
                }
                Ok(_) => {}
                Err(e) => {
                    log::debug!("VT: sem leitura do VT ativo ({e}); sem troca de VT");
                }
            }
        } else {
            log::debug!("VT: sem XDG_VTNR; sem troca de VT, só o modo gráfico");
        }
        let previous_mode = vt_mode(&tty)?;
        if previous_mode != VtMode::Graphics {
            log::info!("VT: modo anterior {previous_mode:?} → gráfico");
            vt_set_mode(&tty, VtMode::Graphics)?;
        }
        let now = vt_mode(&tty)?;
        if now != VtMode::Graphics {
            return Err(Error::Compositor(format!(
                "VT continua em modo {now:?} após KD_GRAPHICS"
            )));
        }
        match vt {
            Some(n) => log::info!("VT: modo gráfico assumido no VT {n}"),
            None => log::info!("VT: modo gráfico assumido (VT sem número conhecido)"),
        }
        Ok(Self {
            tty,
            vt,
            previous_mode,
        })
    }

    /// Número do VT assumido, quando conhecido (`XDG_VTNR`).
    pub fn vt_number(&self) -> Option<i32> {
        self.vt
    }

    /// Modo do VT antes da assunção (restaurado no `Drop`).
    pub fn previous_mode(&self) -> VtMode {
        self.previous_mode
    }
}

impl Drop for VtHandle {
    fn drop(&mut self) {
        // Devolve o console ao modo anterior (best-effort: um
        // erro aqui não pode falhar a saída da sessão).
        if self.previous_mode != VtMode::Graphics {
            if let Err(e) = vt_set_mode(&self.tty, self.previous_mode) {
                log::debug!(
                    "VT: não foi possível restaurar o modo {:?} ({e})",
                    self.previous_mode
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn vt_mode_roundtrips() {
        assert_eq!(VtMode::from_raw(KD_TEXT), Some(VtMode::Text));
        assert_eq!(VtMode::from_raw(KD_GRAPHICS), Some(VtMode::Graphics));
        assert_eq!(VtMode::from_raw(7), None);
        assert_eq!(VtMode::Text.as_raw(), KD_TEXT);
        assert_eq!(VtMode::Graphics.as_raw(), KD_GRAPHICS);
        // Os números conferem com linux/kd.h.
        assert_eq!(KDSETMODE, 0x4B3A);
        assert_eq!(KDGETMODE, 0x4B3B);
        assert_eq!(VT_GETSTATE, 0x5603);
        assert_eq!(VT_ACTIVATE, 0x5606);
        assert_eq!(VT_WAITACTIVE, 0x5607);
    }

    #[test]
    fn vt_number_from_env_parses_and_validates() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::remove_var("XDG_VTNR");
        assert_eq!(vt_number_from_env(), None);
        std::env::set_var("XDG_VTNR", "2");
        assert_eq!(vt_number_from_env(), Some(2));
        std::env::set_var("XDG_VTNR", " 7 ");
        assert_eq!(vt_number_from_env(), Some(7));
        std::env::set_var("XDG_VTNR", "0");
        assert_eq!(vt_number_from_env(), None);
        std::env::set_var("XDG_VTNR", "64");
        assert_eq!(vt_number_from_env(), None);
        std::env::set_var("XDG_VTNR", "tty2");
        assert_eq!(vt_number_from_env(), None);
        std::env::remove_var("XDG_VTNR");
    }

    #[test]
    fn acquire_fails_cleanly_without_a_tty() {
        // `/dev/null` abre, mas não é um tty: o KDGETMODE
        // falha com ENOTTY e a assunção devolve erro limpo,
        // sem pânico e sem tocar o console.
        let result = VtHandle::acquire_from_path("/dev/null");
        assert!(matches!(result, Err(Error::Compositor(_))));
        // Caminho inexistente também falha limpo.
        let result = VtHandle::acquire_from_path("/dev/tty-que-nao-existe");
        assert!(matches!(result, Err(Error::Compositor(_))));
    }
}
