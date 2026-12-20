//! Janelas toplevel do compositor próprio — máquina de estado pura.
//!
//! Fase 10 (ADR 0018): sem Smithay, sem E/S. O estado aqui é o que
//! o `LocalWindowManager` (ver `compositor.rs`) expõe ao shell via
//! o trait `polvo_ipc::WindowManager`, convertido para os tipos do
//! `polvo-ipc`.

/// Uma janela toplevel gerenciada pelo compositor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositorWindow {
    /// Id único enquanto a janela está aberta.
    pub id: u64,
    /// Application ID (`app_id` do xdg-shell), se definido.
    pub app_id: Option<String>,
    /// Título, se definido.
    pub title: Option<String>,
    /// Workspace onde a janela está.
    pub workspace_id: u64,
    /// Flutuante (senão, está no tiling).
    pub floating: bool,
    /// É a janela focada?
    pub focused: bool,
    /// Geometria (x, y, largura, altura) em px lógicos, na saída
    /// do workspace. Fase 12: o layout inicial é tela cheia
    /// (0, 0, saída) — o tiling de verdade é fase futura; o
    /// XWayland (`configure_request`/`configure_notify`) e o
    /// mover/redimensionar atualizam este campo de verdade.
    pub geometry: (i32, i32, i32, i32),
}

/// Estado das janelas: no máximo uma focada por vez.
#[derive(Debug, Default)]
pub struct WindowManagerState {
    windows: std::collections::BTreeMap<u64, CompositorWindow>,
    next_id: u64,
    focused: Option<u64>,
}

impl WindowManagerState {
    /// Estado vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Abre uma janela num workspace e a foca. Devolve o id.
    pub fn open(
        &mut self,
        app_id: Option<String>,
        title: Option<String>,
        workspace_id: u64,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        if let Some(old) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
            old.focused = false;
        }
        self.windows.insert(
            id,
            CompositorWindow {
                id,
                app_id,
                title,
                workspace_id,
                floating: false,
                focused: true,
                // Geometria inicial vazia: o `Compositor` a preenche
                // com o tamanho da saída (ver `open_window`); sem
                // saída conhecida, fica (0, 0, 0, 0) até o primeiro
                // `set_geometry` (XWayland/configure).
                geometry: (0, 0, 0, 0),
            },
        );
        self.focused = Some(id);
        id
    }

    /// Fecha uma janela. `false` se não existia. Se era a focada,
    /// o foco passa para a janela de menor id no mesmo workspace
    /// (ou some, se não houver nenhuma).
    pub fn close(&mut self, id: u64) -> bool {
        let Some(window) = self.windows.remove(&id) else {
            return false;
        };
        if self.focused == Some(id) {
            self.focused = self
                .windows
                .values()
                .filter(|w| w.workspace_id == window.workspace_id)
                .map(|w| w.id)
                .min();
            if let Some(next) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
                next.focused = true;
            }
        }
        true
    }

    /// Foca uma janela. `false` se não existe (o foco não muda).
    pub fn focus(&mut self, id: u64) -> bool {
        if !self.windows.contains_key(&id) {
            return false;
        }
        if let Some(old) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
            old.focused = false;
        }
        if let Some(window) = self.windows.get_mut(&id) {
            window.focused = true;
        }
        self.focused = Some(id);
        true
    }

    /// Move uma janela para outro workspace. `false` se não existe.
    pub fn move_to_workspace(&mut self, id: u64, workspace_id: u64) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                window.workspace_id = workspace_id;
                true
            }
            None => false,
        }
    }

    /// Atualiza app_id e título de uma janela (o cliente xdg
    /// define ambos depois de criar o toplevel). `false` se não
    /// existe. Fase 11: o servidor chama isto quando o cliente
    /// muda `app_id`/`title`.
    pub fn rename(&mut self, id: u64, app_id: Option<String>, title: Option<String>) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                window.app_id = app_id;
                window.title = title;
                true
            }
            None => false,
        }
    }

    /// Alterna o modo flutuante de uma janela. `false` se não existe.
    pub fn set_floating(&mut self, id: u64, floating: bool) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                window.floating = floating;
                true
            }
            None => false,
        }
    }

    /// Define a geometria de uma janela (x, y, largura, altura,
    /// px lógicos). `false` se não existe. Fase 12: o XWayland
    /// (`configure_request`/`configure_notify`) e o grab de
    /// mover/redimensionar usam este método.
    pub fn set_geometry(&mut self, id: u64, geometry: (i32, i32, i32, i32)) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                window.geometry = geometry;
                true
            }
            None => false,
        }
    }

    /// Tira o foco de todas as janelas (nenhuma focada).
    pub fn defocus(&mut self) {
        if let Some(old) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
            old.focused = false;
        }
        self.focused = None;
    }

    /// Janela por id.
    pub fn get(&self, id: u64) -> Option<&CompositorWindow> {
        self.windows.get(&id)
    }

    /// A janela focada, se houver.
    pub fn focused(&self) -> Option<&CompositorWindow> {
        self.focused.and_then(|id| self.windows.get(&id))
    }

    /// Todas as janelas, por id.
    pub fn all(&self) -> Vec<&CompositorWindow> {
        self.windows.values().collect()
    }

    /// Janelas de um workspace, por id.
    pub fn windows_on(&self, workspace_id: u64) -> Vec<&CompositorWindow> {
        self.windows
            .values()
            .filter(|w| w.workspace_id == workspace_id)
            .collect()
    }

    /// Quantas janelas.
    pub fn len(&self) -> usize {
        self.windows.len()
    }

    /// Sem janelas?
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_focuses_and_close_refocuses_same_workspace() {
        let mut state = WindowManagerState::new();
        let a = state.open(Some("foot".to_string()), None, 1);
        let b = state.open(Some("firefox".to_string()), None, 1);
        let c = state.open(Some("thunar".to_string()), None, 2);
        assert_eq!(state.focused().unwrap().id, c);
        assert!(state.close(c));
        // O foco volta para o workspace 2 — vazio — então some;
        // fechar `c` não devia focar `a`/`b` (outro workspace).
        assert_eq!(state.focused(), None);
        assert!(state.focus(b));
        assert_eq!(state.focused().unwrap().id, b);
        assert!(state.close(b));
        assert_eq!(state.focused().unwrap().id, a);
        assert!(!state.close(999));
        assert!(!state.focus(999));
    }

    #[test]
    fn rename_updates_app_id_and_title() {
        let mut state = WindowManagerState::new();
        let a = state.open(None, None, 1);
        assert!(state.rename(a, Some("foot".to_string()), Some("Terminal".to_string())));
        assert_eq!(state.get(a).unwrap().app_id.as_deref(), Some("foot"));
        assert_eq!(state.get(a).unwrap().title.as_deref(), Some("Terminal"));
        assert!(!state.rename(999, None, None));
    }

    #[test]
    fn move_to_workspace_and_floating() {
        let mut state = WindowManagerState::new();
        let a = state.open(None, Some("Janela".to_string()), 1);
        assert!(state.move_to_workspace(a, 3));
        assert_eq!(state.get(a).unwrap().workspace_id, 3);
        assert!(state.windows_on(1).is_empty());
        assert_eq!(state.windows_on(3).len(), 1);
        assert!(state.set_floating(a, true));
        assert!(state.get(a).unwrap().floating);
        assert!(!state.move_to_workspace(999, 1));
        assert!(!state.set_floating(999, true));
    }

    #[test]
    fn geometry_defaults_empty_and_updates() {
        let mut state = WindowManagerState::new();
        let a = state.open(None, Some("Janela".to_string()), 1);
        assert_eq!(state.get(a).unwrap().geometry, (0, 0, 0, 0));
        assert!(state.set_geometry(a, (10, 20, 800, 600)));
        assert_eq!(state.get(a).unwrap().geometry, (10, 20, 800, 600));
        assert!(!state.set_geometry(999, (0, 0, 1, 1)));
    }

    #[test]
    fn defocus_clears_focus() {
        let mut state = WindowManagerState::new();
        let a = state.open(None, None, 1);
        assert!(state.get(a).unwrap().focused);
        state.defocus();
        assert_eq!(state.focused(), None);
        assert!(!state.get(a).unwrap().focused);
    }
}
