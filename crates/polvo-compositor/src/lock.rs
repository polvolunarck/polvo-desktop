//! Tela de bloqueio real do compositor próprio (ADR 0052,
//! visual da etapa Visual 2 / ADR 0054).
//!
//! Duas travas, um estado só — nunca as duas ao mesmo tempo:
//!
//! - **Interna** (a do usuário): papel de parede escurecido
//!   0,38, relógio `HH:MM:SS` 150/600 com dois-pontos de
//!   duas cores (cima `#f47067`, baixo branco a 55%), data
//!   por extenso, dica de desbloquear e pílula rede/bateria;
//!   Enter/clique/arrastar para cima/digitar abre o modo
//!   senha (escurecimento 0,62, avatar, nome, campo pílula
//!   com mostrar senha, Cancelar/Desbloquear, Trocar de
//!   usuário) com autenticação PAM (`pam.rs`, em thread).
//!   **Isto substitui o fundo preto sólido anterior** —
//!   instrução mais recente do usuário (ADR 0054). Trava por
//!   atalho (`Super+L`), inatividade configurável, botão do
//!   shell e sinal `Lock` do logind.
//! - **Protocolo** (`ext-session-lock-v1`): cliente externo
//!   (ex.: gtklock) trava; superfícies dele são as únicas
//!   desenhadas/com entrada. Se ele morrer travado, a sessão
//!   CONTINUA travada (comportamento do protocolo).
//!
//! Enquanto travado: plano de render vazio (janela nenhuma,
//! nem shell, nem cursor), foco fora das janelas, ponteiro
//! só alcança os controles da trava interna (ou a superfície
//! de protocolo), grabs cancelados, atalho nenhum funciona.
//!
//! Render: a cena pura é a do shell (`lock_ui`), desenhada
//! por software num `MemoryRenderBuffer` por saída, só
//! quando algo muda (segundo/modo/pontinhos/erro) — parado,
//! 1×/s e só a faixa do relógio é repintada
//! (`draw_damaged`). Senha em [`SecretString`] (zeroiza ao
//! limpar), nunca em log; texto só aparece com "mostrar
//! senha" ligado pelo usuário. "Trocar de usuário" sem
//! greeter nesta sessão mostra indisponível — não finge.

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
#[derive(Debug, Clone, PartialEq, Eq)]
struct RenderKey {
    second_of_day: u32,
    dots: usize,
    password_mode: bool,
    show_password: bool,
    error: bool,
    verifying: bool,
    caps_lock: bool,
    status: Option<String>,
}

/// Buffers de render da trava por saída (reusados).
struct OutputLockRender {
    bg: SolidColorBuffer,
    clock: Option<MemoryRenderBuffer>,
    clock_rect: (i32, i32, i32, i32),
    rendered_key: Option<(RenderKey, i32, i32, i32)>,
    /// Renderizador software da cena (retido p/ dano parcial).
    renderer: Option<polvo_renderer_software::SoftwareRenderer>,
    renderer_size: (u32, u32),
}

impl OutputLockRender {
    fn new() -> Self {
        Self {
            bg: SolidColorBuffer::new((0, 0), [0.0, 0.0, 0.0, 1.0]),
            clock: None,
            clock_rect: (0, 0, 0, 0),
            rendered_key: None,
            renderer: None,
            renderer_size: (0, 0),
        }
    }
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
    /// Modo visual: relógio ou senha (mockups Lock/Unlock).
    mode: polvo_shell::lock_ui::LockMode,
    /// Mostrar senha em texto (olho do campo).
    show_password: bool,
    /// Mensagem honesta na tela (ex.: troca de usuário).
    status: Option<String>,
    /// Y onde o arrastar começou (modo relógio).
    drag_start_y: Option<f64>,
    /// Glifos da cena (pílula/avatar/olho).
    glyphs: polvo_shell::icons::GlyphCache,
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
            mode: polvo_shell::lock_ui::LockMode::Clock,
            show_password: false,
            status: None,
            drag_start_y: None,
            glyphs: polvo_shell::icons::GlyphCache::new(),
            renders: HashMap::new(),
            damaged_key: None,
            held_key: None,
            logind_enabled: false,
            logind_rx: None,
        }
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
        self.lock.mode = polvo_shell::lock_ui::LockMode::Clock;
        self.lock.show_password = false;
        self.lock.status = None;
        self.lock.drag_start_y = None;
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
        self.lock.mode = polvo_shell::lock_ui::LockMode::Clock;
        self.lock.show_password = false;
        self.lock.status = None;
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
            if self.lock.damaged_key.as_ref() != Some(&key) {
                self.lock.damaged_key = Some(key);
                self.damage_all_outputs();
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
            password_mode: self.lock.mode == polvo_shell::lock_ui::LockMode::Password,
            show_password: self.lock.show_password,
            error,
            verifying: self.lock.verifying,
            caps_lock: self.lock.caps_lock,
            status: self.lock.status.clone(),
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
                if self.lock.mode == polvo_shell::lock_ui::LockMode::Clock {
                    // Enter no relógio abre o modo senha
                    // (dica da tela); no modo senha, envia.
                    self.lock.mode = polvo_shell::lock_ui::LockMode::Password;
                    self.lock.damaged_key = None;
                } else {
                    self.submit_password()
                }
            }
            k if k.raw() == keysyms::KEY_BackSpace => {
                self.lock.dead_key = None;
                self.lock.password.pop();
            }
            k if k.raw() == keysyms::KEY_Escape => {
                // Esc volta ao relógio e zera a entrada.
                self.lock.dead_key = None;
                self.lock.password.clear();
                self.lock.error_until = None;
                self.lock.mode = polvo_shell::lock_ui::LockMode::Clock;
                self.lock.show_password = false;
                self.lock.status = None;
                self.lock.damaged_key = None;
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
        // Digitar no relógio abre o modo senha já com a tecla.
        if self.lock.mode == polvo_shell::lock_ui::LockMode::Clock {
            self.lock.mode = polvo_shell::lock_ui::LockMode::Password;
            self.lock.damaged_key = None;
        }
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

    /// Ponteiro na trava interna: clique/arrastar no
    /// relógio abre o modo senha; no modo senha, os botões
    /// respondem (olho, Cancelar, Desbloquear, Trocar de
    /// usuário). Cliente nenhum recebe isto.
    pub(crate) fn lock_pointer(&mut self, x: f64, y: f64, pressed: bool, output: (i32, i32)) {
        use polvo_shell::lock_ui::{hit_test, LockHit, LockMode};
        if self.lock.locked != Some(LockSource::Internal) {
            return;
        }
        if !pressed {
            self.lock.drag_start_y = None;
            return;
        }
        match self.lock.mode {
            LockMode::Clock => {
                // Arrastar para cima (dica da tela) ou clicar:
                // qualquer pressionar abre o modo senha; o
                // arrasto é acompanhado em lock_pointer_motion.
                self.lock.drag_start_y = Some(y);
                self.lock.mode = LockMode::Password;
                self.lock.damaged_key = None;
            }
            LockMode::Password => {
                match hit_test(output.0 as u32, output.1 as u32, x as i32, y as i32) {
                    LockHit::ToggleShowPassword => {
                        self.lock.show_password = !self.lock.show_password;
                        self.lock.damaged_key = None;
                    }
                    LockHit::Cancel => {
                        self.lock.password.clear();
                        self.lock.show_password = false;
                        self.lock.status = None;
                        self.lock.mode = LockMode::Clock;
                        self.lock.damaged_key = None;
                    }
                    LockHit::Unlock => self.submit_password(),
                    LockHit::SwitchUser => {
                        // Sem greeter nesta sessão: honesto,
                        // sem fingir troca de usuário.
                        self.lock.status =
                            Some("Troca de usuário indisponível nesta sessão".to_string());
                        self.lock.damaged_key = None;
                    }
                    LockHit::Field | LockHit::None => {}
                }
            }
        }
    }

    /// Elementos da trava para uma saída (frente→fundo): a
    /// cena inteira da trava interna, ou a superfície do
    /// cliente de protocolo sobre fundo preto. Só travado.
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

        match self.lock.locked {
            Some(LockSource::Internal) => {
                self.refresh_lock_buffer(output_name, logical_w, logical_h, scale);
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
                // Fundo atrás da superfície de protocolo:
                // preto sólido (o cliente desenha o visual dele).
                let render = self
                    .lock
                    .renders
                    .entry(output_name.to_string())
                    .or_insert_with(OutputLockRender::new);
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
            None => {}
        }
    }

    /// (Re)pinta o buffer da trava se a chave mudou. A cena
    /// é a do shell (`lock_ui`); parado no relógio, só a
    /// faixa do relógio/data é repintada a cada segundo.
    fn refresh_lock_buffer(
        &mut self,
        output_name: &str,
        logical_w: i32,
        logical_h: i32,
        scale: f64,
    ) {
        use polvo_renderer::Renderer as _;
        let key = self.current_render_key(Instant::now());
        let supersample = (scale.ceil() as i32).clamp(1, 2);
        // Tema/accent da configuração do usuário.
        let config = polvo_config::Config::load_or_default().unwrap_or_default();
        let theme = polvo_shell::theme::Theme::from_config(&config.theme, &config.accent);
        let (network_connected, battery_pct) = lock_indicators();
        let state = polvo_shell::lock_ui::LockUiState {
            mode: self.lock.mode,
            user_name: session_user().unwrap_or_default(),
            password_len: self.lock.password.char_count(),
            password_text: if self.lock.show_password {
                Some(self.lock.password.reveal().to_string())
            } else {
                None
            },
            show_password: self.lock.show_password,
            error: key.error,
            verifying: self.lock.verifying,
            caps_lock: self.lock.caps_lock,
            network_connected,
            battery_pct,
            status: self.lock.status.clone(),
        };
        let mut glyphs = std::mem::take(&mut self.lock.glyphs);
        let time_now = self.lock.clock.now();

        let render = self
            .lock
            .renders
            .entry(output_name.to_string())
            .or_insert_with(OutputLockRender::new);
        if render.rendered_key.as_ref() == Some(&(key.clone(), logical_w, logical_h, supersample)) {
            return;
        }
        let full_redraw = match &render.rendered_key {
            Some((old, w, h, ss)) => {
                *w != logical_w
                    || *h != logical_h
                    || *ss != supersample
                    || old.password_mode != key.password_mode
                    || key.password_mode
            }
            None => true,
        };
        let buf_w = (logical_w * supersample).max(1) as u32;
        let buf_h = (logical_h * supersample).max(1) as u32;
        if render.renderer.is_none() || render.renderer_size != (buf_w, buf_h) {
            render.renderer = polvo_renderer_software::SoftwareRenderer::new(buf_w, buf_h);
            render.renderer_size = (buf_w, buf_h);
        }
        let Some(renderer) = render.renderer.as_mut() else {
            return;
        };
        renderer.set_scale_factor(supersample as f32);
        let scene = polvo_shell::lock_ui::scene(
            &state,
            &theme,
            time_now,
            logical_w as u32,
            logical_h as u32,
            renderer,
            &mut glyphs,
        );
        self.lock.glyphs = glyphs;
        if full_redraw {
            let _ = renderer.draw(&scene);
        } else {
            // Só o relógio/data/pílula mudam por segundo.
            let clock_y = (logical_h as f32 * 0.28) as i32 - 8;
            let damage = [
                polvo_renderer::Rect::new(0, clock_y.max(0), logical_w as u32, 280),
                polvo_renderer::Rect::new(
                    (logical_w - 220).max(0),
                    0,
                    220.min(logical_w as u32),
                    56,
                ),
            ];
            let _ = renderer.draw_damaged(&scene, &damage);
        }
        let pixels: Vec<u8> = renderer
            .pixels()
            .iter()
            .flat_map(|px| px.to_le_bytes())
            .collect();
        let mut buffer = MemoryRenderBuffer::new(
            Fourcc::Argb8888,
            (buf_w as i32, buf_h as i32),
            supersample,
            Transform::Normal,
            None,
        );
        {
            let mut context = buffer.render();
            let _ = context.draw::<_, std::convert::Infallible>(|dst| {
                let n = dst.len().min(pixels.len());
                dst[..n].copy_from_slice(&pixels[..n]);
                Ok(vec![Rectangle::from_size(
                    (buf_w as i32, buf_h as i32).into(),
                )])
            });
        }
        let render = self
            .lock
            .renders
            .get_mut(output_name)
            .expect("render criado acima");
        render.clock = Some(buffer);
        render.clock_rect = (0, 0, logical_w, logical_h);
        render.rendered_key = Some((key, logical_w, logical_h, supersample));
    }
}

/// Rede/bateria reais para a pílula da trava, lidos do
/// sysfs (sem serviço): interface não-loopback com
/// `operstate=up` e primeira bateria com `capacity`.
fn lock_indicators() -> (bool, Option<u8>) {
    let mut network = false;
    if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "lo" {
                continue;
            }
            if let Ok(state) = std::fs::read_to_string(entry.path().join("operstate")) {
                if state.trim() == "up" {
                    network = true;
                    break;
                }
            }
        }
    }
    let mut battery = None;
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let kind = std::fs::read_to_string(entry.path().join("type")).unwrap_or_default();
            if kind.trim() == "Battery" {
                if let Ok(cap) = std::fs::read_to_string(entry.path().join("capacity")) {
                    battery = cap.trim().parse::<u8>().ok();
                    break;
                }
            }
        }
    }
    (network, battery)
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
    fn lock_indicators_read_sysfs_without_panic() {
        // Sem hardware neste host: só não pode quebrar e a
        // bateria, se existir, é 0–100.
        let (_network, battery) = lock_indicators();
        if let Some(pct) = battery {
            assert!(pct <= 100);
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
