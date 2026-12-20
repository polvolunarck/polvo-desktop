//! `polvo-runner` — lançador de aplicativos (Fase 4).
//!
//! Uso:
//! - `polvo-runner --list` — lista os apps instalados (id + nome).
//! - `polvo-runner <consulta>` — lança o melhor resultado da busca.
//! - `polvo-runner --id <desktop-id>` — lança o app exato.
//!
//! Saída 0 = lançado; 1 = não encontrado ou erro (mensagem no stderr).
//! O lançamento é real (`polvo-apps::launch`); sem app, não finge.

use polvo_apps::search::SearchIndex;
use polvo_apps::{launch, Catalog};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let catalog = Catalog::scan();

    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        eprintln!(
            "polvo-runner {} — lançador de aplicativos",
            polvo_core::VERSION
        );
        eprintln!("Uso:");
        eprintln!("  polvo-runner --list            lista os apps instalados");
        eprintln!("  polvo-runner <consulta>       lança o melhor resultado");
        eprintln!("  polvo-runner --id <desktop-id> lança o app exato");
        return ExitCode::from(1);
    }

    if args[0] == "--list" {
        for entry in catalog.all() {
            println!("{}\t{}", entry.id, entry.name);
        }
        return ExitCode::SUCCESS;
    }

    if args[0] == "--id" {
        let Some(id) = args.get(1) else {
            eprintln!("polvo-runner: --id precisa de um id");
            return ExitCode::from(1);
        };
        return match catalog.get(id) {
            Some(entry) => launch_or_report(entry),
            None => {
                eprintln!("polvo-runner: app '{id}' não encontrado");
                ExitCode::from(1)
            }
        };
    }

    let query = args.join(" ");
    // Id exato vence a busca por pontuação.
    if let Some(entry) = catalog.get(&query) {
        return launch_or_report(entry);
    }
    let index = SearchIndex::new(&catalog);
    match index.search(&query, 1).into_iter().next() {
        Some(hit) => launch_or_report(hit.entry),
        None => {
            eprintln!("polvo-runner: nada encontrado para '{query}'");
            ExitCode::from(1)
        }
    }
}

fn launch_or_report(entry: &polvo_apps::DesktopEntry) -> ExitCode {
    match launch(entry) {
        Ok(_child) => {
            // Não espera o filho (o drop do Child não mata o
            // processo; ao sair, ele é adotado pelo init). Só
            // confirma que o processo nasceu; se ele morrer na
            // hora, o shell vê pela ausência de janela.
            println!("polvo-runner: lançado {}", entry.id);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("polvo-runner: não lançou {} ({e})", entry.id);
            ExitCode::from(1)
        }
    }
}
