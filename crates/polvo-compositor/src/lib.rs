//! Compositor próprio do Polvo Desktop (Smithay) — Fases 10–11.
//!
//! Preparação da 2ª geração (ver ADR 0018): modelo de estado puro
//! (outputs, janelas, workspaces, entrada, superfícies, sessão),
//! backend Smithay mínimo (DRM/KMS, GBM, EGL, libinput, libseat e
//! udev) e o adaptador `LocalWindowManager`, que permite ao
//! `polvo-shell` rodar sobre o compositor próprio sem reescrever
//! a lógica do shell (ADR 0019).
//!
//! Fase 11 (ADR 0020): loop de eventos com calloop
//! (`event_loop`), display Wayland servidor com xdg-shell e
//! layer-shell (`server`), `DrmCompositor` por saída
//! (`drm_output`), libinput dentro do loop (`input_loop`),
//! XWayland (`xwayland`) e a sessão local (`local_session`).
//!
//! A 1ª geração (shell sobre Niri) continua sendo o caminho
//! funcional e padrão. Sem GPU, sessão ou Niri neste host, nenhum
//! quadro do compositor próprio pode ser provado aqui — o limite
//! honesto está em `docs/STATUS.md`.

pub mod animation;
pub mod autostart;
pub mod backend;
pub mod compositor;
pub mod decoration;
pub mod dmabuf;
pub mod drm_output;
pub mod event_loop;
pub mod frame_stats;
pub mod grab;
pub mod input;
pub mod input_loop;
pub mod ipc_server;
pub mod layout;
pub mod local_session;
pub mod lock;
pub mod output;
pub mod pam;
pub mod protocols;
pub mod server;
pub mod session;
pub mod shortcuts;
pub mod surface;
#[cfg(test)]
mod test_client;
pub mod visual;
pub mod vt;
pub mod window;
pub mod window_ops;
pub mod workspace;
pub mod x11_grab;
pub mod xwayland;

pub use animation::{Animations, FrameVisual, GhostItem};
pub use backend::{probe_all, probe_drm, ProbeReport, ProbeStatus};
pub use compositor::{Compositor, LocalWindowManager, WorkspaceSwitch};
pub use drm_output::{FrameState, OutputCompositor, OutputCompositorState};
pub use event_loop::CompositorLoop;
pub use frame_stats::{stats_path, FrameStats};
pub use input::{
    CompositorInputEvent, InputState, Modifiers, PressState, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT,
};
pub use input_loop::{insert_libinput_source, translate_input_event};
pub use local_session::LocalSession;
pub use output::{OutputMode, OutputSet, OutputState, Transform};
pub use server::{ServerClientData, ServerState};
pub use session::{seat_from_env, CompositorSession};
pub use shortcuts::{ShortcutAction, ShortcutMap};
pub use surface::{Layer, SurfaceRegistry, SurfaceRole, SurfaceState};
pub use vt::{VtHandle, VtMode};
pub use window::{CompositorWindow, Placement, WindowManagerState};
pub use window_ops::KeyOutcome;
pub use workspace::{Workspace, WorkspaceSet};
pub use x11_grab::{move_geometry, resize_geometry, X11MoveResizeGrab};
pub use xwayland::{
    build_command, find_xwayland_binary, pick_display, XWaylandIntegration, XWaylandState,
};
