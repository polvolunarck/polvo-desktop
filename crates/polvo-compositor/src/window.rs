//! Janelas toplevel do compositor próprio — máquina de estado pura.
//!
//! Fase 10 (ADR 0018): sem Smithay, sem E/S. O estado aqui é o que
//! o `LocalWindowManager` (ver `compositor.rs`) expõe ao shell via
//! o trait `polvo_ipc::WindowManager`, convertido para os tipos do
//! `polvo-ipc`.
//!
//! Layout flutuante estilo GNOME: cada janela tem um
//! `Placement` (flutuante, encaixada em meia tela,
//! maximizada, tela cheia), pode estar minimizada sem perder
//! o placement, e guarda a geometria flutuante anterior para
//! restaurar. A geometria de cada placement é calculada em
//! `layout.rs`; aqui só vive o estado.

/// Onde a janela está no layout flutuante.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Placement {
    /// Flutuante: geometria livre, movível/redimensionável.
    #[default]
    Floating,
    /// Encaixada na metade esquerda da área útil (snap).
    SnappedLeft,
    /// Encaixada na metade direita da área útil (snap).
    SnappedRight,
    /// Maximizada na área útil (saída menos o painel).
    Maximized,
    /// Tela cheia na saída inteira (sem painel).
    Fullscreen,
}

impl Placement {
    /// É um placement fixo (não flutuante)?
    pub fn is_fixed(self) -> bool {
        self != Placement::Floating
    }
}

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
    /// Flutuante (`placement == Placement::Floating` — campo
    /// mantido em sincronia para o `polvo-ipc`/shell).
    pub floating: bool,
    /// Placement no layout (flutuante/snap/maximizada/tela
    /// cheia).
    pub placement: Placement,
    /// Minimizada (some da tela e do foco; o placement e a
    /// geometria ficam para restaurar).
    pub minimized: bool,
    /// Geometria flutuante guardada ao sair do flutuante
    /// (snap/maximizar/tela cheia): é para onde o restaurar
    /// volta. `None` se nunca saiu do flutuante.
    pub restore_geometry: Option<(i32, i32, i32, i32)>,
    /// É a janela focada?
    pub focused: bool,
    /// Geometria (x, y, largura, altura) em px lógicos, na saída
    /// do workspace. A inicial é flutuante centralizada
    /// (`layout::initial_geometry`, preenchida pelo
    /// `Compositor::open_window`); mover/redimensionar, snap,
    /// maximizar e o XWayland atualizam este campo de verdade.
    pub geometry: (i32, i32, i32, i32),
}

/// Estado das janelas: no máximo uma focada por vez.
#[derive(Debug, Default)]
pub struct WindowManagerState {
    windows: std::collections::BTreeMap<u64, CompositorWindow>,
    next_id: u64,
    focused: Option<u64>,
    /// Janelas por uso recente (mais recente primeiro) — a
    /// ordem do Alt+Tab. Atualizada em abrir/focar; fechar
    /// remove. Minimizada continua na lista (o Alt+Tab a
    /// restaura, como no GNOME).
    mru: Vec<u64>,
    /// Ordem de empilhamento (fundo → topo): abrir ou focar
    /// uma janela a traz para a frente, como no GNOME.
    stacking: Vec<u64>,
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
                floating: true,
                placement: Placement::Floating,
                minimized: false,
                restore_geometry: None,
                focused: true,
                // Geometria inicial vazia: o `Compositor` a preenche
                // com a flutuante centralizada (ver `open_window`);
                // sem saída conhecida, fica (0, 0, 0, 0) até o
                // primeiro `set_geometry` (XWayland/configure).
                geometry: (0, 0, 0, 0),
            },
        );
        self.focused = Some(id);
        self.touch_mru(id);
        self.raise(id);
        id
    }

    /// Traz a janela para a frente do empilhamento.
    pub fn raise(&mut self, id: u64) {
        if self.windows.contains_key(&id) {
            self.stacking.retain(|w| *w != id);
            self.stacking.push(id);
        }
    }

    /// Posição da janela no empilhamento (0 = fundo). Janela
    /// desconhecida fica no fundo.
    pub fn stacking_index(&self, id: u64) -> usize {
        self.stacking.iter().position(|w| *w == id).unwrap_or(0)
    }

    /// Marca a janela como a mais recentemente usada.
    fn touch_mru(&mut self, id: u64) {
        self.mru.retain(|w| *w != id);
        self.mru.insert(0, id);
    }

    /// Janelas por uso recente (mais recente primeiro), só as
    /// que ainda existem.
    pub fn mru(&self) -> Vec<u64> {
        self.mru
            .iter()
            .copied()
            .filter(|id| self.windows.contains_key(id))
            .collect()
    }

    /// Fecha uma janela. `false` se não existia. Se era a focada,
    /// o foco passa para a janela mais recentemente usada do
    /// mesmo workspace que não esteja minimizada (ou some, se
    /// não houver nenhuma) — fechar a janela da frente devolve
    /// o foco a quem estava atrás dela, como no GNOME.
    pub fn close(&mut self, id: u64) -> bool {
        let Some(window) = self.windows.remove(&id) else {
            return false;
        };
        self.mru.retain(|w| *w != id);
        self.stacking.retain(|w| *w != id);
        if self.focused == Some(id) {
            self.focused = self.next_focusable(window.workspace_id, Some(id));
            if let Some(next) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
                next.focused = true;
            }
        }
        true
    }

    /// Próxima janela focável de um workspace: a mais
    /// recentemente usada, sem minimizadas e sem `exclude`.
    /// Sem histórico (janelas criadas fora do `open`), cai
    /// para o menor id — determinístico.
    pub fn next_focusable(&self, workspace_id: u64, exclude: Option<u64>) -> Option<u64> {
        let usable = |w: &CompositorWindow| {
            w.workspace_id == workspace_id && !w.minimized && Some(w.id) != exclude
        };
        self.mru
            .iter()
            .filter_map(|id| self.windows.get(id))
            .find(|w| usable(w))
            .map(|w| w.id)
            .or_else(|| {
                self.windows
                    .values()
                    .filter(|w| usable(w))
                    .map(|w| w.id)
                    .min()
            })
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
        self.touch_mru(id);
        self.raise(id);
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

    /// Alterna o modo flutuante de uma janela. `false` se não
    /// existe. `floating = true` volta ao placement flutuante;
    /// `false` só marca o campo (o placement fixo concreto é
    /// definido por `set_placement`).
    pub fn set_floating(&mut self, id: u64, floating: bool) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                window.floating = floating;
                if floating {
                    window.placement = Placement::Floating;
                }
                true
            }
            None => false,
        }
    }

    /// Define o placement de uma janela, guardando a
    /// geometria flutuante atual para restaurar quando ela
    /// sai do flutuante. Voltar ao flutuante NÃO mexe na
    /// geometria aqui — quem chama aplica a
    /// `restore_geometry` (ou a geometria do arrasto).
    /// `false` se não existe.
    pub fn set_placement(&mut self, id: u64, placement: Placement) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                if window.placement == Placement::Floating
                    && placement != Placement::Floating
                    && window.geometry.2 > 0
                    && window.geometry.3 > 0
                {
                    window.restore_geometry = Some(window.geometry);
                }
                window.placement = placement;
                window.floating = placement == Placement::Floating;
                true
            }
            None => false,
        }
    }

    /// Define a geometria guardada para restaurar (o fim de
    /// um arrasto com snap guarda a geometria do INÍCIO do
    /// arrasto, não a posição encostada na borda).
    pub fn set_restore_geometry(
        &mut self,
        id: u64,
        geometry: Option<(i32, i32, i32, i32)>,
    ) -> bool {
        match self.windows.get_mut(&id) {
            Some(window) => {
                window.restore_geometry = geometry;
                true
            }
            None => false,
        }
    }

    /// Minimiza ou restaura uma janela. Minimizar a focada
    /// passa o foco à próxima focável do workspace (mesma
    /// regra do fechar); restaurar não foca por si só (quem
    /// chama decide — Alt+Tab foca, clique no dock foca).
    /// `false` se não existe.
    pub fn set_minimized(&mut self, id: u64, minimized: bool) -> bool {
        let Some(window) = self.windows.get_mut(&id) else {
            return false;
        };
        window.minimized = minimized;
        if minimized && self.focused == Some(id) {
            window.focused = false;
            let workspace_id = window.workspace_id;
            self.focused = self.next_focusable(workspace_id, Some(id));
            if let Some(next) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
                next.focused = true;
            }
        }
        true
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

    #[test]
    fn placement_saves_restore_geometry_and_syncs_floating() {
        let mut state = WindowManagerState::new();
        let a = state.open(None, None, 1);
        assert!(state.get(a).unwrap().floating);
        assert_eq!(state.get(a).unwrap().placement, Placement::Floating);
        state.set_geometry(a, (100, 100, 800, 600));
        assert!(state.set_placement(a, Placement::Maximized));
        assert!(!state.get(a).unwrap().floating);
        assert_eq!(
            state.get(a).unwrap().restore_geometry,
            Some((100, 100, 800, 600))
        );
        // Snap a partir de maximizada não sobrescreve o restaurar.
        state.set_geometry(a, (0, 32, 1920, 1048));
        assert!(state.set_placement(a, Placement::SnappedLeft));
        assert_eq!(
            state.get(a).unwrap().restore_geometry,
            Some((100, 100, 800, 600))
        );
        assert!(state.set_placement(a, Placement::Floating));
        assert!(state.get(a).unwrap().floating);
        assert!(!state.set_placement(999, Placement::Maximized));
    }

    #[test]
    fn minimize_focused_moves_focus_and_close_uses_mru() {
        let mut state = WindowManagerState::new();
        let a = state.open(None, None, 1);
        let b = state.open(None, None, 1);
        let c = state.open(None, None, 1);
        // MRU: c, b, a. Focar `a` põe-na na frente.
        assert!(state.focus(a));
        assert_eq!(state.mru(), vec![a, c, b]);
        // Minimizar a focada: foco vai para a próxima da MRU.
        assert!(state.set_minimized(a, true));
        assert_eq!(state.focused().unwrap().id, c);
        assert!(state.get(a).unwrap().minimized);
        // Fechar a focada pula a minimizada e usa a MRU.
        assert!(state.close(c));
        assert_eq!(state.focused().unwrap().id, b);
        // Restaurar não rouba o foco por si só.
        assert!(state.set_minimized(a, false));
        assert_eq!(state.focused().unwrap().id, b);
        assert!(!state.set_minimized(999, true));
    }
}
