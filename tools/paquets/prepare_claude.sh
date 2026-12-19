#!/usr/bin/env bash
# Node.js (musl) et Claude Code pour Bouchaud OS.
#
# Claude Code n'est plus publie en JavaScript depuis la 2.1.113 : c'est un
# executable natif, pose ici sans modification. Son authenticite (signature du
# manifeste, puis SHA-256) est verifiee par claude_officiel.py.
# Node : somme verifiee contre SHASUMS256.txt du dossier de publication.
#   [CLAUDE_CODE_VERSION=stable|latest|X.Y.Z] prepare_claude.sh DOSSIER_SORTIE
set -euo pipefail
OUT=${1:?usage: prepare_claude.sh DOSSIER_SORTIE}
CACHE=${BO_RUNTIMES_CACHE:-$HOME/.local/share/bouchaud-lab/runtimes}
mkdir -p "$CACHE" "$OUT"
ICI=$(cd "$(dirname "$0")" && pwd)
python3 - "$CACHE" "$OUT" <<'PY'
import hashlib, json, os, re, subprocess, sys, urllib.request
cache, out = sys.argv[1:3]
B = "https://unofficial-builds.nodejs.org/download/release"
idx = json.load(urllib.request.urlopen(f"{B}/index.json"))
lts = next(r for r in idx if r["lts"] and "linux-x64-musl" in r["files"])
v = lts["version"]
nom = f"node-{v}-linux-x64-musl.tar.xz"
f = f"{cache}/{nom}"
if not os.path.exists(f):
    urllib.request.urlretrieve(f"{B}/{v}/{nom}", f)
sums = urllib.request.urlopen(f"{B}/{v}/SHASUMS256.txt").read().decode()
attendu = re.search(rf"^([0-9a-f]{{64}})\s+{re.escape(nom)}$", sums, re.M).group(1)
h = hashlib.sha256(open(f, "rb").read()).hexdigest()
if h != attendu:
    sys.exit(f"SOMME_INCORRECTE node {h}")
node = f"{out}/usr/lib/node"
os.makedirs(node, exist_ok=True)
subprocess.run(["tar", "-xJf", f, "-C", node, "--strip-components=1"], check=True)
for d in ("include", "share"):
    subprocess.run(["rm", "-rf", f"{node}/{d}"], check=True)
print("OK node", v, h[:12])
PY
# CLAUDE_CODE_VERSION, sinon la stable publiee par Anthropic.
python3 "$ICI/claude_officiel.py" "$OUT" --cache "$CACHE" --version "${CLAUDE_CODE_VERSION:-stable}"
mkdir -p "$OUT/usr/bin"
musl-gcc -static-pie -fPIE -O2 -Wall -Wextra -Werror "$ICI/../userland/claude.c" -o "$OUT/usr/bin/claude"
