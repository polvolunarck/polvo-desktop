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
//! ver `backend::open_device_via_session`) e deixa a troca de VT
//! com o seat; o `KD_GRAPHICS` aqui é o complemento que falta
//! para o fbcon soltar o master.
//!
//! Ordem na sessão local (`local_session.rs`): abrir a sessão
//! libseat → assumir o VT (ativar o nosso VT se preciso +
//! `KD_GRAPHICS`) → abrir o DRM pela sessão. Sem tty de
//! sessão, `acquire` falha limpo e a sessão segue sem VT (o
//! DRM pode então ficar sem master — registrado, não escondido).
//!
//! Saída da sessão (correção 2026-12-21, ADR 0055): sair do
//! compositor deixava tela preta no hardware real. A causa
//! mais provável estava aqui: o `Drop` só restaurava o modo
//! anterior quando ele NÃO era gráfico — mas o greeter Xorg
//! do LightDM já deixa o VT em `KD_GRAPHICS`, então ao sair
//! nada restaurava `KD_TEXT` e o VT ficava em modo gráfico
//! com o último quadro (preto), sem o greeter retomar. Na VM
//! (virtio-gpu) o greeter retomava mesmo assim, o que
//! escondia o defeito. Agora a restauração é explícita
//! (`VtHandle::release`, chamada na sequência de
//! encerramento da sessão, depois de soltar o DRM): sempre
//! `KD_TEXT` ao sair — quem entrar depois (greeter Xorg ou
//! outra sessão) põe o modo gráfico dele — e volta ao VT
//! anterior só quando fomos nós que ativamos o nosso VT.
//! O `Drop` continua como rede de segurança (idempotente).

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

/// Ativa o VT dado SEM esperar (`VT_ACTIVATE` só). Na saída
/// da sessão não se espera: se o VT de destino estiver em
/// modo `VT_PROCESS` e o dono não confirmar (ex.: o Xorg do
/// greeter morreu), o `VT_WAITACTIVE` bloquearia o logout
/// para sempre — tela preta pior que a que se corrige.
fn vt_activate_no_wait(tty: &File, vt: i32) -> Result<()> {
    // SAFETY: o ioctl recebe o número do VT por valor.
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), VT_ACTIVATE, vt) };
    if rc != 0 {
        return Err(Error::Compositor(format!(
            "VT_ACTIVATE({vt}): {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// Plano de restauração do VT ao sair da sessão (puro, para
/// testes — ADR 0055).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VtRestorePlan {
    /// Pôr o VT em `KD_TEXT`. Sempre `true` quando assumimos
    /// o VT, mesmo se o modo anterior já era gráfico (o
    /// greeter Xorg deixa `KD_GRAPHICS`; não restaurar era a
    /// causa provável da tela preta ao sair no hardware).
    pub set_text: bool,
    /// VT para o qual voltar, quando fomos nós que ativamos
    /// o nosso VT e o anterior era outro.
    pub switch_back_to: Option<i32>,
}

/// Decide a restauração a partir do que a assunção fez.
/// `previous_mode` entra só para o registo/teste: ele NÃO
/// desliga o `KD_TEXT` (era esse o defeito).
pub fn restore_plan(
    _previous_mode: VtMode,
    previous_active_vt: Option<i32>,
    our_vt: Option<i32>,
    switched_to_ours: bool,
) -> VtRestorePlan {
    let switch_back_to = match (switched_to_ours, previous_active_vt, our_vt) {
        (true, Some(previous), Some(ours)) if previous != ours => Some(previous),
        _ => None,
    };
    VtRestorePlan {
        set_text: true,
        switch_back_to,
    }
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
/// O handle vive enquanto a sessão vive. A saída é explícita
/// (`release`, na sequência de encerramento, depois de
/// soltar os gráficos/DRM master): `KD_TEXT` sempre + volta
/// ao VT anterior se fomos nós que trocamos. O `Drop` chama
/// o mesmo `release` como rede de segurança (idempotente).
pub struct VtHandle {
    tty: File,
    vt: Option<i32>,
    previous_mode: VtMode,
    /// VT ativo antes de assumirmos, quando lido.
    previous_active_vt: Option<i32>,
    /// Fomos nós que ativamos o nosso VT (ele não era o
    /// ativo)? Só então a saída troca de volta.
    switched_to_ours: bool,
    /// `release` já rodou (idempotência do Drop).
    released: bool,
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

    /// Assume o VT a partir de um fd já aberto pela sessão
    /// libseat/logind (`TakeDevice` de `/dev/tty{VTNR}`).
    /// É o caminho da sessão do LightDM: o processo não tem
    /// tty de controle e `/dev/ttyN` é `root:tty 0600` sem
    /// ACL para o usuário — abrir direto falha com EACCES
    /// (provado na VM 2026-12-21: "VT assumido: não", e a
    /// restauração de KD_TEXT nunca rodava na sessão real).
    /// Quem abre pela sessão é o logind, como no DRM.
    pub fn acquire_from_fd(fd: std::os::unix::io::OwnedFd) -> Result<Self> {
        Self::acquire_with(File::from(fd))
    }

    /// Assume o VT no tty dado: ativa o nosso VT (se o número
    /// é conhecido e ele não é o ativo) e põe o modo gráfico,
    /// conferindo depois. O modo anterior é guardado para o
    /// `Drop`.
    fn acquire_with(tty: File) -> Result<Self> {
        let vt = vt_number_from_env();
        let mut previous_active_vt = None;
        let mut switched_to_ours = false;
        if let Some(n) = vt {
            match vt_active(&tty) {
                Ok(active) => {
                    previous_active_vt = Some(active);
                    if active != n {
                        log::info!("VT: ativando o VT {n} (ativo: {active})");
                        vt_activate(&tty, n)?;
                        switched_to_ours = true;
                    }
                }
                Err(e) => {
                    log::debug!("VT: sem leitura do VT ativo ({e}); sem troca de VT");
                }
            }
        } else {
            log::debug!("VT: sem XDG_VTNR; sem troca de VT, só o modo gráfico");
        }
        // Daqui em diante, uma falha NÃO pode deixar o VT
        // trocado/gráfico sem dono: desfaz o que já foi feito
        // (KD_TEXT + volta ao VT anterior) antes de propagar.
        let undo = |tty: &File| {
            let _ = vt_set_mode(tty, VtMode::Text);
            if switched_to_ours {
                if let Some(previous) = previous_active_vt {
                    let _ = vt_activate_no_wait(tty, previous);
                }
            }
        };
        let previous_mode = match vt_mode(&tty) {
            Ok(mode) => mode,
            Err(e) => {
                undo(&tty);
                return Err(e);
            }
        };
        if previous_mode != VtMode::Graphics {
            log::info!("VT: modo anterior {previous_mode:?} → gráfico");
            if let Err(e) = vt_set_mode(&tty, VtMode::Graphics) {
                undo(&tty);
                return Err(e);
            }
        } else {
            log::info!(
                "VT: modo anterior já era gráfico (greeter Xorg?); a saída restaura KD_TEXT mesmo assim"
            );
        }
        match vt_mode(&tty) {
            Ok(VtMode::Graphics) => {}
            Ok(now) => {
                undo(&tty);
                return Err(Error::Compositor(format!(
                    "VT continua em modo {now:?} após KD_GRAPHICS"
                )));
            }
            Err(e) => {
                undo(&tty);
                return Err(e);
            }
        }
        match vt {
            Some(n) => log::info!("VT: modo gráfico assumido no VT {n}"),
            None => log::info!("VT: modo gráfico assumido (VT sem número conhecido)"),
        }
        Ok(Self {
            tty,
            vt,
            previous_mode,
            previous_active_vt,
            switched_to_ours,
            released: false,
        })
    }

    /// Número do VT assumido, quando conhecido (`XDG_VTNR`).
    pub fn vt_number(&self) -> Option<i32> {
        self.vt
    }

    /// Modo do VT antes da assunção (só registo: a saída
    /// restaura `KD_TEXT` mesmo se ele já era gráfico).
    pub fn previous_mode(&self) -> VtMode {
        self.previous_mode
    }

    /// VT ativo antes de assumirmos, quando lido.
    pub fn previous_active_vt(&self) -> Option<i32> {
        self.previous_active_vt
    }

    /// Fomos nós que ativamos o nosso VT?
    pub fn switched_to_ours(&self) -> bool {
        self.switched_to_ours
    }

    /// O plano de restauração deste handle (puro).
    pub fn restore_plan(&self) -> VtRestorePlan {
        restore_plan(
            self.previous_mode,
            self.previous_active_vt,
            self.vt,
            self.switched_to_ours,
        )
    }

    /// Restauração explícita e logada do VT (ADR 0055),
    /// chamada na sequência de encerramento DEPOIS de soltar
    /// os gráficos/DRM master: `KD_TEXT` sempre (mesmo se o
    /// modo anterior era gráfico — o greeter Xorg põe o modo
    /// dele ao retomar; ficar em gráfico com o último quadro
    /// era a tela preta) e volta ao VT anterior só se fomos
    /// nós que ativamos o nosso. Idempotente; best-effort
    /// (um erro aqui não pode travar a saída, mas fica no
    /// log em `warn`, nunca em silêncio).
    pub fn release(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        let plan = self.restore_plan();
        log::info!(
            "encerramento: VT {:?} (anterior: modo {:?}, ativo {:?}, trocamos: {}); plano: KD_TEXT={}, voltar ao VT {:?}",
            self.vt,
            self.previous_mode,
            self.previous_active_vt,
            self.switched_to_ours,
            plan.set_text,
            plan.switch_back_to
        );
        if plan.set_text {
            match vt_set_mode(&self.tty, VtMode::Text) {
                Ok(()) => log::info!("encerramento: KD_TEXT restaurado"),
                Err(e) => log::warn!("encerramento: KD_TEXT NÃO restaurado ({e})"),
            }
        }
        if let Some(previous) = plan.switch_back_to {
            match vt_activate_no_wait(&self.tty, previous) {
                Ok(()) => log::info!("encerramento: VT anterior {previous} reativado"),
                Err(e) => log::warn!("encerramento: VT anterior {previous} NÃO reativado ({e})"),
            }
        }
    }
}

impl Drop for VtHandle {
    fn drop(&mut self) {
        // Rede de segurança: a saída normal é o `release`
        // explícito da sequência de encerramento; se algum
        // caminho esquecer, o Drop restaura na mesma ordem
        // (KD_TEXT sempre + volta de VT), idempotente.
        self.release();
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
    #[test]
    fn restore_plan_always_sets_text_even_if_previous_was_graphics() {
        // O defeito de 2026-12-21: greeter Xorg deixa o VT em
        // KD_GRAPHICS; o Drop antigo não restaurava nada e a
        // saída ficava preta no hardware. O plano tem de pôr
        // KD_TEXT nos dois casos.
        for previous in [VtMode::Text, VtMode::Graphics] {
            let plan = restore_plan(previous, Some(7), Some(7), false);
            assert!(
                plan.set_text,
                "KD_TEXT tem de sair com anterior {previous:?}"
            );
            assert_eq!(plan.switch_back_to, None);
        }
    }

    #[test]
    fn restore_plan_switches_back_only_if_we_switched() {
        // Fomos nós que ativamos o VT 8 (ativo era o 7 do
        // greeter): voltar ao 7.
        assert_eq!(
            restore_plan(VtMode::Graphics, Some(7), Some(8), true).switch_back_to,
            Some(7)
        );
        // Não trocamos (o nosso já era o ativo): nunca trocar
        // — o greeter retoma neste VT.
        assert_eq!(
            restore_plan(VtMode::Graphics, Some(7), Some(7), false).switch_back_to,
            None
        );
        // Sem leitura do VT anterior ou sem o nosso número:
        // sem troca inventada, mas KD_TEXT sai na mesma.
        for plan in [
            restore_plan(VtMode::Text, None, Some(8), true),
            restore_plan(VtMode::Text, Some(7), None, true),
            restore_plan(VtMode::Text, Some(8), Some(8), true),
        ] {
            assert_eq!(plan.switch_back_to, None);
            assert!(plan.set_text);
        }
    }
}
