//! Tela de bloqueio real do compositor próprio (ADR 0052).
//!
//! Duas travas, um estado só — nunca as duas ao mesmo tempo:
//!
//! - **Interna** (a do usuário): relógio gigante `HH:MM:SS`
//!   em fundo preto, no visual aprovado na Fase 35 (branco
//!   quente, segundos em cinza apagado, dois-pontos de
//!   quadradinhos vermelho-coral), campo de senha discreto
//!   que só aparece ao digitar e autenticação PAM
//!   (`pam.rs`, em thread). Trava por atalho (`Super+L`),
//!   por inatividade configurável, pelo botão do shell e
//!   pelo sinal `Lock` do logind.
//! - **Protocolo** (`ext-session-lock-v1`, que o Smithay
//!   0.7.0 suporta): um cliente de trava externo (ex.:
//!   gtklock) pode travar; as superfícies dele são as únicas
//!   desenhadas e as únicas com entrada. Se o cliente morrer
//!   travado, a sessão CONTINUA travada (é o comportamento
//!   do protocolo — seguro, destrava matando a sessão por
//!   outro VT).
//!
//! Enquanto travado (qualquer uma): o plano de render é
//! vazio (janela nenhuma desenha, nem shell, nem cursor,
//! nem fantasma de animação), o foco de teclado sai das
//! janelas, o ponteiro não alcança cliente nenhum, grabs
//! são cancelados e atalho nenhum do compositor funciona
//! (nem o de sair). O modelo de janelas continua vivo atrás
//! — desbloquear devolve tudo como estava.
//!
//! Render do relógio: um `MemoryRenderBuffer` por saída,
//! repintado só quando algo muda (segundo, pontinhos, erro)
//! — no máximo 1×/s parado, dano só no retângulo do
//! relógio. Zero alocação nova por quadro: sem mudança, o
//! elemento reusa o buffer e o quadro nem é apresentado
//! (sem dano, o `present_frames` não roda). A fonte é a
//! "Polvo Clock" (subset só-dígitos da Noto Sans Condensed
//! Black, a do mock, OFL — `assets/fonts/`); sem o arquivo,
//! cai para a sans negrito do sistema e registra.
//!
//! Senha: vive em [`SecretString`] (zeroiza ao limpar),
//! nunca vai para log/tela/erro — a tela mostra pontinhos e
//! um erro genérico (campo coral), sem motivo.

use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::input::keyboard::{keysyms, FilterResult, Keycode, Keysym, ModifiersState};
use smithay::reexports::wayland_server::protocol::{wl_output, wl_surface};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::{Logical, Point, Rectangle, Size, Transform, SERIAL_COUNTER};
use smithay::wayland::compositor::with_states;
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};

use crate::input::PressState;
use crate::pam::{session_user, AuthOutcome, Authenticator, PamAuthenticator, SecretString};
use crate::server::{PolvoRenderElement, ServerState};

/// Quem travou a sessão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockSource {
    /// A trava interna (relógio + PAM).
    Internal,
    /// Cliente externo via `ext-session-lock-v1`.
    Protocol,
}

/// Cores do visual aprovado (mock da Fase 35).
mod colors {
    /// Branco quente das horas/minutos.
    pub const WARM: (u8, u8, u8) = (247, 243, 236);
    /// Cinza bem escuro apagado dos segundos.
    pub const SECONDS: (u8, u8, u8) = (46, 46, 46);
    /// Vermelho-coral dos dois-pontos (único acento).
    pub const CORAL: (u8, u8, u8) = (255, 90, 78);
    /// Fundo do campo de senha.
    pub const FIELD_BG: (u8, u8, u8) = (18, 18, 18);
    /// Contorno do campo de senha.
    pub const FIELD_BORDER: (u8, u8, u8) = (60, 60, 60);
    /// Pontinhos da senha.
    pub const DOTS: (u8, u8, u8) = (200, 200, 200);
    /// Pontinhos enquanto verifica.
    pub const DOTS_VERIFYING: (u8, u8, u8) = (110, 110, 110);
}

/// Quanto tempo o erro genérico fica na tela.
const ERROR_SHOW: Duration = Duration::from_millis(1200);
/// Teto de caracteres da senha (PAM aceita mais; isto é só
/// para a entrada não crescer sem fim com tecla presa).
const MAX_PASSWORD_CHARS: usize = 256;
/// Repetição de tecla segurada na trava (o cliente Wayland
/// repetiria; aqui quem repete é o compositor).
const REPEAT_DELAY: Duration = Duration::from_millis(500);
const REPEAT_INTERVAL: Duration = Duration::from_millis(45);

/// Chave do que está pintado: mudou, repinta + dano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RenderKey {
    second_of_day: u32,
    dots: usize,
    prompt: bool,
    error: bool,
    verifying: bool,
    caps_lock: bool,
}

/// Buffers de render da trava por saída (reusados).
struct OutputLockRender {
    bg: SolidColorBuffer,
    clock: Option<MemoryRenderBuffer>,
    clock_rect: (i32, i32, i32, i32),
    rendered_key: Option<(RenderKey, i32, i32, i32)>,
}

/// Estado da tela de bloqueio (um campo no `ServerState`).
pub struct LockManager {
    /// Global `ext_session_lock_manager_v1`.
    manager_state: SessionLockManagerState,
    /// `None` = destravado.
    locked: Option<LockSource>,
    /// Confirmação pendente do cliente de protocolo (enviada
    /// no tick seguinte ao travar, com as janelas já fora do
    /// plano de render).
    pending_confirmation: Option<SessionLocker>,
    /// Superfícies do cliente de protocolo, por nome de saída.
    protocol_surfaces: Vec<(String, LockSurface)>,
    /// Senha digitada (só na trava interna).
    password: SecretString,
    /// Tecla morta aguardando composição (´ + a = á).
    dead_key: Option<char>,
    /// Autenticação em curso (thread PAM).
    verifying: bool,
    /// Erro genérico visível até este instante.
    error_until: Option<Instant>,
    /// Caps Lock ligado (contorno do campo acende).
    caps_lock: bool,
    /// Quem confere a senha (PAM real; falso nos testes).
    authenticator: Arc<dyn Authenticator>,
    /// Resultado da thread de autenticação.
    auth_rx: Option<mpsc::Receiver<AuthOutcome>>,
    /// Inatividade até travar sozinho (`ZERO` = desligado).
    idle_timeout: Duration,
    /// Última atividade de entrada (tecla/ponteiro).
    last_activity: Instant,
    /// Relógio local (TZif, o mesmo do shell).
    clock: polvo_shell::clock::Clock,
    /// Motor de texto do relógio, preguiçoso:
    /// `None` = não tentou, `Some(None)` = sem fonte.
    text_engine: Option<Option<polvo_text::TextEngine>>,
    /// A fonte "Polvo Clock" carregou? (senão, sans do sistema)
    clock_font: bool,
    /// Buffers por saída.
    renders: HashMap<String, OutputLockRender>,
    /// Última chave danificada (para danificar 1×/s, não a
    /// cada tick de 16 ms).
    damaged_key: Option<RenderKey>,
    /// Tecla segurada para repetição: (keysym, modificadores,
    /// desde quando, última repetição).
    held_key: Option<(Keysym, ModifiersState, Instant, Instant)>,
    /// Integração logind ligada (só na sessão real; testes não
    /// falam com o barramento do sistema).
    logind_enabled: bool,
    /// Sinais `Lock` do logind vindos da thread escutadora.
    logind_rx: Option<mpsc::Receiver<()>>,
}

impl LockManager {
    pub fn new(display_handle: &DisplayHandle) -> Self {
        Self {
            // Qualquer cliente pode pedir a trava (é assim no
            // sway/niri; travar é só um incômodo, destravar é
            // que exige autenticação do cliente de trava).
            manager_state: SessionLockManagerState::new::<ServerState, _>(display_handle, |_| true),
            locked: None,
            pending_confirmation: None,
            protocol_surfaces: Vec::new(),
            password: SecretString::new(),
            dead_key: None,
            verifying: false,
            error_until: None,
            caps_lock: false,
            authenticator: Arc::new(PamAuthenticator),
            auth_rx: None,
            idle_timeout: Duration::from_secs(300),
            last_activity: Instant::now(),
            clock: polvo_shell::clock::Clock::system(),
            text_engine: None,
            clock_font: false,
            renders: HashMap::new(),
            damaged_key: None,
            held_key: None,
            logind_enabled: false,
            logind_rx: None,
        }
    }
}

/// Geometria do relógio (px lógicos), a partir das
/// proporções do mock da Fase 35: relógio ocupando ~80% da
/// largura, dois-pontos de 0,16em com quadradinhos de
/// 0,085em, respiro de 0,06em entre as partes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockLayout {
    /// Tamanho da fonte (px lógicos).
    pub font_size: f32,
    /// Largura total do relógio.
    pub total_width: f32,
    /// Largura de cada par de dígitos.
    pub pair_width: f32,
    /// Largura da coluna dos dois-pontos.
    pub colon_width: f32,
    /// Respiro entre partes.
    pub gap: f32,
}

/// Calcula a geometria: `pair_width_at_100` é a largura
/// medida de um par de dígitos ("88") a 100px na fonte real
/// — a fonte decide a largura, não um chute.
pub fn clock_layout(output_w: f32, output_h: f32, pair_width_at_100: f32) -> ClockLayout {
    // Total a 100px: 3 pares + 2 colunas (16) + 4 respiros (6).
    let total_at_100 = 3.0 * pair_width_at_100 + 2.0 * 16.0 + 4.0 * 6.0;
    let by_width = output_w * 0.80 / total_at_100 * 100.0;
    // Teto pela altura (tela muito larga/baixa não estoura).
    let font_size = by_width.min(output_h * 0.55).max(1.0);
    ClockLayout {
        font_size,
        total_width: total_at_100 / 100.0 * font_size,
        pair_width: pair_width_at_100 / 100.0 * font_size,
        colon_width: 0.16 * font_size,
        gap: 0.06 * font_size,
    }
}

/// Compõe tecla morta + caractere (ABNT2: ´ ` ^ ~ ¨).
/// `None` = sem composição conhecida (o caractere entra
/// sozinho, como nos prompts simples).
pub fn compose_dead_key(dead: char, ch: char) -> Option<char> {
    let table: &[(char, char, char)] = &[
        ('´', 'a', 'á'),
        ('´', 'e', 'é'),
        ('´', 'i', 'í'),
        ('´', 'o', 'ó'),
        ('´', 'u', 'ú'),
        ('´', 'A', 'Á'),
        ('´', 'E', 'É'),
        ('´', 'I', 'Í'),
        ('´', 'O', 'Ó'),
        ('´', 'U', 'Ú'),
        ('´', 'c', 'ć'),
        ('´', 'C', 'Ć'),
        ('`', 'a', 'à'),
        ('`', 'e', 'è'),
        ('`', 'i', 'ì'),
        ('`', 'o', 'ò'),
        ('`', 'u', 'ù'),
        ('`', 'A', 'À'),
        ('`', 'E', 'È'),
        ('`', 'I', 'Ì'),
        ('`', 'O', 'Ò'),
        ('`', 'U', 'Ù'),
        ('^', 'a', 'â'),
        ('^', 'e', 'ê'),
        ('^', 'i', 'î'),
        ('^', 'o', 'ô'),
        ('^', 'u', 'û'),
        ('^', 'A', 'Â'),
        ('^', 'E', 'Ê'),
        ('^', 'I', 'Î'),
        ('^', 'O', 'Ô'),
        ('^', 'U', 'Û'),
        ('~', 'a', 'ã'),
        ('~', 'o', 'õ'),
        ('~', 'n', 'ñ'),
        ('~', 'A', 'Ã'),
        ('~', 'O', 'Õ'),
        ('~', 'N', 'Ñ'),
        ('¨', 'a', 'ä'),
        ('¨', 'e', 'ë'),
        ('¨', 'i', 'ï'),
        ('¨', 'o', 'ö'),
        ('¨', 'u', 'ü'),
        ('¨', 'A', 'Ä'),
        ('¨', 'E', 'Ë'),
        ('¨', 'I', 'Ï'),
        ('¨', 'O', 'Ö'),
        ('¨', 'U', 'Ü'),
    ];
    table
        .iter()
        .find(|(d, c, _)| *d == dead && *c == ch)
        .map(|(_, _, composed)| *composed)
}

/// Tecla morta pelo keysym, se for uma.
fn dead_key_char(keysym: Keysym) -> Option<char> {
    match keysym.raw() {
        keysyms::KEY_dead_acute => Some('´'),
        keysyms::KEY_dead_grave => Some('`'),
        keysyms::KEY_dead_circumflex => Some('^'),
        keysyms::KEY_dead_tilde => Some('~'),
        keysyms::KEY_dead_diaeresis => Some('¨'),
        _ => None,
    }
}

/// Fonte do relógio embutida no binário (subset OFL de
/// 3,2 KB; o `build.rs` decodifica o
/// `assets/fonts/PolvoClock.ttf.b64` versionado — ADR
/// 0052). Sem busca de caminho em runtime; a variável
/// `POLVO_CLOCK_FONT` pode apontar outra fonte (dev).
static CLOCK_FONT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/PolvoClock.ttf"));

impl ServerState {
    /// A sessão está travada (qualquer trava)?
    pub fn is_locked(&self) -> bool {
        self.lock.locked.is_some()
    }

    /// Quem travou, se travado.
    pub fn lock_source(&self) -> Option<LockSource> {
        self.lock.locked
    }

    /// Troca o autenticador (testes injetam um falso — nunca
    /// PAM real em teste).
    pub fn set_authenticator(&mut self, authenticator: Arc<dyn Authenticator>) {
        self.lock.authenticator = authenticator;
    }

    /// Config da trava (inatividade; atalho vai pelo
    /// `ShortcutMap`).
    pub fn set_lock_config(&mut self, config: &polvo_config::LockConfig) {
        self.lock.idle_timeout = Duration::from_secs(config.idle_timeout_seconds as u64);
    }

    /// Liga a integração com o logind (sinal `Lock` trava;
    /// `SetLockedHint` avisa). Só a sessão real chama — os
    /// testes não falam com o barramento do sistema.
    pub fn enable_logind_lock(&mut self) {
        if self.lock.logind_enabled {
            return;
        }
        self.lock.logind_enabled = true;
        let (tx, rx) = mpsc::channel::<()>();
        self.lock.logind_rx = Some(rx);
        std::thread::spawn(move || {
            // Thread escutadora: conecta, espera o sinal,
            // avisa o loop, repete. Sem logind/barramento,
            // morre em silêncio registrado — a trava por
            // atalho/inatividade continua valendo.
            loop {
                match polvo_session::LogindSession::current() {
                    Ok(session) => match session.wait_lock_signal() {
                        Ok(()) => {
                            if tx.send(()).is_err() {
                                return;
                            }
                        }
                        Err(e) => {
                            log::warn!("logind: escuta do sinal Lock parou ({e})");
                            return;
                        }
                    },
                    Err(e) => {
                        log::info!("logind indisponível para a trava ({e})");
                        return;
                    }
                }
            }
        });
    }

    fn logind_set_hint(&self, locked: bool) {
        if !self.lock.logind_enabled {
            return;
        }
        // Fora do loop (D-Bus pode demorar): thread curta,
        // melhor-esforço, erro só registrado.
        std::thread::spawn(move || {
            match polvo_session::LogindSession::current().and_then(|s| s.set_locked_hint(locked)) {
                Ok(()) => log::debug!("logind: LockedHint={locked}"),
                Err(e) => log::warn!("logind: SetLockedHint({locked}) falhou ({e})"),
            }
        });
    }

    /// Registra atividade de entrada (zera o relógio da
    /// inatividade). Chamado em toda tecla/ponteiro.
    pub(crate) fn note_activity(&mut self) {
        self.lock.last_activity = Instant::now();
    }

    /// Trava com a trava interna (relógio + PAM). Já travado
    /// (qualquer trava) = nada muda, devolve `false`.
    pub fn lock_internal(&mut self) -> bool {
        if self.lock.locked.is_some() {
            return false;
        }
        self.lock.locked = Some(LockSource::Internal);
        self.lock.password.clear();
        self.lock.dead_key = None;
        self.lock.error_until = None;
        self.lock.damaged_key = None;
        self.after_lock_change();
        log::info!("tela travada (relógio)");
        true
    }

    /// Destrava (só chamado com autenticação confirmada ou
    /// pelo cliente de protocolo dono da trava).
    fn unlock_now(&mut self) {
        self.lock.locked = None;
        self.lock.password.clear();
        self.lock.dead_key = None;
        self.lock.verifying = false;
        self.lock.error_until = None;
        self.lock.protocol_surfaces.clear();
        self.lock.pending_confirmation = None;
        self.lock.held_key = None;
        self.lock.last_activity = Instant::now();
        self.after_lock_change();
        log::info!("tela destravada");
    }

    /// Efeitos comuns de travar/destravar: grabs cancelados,
    /// foco do seat refeito, dano total, aviso ao logind.
    fn after_lock_change(&mut self) {
        self.alt_tab = None;
        self.super_tap.pointer_button();
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time_ms();
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, time);
        }
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.unset_grab(self);
        }
        self.refresh_keyboard_focus();
        self.damage_all_outputs();
        self.logind_set_hint(self.lock.locked.is_some());
    }

    /// Dano na saída inteira (todas as saídas do modelo).
    pub(crate) fn damage_all_outputs(&mut self) {
        let outputs: Vec<(String, (i32, i32))> = {
            let borrowed = self.compositor.borrow();
            borrowed
                .outputs()
                .names()
                .iter()
                .filter_map(|name| {
                    borrowed
                        .outputs()
                        .get(name)
                        .map(|o| (name.to_string(), o.logical_size()))
                })
                .map(|(name, (w, h))| (name, (w as i32, h as i32)))
                .collect()
        };
        for (name, (w, h)) in outputs {
            self.damage_output(&name, (0, 0, w, h));
        }
    }

    /// Superfície de trava de protocolo da saída, se houver.
    pub(crate) fn protocol_lock_surface(&self, output_name: &str) -> Option<wl_surface::WlSurface> {
        self.lock
            .protocol_surfaces
            .iter()
            .find(|(name, surface)| name == output_name && surface.alive())
            .map(|(_, surface)| surface.wl_surface().clone())
    }

    /// A superfície é uma superfície de trava de protocolo?
    /// Devolve o nome da saída dela.
    pub(crate) fn lock_surface_output(&self, surface: &wl_surface::WlSurface) -> Option<String> {
        self.lock
            .protocol_surfaces
            .iter()
            .find(|(_, s)| s.wl_surface() == surface)
            .map(|(name, _)| name.clone())
    }

    /// Foco de teclado enquanto travado: `None` na trava
    /// interna (a entrada é nossa), a superfície de trava na
    /// de protocolo.
    pub(crate) fn locked_keyboard_focus(&self) -> Option<wl_surface::WlSurface> {
        match self.lock.locked {
            Some(LockSource::Protocol) => self
                .primary_output_name()
                .and_then(|name| self.protocol_lock_surface(&name))
                .or_else(|| {
                    self.lock
                        .protocol_surfaces
                        .iter()
                        .find(|(_, s)| s.alive())
                        .map(|(_, s)| s.wl_surface().clone())
                }),
            _ => None,
        }
    }

    /// Tick da trava (timer de 16 ms da sessão): confirmação
    /// do protocolo, resultado da autenticação, inatividade,
    /// sinal do logind, pedido do shell, repetição de tecla
    /// e dano do relógio 1×/s.
    pub fn tick_lock(&mut self) {
        self.tick_lock_at(Instant::now());
    }

    /// `tick_lock` num instante dado (testes sem dormir).
    pub fn tick_lock_at(&mut self, now: Instant) {
        // Pedido do shell embutido (botão Bloquear).
        if let Some(shell) = self.shell.as_mut() {
            if shell.take_lock_request() {
                self.lock_internal();
            }
        }
        // Sinal Lock do logind.
        if let Some(rx) = &self.lock.logind_rx {
            let mut asked = false;
            while rx.try_recv().is_ok() {
                asked = true;
            }
            if asked {
                log::info!("logind pediu o bloqueio");
                self.lock_internal();
            }
        }
        // Confirmação ao cliente de protocolo: as janelas já
        // saíram do plano de render e o dano total está
        // marcado — o próximo quadro é só a trava.
        if let Some(confirmation) = self.lock.pending_confirmation.take() {
            confirmation.lock();
        }
        // Resultado da autenticação (thread PAM).
        if let Some(rx) = &self.lock.auth_rx {
            if let Ok(outcome) = rx.try_recv() {
                self.lock.auth_rx = None;
                self.lock.verifying = false;
                match outcome {
                    AuthOutcome::Success => {
                        if self.lock.locked == Some(LockSource::Internal) {
                            self.unlock_now();
                        }
                    }
                    AuthOutcome::Failure => {
                        // Erro genérico, sem motivo — e a
                        // senha digitada já foi zerada no envio.
                        self.lock.error_until = Some(now + ERROR_SHOW);
                        self.lock.damaged_key = None;
                    }
                }
            }
        }
        // Repetição de tecla segurada.
        if self.lock.locked == Some(LockSource::Internal) {
            if let Some((keysym, modifiers, since, last)) = self.lock.held_key {
                if now.duration_since(since) >= REPEAT_DELAY
                    && now.duration_since(last) >= REPEAT_INTERVAL
                {
                    self.lock.held_key = Some((keysym, modifiers, since, now));
                    self.lock_key_action(keysym, modifiers);
                }
            }
        }
        // Inatividade: trava sozinho.
        if self.lock.locked.is_none()
            && !self.lock.idle_timeout.is_zero()
            && now.duration_since(self.lock.last_activity) >= self.lock.idle_timeout
        {
            log::info!(
                "inatividade de {}s: travando a tela",
                self.lock.idle_timeout.as_secs()
            );
            self.lock_internal();
        }
        // Dano do relógio: só quando a chave muda (segundo,
        // pontinhos, erro que expira) — parado, 1×/s.
        if self.lock.locked == Some(LockSource::Internal) {
            let key = self.current_render_key(now);
            if self.lock.damaged_key != Some(key) {
                self.lock.damaged_key = Some(key);
                let rects: Vec<(String, (i32, i32, i32, i32))> = self
                    .lock
                    .renders
                    .iter()
                    .map(|(name, render)| (name.clone(), render.clock_rect))
                    .collect();
                if rects.is_empty() {
                    self.damage_all_outputs();
                } else {
                    for (name, rect) in rects {
                        self.damage_output(&name, rect);
                    }
                }
            }
        }
    }

    /// Chave do estado visual atual da trava interna.
    fn current_render_key(&self, now: Instant) -> RenderKey {
        let time = self.lock.clock.now();
        let error = self.lock.error_until.is_some_and(|until| now < until);
        let dots = self.lock.password.char_count();
        RenderKey {
            second_of_day: time.hour * 3600 + time.minute * 60 + time.second,
            dots,
            prompt: dots > 0 || error || self.lock.verifying,
            error,
            verifying: self.lock.verifying,
            caps_lock: self.lock.caps_lock,
        }
    }

    /// Tecla na trava interna: traduz pelo keymap do seat
    /// (ABNT2 incluso) e consome — cliente nenhum recebe.
    pub(crate) fn lock_key(&mut self, code: u32, state: PressState) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time_ms();
        let key_state = match state {
            PressState::Pressed => smithay::backend::input::KeyState::Pressed,
            PressState::Released => smithay::backend::input::KeyState::Released,
        };
        let mut captured: Option<(Keysym, ModifiersState)> = None;
        keyboard.input(
            self,
            Keycode::new(code + 8),
            key_state,
            serial,
            time,
            |_, modifiers, handle| {
                captured = Some((handle.modified_sym(), *modifiers));
                FilterResult::<()>::Intercept(())
            },
        );
        let Some((keysym, modifiers)) = captured else {
            return;
        };
        self.lock.caps_lock = modifiers.caps_lock;
        match state {
            PressState::Pressed => {
                let now = Instant::now();
                self.lock.held_key = Some((keysym, modifiers, now, now));
                self.lock_key_action(keysym, modifiers);
            }
            PressState::Released => {
                if self
                    .lock
                    .held_key
                    .is_some_and(|(held, _, _, _)| held == keysym)
                {
                    self.lock.held_key = None;
                }
            }
        }
    }

    /// Ação de uma tecla (pressionada ou repetida) na trava.
    fn lock_key_action(&mut self, keysym: Keysym, modifiers: ModifiersState) {
        if self.lock.locked != Some(LockSource::Internal) {
            return;
        }
        match keysym {
            k if k.raw() == keysyms::KEY_Return || k.raw() == keysyms::KEY_KP_Enter => {
                self.submit_password()
            }
            k if k.raw() == keysyms::KEY_BackSpace => {
                self.lock.dead_key = None;
                self.lock.password.pop();
            }
            k if k.raw() == keysyms::KEY_Escape => {
                self.lock.dead_key = None;
                self.lock.password.clear();
                self.lock.error_until = None;
            }
            _ if modifiers.ctrl && keysym.raw() == keysyms::KEY_u => {
                self.lock.dead_key = None;
                self.lock.password.clear();
            }
            _ => {
                if modifiers.ctrl || modifiers.alt || modifiers.logo {
                    return;
                }
                if let Some(dead) = dead_key_char(keysym) {
                    // Tecla morta repetida compõe consigo
                    // mesma no xkb; aqui a segunda vira o
                    // acento literal (´).
                    if self.lock.dead_key == Some(dead) {
                        self.lock.dead_key = None;
                        self.push_password_char(dead);
                    } else {
                        self.lock.dead_key = Some(dead);
                    }
                    return;
                }
                if let Some(ch) = keysym.key_char() {
                    if !ch.is_control() {
                        let ch = match self.lock.dead_key.take() {
                            Some(dead) => compose_dead_key(dead, ch).unwrap_or(ch),
                            None => ch,
                        };
                        self.push_password_char(ch);
                    }
                }
            }
        }
    }

    fn push_password_char(&mut self, ch: char) {
        if self.lock.password.char_count() < MAX_PASSWORD_CHARS {
            self.lock.password.push(ch);
            // Digitar limpa o erro anterior.
            self.lock.error_until = None;
        }
    }

    /// Enter na trava: manda a senha para a thread de
    /// autenticação e zera a entrada. Senha vazia ou
    /// verificação em curso: nada acontece.
    fn submit_password(&mut self) {
        if self.lock.verifying || self.lock.password.is_empty() {
            return;
        }
        let Some(user) = session_user() else {
            log::warn!("tela de bloqueio: usuário da sessão desconhecido");
            self.lock.password.clear();
            self.lock.error_until = Some(Instant::now() + ERROR_SHOW);
            return;
        };
        // A senha muda de dono: a entrada da tela zera já, a
        // cópia da thread zera ao cair depois da conferência.
        let mut password = SecretString::new();
        std::mem::swap(&mut password, &mut self.lock.password);
        self.lock.dead_key = None;
        self.lock.verifying = true;
        self.lock.damaged_key = None;
        let authenticator = Arc::clone(&self.lock.authenticator);
        let (tx, rx) = mpsc::channel();
        self.lock.auth_rx = Some(rx);
        std::thread::spawn(move || {
            let outcome = authenticator.authenticate(&user, &password);
            drop(password);
            let _ = tx.send(outcome);
        });
    }

    /// Elementos da trava para uma saída (frente→fundo):
    /// relógio/campo sobre o fundo preto, ou a
    /// superfície do cliente de protocolo sobre ele. Só chamado travado.
    pub(crate) fn push_lock_elements(
        &mut self,
        renderer: &mut GlesRenderer,
        output_name: &str,
        scale: f64,
        elements: &mut Vec<PolvoRenderElement>,
    ) {
        let (logical_w, logical_h) = self
            .compositor
            .borrow()
            .outputs()
            .get(output_name)
            .map(|o| o.logical_size())
            .unwrap_or((1920, 1080));
        let (logical_w, logical_h) = (logical_w as i32, logical_h as i32);

        // Frente: relógio (interna) ou superfície (protocolo).
        match self.lock.locked {
            Some(LockSource::Internal) => {
                self.refresh_clock_buffer(output_name, logical_w, logical_h, scale);
                if let Some(render) = self.lock.renders.get(output_name) {
                    if let Some(buffer) = &render.clock {
                        let (x, y, w, h) = render.clock_rect;
                        let location =
                            Point::from(((x as f64 * scale).round(), (y as f64 * scale).round()));
                        if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                            renderer,
                            location,
                            buffer,
                            Some(1.0),
                            Some(Rectangle::new(
                                Point::from((0.0, 0.0)),
                                Size::from((w as f64, h as f64)),
                            )),
                            Some(Size::from((w, h))),
                            Kind::Unspecified,
                        ) {
                            elements.push(PolvoRenderElement::Title(element));
                        }
                    }
                }
            }
            Some(LockSource::Protocol) => {
                if let Some(surface) = self.protocol_lock_surface(output_name) {
                    let element = with_states(&surface, |states| {
                        WaylandSurfaceRenderElement::from_surface(
                            renderer,
                            &surface,
                            states,
                            Point::from((0.0, 0.0)),
                            1.0,
                            Kind::Unspecified,
                        )
                    });
                    if let Ok(Some(element)) = element {
                        elements.push(PolvoRenderElement::Surface(element));
                    }
                }
            }
            None => return,
        }

        // Fundo: preto sólido (pedido do usuário), sem o
        // gradiente do papel de parede.
        let render = self
            .lock
            .renders
            .entry(output_name.to_string())
            .or_insert_with(|| OutputLockRender {
                bg: SolidColorBuffer::new((0, 0), [0.0, 0.0, 0.0, 1.0]),
                clock: None,
                clock_rect: (0, 0, 0, 0),
                rendered_key: None,
            });
        render
            .bg
            .update((logical_w, logical_h), crate::visual::LOCK_BG);
        elements.push(PolvoRenderElement::Solid(
            SolidColorRenderElement::from_buffer(
                &render.bg,
                Point::from((0, 0)),
                scale,
                1.0,
                Kind::Unspecified,
            ),
        ));
    }

    /// (Re)pinta o buffer do relógio se a chave mudou.
    fn refresh_clock_buffer(
        &mut self,
        output_name: &str,
        logical_w: i32,
        logical_h: i32,
        scale: f64,
    ) {
        let key = self.current_render_key(Instant::now());
        // Supersample inteiro (1 ou 2): texto nítido em escala
        // fracionária sem buffer gigante.
        let supersample = (scale.ceil() as i32).clamp(1, 2);
        let render = self
            .lock
            .renders
            .entry(output_name.to_string())
            .or_insert_with(|| OutputLockRender {
                bg: SolidColorBuffer::new((0, 0), [0.0, 0.0, 0.0, 1.0]),
                clock: None,
                clock_rect: (0, 0, 0, 0),
                rendered_key: None,
            });
        if render.rendered_key == Some((key, logical_w, logical_h, supersample)) {
            return;
        }

        // Motor de texto preguiçoso + fonte do relógio.
        if self.lock.text_engine.is_none() {
            let engine = match polvo_text::TextEngine::new() {
                Ok(mut engine) => {
                    // Fonte embutida; POLVO_CLOCK_FONT troca
                    // por um arquivo (dev/teste visual).
                    let mut loaded = false;
                    if let Ok(path) = std::env::var("POLVO_CLOCK_FONT") {
                        if !path.is_empty() {
                            match engine.load_font_file(std::path::Path::new(&path)) {
                                Ok(()) => loaded = engine.has_family("Polvo Clock"),
                                Err(e) => {
                                    log::warn!("tela de bloqueio: fonte {path} ({e})");
                                }
                            }
                        }
                    }
                    if !loaded {
                        engine.load_font_data(CLOCK_FONT.to_vec());
                        loaded = engine.has_family("Polvo Clock");
                    }
                    if !loaded {
                        log::warn!(
                            "tela de bloqueio: fonte do relógio não carregou; \
                             relógio na sans negrito do sistema"
                        );
                    }
                    self.lock.clock_font = loaded;
                    Some(engine)
                }
                Err(e) => {
                    log::warn!("tela de bloqueio: sem motor de texto ({e})");
                    None
                }
            };
            self.lock.text_engine = Some(engine);
        }
        let family = if self.lock.clock_font {
            Some("Polvo Clock")
        } else {
            None
        };
        let Some(engine) = self.lock.text_engine.as_mut().and_then(|e| e.as_mut()) else {
            return;
        };

        let time = self.lock.clock.now();
        let painted = paint_clock(
            engine,
            family,
            logical_w,
            logical_h,
            supersample,
            (time.hour, time.minute, time.second),
            key,
        );
        let render = self
            .lock
            .renders
            .get_mut(output_name)
            .expect("render criado acima");
        render.clock = Some(painted.0);
        render.clock_rect = painted.1;
        render.rendered_key = Some((key, logical_w, logical_h, supersample));
    }
}

/// Pinta o relógio (+ campo, se o prompt está visível) num
/// buffer novo e devolve `(buffer, retângulo lógico)`.
/// Buffer em px de supersample; o retângulo é lógico.
fn paint_clock(
    engine: &mut polvo_text::TextEngine,
    family: Option<&str>,
    logical_w: i32,
    logical_h: i32,
    supersample: i32,
    (hour, minute, second): (u32, u32, u32),
    key: RenderKey,
) -> (MemoryRenderBuffer, (i32, i32, i32, i32)) {
    let ss = supersample as f32;
    let pairs = [
        (format!("{hour:02}"), colors::WARM),
        (format!("{minute:02}"), colors::WARM),
        (format!("{second:02}"), colors::SECONDS),
    ];
    // Larguras REAIS dos três pares na fonte, a 100px —
    // medir só "88" cortava o relógio quando um par real
    // era mais largo que ele (defeito "7:19:5" da VM).
    let widths_at_100: Vec<f32> = pairs
        .iter()
        .map(|(text, _)| engine.layout_styled(text, 100.0, 900, family, None).width)
        .collect();
    let mean_pair_at_100 = widths_at_100.iter().sum::<f32>() / 3.0;
    let mut layout = clock_layout(logical_w as f32, logical_h as f32, mean_pair_at_100);
    let mut pair_layouts: Vec<_> = pairs
        .iter()
        .map(|(text, _)| engine.layout_styled(text, layout.font_size * ss, 900, family, None))
        .collect();
    // Total real no tamanho final; se passar de 92% da
    // largura, encolhe a fonte na proporção e remede.
    let real_total = |layout: &ClockLayout,
                      pair_layouts: &[std::rc::Rc<polvo_text::TextLayout>]| {
        pair_layouts.iter().map(|l| l.width).sum::<f32>() / ss
            + 2.0 * layout.colon_width
            + 4.0 * layout.gap
    };
    let mut total_width = real_total(&layout, &pair_layouts);
    let max_total = logical_w as f32 * 0.92;
    if total_width > max_total && total_width > 0.0 {
        let factor = max_total / total_width;
        layout.font_size *= factor;
        layout.total_width *= factor;
        layout.pair_width *= factor;
        layout.colon_width *= factor;
        layout.gap *= factor;
        pair_layouts = pairs
            .iter()
            .map(|(text, _)| engine.layout_styled(text, layout.font_size * ss, 900, family, None))
            .collect();
        total_width = real_total(&layout, &pair_layouts).min(max_total);
    }
    layout.total_width = total_width;
    // Altura de caixa (cap height) medida dos glifos.
    let cap_h = pair_layouts
        .iter()
        .flat_map(|l| l.glyphs.iter().map(|g| g.height as f32))
        .fold(0.0f32, f32::max)
        .max(layout.font_size * 0.72 * ss);

    // Centros verticais (mock): parado no meio; digitando, o
    // relógio sobe e o campo aparece embaixo.
    let clock_cy = if key.prompt {
        logical_h as f32 * 0.36
    } else {
        logical_h as f32 * 0.50
    };
    let field_factor = (logical_w as f32 / 1920.0).clamp(0.55, 1.0);
    let field_w = 420.0 * field_factor;
    let field_h = 54.0 * field_factor;
    let field_cy = logical_h as f32 * 0.62;

    let pad = 16.0;
    let rect_x = ((logical_w as f32 - layout.total_width) / 2.0 - pad).floor() as i32;
    let clock_top = clock_cy - cap_h / ss / 2.0;
    let rect_y = (clock_top - pad).floor() as i32;
    let rect_w = (layout.total_width + pad * 2.0).ceil() as i32;
    let bottom = if key.prompt {
        field_cy + field_h / 2.0
    } else {
        clock_cy + cap_h / ss / 2.0
    };
    let rect_h = (bottom + pad).ceil() as i32 - rect_y;

    let buf_w = rect_w * supersample;
    let buf_h = rect_h * supersample;
    let mut buffer = MemoryRenderBuffer::new(
        Fourcc::Argb8888,
        (buf_w, buf_h),
        supersample,
        Transform::Normal,
        None,
    );
    {
        let mut context = buffer.render();
        let _ = context.draw::<_, std::convert::Infallible>(|pixels| {
            for pixel in pixels.iter_mut() {
                *pixel = 0;
            }
            let mut canvas = Canvas {
                pixels,
                width: buf_w,
                height: buf_h,
            };
            // Origem do relógio no buffer (px de supersample).
            let origin_x = (logical_w as f32 / 2.0 - layout.total_width / 2.0 - rect_x as f32) * ss;
            let cap_top = (clock_cy - rect_y as f32) * ss - cap_h / 2.0;
            let mut x = origin_x;
            for (index, ((_, color), pair)) in pairs.iter().zip(pair_layouts.iter()).enumerate() {
                let min_y = pair.glyphs.iter().map(|g| g.y).min().unwrap_or(0) as f32;
                for glyph in &pair.glyphs {
                    canvas.blit_glyph(
                        glyph,
                        x + glyph.x as f32,
                        cap_top + (glyph.y as f32 - min_y),
                        *color,
                    );
                }
                x += pair.width;
                if index < 2 {
                    x += layout.gap * ss;
                    // Dois-pontos: pares de quadradinhos coral.
                    let sq = layout.font_size * 0.085 * ss;
                    let cx = x + layout.colon_width * ss / 2.0;
                    // O mock põe os quadrados a 0,30em e
                    // 0,62em abaixo do topo da caixa dos
                    // dígitos (caixa ≈ 0,72em).
                    for frac in [0.30f32, 0.62] {
                        canvas.fill_rect(
                            cx - sq / 2.0,
                            cap_top + layout.font_size * ss * frac,
                            sq,
                            sq,
                            colors::CORAL,
                        );
                    }
                    x += layout.colon_width * ss + layout.gap * ss;
                }
            }
            if key.prompt {
                let fx = (logical_w as f32 / 2.0 - field_w / 2.0 - rect_x as f32) * ss;
                let fy = (field_cy - field_h / 2.0 - rect_y as f32) * ss;
                let border = if key.error {
                    colors::CORAL
                } else if key.caps_lock {
                    colors::WARM
                } else {
                    colors::FIELD_BORDER
                };
                canvas.rounded_field(
                    fx,
                    fy,
                    field_w * ss,
                    field_h * ss,
                    field_h * ss / 2.0,
                    colors::FIELD_BG,
                    border,
                    2.0 * ss,
                );
                // Pontinhos centrados, sem passar do campo.
                let spacing = 26.0 * field_factor * ss;
                let radius = 6.0 * field_factor * ss;
                let max_dots = ((field_w * ss - 48.0 * field_factor * ss) / spacing)
                    .floor()
                    .max(1.0) as usize;
                let dots = key.dots.min(max_dots);
                let dot_color = if key.error {
                    colors::CORAL
                } else if key.verifying {
                    colors::DOTS_VERIFYING
                } else {
                    colors::DOTS
                };
                let start_x = fx + field_w * ss / 2.0 - (dots as f32 - 1.0) * spacing / 2.0;
                for i in 0..dots {
                    canvas.fill_circle(
                        start_x + i as f32 * spacing,
                        fy + field_h * ss / 2.0,
                        radius,
                        dot_color,
                    );
                }
            }
            Ok(vec![Rectangle::from_size((buf_w, buf_h).into())])
        });
    }
    (buffer, (rect_x, rect_y, rect_w, rect_h))
}

/// Desenho mínimo em pixels ARGB8888 premultiplicados
/// (memória LE: B, G, R, A) — o mesmo formato da barra SSD.
struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: i32,
    height: i32,
}

impl Canvas<'_> {
    fn blend(&mut self, x: i32, y: i32, color: (u8, u8, u8), alpha: f32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || alpha <= 0.0 {
            return;
        }
        let at = ((y * self.width + x) * 4) as usize;
        let inv = 1.0 - alpha;
        self.pixels[at] = (color.2 as f32 * alpha + self.pixels[at] as f32 * inv) as u8;
        self.pixels[at + 1] = (color.1 as f32 * alpha + self.pixels[at + 1] as f32 * inv) as u8;
        self.pixels[at + 2] = (color.0 as f32 * alpha + self.pixels[at + 2] as f32 * inv) as u8;
        self.pixels[at + 3] = (255.0 * alpha + self.pixels[at + 3] as f32 * inv) as u8;
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: (u8, u8, u8)) {
        let (x0, y0) = (x.round() as i32, y.round() as i32);
        let (x1, y1) = ((x + w).round() as i32, (y + h).round() as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend(px, py, color, 1.0);
            }
        }
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: (u8, u8, u8)) {
        let r = radius.ceil() as i32;
        for py in (cy as i32 - r)..=(cy as i32 + r) {
            for px in (cx as i32 - r)..=(cx as i32 + r) {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let alpha = (radius + 0.5 - dist).clamp(0.0, 1.0);
                self.blend(px, py, color, alpha);
            }
        }
    }

    /// Campo arredondado (pílula) com contorno, via SDF.
    #[allow(clippy::too_many_arguments)]
    fn rounded_field(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: (u8, u8, u8),
        border: (u8, u8, u8),
        border_w: f32,
    ) {
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let (hx, hy) = (w / 2.0 - radius, h / 2.0 - radius);
        for py in (y.floor() as i32)..((y + h).ceil() as i32) {
            for px in (x.floor() as i32)..((x + w).ceil() as i32) {
                let dx = (px as f32 + 0.5 - cx).abs() - hx;
                let dy = (py as f32 + 0.5 - cy).abs() - hy;
                let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
                let dist = outside + dx.max(dy).min(0.0) - radius;
                if dist <= 0.0 {
                    let color = if dist > -border_w { border } else { fill };
                    let alpha = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend(px, py, color, alpha);
                }
            }
        }
    }

    fn blit_glyph(
        &mut self,
        glyph: &polvo_text::PlacedGlyph,
        origin_x: f32,
        origin_y: f32,
        color: (u8, u8, u8),
    ) {
        let gx = origin_x.round() as i32;
        let gy = origin_y.round() as i32;
        for row in 0..glyph.height as i32 {
            for col in 0..glyph.width as i32 {
                let index = (row * glyph.width as i32 + col) as usize;
                let alpha = match glyph.kind {
                    polvo_text::GlyphKind::Mask => {
                        *glyph.data.get(index).unwrap_or(&0) as f32 / 255.0
                    }
                    polvo_text::GlyphKind::Color => {
                        *glyph.data.get(index * 4 + 3).unwrap_or(&0) as f32 / 255.0
                    }
                };
                if alpha > 0.0 {
                    self.blend(gx + col, gy + row, color, alpha);
                }
            }
        }
    }
}

impl SessionLockHandler for ServerState {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.lock.manager_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        if self.lock.locked.is_some() {
            // Já travado (interna ou outro cliente): recusar
            // soltando a confirmação — o Smithay manda
            // `finished` ao cliente.
            log::info!("ext-session-lock: pedido recusado, já travado");
            drop(confirmation);
            return;
        }
        self.lock.locked = Some(LockSource::Protocol);
        self.lock.pending_confirmation = Some(confirmation);
        self.after_lock_change();
        log::info!("tela travada (ext-session-lock)");
    }

    fn unlock(&mut self) {
        // O Smithay chama isto também num `unlock_and_destroy`
        // inválido (sem trava do protocolo): só destrava se a
        // trava corrente é a do protocolo — nunca a interna.
        if self.lock.locked == Some(LockSource::Protocol) {
            self.unlock_now();
        }
    }

    fn new_surface(&mut self, surface: LockSurface, output: wl_output::WlOutput) {
        let name = self
            .bound_outputs
            .get(&output)
            .cloned()
            .or_else(|| self.primary_output_name())
            .unwrap_or_default();
        let size = self
            .compositor
            .borrow()
            .outputs()
            .get(&name)
            .map(|o| o.logical_size())
            .unwrap_or((1920, 1080));
        surface.with_pending_state(|state| {
            state.size = Some(Size::<u32, Logical>::from(size));
        });
        self.lock
            .protocol_surfaces
            .retain(|(existing, _)| existing != &name);
        self.lock.protocol_surfaces.push((name.clone(), surface));
        self.refresh_keyboard_focus();
        self.damage_output(&name, (0, 0, size.0 as i32, size.1 as i32));
        log::info!("ext-session-lock: superfície de trava em {name}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_layout_occupies_most_of_width() {
        // Par medido da Polvo Clock: ~117,2px a 100px.
        let layout = clock_layout(1920.0, 1080.0, 117.2);
        assert!(
            (layout.total_width - 1920.0 * 0.80).abs() < 1.0,
            "total {}",
            layout.total_width
        );
        assert!(layout.font_size > 300.0 && layout.font_size < 500.0);
        // Tela menor escala junto.
        let small = clock_layout(1366.0, 768.0, 117.2);
        assert!((small.total_width - 1366.0 * 0.80).abs() < 1.0);
        // Tela baixíssima: teto pela altura.
        let short = clock_layout(1920.0, 400.0, 117.2);
        assert!(short.font_size <= 400.0 * 0.55 + 0.01);
    }

    #[test]
    fn clock_paint_has_warm_coral_gray_and_dots() {
        // Pinta o relógio como a tela pinta (fonte do repo) e
        // confere as cores do mock nos pixels: branco quente
        // nas horas, coral nos quadradinhos, cinza apagado
        // nos segundos e pontinhos no campo.
        let mut engine = polvo_text::TextEngine::new().expect("motor de texto");
        engine.load_font_data(CLOCK_FONT.to_vec());
        assert!(engine.has_family("Polvo Clock"));
        let key = RenderKey {
            second_of_day: 23 * 3600 + 47 * 60 + 8,
            dots: 3,
            prompt: true,
            error: false,
            verifying: false,
            caps_lock: false,
        };
        let (mut buffer, rect) = paint_clock(
            &mut engine,
            Some("Polvo Clock"),
            1920,
            1080,
            1,
            (23, 47, 8),
            key,
        );
        // Relógio ~80% da largura, centrado.
        assert!(rect.2 > 1400 && rect.2 < 1650, "largura {}", rect.2);
        assert!((rect.0 + rect.2 / 2 - 960).abs() <= 2);
        let mut pixels = Vec::new();
        {
            let mut context = buffer.render();
            let _ = context.draw::<_, std::convert::Infallible>(|px| {
                pixels = px.to_vec();
                Ok(vec![])
            });
        }
        let has_color = |target: (u8, u8, u8)| {
            pixels.chunks_exact(4).any(|p| {
                // Memória LE: B, G, R, A.
                (p[2] as i32 - target.0 as i32).abs() <= 2
                    && (p[1] as i32 - target.1 as i32).abs() <= 2
                    && (p[0] as i32 - target.2 as i32).abs() <= 2
                    && p[3] > 250
            })
        };
        assert!(has_color(colors::WARM), "branco quente");
        assert!(has_color(colors::CORAL), "quadradinhos coral");
        assert!(has_color(colors::SECONDS), "segundos cinza");
        assert!(has_color(colors::DOTS), "pontinhos");
        assert!(has_color(colors::FIELD_BG), "campo");
        // Dump opcional para conferência visual manual:
        // POLVO_LOCK_DUMP=/tmp/relogio.ppm cargo test ...
        if let Ok(path) = std::env::var("POLVO_LOCK_DUMP") {
            let mut ppm = format!("P6\n{} {}\n255\n", rect.2, rect.3).into_bytes();
            for p in pixels.chunks_exact(4) {
                ppm.extend_from_slice(&[p[2], p[1], p[0]]);
            }
            std::fs::write(path, ppm).expect("dump");
        }
    }

    #[test]
    fn dead_keys_compose_portuguese() {
        assert_eq!(compose_dead_key('´', 'a'), Some('á'));
        assert_eq!(compose_dead_key('~', 'o'), Some('õ'));
        assert_eq!(compose_dead_key('^', 'e'), Some('ê'));
        assert_eq!(compose_dead_key('`', 'a'), Some('à'));
        assert_eq!(compose_dead_key('´', 'x'), None);
    }

    // --- Testes com cliente Wayland in-process ---

    use crate::input::{CompositorInputEvent, BTN_LEFT};
    use crate::server::Harness;
    use crate::test_client::shm_buffer;
    use wayland_client::protocol::{wl_compositor, wl_output, wl_seat, wl_shm};
    use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1;
    use wayland_protocols::xdg::shell::client::xdg_wm_base;

    // Keycodes evdev.
    const SUPER: u32 = 125;
    const Q: u32 = 16;
    const S: u32 = 31;
    const O: u32 = 24;
    const L: u32 = 38;
    const X: u32 = 45;
    const ENTER: u32 = 28;

    /// Autenticador falso: aceita só a senha fictícia do
    /// teste. Nunca PAM real, nunca senha real.
    struct FakeAuthenticator;
    impl Authenticator for FakeAuthenticator {
        fn authenticate(&self, _user: &str, password: &SecretString) -> AuthOutcome {
            if password.matches("sol") {
                AuthOutcome::Success
            } else {
                AuthOutcome::Failure
            }
        }
    }

    fn bind_seat(h: &mut Harness) {
        let seat = h.client.bind::<wl_seat::WlSeat, ()>("wl_seat", ());
        let qh = h.client.queue_handle();
        let _keyboard = seat.get_keyboard(&qh, ());
        let _pointer = seat.get_pointer(&qh, ());
        h.pump_n(2);
    }

    /// Janela mapeada e focada (buffer 800×600).
    fn make_window(h: &mut Harness) {
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let shm = h.client.bind::<wl_shm::WlShm, ()>("wl_shm", ());
        let xdg = h
            .client
            .bind::<xdg_wm_base::XdgWmBase, ()>("xdg_wm_base", ());
        let qh = h.client.queue_handle();
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_app_id("org.example.Trava".to_string());
        let (buffer, _fd) = shm_buffer(&qh, &shm, 800, 600);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        h.pump_n(5);
        h.state.refresh_keyboard_focus();
        h.pump_n(2);
    }

    fn key(h: &mut Harness, code: u32, pressed: bool) -> bool {
        let state = if pressed {
            PressState::Pressed
        } else {
            PressState::Released
        };
        let exit = h.state.handle_key_event(code, state);
        h.pump_n(2);
        exit
    }

    fn tap(h: &mut Harness, code: u32) {
        key(h, code, true);
        key(h, code, false);
    }

    /// Espera a thread de autenticação responder (tick até
    /// destravar ou o erro aparecer), sem dormir fixo.
    fn wait_auth(h: &mut Harness) {
        for _ in 0..200 {
            h.state.tick_lock();
            if !h.state.lock.verifying {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("autenticação não respondeu");
    }

    #[test]
    fn lock_hides_windows_and_blocks_input() {
        let mut h = Harness::new();
        h.pump_n(3);
        bind_seat(&mut h);
        make_window(&mut h);
        assert!(!h.state.render_plan("HDMI-A-1").is_empty());
        assert!(h.state.keyboard_focus_surface().is_some());

        assert!(h.state.lock_internal());
        h.pump_n(2);
        // Janela escondida: plano vazio, sem foco, sem
        // superfície sob o ponteiro.
        assert!(h.state.render_plan("HDMI-A-1").is_empty());
        assert!(h.state.keyboard_focus_surface().is_none());
        assert!(h.state.surface_at(960.0, 540.0).is_none());

        // Tecla não chega ao cliente.
        let keys_before = h.client.client().keyboard_keys.len();
        tap(&mut h, X);
        assert_eq!(h.client.client().keyboard_keys.len(), keys_before);
        // Atalho de sair não funciona travado.
        key(&mut h, SUPER, true);
        let exit = key(&mut h, Q, true);
        key(&mut h, Q, false);
        key(&mut h, SUPER, false);
        assert!(!exit);
        assert!(h.state.is_locked());
        // Clique não chega ao cliente nem foca janela.
        let buttons_before = h.client.client().pointer_buttons.len();
        h.state
            .apply_input(CompositorInputEvent::PointerMotion { x: 960.0, y: 540.0 });
        h.state.send_pointer_motion(960.0, 540.0);
        h.state.apply_input(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Pressed,
        });
        h.state.send_pointer_button(BTN_LEFT, PressState::Pressed);
        h.pump_n(2);
        assert_eq!(h.client.client().pointer_buttons.len(), buttons_before);
    }

    #[test]
    fn wrong_password_keeps_locked_right_unlocks() {
        let mut h = Harness::new();
        h.pump_n(3);
        bind_seat(&mut h);
        make_window(&mut h);
        h.state.set_authenticator(Arc::new(FakeAuthenticator));
        assert!(h.state.lock_internal());

        // Senha errada: continua travado, entrada zerada.
        tap(&mut h, X);
        tap(&mut h, X);
        tap(&mut h, ENTER);
        wait_auth(&mut h);
        assert!(h.state.is_locked());
        assert_eq!(h.state.lock.password.char_count(), 0);
        assert!(h.state.lock.error_until.is_some());

        // Senha certa: destrava e a janela volta ao plano.
        tap(&mut h, S);
        tap(&mut h, O);
        tap(&mut h, L);
        assert_eq!(h.state.lock.password.char_count(), 3);
        tap(&mut h, ENTER);
        wait_auth(&mut h);
        assert!(!h.state.is_locked());
        h.pump_n(2);
        assert!(!h.state.render_plan("HDMI-A-1").is_empty());
        assert!(h.state.keyboard_focus_surface().is_some());
    }

    #[test]
    fn super_l_shortcut_locks() {
        let mut h = Harness::new();
        h.pump_n(3);
        bind_seat(&mut h);
        make_window(&mut h);
        key(&mut h, SUPER, true);
        key(&mut h, L, true);
        key(&mut h, L, false);
        key(&mut h, SUPER, false);
        assert_eq!(h.state.lock_source(), Some(LockSource::Internal));
    }

    #[test]
    fn idle_timeout_locks_and_activity_resets() {
        let mut h = Harness::new();
        h.pump_n(3);
        // Padrão: 300s. Antes disso, nada; depois, trava.
        let start = Instant::now();
        h.state.tick_lock_at(start + Duration::from_secs(299));
        assert!(!h.state.is_locked());
        h.state.tick_lock_at(start + Duration::from_secs(301));
        assert!(h.state.is_locked());
    }

    #[test]
    fn idle_timeout_zero_never_locks() {
        let mut h = Harness::new();
        h.pump_n(3);
        h.state.set_lock_config(&polvo_config::LockConfig {
            idle_timeout_seconds: 0,
        });
        h.state
            .tick_lock_at(Instant::now() + Duration::from_secs(100_000));
        assert!(!h.state.is_locked());
    }

    #[test]
    fn protocol_lock_hides_windows_and_unlocks() {
        let mut h = Harness::new();
        h.pump_n(3);
        bind_seat(&mut h);
        make_window(&mut h);
        let output = h.client.bind::<wl_output::WlOutput, ()>("wl_output", ());
        let compositor = h
            .client
            .bind::<wl_compositor::WlCompositor, ()>("wl_compositor", ());
        let manager = h
            .client
            .bind::<ext_session_lock_manager_v1::ExtSessionLockManagerV1, ()>(
                "ext_session_lock_manager_v1",
                (),
            );
        h.pump_n(2);
        let qh = h.client.queue_handle();
        let lock = manager.lock(&qh, ());
        h.pump_n(2);
        assert_eq!(h.state.lock_source(), Some(LockSource::Protocol));
        assert!(h.state.render_plan("HDMI-A-1").is_empty());
        // Confirmação no tick -> evento locked no cliente.
        h.state.tick_lock();
        h.pump_n(2);
        assert_eq!(h.client.client().lock_locked, 1);
        // Superfície de trava na saída: configure com o
        // tamanho da saída e foco de teclado nela.
        let surface = compositor.create_surface(&qh, ());
        let lock_surface = lock.get_lock_surface(&surface, &output, &qh, ());
        h.pump_n(2);
        assert_eq!(h.client.client().lock_configures.len(), 1);
        let (_, w, height) = h.client.client().lock_configures[0];
        assert_eq!((w, height), (1920, 1080));
        assert!(h.state.keyboard_focus_surface().is_some());
        // Trava interna por cima é recusada.
        assert!(!h.state.lock_internal());
        // Cliente destrava: janelas voltam.
        lock_surface.destroy();
        lock.unlock_and_destroy();
        h.pump_n(2);
        assert!(!h.state.is_locked());
        assert!(!h.state.render_plan("HDMI-A-1").is_empty());
    }

    #[test]
    fn protocol_lock_refused_while_internally_locked() {
        let mut h = Harness::new();
        h.pump_n(3);
        bind_seat(&mut h);
        assert!(h.state.lock_internal());
        let manager = h
            .client
            .bind::<ext_session_lock_manager_v1::ExtSessionLockManagerV1, ()>(
                "ext_session_lock_manager_v1",
                (),
            );
        h.pump_n(2);
        let qh = h.client.queue_handle();
        let _lock = manager.lock(&qh, ());
        h.pump_n(2);
        // Recusado com finished; a trava interna continua.
        assert_eq!(h.client.client().lock_finished, 1);
        assert_eq!(h.state.lock_source(), Some(LockSource::Internal));
    }

    #[test]
    fn dmabuf_global_absent_without_gpu() {
        let mut h = Harness::new();
        h.pump_n(3);
        // Sem GPU neste host de teste, o global não é
        // anunciado (cliente cai para shm, sem fingir).
        assert!(!h.state.dmabuf_announced());
        assert!(!h
            .client
            .client()
            .globals
            .iter()
            .any(|(_, interface, _)| interface == "zwp_linux_dmabuf_v1"));
        // O global da trava, esse sim, existe sempre.
        assert!(h
            .client
            .client()
            .globals
            .iter()
            .any(|(_, interface, _)| interface == "ext_session_lock_manager_v1"));
    }
}
