//! Catálogo de aplicativos do Polvo Desktop (Fase 4).
//!
//! Leitura real de arquivos `.desktop`, resolução de ícones,
//! busca e lançamento — sem catálogo fictício.

pub mod catalog;
pub mod desktop;
pub mod icons;
pub mod launch;
pub mod search;

pub use catalog::Catalog;
pub use desktop::{parse_desktop_file, parse_desktop_text, DesktopEntry};
pub use icons::{decode_png, resolve_icon, IconCache};
pub use launch::launch;
pub use search::{normalize, SearchHit, SearchIndex};
