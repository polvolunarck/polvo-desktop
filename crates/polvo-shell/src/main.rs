//! Binário `polvo-shell`.

use polvo_core::init_logging;

fn main() {
    if let Err(e) = init_logging() {
        eprintln!("polvo-shell: aviso: {e}");
    }
    if let Err(e) = polvo_shell::run() {
        log::error!("polvo-shell não iniciou: {e}");
        eprintln!("polvo-shell: {e}");
        std::process::exit(1);
    }
}
