//! Entrada (teclado/ponteiro) do compositor próprio — modelo puro.
//!
//! Fase 10 (ADR 0018): o backend libinput (`backend::open_libinput`)
//! alimenta este modelo com eventos reais; aqui só vive a decisão:
//! quais teclas estão pressionadas, quais modificadores valem, onde
//! está o ponteiro. Sem dispositivo, tudo é testável.
//!
//! Os keycodes são evdev (os mesmos que o `polvo-wayland` e o
//! `polvo-shell` usam): `KEY_LEFTCTRL = 29`, `KEY_LEFTSHIFT = 42`,
//! `KEY_LEFTALT = 56`, `KEY_LEFTMETA = 125` (e os da direita).

/// Keycodes evdev dos modificadores.
pub const KEY_LEFTCTRL: u32 = 29;
/// Keycode evdev: Shift esquerdo.
pub const KEY_LEFTSHIFT: u32 = 42;
/// Keycode evdev: Alt esquerdo.
pub const KEY_LEFTALT: u32 = 56;
/// Keycode evdev: Super/Logo esquerdo.
pub const KEY_LEFTMETA: u32 = 125;
/// Keycode evdev: Shift direito.
pub const KEY_RIGHTSHIFT: u32 = 54;
/// Keycode evdev: Ctrl direito.
pub const KEY_RIGHTCTRL: u32 = 97;
/// Keycode evdev: Alt direito.
pub const KEY_RIGHTALT: u32 = 100;
/// Keycode evdev: Super/Logo direito.
pub const KEY_RIGHTMETA: u32 = 126;

/// Keycode evdev: Q (atalho de saída Super+Q, Fase 28).
pub const KEY_Q: u32 = 16;
/// Keycode evdev: Backspace (atalho de saída
/// Ctrl+Alt+Backspace, Fase 28).
pub const KEY_BACKSPACE: u32 = 14;

/// O atalho de saída da sessão (Fase 28): Super+Q ou
/// Ctrl+Alt+Backspace. Sem isto, uma sessão do compositor
/// próprio sem cliente focado (ou com a tela errada) não
/// tinha saída pelo teclado — só SIGTERM de fora ou botão
/// de energia. A troca de VT (Ctrl+Alt+F1..F12) continua
/// pendente: exige `switch_session` do libseat/logind e a
/// sessão libseat hoje é movida para o libinput (não fica
/// guardada para trocar de VT) — ver ADR 0046.
pub fn is_exit_shortcut(code: u32, modifiers: Modifiers) -> bool {
    (code == KEY_Q && modifiers.logo) || (code == KEY_BACKSPACE && modifiers.ctrl && modifiers.alt)
}

/// Botões do ponteiro, códigos evdev (`linux/input-event-codes.h`):
/// `BTN_LEFT = 0x110`, `BTN_RIGHT = 0x111`, `BTN_MIDDLE = 0x112`.
/// É isto que o `button_code()` do backend libinput do Smithay
/// devolve e que o `wl_pointer.button` espera. ATENÇÃO (Fase 23,
/// ADR 0042): até à Fase 22 o compositor tratava 274 como
/// esquerdo — 274 é `BTN_MIDDLE` (0x112); o clique esquerdo real
/// (272) nunca focava janela nenhuma, e o teste no host usava o
/// mesmo 274 errado, escondendo o bug (o mesmo padrão do offset
/// de keycode do Ciclo 1 da Fase 15). O `polvo-shell` já tinha os
/// valores certos (`BTN_LEFT = 0x110` em `shell.rs`).
pub const BTN_LEFT: u32 = 0x110;
/// Botão direito do ponteiro (evdev `BTN_RIGHT`).
pub const BTN_RIGHT: u32 = 0x111;
/// Botão do meio do ponteiro (evdev `BTN_MIDDLE`).
pub const BTN_MIDDLE: u32 = 0x112;

/// Modificadores ativos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Ctrl (qualquer lado).
    pub ctrl: bool,
    /// Alt (qualquer lado).
    pub alt: bool,
    /// Shift (qualquer lado).
    pub shift: bool,
    /// Super/Logo (qualquer lado).
    pub logo: bool,
}

/// Estado de uma tecla ou botão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressState {
    /// Pressionado.
    Pressed,
    /// Solto.
    Released,
}

/// Evento de entrada normalizado (do libinput ou de teste).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CompositorInputEvent {
    /// Tecla por keycode evdev.
    Key {
        /// Keycode evdev.
        code: u32,
        /// Pressionada ou solta.
        state: PressState,
    },
    /// Movimento absoluto do ponteiro (px lógicos).
    PointerMotion {
        /// Nova posição X.
        x: f64,
        /// Nova posição Y.
        y: f64,
    },
    /// Botão do ponteiro, código evdev (`BTN_LEFT`/`BTN_RIGHT`/
    /// `BTN_MIDDLE` — ver as constantes acima).
    PointerButton {
        /// Código do botão.
        button: u32,
        /// Pressionado ou solto.
        state: PressState,
    },
    /// Roda/eixo: deltas (linhas lógicas; negativo = para cima/esquerda).
    PointerAxis {
        /// Delta horizontal.
        horizontal: f64,
        /// Delta vertical.
        vertical: f64,
    },
}

/// Estado da entrada do compositor.
#[derive(Debug, Clone)]
pub struct InputState {
    pressed: std::collections::BTreeSet<u32>,
    buttons: std::collections::BTreeSet<u32>,
    modifiers: Modifiers,
    pointer_x: f64,
    pointer_y: f64,
    /// Limites do layout (largura, altura) para o clamp do ponteiro.
    bounds: (u32, u32),
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            pressed: std::collections::BTreeSet::new(),
            buttons: std::collections::BTreeSet::new(),
            modifiers: Modifiers::default(),
            pointer_x: 0.0,
            pointer_y: 0.0,
            bounds: (1920, 1080),
        }
    }
}

impl InputState {
    /// Estado novo, com os limites do layout.
    pub fn new(bounds: (u32, u32)) -> Self {
        Self {
            bounds,
            ..Self::default()
        }
    }

    /// Muda os limites do layout (troca de saída/modo) e prende o
    /// ponteiro dentro deles.
    pub fn set_bounds(&mut self, bounds: (u32, u32)) {
        self.bounds = bounds;
        self.clamp_pointer();
    }

    /// Aplica um evento ao estado. Repetir uma tecla já pressionada
    /// não muda nada (sem repetição por software aqui — a repetição
    /// é do cliente, via protocolo).
    pub fn apply(&mut self, event: CompositorInputEvent) {
        match event {
            CompositorInputEvent::Key { code, state } => {
                match state {
                    PressState::Pressed => {
                        self.pressed.insert(code);
                    }
                    PressState::Released => {
                        self.pressed.remove(&code);
                    }
                }
                self.refresh_modifiers();
            }
            CompositorInputEvent::PointerMotion { x, y } => {
                self.pointer_x = x;
                self.pointer_y = y;
                self.clamp_pointer();
            }
            CompositorInputEvent::PointerButton { button, state } => match state {
                PressState::Pressed => {
                    self.buttons.insert(button);
                }
                PressState::Released => {
                    self.buttons.remove(&button);
                }
            },
            CompositorInputEvent::PointerAxis { .. } => {
                // Eixo não tem estado persistente no modelo.
            }
        }
    }

    fn clamp_pointer(&mut self) {
        let max_x = self.bounds.0.saturating_sub(1) as f64;
        let max_y = self.bounds.1.saturating_sub(1) as f64;
        self.pointer_x = self.pointer_x.clamp(0.0, max_x);
        self.pointer_y = self.pointer_y.clamp(0.0, max_y);
    }

    fn refresh_modifiers(&mut self) {
        let has = |codes: &[u32]| codes.iter().any(|c| self.pressed.contains(c));
        self.modifiers = Modifiers {
            ctrl: has(&[KEY_LEFTCTRL, KEY_RIGHTCTRL]),
            alt: has(&[KEY_LEFTALT, KEY_RIGHTALT]),
            shift: has(&[KEY_LEFTSHIFT, KEY_RIGHTSHIFT]),
            logo: has(&[KEY_LEFTMETA, KEY_RIGHTMETA]),
        };
    }

    /// A tecla está pressionada?
    pub fn is_pressed(&self, code: u32) -> bool {
        self.pressed.contains(&code)
    }

    /// Modificadores ativos.
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Posição do ponteiro (px lógicos, já com clamp).
    pub fn pointer(&self) -> (f64, f64) {
        (self.pointer_x, self.pointer_y)
    }

    /// O botão está pressionado?
    pub fn is_button_pressed(&self, button: u32) -> bool {
        self.buttons.contains(&button)
    }

    /// Teclas pressionadas, ordenadas.
    pub fn pressed_keys(&self) -> Vec<u32> {
        self.pressed.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_track_both_sides() {
        let mut state = InputState::default();
        state.apply(CompositorInputEvent::Key {
            code: KEY_LEFTSHIFT,
            state: PressState::Pressed,
        });
        assert!(state.modifiers().shift);
        state.apply(CompositorInputEvent::Key {
            code: KEY_RIGHTCTRL,
            state: PressState::Pressed,
        });
        assert!(state.modifiers().ctrl);
        assert!(!state.modifiers().alt);
        state.apply(CompositorInputEvent::Key {
            code: KEY_LEFTSHIFT,
            state: PressState::Released,
        });
        assert!(!state.modifiers().shift);
        assert!(state.modifiers().ctrl);
        // Repetir tecla pressionada não duplica nem quebra.
        state.apply(CompositorInputEvent::Key {
            code: KEY_RIGHTCTRL,
            state: PressState::Pressed,
        });
        assert_eq!(state.pressed_keys(), vec![KEY_RIGHTCTRL]);
    }

    #[test]
    fn pointer_clamps_to_bounds() {
        let mut state = InputState::new((800, 600));
        state.apply(CompositorInputEvent::PointerMotion { x: 799.0, y: 599.0 });
        assert_eq!(state.pointer(), (799.0, 599.0));
        state.apply(CompositorInputEvent::PointerMotion {
            x: 5000.0,
            y: -10.0,
        });
        assert_eq!(state.pointer(), (799.0, 0.0));
        state.set_bounds((400, 300));
        assert_eq!(state.pointer(), (399.0, 0.0));
    }

    #[test]
    fn exit_shortcut_needs_modifiers() {
        let none = Modifiers::default();
        assert!(!is_exit_shortcut(KEY_Q, none));
        assert!(!is_exit_shortcut(KEY_BACKSPACE, none));
        let logo = Modifiers { logo: true, ..none };
        assert!(is_exit_shortcut(KEY_Q, logo));
        assert!(!is_exit_shortcut(KEY_BACKSPACE, logo));
        let ctrl = Modifiers { ctrl: true, ..none };
        assert!(!is_exit_shortcut(KEY_BACKSPACE, ctrl));
        let ctrl_alt = Modifiers {
            ctrl: true,
            alt: true,
            ..none
        };
        assert!(is_exit_shortcut(KEY_BACKSPACE, ctrl_alt));
        assert!(!is_exit_shortcut(KEY_Q, ctrl_alt));
    }

    #[test]
    fn buttons_and_axis() {
        let mut state = InputState::default();
        state.apply(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Pressed,
        });
        assert!(state.is_button_pressed(BTN_LEFT));
        state.apply(CompositorInputEvent::PointerAxis {
            horizontal: 0.0,
            vertical: -3.0,
        });
        assert!(state.is_button_pressed(BTN_LEFT));
        state.apply(CompositorInputEvent::PointerButton {
            button: BTN_LEFT,
            state: PressState::Released,
        });
        assert!(!state.is_button_pressed(BTN_LEFT));
    }
}
