#!/usr/bin/env bash
# Node.js (musl) + Claude Code (bundle JavaScript) pour Bouchaud OS.
#
# Pourquoi le bundle JS et pas l'executable natif : l'executable natif de
# Claude Code est un ET_EXEC lie a 0x200000, que le chargeur du noyau refuse
# (creneau utilisateur PIE uniquement). Node musl est un PIE : il tourne. La
# version est epinglee (CLAUDE_CODE_VERSION) parce que les versions recentes ne
# livrent plus de cli.js.
# Node : somme verifiee contre SHASUMS256.txt du dossier de publication.
# Claude Code : integrite sha512 publiee par le registre npm.
#   prepare_claude.sh DOSSIER_SORTIE
set -euo pipefail
OUT=${1:?usage: prepare_claude.sh DOSSIER_SORTIE}
CACHE=${BO_RUNTIMES_CACHE:-$HOME/.local/share/bouchaud-lab/runtimes}
mkdir -p "$CACHE" "$OUT"
CLAUDE_CODE_VERSION=${CLAUDE_CODE_VERSION:-2.1.100} python3 - "$CACHE" "$OUT" <<'PY'
import base64, hashlib, json, os, re, subprocess, sys, urllib.request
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
ver = os.environ["CLAUDE_CODE_VERSION"]
meta = json.load(urllib.request.urlopen(f"https://registry.npmjs.org/@anthropic-ai/claude-code/{ver}"))
tb = f"{cache}/claude-code-{ver}.tgz"
if not os.path.exists(tb):
    urllib.request.urlretrieve(meta["dist"]["tarball"], tb)
algo, b64 = meta["dist"]["integrity"].split("-", 1)
got = base64.b64encode(hashlib.new(algo, open(tb, "rb").read()).digest()).decode()
if got != b64:
    sys.exit("INTEGRITE_INCORRECTE claude-code")
cc = f"{out}/usr/lib/claude-code"
os.makedirs(cc, exist_ok=True)
subprocess.run(["tar", "-xzf", tb, "-C", cc, "--strip-components=1"], check=True)
print("OK claude-code", ver)
PY
