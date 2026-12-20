//! Workspaces do compositor próprio — política documentada e testável.
//!
//! Fase 10 (ADR 0018). A política é a do Niri, que o Polvo OS já
//! usa na 1ª geração:
//!
//! - Workspaces são dinâmicos e vivem numa saída: cada saída tem
//!   pelo menos um workspace; workspace novo é criado quando uma
//!   janela é movida para um índice/nome sem workspace, ou quando
//!   o usuário pede.
//! - O workspace ativo de cada saída é o que está visível nela;
//!   só um workspace é o focado em todo o compositor.
//! - Workspaces vazios são podados quando deixam de ser o ativo
//!   da saída — exceto um vazio por saída, para o usuário sempre
//!   ter para onde ir. Workspace com janelas nunca é podado.
//! - O índice (`idx`) é a posição 1-based do workspace na saída;
//!   o id é estável mesmo se o workspace mudar de saída.

/// Um workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// Id único e estável.
    pub id: u64,
    /// Nome opcional (`"web"`, ...).
    pub name: Option<String>,
    /// Nome da saída onde está.
    pub output: String,
    /// Id da janela ativa do workspace, se houver.
    pub active_window_id: Option<u64>,
}

/// Conjunto de workspaces do compositor.
#[derive(Debug, Default)]
pub struct WorkspaceSet {
    workspaces: std::collections::BTreeMap<u64, Workspace>,
    /// Saída → workspace ativo nela.
    active: std::collections::HashMap<String, u64>,
    /// Workspace focado (só um no compositor).
    focused: Option<u64>,
    next_id: u64,
}

impl WorkspaceSet {
    /// Conjunto vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Garante que a saída tem pelo menos um workspace; devolve o
    /// ativo dela (cria o primeiro se não houver nenhum).
    pub fn ensure_output(&mut self, output: &str) -> u64 {
        if let Some(&id) = self.active.get(output) {
            return id;
        }
        let id = self.create(output, None);
        self.active.insert(output.to_string(), id);
        self.focused = Some(id);
        id
    }

    /// Cria um workspace numa saída. Não ativa nem foca.
    pub fn create(&mut self, output: &str, name: Option<String>) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.workspaces.insert(
            id,
            Workspace {
                id,
                name,
                output: output.to_string(),
                active_window_id: None,
            },
        );
        id
    }

    /// Cria ou devolve o workspace com este nome numa saída.
    pub fn by_name_or_create(&mut self, output: &str, name: &str) -> u64 {
        if let Some(ws) = self
            .workspaces
            .values()
            .find(|w| w.output == output && w.name.as_deref() == Some(name))
        {
            return ws.id;
        }
        self.create(output, Some(name.to_string()))
    }

    /// Ativa e foca um workspace. `false` se não existe.
    pub fn activate(&mut self, id: u64) -> bool {
        let Some(ws) = self.workspaces.get(&id) else {
            return false;
        };
        let output = ws.output.clone();
        self.active.insert(output, id);
        self.focused = Some(id);
        true
    }

    /// O workspace focado.
    pub fn focused(&self) -> Option<&Workspace> {
        self.focused.and_then(|id| self.workspaces.get(&id))
    }

    /// O workspace ativo de uma saída.
    pub fn active_on(&self, output: &str) -> Option<&Workspace> {
        self.active
            .get(output)
            .and_then(|id| self.workspaces.get(id))
    }

    /// Workspace por id.
    pub fn get(&self, id: u64) -> Option<&Workspace> {
        self.workspaces.get(&id)
    }

    /// Workspaces de uma saída, por id.
    pub fn on_output(&self, output: &str) -> Vec<&Workspace> {
        self.workspaces
            .values()
            .filter(|w| w.output == output)
            .collect()
    }

    /// Todos os workspaces, por id.
    pub fn all(&self) -> Vec<&Workspace> {
        self.workspaces.values().collect()
    }

    /// Índice 1-based do workspace na sua saída (posição por id).
    /// `None` se o workspace não existe.
    pub fn index_on_output(&self, id: u64) -> Option<u8> {
        let ws = self.workspaces.get(&id)?;
        let position = self.on_output(&ws.output).iter().position(|w| w.id == id)?;
        Some((position + 1) as u8)
    }

    /// Workspace pelo índice 1-based numa saída. `None` se não há.
    pub fn by_index(&self, output: &str, index: u8) -> Option<&Workspace> {
        self.on_output(output)
            .into_iter()
            .nth(index.saturating_sub(1) as usize)
    }

    /// Define a janela ativa de um workspace. `false` se não existe.
    pub fn set_active_window(&mut self, id: u64, window_id: Option<u64>) -> bool {
        match self.workspaces.get_mut(&id) {
            Some(ws) => {
                ws.active_window_id = window_id;
                true
            }
            None => false,
        }
    }

    /// Poda workspaces vazios segundo a política: remove os vazios
    /// que não são o ativo da saída, mantendo sempre pelo menos um
    /// workspace por saída (mesmo vazio). `has_windows` diz se o
    /// workspace tem janelas. Devolve os ids removidos.
    pub fn prune_empty(&mut self, has_windows: impl Fn(u64) -> bool) -> Vec<u64> {
        let mut removed = Vec::new();
        let ids: Vec<u64> = self.workspaces.keys().copied().collect();
        for id in ids {
            let Some(ws) = self.workspaces.get(&id) else {
                continue;
            };
            let output = ws.output.clone();
            if has_windows(id) {
                continue;
            }
            if self.active.get(&output) == Some(&id) {
                continue;
            }
            // Manter pelo menos um por saída.
            let siblings = self.on_output(&output).len();
            if siblings <= 1 {
                continue;
            }
            self.workspaces.remove(&id);
            if self.focused == Some(id) {
                self.focused = self.active.get(&output).copied();
            }
            removed.push(id);
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_output_creates_one_and_activates() {
        let mut set = WorkspaceSet::new();
        let first = set.ensure_output("HDMI-A-1");
        assert_eq!(set.ensure_output("HDMI-A-1"), first);
        assert_eq!(set.focused().unwrap().id, first);
        assert_eq!(set.active_on("HDMI-A-1").unwrap().id, first);
        assert_eq!(set.index_on_output(first), Some(1));
    }

    #[test]
    fn activate_switches_focus_and_by_index() {
        let mut set = WorkspaceSet::new();
        let a = set.ensure_output("HDMI-A-1");
        let b = set.create("HDMI-A-1", Some("web".to_string()));
        assert!(set.activate(b));
        assert_eq!(set.focused().unwrap().id, b);
        assert_eq!(set.by_index("HDMI-A-1", 1).unwrap().id, a);
        assert_eq!(set.by_index("HDMI-A-1", 2).unwrap().id, b);
        assert_eq!(set.by_index("HDMI-A-1", 3), None);
        assert!(!set.activate(999));
        assert_eq!(set.by_name_or_create("HDMI-A-1", "web"), b);
        let c = set.by_name_or_create("HDMI-A-1", "chat");
        assert_ne!(c, b);
    }

    #[test]
    fn prune_keeps_one_empty_per_output_and_never_with_windows() {
        let mut set = WorkspaceSet::new();
        let a = set.ensure_output("HDMI-A-1");
        let b = set.create("HDMI-A-1", None);
        let c = set.create("HDMI-A-1", None);
        let d = set.ensure_output("eDP-1");
        // `b` tem janela; `a` é o ativo; `c` é vazio e podável.
        let removed = set.prune_empty(|id| id == b);
        assert_eq!(removed, vec![c]);
        assert!(set.get(c).is_none());
        // Agora só `a` (ativo) e `b` (com janela) restam: nada poda.
        assert!(set.prune_empty(|id| id == b).is_empty());
        // `d` é o único da eDP-1: nunca é podado, mesmo vazio.
        assert!(set.get(d).is_some());
        assert_eq!(set.get(a).unwrap().output, "HDMI-A-1");
    }
}
