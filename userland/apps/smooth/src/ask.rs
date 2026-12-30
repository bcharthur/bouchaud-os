//! Repris de `crates/shell/src/ask.rs` (GPL-3.0-only) : ce que les réglages nomment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Claude,
    Codex,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    None,
    Limits,
    Missing,
    Old,
    Silent,
    Nothing,
    Spent,
}
