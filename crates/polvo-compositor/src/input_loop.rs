//! libinput dentro do loop de eventos.
//!
//! Fase 11 (ADR 0020): o backend libinput da Fase 10 vira fonte
//! do calloop — os eventos (teclado, ponteiro, botão, eixo)
//! fluem para o compositor e são traduzidos para os eventos
//! internos modelados na Fase 10 (`CompositorInputEvent`).
//!
//! A tradução é pura e genérica sobre o backend (`InputBackend`):
//! os testes usam um backend falso (`FakeBackend`, só em teste)
//! que prova cada mapeamento sem dispositivo real. O que NÃO é
//! provado aqui: nenhum evento libinput real (sem dispositivo
//! de entrada neste host) — a fonte real é inserida no loop e
//! despachada sem dispositivos (ver o teste de integração em
//! `local_session.rs`), o que prova a ligação, não a entrada.
//!
//! Eventos sem equivalente no modelo interno (gestos, toque,
//! tablet, switch, conexão/remoção de dispositivo) são
//! ignorados — não inventados. O movimento relativo soma na
//! posição atual do ponteiro; o absoluto é transformado para
//! o tamanho da saída focada.

use calloop::{LoopHandle, RegistrationToken};
use polvo_core::{Error, Result};
use smithay::backend::input::{
    AbsolutePositionEvent, Axis, ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
    PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
};
use smithay::backend::libinput::LibinputInputBackend;
use smithay::utils::{Logical, Size};

#[cfg(test)]
use crate::input::BTN_LEFT;
use crate::input::{CompositorInputEvent, PressState};

/// Traduz um evento do backend de entrada para eventos internos
/// do compositor.
///
/// - `pointer`: a posição atual do ponteiro no modelo (o
///   movimento relativo soma nela; o clamp é do `InputState`).
/// - `output_size`: o tamanho da saída focada, em px lógicos
///   (o movimento absoluto é transformado para ele).
pub fn translate_input_event<B: InputBackend>(
    event: InputEvent<B>,
    pointer: (f64, f64),
    output_size: (u32, u32),
) -> Vec<CompositorInputEvent> {
    match event {
        InputEvent::Keyboard { event } => vec![CompositorInputEvent::Key {
            // O `key_code()` do Smithay JÁ é o keycode xkb
            // (evdev + 8 — o backend libinput soma 8 ao evdev
            // em `KeyboardKeyEvent::key_code`; ver
            // `smithay::backend::libinput`). O modelo trabalha
            // com evdev puro (ver `input::KEY_LEFTCTRL` etc.),
            // então volta 8 aqui, na borda. O `send_key`
            // soma 8 de novo ao montar o `Keycode` do Smithay
            // — sem esta volta, a tecla chegava ao cliente
            // com +8 (Ciclo 1 da Fase 15: 'c' virava RSHIFT,
            // Enter virava J, e o foot não executava nada
            // digitado, embora o log mostrasse `foco=true`).
            code: {
                let xkb: u32 = event.key_code().into();
                xkb.saturating_sub(8)
            },
            state: match event.state() {
                KeyState::Pressed => PressState::Pressed,
                KeyState::Released => PressState::Released,
            },
        }],
        InputEvent::PointerMotion { event } => vec![CompositorInputEvent::PointerMotion {
            x: pointer.0 + event.delta_x(),
            y: pointer.1 + event.delta_y(),
        }],
        InputEvent::PointerMotionAbsolute { event } => {
            let size: Size<i32, Logical> = Size::from((output_size.0 as i32, output_size.1 as i32));
            let pos = event.position_transformed(size);
            vec![CompositorInputEvent::PointerMotion { x: pos.x, y: pos.y }]
        }
        InputEvent::PointerButton { event } => vec![CompositorInputEvent::PointerButton {
            button: event.button_code(),
            state: match event.state() {
                ButtonState::Pressed => PressState::Pressed,
                ButtonState::Released => PressState::Released,
            },
        }],
        InputEvent::PointerAxis { event } => {
            // Roda: passos de 120 (v120) viram linhas lógicas;
            // sem v120, usa o deslocamento contínuo em px.
            let horizontal = event
                .amount_v120(Axis::Horizontal)
                .map(|v| v / 120.0)
                .or_else(|| event.amount(Axis::Horizontal))
                .unwrap_or(0.0);
            let vertical = event
                .amount_v120(Axis::Vertical)
                .map(|v| v / 120.0)
                .or_else(|| event.amount(Axis::Vertical))
                .unwrap_or(0.0);
            vec![CompositorInputEvent::PointerAxis {
                horizontal,
                vertical,
            }]
        }
        // Sem equivalente no modelo interno: ignorado (não
        // inventado). Ver o cabeçalho do módulo.
        _ => Vec::new(),
    }
}

/// Insere o backend libinput no loop: cada evento do backend
/// chega no `on_event`, com acesso ao dado do loop (que traduz
/// e aplica — ex.: a sessão local lê a posição do ponteiro do
/// servidor e aplica cada evento traduzido ao modelo).
pub fn insert_libinput_source<D, F>(
    handle: &LoopHandle<'_, D>,
    backend: LibinputInputBackend,
    mut on_event: F,
) -> Result<RegistrationToken>
where
    D: 'static,
    F: FnMut(InputEvent<LibinputInputBackend>, &mut D) + 'static,
{
    handle
        .insert_source(backend, move |event, _, data| {
            on_event(event, data);
        })
        .map_err(|e| Error::Compositor(format!("fonte libinput: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::input::{
        AxisRelativeDirection, AxisSource, Device as InputDevice, DeviceCapability, Event, Keycode,
        PointerMotionAbsoluteEvent, UnusedEvent,
    };
    use std::path::PathBuf;

    /// Dispositivo falso (só para a tradução de teste).
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct FakeDevice;

    impl InputDevice for FakeDevice {
        fn id(&self) -> String {
            "fake".to_string()
        }

        fn name(&self) -> String {
            "Fake Device".to_string()
        }

        fn has_capability(&self, capability: DeviceCapability) -> bool {
            matches!(
                capability,
                DeviceCapability::Keyboard | DeviceCapability::Pointer
            )
        }

        fn usb_id(&self) -> Option<(u32, u32)> {
            None
        }

        fn syspath(&self) -> Option<PathBuf> {
            None
        }
    }

    /// Backend falso: só os eventos traduzidos têm tipo real;
    /// o resto é `UnusedEvent` (o Smithay já implementa todos
    /// os traits para ele).
    #[derive(Debug)]
    struct FakeBackend;

    impl InputBackend for FakeBackend {
        type Device = FakeDevice;
        type KeyboardKeyEvent = FakeKeyEvent;
        type PointerAxisEvent = FakeAxisEvent;
        type PointerButtonEvent = FakeButtonEvent;
        type PointerMotionEvent = FakeMotionEvent;
        type PointerMotionAbsoluteEvent = FakeAbsoluteEvent;
        type GestureSwipeBeginEvent = UnusedEvent;
        type GestureSwipeUpdateEvent = UnusedEvent;
        type GestureSwipeEndEvent = UnusedEvent;
        type GesturePinchBeginEvent = UnusedEvent;
        type GesturePinchUpdateEvent = UnusedEvent;
        type GesturePinchEndEvent = UnusedEvent;
        type GestureHoldBeginEvent = UnusedEvent;
        type GestureHoldEndEvent = UnusedEvent;
        type TouchDownEvent = UnusedEvent;
        type TouchUpEvent = UnusedEvent;
        type TouchMotionEvent = UnusedEvent;
        type TouchCancelEvent = UnusedEvent;
        type TouchFrameEvent = UnusedEvent;
        type TabletToolAxisEvent = UnusedEvent;
        type TabletToolProximityEvent = UnusedEvent;
        type TabletToolTipEvent = UnusedEvent;
        type TabletToolButtonEvent = UnusedEvent;
        type SwitchToggleEvent = UnusedEvent;
        type SpecialEvent = ();
    }

    /// Evento falso com os campos que a tradução lê.
    #[derive(Debug, Clone, Copy)]
    struct FakeEvent {
        code: u32,
        pressed: bool,
        dx: f64,
        dy: f64,
        x: f64,
        y: f64,
        amount: f64,
        amount_v120: Option<f64>,
    }

    impl Default for FakeEvent {
        fn default() -> Self {
            Self {
                code: 0,
                pressed: false,
                dx: 0.0,
                dy: 0.0,
                x: 0.0,
                y: 0.0,
                amount: 0.0,
                amount_v120: None,
            }
        }
    }

    type FakeKeyEvent = FakeEvent;
    type FakeMotionEvent = FakeEvent;
    type FakeAbsoluteEvent = FakeEvent;
    type FakeButtonEvent = FakeEvent;
    type FakeAxisEvent = FakeEvent;

    impl Event<FakeBackend> for FakeEvent {
        fn time(&self) -> u64 {
            0
        }

        fn device(&self) -> FakeDevice {
            FakeDevice
        }
    }

    impl KeyboardKeyEvent<FakeBackend> for FakeEvent {
        fn key_code(&self) -> Keycode {
            // Fiel ao backend libinput real do Smithay, que
            // soma 8 ao evdev (`key_code` = keycode xkb).
            // O mock antigo devolvia o evdev cru e escondia
            // o bug do offset duplo (Ciclo 1 da Fase 15).
            Keycode::new(self.code + 8)
        }

        fn state(&self) -> KeyState {
            if self.pressed {
                KeyState::Pressed
            } else {
                KeyState::Released
            }
        }

        fn count(&self) -> u32 {
            1
        }
    }

    impl PointerMotionEvent<FakeBackend> for FakeEvent {
        fn delta_x(&self) -> f64 {
            self.dx
        }

        fn delta_y(&self) -> f64 {
            self.dy
        }

        fn delta_x_unaccel(&self) -> f64 {
            self.dx
        }

        fn delta_y_unaccel(&self) -> f64 {
            self.dy
        }
    }

    impl smithay::backend::input::AbsolutePositionEvent<FakeBackend> for FakeEvent {
        fn x(&self) -> f64 {
            self.x
        }

        fn y(&self) -> f64 {
            self.y
        }

        fn x_transformed(&self, width: i32) -> f64 {
            self.x * width as f64
        }

        fn y_transformed(&self, height: i32) -> f64 {
            self.y * height as f64
        }
    }

    impl PointerMotionAbsoluteEvent<FakeBackend> for FakeEvent {}

    impl PointerButtonEvent<FakeBackend> for FakeEvent {
        fn button_code(&self) -> u32 {
            self.code
        }

        fn state(&self) -> ButtonState {
            if self.pressed {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            }
        }
    }

    impl PointerAxisEvent<FakeBackend> for FakeEvent {
        fn amount(&self, _axis: Axis) -> Option<f64> {
            Some(self.amount)
        }

        fn amount_v120(&self, _axis: Axis) -> Option<f64> {
            self.amount_v120
        }

        fn source(&self) -> AxisSource {
            AxisSource::Wheel
        }

        fn relative_direction(&self, _axis: Axis) -> AxisRelativeDirection {
            AxisRelativeDirection::Identical
        }
    }

    /// Tecla de teste: `code` é o evdev puro (o `key_code()`
    /// do mock soma 8, como o backend libinput real — ver o
    /// `impl KeyboardKeyEvent` acima).
    fn key(code: u32, pressed: bool) -> InputEvent<FakeBackend> {
        InputEvent::Keyboard {
            event: FakeEvent {
                code,
                pressed,
                ..FakeEvent::default()
            },
        }
    }

    #[test]
    fn keyboard_keycode_and_state_translate() {
        // O mock soma 8 ao evdev (como o backend libinput
        // real) e o `translate` tira 8 — o modelo recebe o
        // evdev puro. Sem a normalização, o `send_key`
        // somaria 8 de novo e o cliente receberia evdev+8
        // (regressão do Ciclo 1 da Fase 15).
        let events = translate_input_event(key(30, true), (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::Key {
                code: 30,
                state: PressState::Pressed
            }]
        );
        let events = translate_input_event(key(30, false), (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::Key {
                code: 30,
                state: PressState::Released
            }]
        );
        // Modificador (Ctrl esquerdo, evdev 29) passa pelo
        // mesmo caminho — o `InputState` decide o modificador.
        let events = translate_input_event(key(29, true), (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events[0],
            CompositorInputEvent::Key {
                code: 29,
                state: PressState::Pressed
            }
        );
    }

    #[test]
    fn relative_motion_adds_to_current_pointer() {
        let event: InputEvent<FakeBackend> = InputEvent::PointerMotion {
            event: FakeEvent {
                dx: 10.0,
                dy: -5.0,
                ..FakeEvent::default()
            },
        };
        let events = translate_input_event(event, (100.0, 200.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::PointerMotion { x: 110.0, y: 195.0 }]
        );
    }

    #[test]
    fn absolute_motion_transforms_to_output_size() {
        let event: InputEvent<FakeBackend> = InputEvent::PointerMotionAbsolute {
            event: FakeEvent {
                x: 0.5,
                y: 0.25,
                ..FakeEvent::default()
            },
        };
        let events = translate_input_event(event, (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::PointerMotion { x: 960.0, y: 270.0 }]
        );
    }

    #[test]
    fn button_and_axis_translate() {
        let event: InputEvent<FakeBackend> = InputEvent::PointerButton {
            event: FakeEvent {
                // Código evdev real do botão esquerdo — o que o
                // libinput entrega (ADR 0042).
                code: BTN_LEFT,
                pressed: true,
                ..FakeEvent::default()
            },
        };
        let events = translate_input_event(event, (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::PointerButton {
                button: BTN_LEFT,
                state: PressState::Pressed
            }]
        );
        // Roda com v120: 120 vira 1 linha; sem v120, o valor
        // contínuo passa direto.
        let event: InputEvent<FakeBackend> = InputEvent::PointerAxis {
            event: FakeEvent {
                amount: 3.0,
                amount_v120: Some(240.0),
                ..FakeEvent::default()
            },
        };
        let events = translate_input_event(event, (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::PointerAxis {
                horizontal: 2.0,
                vertical: 2.0
            }]
        );
        let event: InputEvent<FakeBackend> = InputEvent::PointerAxis {
            event: FakeEvent {
                amount: 1.5,
                amount_v120: None,
                ..FakeEvent::default()
            },
        };
        let events = translate_input_event(event, (0.0, 0.0), (1920, 1080));
        assert_eq!(
            events,
            vec![CompositorInputEvent::PointerAxis {
                horizontal: 1.5,
                vertical: 1.5
            }]
        );
    }

    #[test]
    fn unmapped_events_are_ignored_not_invented() {
        let event: InputEvent<FakeBackend> = InputEvent::DeviceAdded { device: FakeDevice };
        assert!(translate_input_event(event, (0.0, 0.0), (1920, 1080)).is_empty());
        // `UnusedEvent` é um enum vazio (não instanciável), então
        // o segundo caso usa o evento especial do backend (unit).
        let event: InputEvent<FakeBackend> = InputEvent::Special(());
        assert!(translate_input_event(event, (0.0, 0.0), (1920, 1080)).is_empty());
    }

    #[test]
    fn translated_events_apply_to_the_model() {
        let mut state = crate::input::InputState::new((1920, 1080));
        for event in translate_input_event(key(29, true), (0.0, 0.0), (1920, 1080)) {
            state.apply(event);
        }
        assert!(state.modifiers().ctrl);
        for event in translate_input_event::<FakeBackend>(
            InputEvent::PointerMotion {
                event: FakeEvent {
                    dx: 50.0,
                    dy: 25.0,
                    ..FakeEvent::default()
                },
            },
            state.pointer(),
            (1920, 1080),
        ) {
            state.apply(event);
        }
        assert_eq!(state.pointer(), (50.0, 25.0));
    }
}
