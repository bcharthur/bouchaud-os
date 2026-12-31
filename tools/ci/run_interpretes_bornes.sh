#!/usr/bin/env bash
# AUCUN PROGRAMME INTERPRETE N'ARRETE LA MACHINE
# (BOUCHAUD_INTERPRETE_BORNE_V1, BOUCHAUD_WASM_BORNE_V1).
#
#   tools/ci/run_interpretes_bornes.sh BOOTIMAGE
#
# Rust, Python et WebAssembly ont quitte le noyau : il ne doit plus en interpreter
# aucun. Rust vit en anneau 3 (`/bin/essai-rust`) : un demarrage, une suite de
# petits programmes hostiles, chacun doit rendre une erreur ou finir, et le
# suivant doit tourner (`run_python_disque.sh` eprouve CPython en anneau 3).
# Dans le noyau, sept d'entre eux arretaient la machine (double faute, allocation
# refusee, division).
#
# BO_ACCEL=kvm : KVM au lieu de TCG.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_interpretes_bornes.sh BOOTIMAGE}
SORTIE=${BO_SORTIE:-target/interpretes-bornes}
rm -rf "$SORTIE"; mkdir -p "$SORTIE/scen/essai" "$SORTIE/scen/bin"
# Sans bibliotheque a charger : le disque d'essai n'en porte aucune.
rustup target add x86_64-unknown-linux-musl >/dev/null 2>&1 || true
rustc --edition 2021 -O -C panic=abort --target x86_64-unknown-linux-musl -o "$SORTIE/scen/bin/essai-rust" userland/apps/essai-rust/essai.rs
python3 - "$SORTIE/scen" <<'PY'
import sys
racine = sys.argv[1]

def leb(n):
    o = b""
    while True:
        b, n = n & 127, n >> 7
        if not n:
            return o + bytes([b])
        o += bytes([b | 128])

def sleb(n):
    o = b""
    while True:
        b, n = n & 127, n >> 7
        if n == 0 and not b & 64:
            return o + bytes([b])
        o += bytes([b | 128])

def section(genre, corps):
    return bytes([genre]) + leb(len(corps)) + corps

def module(pages, corps):
    """Un module dont `_start` execute `corps`, avec `pages` pages de 64 Kio."""
    code = b"\0" + corps + b"\x0b"
    return (b"\0asm\1\0\0\0" + section(1, b"\1\x60\0\0") + section(3, b"\1\0") + section(5, b"\1\0" + leb(pages))
            + section(7, b"\1\6_start\0\0") + section(10, b"\1" + leb(len(code)) + code))

N = 20000
essais = {
    "recursion.rs": 'fn f(n: i64) -> i64 { f(n + 1) } fn main() { println!("{}", f(0)); }',
    "parentheses.rs": "fn main() { let x = " + "(" * N + "1" + ")" * N + "; }",
    "chaine.rs": "fn main() { let x = 1" + "+1" * N + "; }",
    "texte.rs": 'fn main() { let mut s = "abcdefgh"; for i in 0..60 { s += s; } }',
    "division.rs": "fn main() { let a = 0 - 9223372036854775807 - 1; let b = a / (0 - 1); }",
    "parametres.rs": "fn f(5) {} fn main() {}",
    "boucle.rs": "fn main() { loop {} }",
    "juste.rs": 'fn main() { println!("RUST_VIVANT {}", 6 * 7); }',
    # (memory.grow 30000) ; 40000 pages declarees ; grandir sans fin.
    "grandit.wasm": module(1, b"\x41" + sleb(30000) + b"\x40\0\x1a"),
    "declare.wasm": module(40000, b""),
    "sans-fin.wasm": module(1, b"\x03\x40\x41" + sleb(64) + b"\x40\0\x41\x7f\x47\x0d\0\x0b"),
    "memoire.py": "x = bytearray(10 ** 9)\nprint('PYTHON_TROP')\n",
    "juste.py": "print('PYTHON_VIVANT', sum(x * x for x in range(5)))\n",
}
autorun = []
for nom, contenu in essais.items():
    with open(f"{racine}/essai/{nom}", "wb") as f:
        f.write(contenu if isinstance(contenu, bytes) else contenu.encode())
    outil = {"rs": "rustc", "wasm": "wasm", "py": "python"}[nom.rsplit(".", 1)[1]]
    autorun += [f"{outil} /essai/{nom}", f"echo ESSAI_FINI {nom}"]
    if outil == "rustc":
        autorun += [f"exec /bin/essai-rust /essai/{nom}", f"echo ANNEAU3_FINI {nom}"]
open(f"{racine}/autorun", "w").write("\n".join(autorun + ["echo ESSAIS_TERMINES"]) + "\n")
PY
(cd tools/userland && IMAGE="$PWD/../../$SORTIE/disque.img" ./mkdisk.sh "$PWD/../../$SORTIE/scen" >/dev/null)
LOG=$SORTIE/serie.log; : > "$LOG"
accel=(-cpu max); [ "${BO_ACCEL:-tcg}" = kvm ] && accel=(-enable-kvm -cpu host)
qemu-system-x86_64 "${accel[@]}" -drive format=raw,file="$BOOT" -drive format=raw,file="$SORTIE/disque.img" \
  -m 2048 -smp 2 -display none -no-reboot -serial file:"$LOG" &
PID=$!
LIMITE=$((SECONDS + ${BO_ATTENTE:-900}))
while kill -0 "$PID" 2>/dev/null && (( SECONDS < LIMITE )); do
  grep -aqE '\] ESSAIS_TERMINES|KERNEL PANIC' "$LOG" && { sleep 1; break; }
  sleep 1
done
kill -TERM "$PID" 2>/dev/null || true; wait "$PID" 2>/dev/null || true

PROPRE=$SORTIE/serie-propre.log
sed -E 's/\x1b\[[0-9;]*m//g; s/^\[[^]]*\]\[[^]]*\]\[FPS:[^]]*\] //' "$LOG" > "$PROPRE"
grep -aE '^(ESSAI|ANNEAU3_|RUST_|PYTHON_|erreur|wasm:|python:|\*\*\* KERNEL|panicked)' "$PROPRE" | cut -c1-160 || true
echecs=0
exige() { local quoi=$1; shift; if "$@"; then echo "  ok      $quoi"; else echo "  ECHEC   $quoi"; echecs=$((echecs + 1)); fi; }
vu() { grep -aqE "$1" "$PROPRE"; }
absent() { ! vu "$1"; }
exige "aucune panique noyau" absent 'KERNEL PANIC|panicked at|DOUBLE FAULT'
exige "les treize essais finissent" test "$(grep -acE '^ESSAI_FINI ' "$PROPRE")" = 13
exige "la suite va au bout" vu '^ESSAIS_TERMINES'
exige "le noyau n'interprete plus Rust" test "$(grep -acE '^rustc: commande inconnue' "$PROPRE")" = 8
exige "les huit programmes Rust finissent en anneau 3" test "$(grep -acE '^ANNEAU3_FINI ' "$PROPRE")" = 8
exige "un programme Rust ordinaire tourne encore" vu '^RUST_VIVANT 42'
exige "le noyau n'interprete plus WebAssembly" test "$(grep -acE '^wasm: commande inconnue' "$PROPRE")" = 3
exige "le noyau n'interprete plus Python" test "$(grep -acE '^python: commande inconnue' "$PROPRE")" = 2
exige "aucun programme Python n'a tourne" absent '^PYTHON_'
[ "$echecs" = 0 ] && echo INTERPRETES_BORNES_OK || { echo "INTERPRETES_BORNES_ECHEC n=$echecs"; exit 1; }
