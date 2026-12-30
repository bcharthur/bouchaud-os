//! Ce que la recherche de limites d'usage a trouvé : rien, dans Bouchaud OS.
use crate::ask::Outcome;

/// Repris de `crates/shell/src/jobs.rs` (GPL-3.0-only) : les réglages le nomment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub codex_since: Option<i64>,
    pub t3: Option<usize>,
    pub orca: Option<usize>,
    pub claude: bool,
    pub own: Vec<usize>,
    pub copilot: bool,
    pub opencode: bool,
    pub asked: [Outcome; 2],
}
