#!/bin/bash
# Dependances du navigateur Ladybird complet, sans backend GPU.
# Reutilise le clone vcpkg M6 et son cache de telechargements/binaire.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
BASELINE=40f3c709db80acf154ac4b17a1f83c564ebd022e
VCPKG="$ROOT/third_party/vcpkg-gfx"
MANIFEST="$ROOT/third_party/vcpkg-browser-manifest"
INSTALLED="$ROOT/third_party/vcpkg-browser-installed"
DOWNLOADS="$ROOT/third_party/vcpkg-downloads"
OVERLAY_PORTS="$ROOT/third_party/ladybird/Meta/CMake/vcpkg/overlay-ports"
LOCAL_OVERLAY_PORTS="$MANIFEST/overlay-ports"

# Ladybird epingle fontconfig 2.17.1#1. Son port vcpkg telecharge normalement
# une archive generee par gitlab.freedesktop.org. Cet endpoint a deja bloque
# plusieurs executions GitHub Actions (504), alors que le depot Git lui-meme est
# miroir sur GitHub. On conserve EXACTEMENT le port vcpkg #1 et ses patches,
# mais on remplace seulement son transport de source par un commit immuable du
# miroir. Le tag 2.17.1 du miroir pointe sur ce commit.
FONTCONFIG_PORT_TREE=91f5aca0263a76ef0580e8250dcb01c0132f499e
FONTCONFIG_GIT_COMMIT=6d0a98982ec351c165c9224c8b7dbdfca3010e47
FONTCONFIG_FETCH_REF=2.17.1

say(){ printf '\033[1;36m%s\033[0m\n' "$*"; }
ok(){ printf '\033[32m%s\033[0m\n' "$*"; }

# Bootstrap the package manager only. The old M6 helper also built a second
# Skia/fontconfig graph before the actual browser manifest was installed.
if [ ! -d "$VCPKG/.git" ]; then
    git clone --filter=blob:none https://github.com/microsoft/vcpkg.git "$VCPKG"
fi
if [ "$(git -C "$VCPKG" rev-parse --is-shallow-repository)" = "true" ]; then
    git -C "$VCPKG" fetch -q --unshallow origin
fi
if ! git -C "$VCPKG" cat-file -e "$BASELINE^{commit}" 2>/dev/null; then
    git -C "$VCPKG" fetch -q origin "$BASELINE"
fi
git -C "$VCPKG" checkout -q --detach "$BASELINE"
if [ ! -x "$VCPKG/vcpkg" ]; then
    "$VCPKG/bootstrap-vcpkg.sh" -disableMetrics
fi
mkdir -p "$MANIFEST" "$DOWNLOADS"

./tools/ladybird/fetch.sh
python3 - "$ROOT/third_party/ladybird/vcpkg.json" "$MANIFEST/vcpkg.json" <<'PYMANIFEST'
import json, sys
src, dst = sys.argv[1:]
with open(src, encoding="utf-8") as f:
    data = json.load(f)

# BOUCHAUD_P10_VIRGL_VULKAN_BRIDGE_20261109
# Un mode opt-in restaure les dependances Vulkan et Skia/Vulkan.
# ATTENTION: compiler n'implique pas un pilote DRM/Venus en ring3.
import os
vulkan_requested = os.environ.get("BOUCHAUD_P10_GPU_VULKAN") == "1"
remove = {"dbus", "libproxy"}
if not vulkan_requested:
    remove.update(("vulkan", "vulkan-headers", "vulkan-loader", "vulkan-memory-allocator"))
out = []
for dep in data.get("dependencies", []):
    name = dep if isinstance(dep, str) else dep.get("name")
    if name in remove:
        continue
    if isinstance(dep, dict) and name == "skia":
        dep = dict(dep)
        features = [x for x in dep.get("features", []) if x != "vulkan"]
        if vulkan_requested:
            features.append("vulkan")
        dep["features"] = features
    out.append(dep)
if vulkan_requested and not any(
    (dep if isinstance(dep, str) else dep.get("name")) == "vulkan-loader" for dep in out
):
    # L'overlay Ladybird de "vulkan" est un paquet vide pour les hôtes
    # qui fournissent déjà le loader. Le profil Bouchaud le construit.
    out.append("vulkan-loader")
data["dependencies"] = out

with open(dst, "w", encoding="utf-8") as f:
    json.dump(data, f, indent=2)
    f.write("\n")
PYMANIFEST

[ -d "$OVERLAY_PORTS/pdfjs" ] || { echo "overlay Ladybird pdfjs absent: $OVERLAY_PORTS" >&2; exit 1; }
[ -d "$OVERLAY_PORTS/wuffs" ] || { echo "overlay Ladybird wuffs absent: $OVERLAY_PORTS" >&2; exit 1; }

# --- fontconfig : meme port, source Git robuste ------------------------------
#
# Le run #19 a demontre que le port compile ; son unique panne est le 504 de
# l'archive GitLab. Le baseline vcpkg possede encore l'arbre exact du port #1.
# On l'extrait comme overlay local, puis on ne remplace que vcpkg_from_gitlab
# par vcpkg_from_git vers le miroir GitHub epingle. Les patches, options Meson,
# dependances et numero de port restent donc ceux demandes par Ladybird.
FONTCONFIG_OVERLAY="$LOCAL_OVERLAY_PORTS/fontconfig"
rm -rf "$FONTCONFIG_OVERLAY"
mkdir -p "$FONTCONFIG_OVERLAY"
git -C "$VCPKG" archive "$FONTCONFIG_PORT_TREE" | tar -x -C "$FONTCONFIG_OVERLAY"

python3 - "$FONTCONFIG_OVERLAY/portfile.cmake" "$FONTCONFIG_GIT_COMMIT" "$FONTCONFIG_FETCH_REF" <<'PYFONTCONFIG'
from pathlib import Path
import sys

path = Path(sys.argv[1])
commit = sys.argv[2]
fetch_ref = sys.argv[3]
text = path.read_text(encoding="utf-8")
start = text.find("vcpkg_from_gitlab(")
patches = text.find("    PATCHES", start)
if start < 0 or patches < 0:
    raise SystemExit("port fontconfig inattendu : bloc vcpkg_from_gitlab introuvable")
replacement = f'''vcpkg_from_git(\n    OUT_SOURCE_PATH SOURCE_PATH\n    URL https://github.com/arthenica/fontconfig.git\n    REF {commit}\n    FETCH_REF {fetch_ref}\n'''
text = text[:start] + replacement + text[patches:]
path.write_text(text, encoding="utf-8")
PYFONTCONFIG

grep -Fq "REF $FONTCONFIG_GIT_COMMIT" "$FONTCONFIG_OVERLAY/portfile.cmake"
grep -Fq '"port-version": 1' "$FONTCONFIG_OVERLAY/vcpkg.json"
say "fontconfig : port 2.17.1#1 conserve, source miroir GitHub epinglee"

# Le port libedit 2024-08-08#0 de Ladybird garde son archive et son SHA-512.
# GitHub Actions reçoit parfois HTTP 454 chez l'amont. vcpkg peut aussi
# vérifier la copie octet pour octet des distfiles MacPorts.
LIBEDIT_OVERLAY="$LOCAL_OVERLAY_PORTS/libedit"
mkdir -p "$LIBEDIT_OVERLAY"
git -C "$VCPKG" archive 56b7b25793f17cac55a48c44958b26f6ca8440d5 | tar -x -C "$LIBEDIT_OVERLAY"
python3 - "$LIBEDIT_OVERLAY/portfile.cmake" <<'PYLIBEDIT'
from pathlib import Path
import sys

port = Path(sys.argv[1])
source = port.read_text()
filename = 'libedit-${REF_SHORT_VERSION_DATE}-3.1.tar.gz'
upstream = f'"https://thrysoee.dk/editline/{filename}"'
mirror = f'"https://distfiles.macports.org/libedit/{filename}"'
if source.count(upstream) != 1:
    raise SystemExit("port libedit inattendu")
port.write_text(source.replace(upstream, f'{upstream} {mirror}'))
PYLIBEDIT

# libmount 2.41.3#1 : le miroir mirrors.edge.kernel.org repond 404 sur
# util-linux-2.41.3.tar.xz alors que cdn.kernel.org (meme arbre pub/) le sert.
# Meme port, meme SHA-512 : on ajoute seulement une URL de repli, la verification
# d'empreinte de vcpkg reste entiere.
LIBMOUNT_OVERLAY="$LOCAL_OVERLAY_PORTS/libmount"
rm -rf "$LIBMOUNT_OVERLAY"
mkdir -p "$LIBMOUNT_OVERLAY"
git -C "$VCPKG" archive 57fea6e580958cd9cd7a0834aa38a03e6a22f930 | tar -x -C "$LIBMOUNT_OVERLAY"
python3 - "$LIBMOUNT_OVERLAY/portfile.cmake" <<'PYLIBMOUNT'
from pathlib import Path
import sys

port = Path(sys.argv[1])
source = port.read_text()
upstream = '"https://mirrors.edge.kernel.org/pub/linux/utils/util-linux/v${VERSION_SHORT}/util-linux-${VERSION}.tar.xz"'
cdn = '"https://cdn.kernel.org/pub/linux/utils/util-linux/v${VERSION_SHORT}/util-linux-${VERSION}.tar.xz"'
if source.count(upstream) != 1:
    raise SystemExit("port libmount inattendu")
port.write_text(source.replace(upstream, f'{cdn} {upstream}'))
PYLIBMOUNT
grep -Fq '"version": "2.41.3"' "$LIBMOUNT_OVERLAY/vcpkg.json"
grep -Fq '"port-version": 1' "$LIBMOUNT_OVERLAY/vcpkg.json"

# L'install root est réutilisable uniquement si le manifeste transformé, les
# overlays réellement consommés et la baseline sont identiques. Le stamp ferme
# la régression historique où un cache ancien conservait dbus[systemd] après sa
# suppression: au moindre changement, l'arbre est reconstruit intégralement.
INSTALL_STAMP="$INSTALLED/.bouchaud-inputs.sha256"
INPUT_FINGERPRINT=$(
    {
        printf '%s\n' "$BASELINE"
        sha256sum "$MANIFEST/vcpkg.json" "$ROOT/tools/ladybird/triplets/x64-linux.cmake"
        find "$LOCAL_OVERLAY_PORTS" "$OVERLAY_PORTS" -type f -print0 \
            | sort -z | xargs -0 sha256sum
    } | sha256sum | cut -d' ' -f1
)
if [ -f "$INSTALL_STAMP" ] && [ "$(cat "$INSTALL_STAMP")" = "$INPUT_FINGERPRINT" ]; then
    say "vcpkg : install root exact restauré"
else
    say "vcpkg : entrées modifiées, reconstruction propre de l'install root"
    rm -rf "$INSTALLED"
    mkdir -p "$INSTALLED"
fi

# Garde-fou contre une regression du transformateur de manifeste lui-meme.
python3 - "$MANIFEST/vcpkg.json" <<'PYCHECK'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    data = json.load(f)
names = {d if isinstance(d, str) else d.get("name") for d in data.get("dependencies", [])}
import os
vulkan_requested = os.environ.get("BOUCHAUD_P10_GPU_VULKAN") == "1"
for forbidden in ("dbus", "libproxy") + (() if vulkan_requested else ("vulkan", "vulkan-headers", "vulkan-loader", "vulkan-memory-allocator")):
    if forbidden in names:
        raise SystemExit(f"dependance interdite encore presente dans le manifeste: {forbidden}")
if vulkan_requested:
    requis = {"vulkan", "vulkan-headers", "vulkan-loader", "vulkan-memory-allocator"}
    if not requis <= names:
        raise SystemExit(f"P10_VULKAN_FAIL dependances absentes: {sorted(requis - names)}")
    print("P10_VULKAN_DEPS_REQUESTED compilation Skia Vulkan opt-in")
else:
    print("  manifeste Bouchaud propre : dbus/libproxy/vulkan absents")
PYCHECK

say "== vcpkg navigateur Ladybird =="
printf '  overlay ports Ladybird : %s\n' "$OVERLAY_PORTS"
printf '  overlay ports Bouchaud  : %s\n' "$LOCAL_OVERLAY_PORTS"
export VCPKG_DOWNLOADS="$DOWNLOADS"

# Reprise pour les pannes reseau transitoires. Comme l'install root est propre,
# une seconde tentative ne peut pas ressusciter le graphe d'un ancien manifeste.
#
# Ne PAS utiliser --clean-after-build ici : cette option supprime aussi les
# archives de $VCPKG_DOWNLOADS apres chaque paquet. Cela annulait exactement le
# cache de sources que ce script et le workflow cherchent a conserver. On garde
# le nettoyage des buildtrees et packages temporaires pour contenir l'espace
# disque, mais les telechargements verifies restent disponibles au run suivant.
ATTENTE=15
TENTATIVE=1
MAX=3
while :; do
    if "$VCPKG/vcpkg" install \
        --x-manifest-root="$MANIFEST" \
        --x-install-root="$INSTALLED" \
        --overlay-ports="$LOCAL_OVERLAY_PORTS" \
        --overlay-ports="$OVERLAY_PORTS" \
        --overlay-triplets="$ROOT/tools/ladybird/triplets" \
        --triplet x64-linux \
        --clean-buildtrees-after-build \
        --clean-packages-after-build
    then
        break
    fi
    find "$DOWNLOADS" -maxdepth 1 -name '*.part' -delete 2>/dev/null || true
    if [ "$TENTATIVE" -ge "$MAX" ]; then
        echo "vcpkg a echoue $MAX fois — ce n'est plus une panne passagere" >&2
        echo "  binary cache et archives restent disponibles pour le prochain run" >&2
        exit 1
    fi
    say "  tentative $TENTATIVE/$MAX echouee ; reprise dans ${ATTENTE}s"
    sleep "$ATTENTE"
    ATTENTE=$((ATTENTE * 2))
    TENTATIVE=$((TENTATIVE + 1))
done

printf '%s\n' "$INPUT_FINGERPRINT" > "$INSTALL_STAMP"

PREFIX="$INSTALLED/x64-linux"
for f in "$PREFIX/lib/libskia.a" "$PREFIX/lib/libssl.a" "$PREFIX/lib/libcrypto.a"; do
    [ -f "$f" ] || { echo "archive attendue absente: $f" >&2; exit 1; }
done
if [[ ${BOUCHAUD_P10_GPU_VULKAN:-0} == 1 ]]; then
    [ -f "$PREFIX/lib/libvulkan.so.1" ] || { echo "Vulkan Loader partagé absent" >&2; exit 1; }
fi
ok "dependances navigateur pretes : $PREFIX"
printf '  archives : %s\n' "$(find "$PREFIX/lib" -maxdepth 1 -name '*.a' | wc -l)"
printf '  taille   : %s\n' "$(du -sh "$PREFIX" | cut -f1)"
