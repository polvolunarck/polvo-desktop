//! Shell do Polvo Desktop — FASE 4.
//!
//! Painel superior, dock, overview, grade de aplicativos, busca global
//! e configurações rápidas — sobre a trait `Renderer` (o shell não
//! conhece o backend), o cliente Wayland da Fase 2 e o texto da Fase 3.
//! A lógica (modelos + cenas) é testável sem sessão; a apresentação
//! real (layer-shell + GLES/software) só acontece numa sessão Wayland
//! com Niri — ver `docs/STATUS.md` e `docs/decisions/0008-shell-fase4.md`.

pub mod clock;
pub mod date_menu;
pub mod dock;
pub mod grid;
pub mod icons;
pub mod keys;
pub mod lock_ui;
pub mod metrics;
pub mod overview;
pub mod panel;
pub mod quick_settings;
pub mod runner;
pub mod search;
pub mod settings_ui;
pub mod shell;
pub mod shell_run;
pub mod theme;
pub mod util;
pub mod widgets;

pub use shell::{OverlayKind, Shell};
pub use shell_run::run;

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_core::Error;

    #[test]
    fn shell_refuses_without_wayland() {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("XDG_SESSION_TYPE");
        std::env::remove_var("DISPLAY");
        let err = run().unwrap_err();
        assert!(matches!(err, Error::Wayland(_)));
    }
}
