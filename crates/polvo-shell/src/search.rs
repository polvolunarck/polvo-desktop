//! Busca global: apps instalados + configurações e ações do sistema.
//!
//! Apps vêm do `SearchIndex` (real). Ações do sistema são uma lista
//! estática com estado honesto: as que ainda não existem (Fase 5/6)
//! aparecem marcadas como pendentes e **não executam nada** ao
//! serem escolhidas — só log. A única ação disponível nesta fase é
//! "Sobre o Polvo Desktop" (overlay real com nome/versão).

use polvo_apps::search::{normalize, SearchIndex};
use polvo_apps::{Catalog, DesktopEntry};

/// Uma ação do sistema na busca global.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemAction {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    /// `false` = ainda não existe (Fase 5/6); aparece marcada.
    pub available: bool,
    /// Nota da fase quando indisponível.
    pub pending_note: Option<&'static str>,
}

/// Ações do sistema conhecidas pelo shell.
pub fn system_actions() -> Vec<SystemAction> {
    vec![
        SystemAction {
            id: "settings",
            title: "Abrir configurações",
            subtitle: "Configurações do sistema",
            available: false,
            pending_note: Some("Fase 6 — polvo-settings"),
        },
        SystemAction {
            id: "lock",
            title: "Bloquear tela",
            subtitle: "Bloqueia a sessão",
            available: false,
            pending_note: Some("Fase 6 — bloqueio de tela"),
        },
        SystemAction {
            id: "poweroff",
            title: "Desligar",
            subtitle: "Desliga o computador",
            available: false,
            pending_note: Some("Fase 6 — logind"),
        },
        SystemAction {
            id: "reboot",
            title: "Reiniciar",
            subtitle: "Reinicia o computador",
            available: false,
            pending_note: Some("Fase 6 — logind"),
        },
        SystemAction {
            id: "about",
            title: "Sobre o Polvo Desktop",
            subtitle: "Versão e informações",
            available: true,
            pending_note: None,
        },
    ]
}

/// Um resultado da busca global.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalResult {
    App(Box<DesktopEntry>),
    Action(SystemAction),
}

impl GlobalResult {
    pub fn title(&self) -> String {
        match self {
            GlobalResult::App(e) => e.name.clone(),
            GlobalResult::Action(a) => a.title.to_string(),
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            GlobalResult::App(e) => e
                .generic_name
                .clone()
                .unwrap_or_else(|| "Aplicativo".to_string()),
            GlobalResult::Action(a) => {
                if let Some(note) = a.pending_note {
                    format!("{} — {note}", a.subtitle)
                } else {
                    a.subtitle.to_string()
                }
            }
        }
    }

    pub fn is_available(&self) -> bool {
        match self {
            GlobalResult::App(_) => true,
            GlobalResult::Action(a) => a.available,
        }
    }
}

/// Busca global: apps (por pontuação) e depois ações do sistema
/// que casam com a consulta. Consulta vazia = todos os apps +
/// todas as ações.
pub fn global_search(catalog: &Catalog, query: &str, limit: usize) -> Vec<GlobalResult> {
    let index = SearchIndex::new(catalog);
    let mut out: Vec<GlobalResult> = index
        .search(query, limit)
        .into_iter()
        .map(|h| GlobalResult::App(Box::new(h.entry.clone())))
        .collect();
    let q = normalize(query.trim());
    for action in system_actions() {
        let hay = normalize(&format!("{} {}", action.title, action.subtitle));
        if q.is_empty() || hay.contains(&q) {
            out.push(GlobalResult::Action(action));
        }
    }
    if limit > 0 {
        out.truncate(limit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_returns_apps_then_actions() {
        let cat = Catalog::scan();
        let results = global_search(&cat, "libreoffice", 10);
        assert!(!results.is_empty());
        assert!(matches!(results[0], GlobalResult::App(_)));
    }

    #[test]
    fn empty_query_includes_actions() {
        let cat = Catalog::scan();
        let results = global_search(&cat, "", 0);
        assert!(results
            .iter()
            .any(|r| matches!(r, GlobalResult::Action(a) if a.id == "about")));
        assert!(results.iter().any(|r| matches!(r, GlobalResult::App(_))));
    }

    #[test]
    fn pending_actions_are_marked_unavailable() {
        let actions = system_actions();
        let settings = actions.iter().find(|a| a.id == "settings").unwrap();
        assert!(!settings.available);
        assert!(settings.pending_note.is_some());
        let about = actions.iter().find(|a| a.id == "about").unwrap();
        assert!(about.available);
        let results = global_search(&Catalog::scan(), "configurações", 10);
        let found = results
            .iter()
            .find(|r| matches!(r, GlobalResult::Action(a) if a.id == "settings"))
            .unwrap();
        assert!(!found.is_available());
        assert!(found.subtitle().contains("Fase 6"));
    }

    #[test]
    fn limit_is_respected() {
        let cat = Catalog::scan();
        let results = global_search(&cat, "", 3);
        assert_eq!(results.len(), 3);
    }
}
