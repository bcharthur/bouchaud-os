#!/usr/bin/env bash
# La marque de l'ecran de demarrage, tracee par `atelier::toile::marque` -- le
# meme code que la barre du haut -- en ARGB brut, lisible sans allocation.
#   tools/assets/marque.sh        (refait src/assets/atelier/logo/marque-128.argb)
set -euo pipefail
R=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir "$T/src"; cp "$R/rust-toolchain.toml" "$T/"
cat > "$T/Cargo.toml" <<F
[package]
name = "marque"
version = "0.1.0"
edition = "2021"
[dependencies]
vibe-gfx = { path = "$R/third_party/vibeos/gfx" }
[workspace]
F
cat > "$T/src/main.rs" <<F
#![allow(dead_code)]
#[path = "$R/src/gui/atelier/toile.rs"]
mod toile;
fn main() {
    let octets: Vec<u8> = toile::marque(128, 0x0a84ff).iter().flat_map(|p| p.to_le_bytes()).collect();
    std::fs::write("$R/src/assets/atelier/logo/marque-128.argb", octets).unwrap();
}
F
cd "$T" && CARGO_TARGET_DIR="$T/t" cargo run -q --release
