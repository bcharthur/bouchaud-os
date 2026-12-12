#!/usr/bin/env bash
# Assemble la chaine Rust musl (rustc, cargo, rust-std) pour Bouchaud OS.
# Chaque archive est verifiee contre la somme officielle du canal stable avant
# depliage ; rien n'est utilise sans correspondance.
#   prepare_rust.sh DOSSIER_SORTIE   -> DOSSIER_SORTIE/usr/lib/rust/{bin,lib,...}
set -euo pipefail
OUT=${1:?usage: prepare_rust.sh DOSSIER_SORTIE}
CACHE=${BO_RUNTIMES_CACHE:-$HOME/.local/share/bouchaud-lab/runtimes}
mkdir -p "$CACHE" "$OUT"
curl -sSL https://static.rust-lang.org/dist/channel-rust-stable.toml -o "$CACHE/stable.toml"
python3 - "$CACHE" "$OUT" <<'PY'
import hashlib, os, subprocess, sys, tomllib, urllib.request
cache, out = sys.argv[1:3]
t = tomllib.load(open(f"{cache}/stable.toml", "rb"))
tgt = "x86_64-unknown-linux-musl"
dest = f"{out}/usr/lib/rust"
os.makedirs(dest, exist_ok=True)
for p in ("rustc", "cargo", "rust-std"):
    e = t["pkg"][p]["target"][tgt]
    f = f"{cache}/{os.path.basename(e['xz_url'])}"
    if not os.path.exists(f):
        urllib.request.urlretrieve(e["xz_url"], f)
    h = hashlib.sha256(open(f, "rb").read()).hexdigest()
    if h != e["xz_hash"]:
        sys.exit(f"SOMME_INCORRECTE {p} {h}")
    tmp = f"{cache}/dep-{p}"
    subprocess.run(["rm", "-rf", tmp], check=True)
    os.makedirs(tmp)
    subprocess.run(["tar", "-xJf", f, "-C", tmp, "--strip-components=1"], check=True)
    comp = f"{tmp}/{p}" if p != "rust-std" else f"{tmp}/rust-std-{tgt}"
    subprocess.run(["cp", "-a", comp + "/.", dest], check=True)
    print("OK", p, h[:12])
print("VERSION", t["pkg"]["rust"]["version"])
PY
