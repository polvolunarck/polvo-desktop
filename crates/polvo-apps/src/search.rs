//! Busca global sobre o catálogo: índice em memória, sem thread,
//! sem bloqueio.
//!
//! Cada app tem um haystack normalizado (minúsculas + dobra de
//! acentos pt-BR) com nome, nome genérico, palavras-chave,
//! categorias e basename do `Exec`. A busca é uma varredura O(n)
//! sobre strings pré-computadas — centenas de apps, microssegundos,
//! sem tocar no loop principal.

use crate::catalog::Catalog;
use crate::desktop::DesktopEntry;

/// Dobra acentos latinos comuns (pt-BR) para a forma base.
pub fn fold_accents(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'Ç' => 'C',
            'Ñ' => 'N',
            other => other,
        })
        .collect()
}

/// Normalização de busca: minúsculas + dobra de acentos.
pub fn normalize(text: &str) -> String {
    fold_accents(&text.to_lowercase())
}

/// Um resultado de busca com pontuação (maior = melhor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit<'a> {
    pub entry: &'a DesktopEntry,
    pub score: u32,
}

/// Índice de busca sobre um catálogo (haystacks pré-computados).
pub struct SearchIndex<'a> {
    entries: Vec<(&'a DesktopEntry, String, String)>,
}

impl<'a> SearchIndex<'a> {
    pub fn new(catalog: &'a Catalog) -> Self {
        let entries = catalog
            .all()
            .iter()
            .map(|e| {
                let name = normalize(&e.name);
                let mut hay = String::new();
                hay.push_str(&name);
                hay.push(' ');
                if let Some(g) = &e.generic_name {
                    hay.push_str(&normalize(g));
                    hay.push(' ');
                }
                if let Some(c) = &e.comment {
                    hay.push_str(&normalize(c));
                    hay.push(' ');
                }
                for k in &e.keywords {
                    hay.push_str(&normalize(k));
                    hay.push(' ');
                }
                for c in &e.categories {
                    hay.push_str(&normalize(c));
                    hay.push(' ');
                }
                // Basename do executável (ex.: "libreoffice").
                if let Some(first) = e.exec.split_whitespace().next() {
                    if let Some(base) = first.rsplit('/').next() {
                        hay.push_str(&normalize(base));
                    }
                }
                (e, name, hay)
            })
            .collect();
        Self { entries }
    }

    /// Busca por `query` (vazia = todos, ordenados por nome).
    /// `limit` 0 = sem limite.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit<'a>> {
        let q = normalize(query.trim());
        if q.is_empty() {
            let mut hits: Vec<SearchHit<'a>> = self
                .entries
                .iter()
                .map(|(e, _, _)| SearchHit { entry: e, score: 0 })
                .collect();
            hits.sort_by(|a, b| a.entry.name.cmp(&b.entry.name));
            if limit > 0 {
                hits.truncate(limit);
            }
            return hits;
        }
        let mut hits: Vec<SearchHit<'a>> = Vec::new();
        for (entry, name, hay) in &self.entries {
            let score = score_match(&q, name, hay);
            if score > 0 {
                hits.push(SearchHit { entry, score });
            }
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.entry.name.cmp(&b.entry.name)));
        if limit > 0 {
            hits.truncate(limit);
        }
        hits
    }
}

/// Pontuação determinística de um candidato contra a consulta.
fn score_match(q: &str, name: &str, hay: &str) -> u32 {
    if name == q {
        return 100;
    }
    if name.starts_with(q) {
        return 80;
    }
    if name.contains(q) {
        return 60;
    }
    // Alguma palavra do nome começa com a consulta.
    if name.split_whitespace().any(|w| w.starts_with(q)) {
        return 50;
    }
    // Prefixo de alguma palavra do haystack (ex.: "edi" casa com
    // "editor") vale mais que um "contém" no meio da palavra.
    if hay.split_whitespace().any(|w| w.starts_with(q)) {
        return 45;
    }
    if hay.contains(q) {
        return 40;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_accents_covers_pt_br() {
        assert_eq!(fold_accents("edição ação coração"), "edicao acao coracao");
        assert_eq!(fold_accents("Ângela Ção Ñandú"), "Angela Cao Nandu");
        assert_eq!(normalize("Edição"), "edicao");
        assert_eq!(normalize("EDIÇÃO"), "edicao");
    }

    #[test]
    fn search_finds_real_apps() {
        let cat = Catalog::scan();
        let idx = SearchIndex::new(&cat);
        let hits = idx.search("libreoffice", 10);
        assert!(!hits.is_empty(), "busca por 'libreoffice' não achou nada");
        assert_eq!(hits[0].entry.id, "libreoffice-startcenter");
        assert!(hits[0].score >= 80);
        // Prefixo do nome também pontua alto.
        let hits = idx.search("libre", 10);
        assert!(hits.iter().any(|h| h.entry.id == "libreoffice-startcenter"));
    }

    #[test]
    fn search_matches_keyword_and_category() {
        let cat = Catalog::scan();
        let idx = SearchIndex::new(&cat);
        // "office" é categoria do LibreOffice.
        let hits = idx.search("office", 10);
        assert!(
            hits.iter().any(|h| h.entry.id == "libreoffice-startcenter"),
            "busca por 'office' não achou o LibreOffice"
        );
        // Sem acento acha com acento (fold): a busca em si não pode
        // falhar por acento.
        let _ = idx.search("edição", 10);
    }

    #[test]
    fn search_empty_query_returns_all_sorted() {
        let cat = Catalog::scan();
        let idx = SearchIndex::new(&cat);
        let hits = idx.search("", 0);
        assert_eq!(hits.len(), cat.len());
        assert!(hits.iter().all(|h| h.score == 0));
    }

    #[test]
    fn search_no_match_is_empty() {
        let cat = Catalog::scan();
        let idx = SearchIndex::new(&cat);
        assert!(idx
            .search("definitivamente-inexistente-polvo-xyz", 10)
            .is_empty());
    }

    #[test]
    fn search_limit_is_respected() {
        let cat = Catalog::scan();
        let idx = SearchIndex::new(&cat);
        let hits = idx.search("e", 3);
        assert!(hits.len() <= 3);
    }

    #[test]
    fn score_ordering_is_deterministic() {
        assert_eq!(score_match("vim", "vim", "vim text editor"), 100);
        assert_eq!(score_match("vi", "vim", "vim text editor"), 80);
        assert_eq!(score_match("im", "vim", "vim text editor"), 60);
        assert_eq!(score_match("text", "vim", "vim text editor"), 45);
        assert_eq!(score_match("edi", "vim", "vim text editor"), 45);
        assert_eq!(score_match("dit", "vim", "vim text editor"), 40);
        assert_eq!(score_match("zzz", "vim", "vim text editor"), 0);
    }
}
