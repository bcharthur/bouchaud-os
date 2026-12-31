#!/bin/bash
# Build the real pinned Ladybird libraries and Services/WebContent in a disposable
# worktree. Only the runtime services are linked static-pie for Bouchaud's
# Linux-ABI userland; build-time generators remain normal Ubuntu executables.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
LB="$ROOT/third_party/ladybird"
FINAL_SRC="$ROOT/third_party/ladybird-browser-src"
SRC="$ROOT/third_party/ladybird-browser-prepared"
BUILD="$ROOT/third_party/build-ladybird-browser-bouchaud"
VULKAN_COMPOSITOR=OFF
if [[ ${BOUCHAUD_P10_GPU_VULKAN:-0} == 1 ]]; then
    VULKAN_COMPOSITOR=ON
    BUILD="$BUILD-vulkan"
fi
# BOUCHAUD_NAUTILE_TAILLE_V1 : le slot de mise a jour a une taille fixe. Le code
# jamais appele part, les fonctions identiques n'en font qu'une quand personne ne
# compare leurs adresses (`safe`), les relocations se compactent (glibc >= 2.36).
TAILLE_CXX="-ffunction-sections -fdata-sections"
TAILLE_LIEN="-Wl,--gc-sections -Wl,--icf=safe -Wl,-z,pack-relative-relocs"
# BOUCHAUD_PGO_V1 : le compilateur place le code d'apres un vrai parcours
# (la suite de mesure de Nautile), comme Chrome et Firefox. `BO_PGO=genere`
# construit a part les services instrumentes ; sinon le profil versionne sert,
# et sans lui la construction reste celle d'avant.
PGO_PROFIL="$ROOT/tools/ladybird/profil/nautile.profdata.xz"
PGO_FLAGS=""
if [[ "${BO_PGO:-}" == genere ]]; then
    BUILD="$BUILD-pgo"
    PGO_FLAGS="-fprofile-generate -mllvm -runtime-counter-relocation=true"
elif [[ -s "$PGO_PROFIL" ]]; then
    PGO_LU="$ROOT/third_party/nautile.profdata"
    xz -dc "$PGO_PROFIL" > "$PGO_LU"
    PGO_FLAGS="-fprofile-use=$PGO_LU -Wno-profile-instr-unprofiled -Wno-profile-instr-out-of-date -Wno-backend-plugin"
fi
VCPKG_INSTALLED_ROOT="$ROOT/third_party/vcpkg-browser-installed"
VCPKG_TRIPLET="x64-linux"
VCPKG="$VCPKG_INSTALLED_ROOT/$VCPKG_TRIPLET"

say(){ printf '\033[1;36m%s\033[0m\n' "$*"; }
ok(){ printf '\033[32m%s\033[0m\n' "$*"; }

./tools/ladybird/fetch.sh
./tools/ladybird/fetch.sh --verifie
./tools/ladybird/browser-vcpkg.sh

# A real worktree keeps the source pinned and avoids copying several GiB.
if [ -e "$SRC/.git" ]; then
    git -C "$LB" worktree remove --force "$SRC" >/dev/null 2>&1 || true
fi
rm -rf "$SRC"
git -C "$LB" worktree prune
git -C "$LB" worktree add --force --detach "$SRC" HEAD >/dev/null
# BOUCHAUD_UI_V1 : la chaine ne greffe plus rien de navigateur dans
# WebContent. Le chrome, les onglets, l'entree et la presentation vivent dans
# le processus navigateur (UI/Bouchaud, prepare-ui-bouchaud.py, en dernier) ;
# WebContent garde le chemin upstream (IPC, Compositor). Retires :
# prepare-m11-chrome, -m11-page-registry, -m11-input-ownership,
# -v19-navigateur, -repaint, -browser-host, -console, -image-decoder,
# -platform-complete, -m9-navigation (docs/ladybird/UI_BOUCHAUD.md).
python3 tools/ladybird/prepare-browser-source.py "$SRC"
python3 tools/ladybird/prepare-m9-source.py "$SRC"
python3 tools/ladybird/prepare-m9-diagnostics.py "$SRC"
python3 tools/ladybird/prepare-m16-dns.py "$SRC"
python3 tools/ladybird/prepare-dns-une-question.py "$SRC"
python3 tools/ladybird/prepare-dns-attente-partagee.py "$SRC"
python3 tools/ladybird/prepare-xml-attributs.py "$SRC"
python3 tools/ladybird/prepare-saisie-mise-en-page.py "$SRC"
python3 tools/ladybird/prepare-debordement-boites.py "$SRC"
python3 tools/ladybird/prepare-animation-annulee.py "$SRC"
python3 tools/ladybird/prepare-cadence-affichage.py "$SRC"
python3 tools/ladybird/prepare-fonts-systeme.py "$SRC"
python3 tools/ladybird/prepare-v16-fonts.py "$SRC"
python3 tools/ladybird/prepare-tls-diagnostic.py "$SRC"
python3 tools/ladybird/prepare-browser-runtime-link.py "$SRC"
if [[ "$VULKAN_COMPOSITOR" == ON ]]; then
    python3 tools/ladybird/prepare-vulkan-bouchaud.py "$SRC"
fi
python3 tools/ladybird/prepare-sandbox-bouchaud.py "$SRC"
python3 tools/ladybird/prepare-audio-bouchaud.py "$SRC"
python3 tools/ladybird/prepare-worker-terminate.py "$SRC"
python3 tools/ladybird/prepare-compositor-lien.py "$SRC"
python3 tools/ladybird/prepare-control-channel-diagnostics.py "$SRC"
python3 tools/ladybird/prepare-compositor-memoire.py "$SRC"
python3 tools/ladybird/prepare-skia-init.py "$SRC"
python3 tools/ladybird/prepare-video-rapide.py "$SRC"
python3 tools/ladybird/prepare-mse-mp4.py "$SRC"
python3 tools/ladybird/prepare-mse-retrait.py "$SRC"
python3 tools/ladybird/prepare-fluidite.py "$SRC"
python3 tools/ladybird/prepare-peinture-blocs.py "$SRC"
python3 tools/ladybird/prepare-video-tenue.py "$SRC"
python3 tools/ladybird/prepare-langue-blocage.py "$SRC"
python3 tools/ladybird/prepare-etapes.py "$SRC"
python3 tools/ladybird/prepare-mesures-gardees.py "$SRC"
python3 tools/ladybird/prepare-images-reduites.py "$SRC"
python3 tools/ladybird/prepare-zones-sales.py "$SRC"
python3 tools/ladybird/prepare-echange-processus.py "$SRC"
python3 tools/ladybird/prepare-cookie-apres-transfert.py "$SRC"
python3 tools/ladybird/prepare-telechargement-court.py "$SRC"
python3 tools/ladybird/prepare-performance.py "$SRC"
# BOUCHAUD_C22_NATIVE_POSTGC_V20_GUARD: verifier le vrai source C++ qui sera compile.
python3 - "$SRC/Libraries/LibWeb/HTML/LocalTraversableNavigable.cpp" <<'PY_C22_NATIVE_GUARD'
from pathlib import Path
import sys
p = Path(sys.argv[1])
if not p.is_file():
    raise SystemExit('C22_NATIVE_GUARD_FAIL cpp_missing')
s = p.read_text(encoding='utf-8')
required = [
    'bouchaud_c22_collect_after_discard(*owning_heap_ptr, final_pass);',
    'after_discard_gc scheduled=1 version=V20',
    'after_discard_gc deferred=0 completed=1 version=V20',
]
missing = [item for item in required if item not in s]
if missing:
    raise SystemExit('C22_NATIVE_GUARD_FAIL missing=' + repr(missing))
print('C22_NATIVE_GUARD_OK gc_final_pass_preserved=1 runtime_markers=2')
PY_C22_NATIVE_GUARD
# BOUCHAUD_C22_PARTITIONS_COLLECTEES_V1 : les tas mimalloc partitionnes
# (layout, paintables...) rendent leurs pages videes apres chaque balayage GC.
python3 tools/ladybird/prepare-c22-partitions.py "$SRC"
python3 tools/ladybird/prepare-gc-retention-proof.py "$SRC"
python3 tools/ladybird/prepare-parser-resume-after-gc.py "$SRC"
python3 tools/ladybird/prepare-cache-journal.py "$SRC"
# BOUCHAUD_LIBJS_VALEUR_DIAGNOSTIC_V1 : l'assertion Value.cpp:484 nomme la
# famille de la valeur (vide / accesseur / inconnue) AVANT de se declencher.
python3 tools/ladybird/prepare-libjs-valeur-diagnostic.py "$SRC"
python3 tools/ladybird/prepare-full-browser-host.py "$SRC"
# BOUCHAUD_P15_P17_P18_PATCHERS_ABSENTS_V1
#
# Le commit p18 (b16a6fd6) appelait ici prepare-p17-ipc-recovery.py et
# prepare-p15-forensics.py, et plus bas prepare-p18-network-selfheal.py. Ces
# trois fichiers n'ont JAMAIS ete versionnes, sur aucune branche : chaque run
# de ladybird-native-browser tombait sur « can't open file ». Tout artefact
# Ladybird jamais produit par la CI l'a ete SANS eux.
#
# Le cote noyau de p15/p17/p18 (forensique syscall, gardien des fils noyau,
# repli reseau LAB) est autonome et reste en place ; rien dans le noyau ni
# dans les verdicts runtime n'attend un Ladybird patche par eux. Les appels
# sont retires plutot que remplaces par des patchers reconstitues de memoire :
# un patcher invente ne serait pas celui qui a ete teste sur le Trigkey.
# Pour les retablir : versionner les trois fichiers et remettre les appels ;
# tools/verifie-scripts-ladybird-presents.py refuse un appel sans fichier.
python3 tools/ladybird/prepare-network-live.py "$SRC"
python3 tools/ladybird/prepare-ui-bouchaud.py "$SRC"
# BOUCHAUD_SERVICES_UNIQUES_V2 : APRES UI/Bouchaud, dont il relit la cible.
python3 tools/ladybird/prepare-services-uniques.py "$SRC"

# Prepare from a clean upstream tree, then preserve timestamps ONLY for equal
# content. Ninja can reuse its dependency graph without hiding changed headers.
# --checksum is required: equal length/mtime is not proof of equal content.
if [ ! -e "$FINAL_SRC/.git" ]; then
    git clone --shared --no-checkout "$LB" "$FINAL_SRC"
fi
# Update metadata/index only; checkout/reset --hard would touch every source.
git -C "$FINAL_SRC" fetch --quiet "$LB" HEAD
git -C "$FINAL_SRC" reset --mixed --quiet FETCH_HEAD
rsync -a --no-times --checksum --delete --exclude=.git "$SRC/" "$FINAL_SRC/"
git -C "$LB" worktree remove --force "$SRC"
SRC="$FINAL_SRC"

# Le chrome M11 seul, avec les avertissements d'upstream, avant d'engager les
# quinze minutes du build. Les fautes qu'il attrape sont des avertissements
# promus en erreurs par Ladybird : elles ne se voient qu'au tout dernier objet
# compile, apres que tout le reste a ete reconstruit pour rien.
./tools/ladybird/verifie-chrome.sh

# Do not destroy a build directory restored by GitHub Actions. CMake/Ninja can
# reconfigure it in place and ccache catches recompilations forced only by fresh
# worktree mtimes. Set BO_CLEAN_LADYBIRD_BUILD=1 for deliberate clean rebuilds.
if [ "${BO_CLEAN_LADYBIRD_BUILD:-0}" = "1" ]; then
    say "nettoyage explicite du build Ladybird"
    rm -rf "$BUILD"
fi
mkdir -p "$BUILD"

export PKG_CONFIG_PATH="$VCPKG/lib/pkgconfig:$VCPKG/share/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export CMAKE_PREFIX_PATH="$VCPKG${CMAKE_PREFIX_PATH:+:$CMAKE_PREFIX_PATH}"
export CARGO_NET_GIT_FETCH_WITH_CLI=true

# Ladybird upstream utilise LLVM 20 dans son environnement Ubuntu. Clang 18
# parse le C++ moderne d'AK mais segfault dans LibWasm/BytecodeInterpreter.cpp
# pendant la generation LLVM IR (run #36, exit 139). Ne plus prendre le `clang`
# non versionne du runner : forcer exactement la generation LLVM supportee par
# le snapshot Ladybird epingle.
LLVM_VERSION="${BO_LLVM_VERSION:-20}"
CLANG=$(command -v "clang-${LLVM_VERSION}" || true)
CLANGXX=$(command -v "clang++-${LLVM_VERSION}" || true)
LLVM_AR=$(command -v "llvm-ar-${LLVM_VERSION}" || true)
LLVM_RANLIB=$(command -v "llvm-ranlib-${LLVM_VERSION}" || true)
LLD=$(command -v "ld.lld-${LLVM_VERSION}" || true)
CCACHE=$(command -v ccache || true)

for tool in "$CLANG" "$CLANGXX" "$LLVM_AR" "$LLVM_RANLIB" "$LLD" "$CCACHE"; do
    [ -n "$tool" ] || {
        echo "Toolchain LLVM ${LLVM_VERSION}/ccache incomplete ; le workflow doit installer clang/lld/llvm-${LLVM_VERSION} et ccache" >&2
        exit 1
    }
done

# `-fuse-ld=lld` cherche aussi son linker dans PATH. Mettre le bindir reel de
# clang-20 devant /usr/bin evite qu'un ld.lld 18 non versionne soit repris.
LLVM_BINDIR=$(dirname "$(readlink -f "$CLANGXX")")
export PATH="$LLVM_BINDIR:$PATH"

CLANG_MAJOR=$("$CLANGXX" -dumpversion | cut -d. -f1)
if [ "$CLANG_MAJOR" -lt "$LLVM_VERSION" ]; then
    echo "Clang trop ancien : $($CLANGXX --version | awk 'NR<=1'), LLVM ${LLVM_VERSION}+ requis" >&2
    exit 1
fi

# ccache is the durable layer. Even if a fresh Ladybird worktree gives every
# source a newer timestamp and Ninja decides to rebuild it, unchanged compile
# commands are served from this cache instead of spending another 90 minutes.
export CCACHE_DIR="${CCACHE_DIR:-$HOME/.cache/ccache}"
export CCACHE_BASEDIR="$ROOT"
export CCACHE_NOHASHDIR=true
mkdir -p "$CCACHE_DIR"
ccache --max-size="${BO_CCACHE_MAXSIZE:-4G}" >/dev/null
ccache --zero-stats >/dev/null || true

say "Compilateur Ladybird : $($CLANGXX --version | awk 'NR<=1')"
say "Linker Ladybird      : $($LLD --version | awk 'NR<=1')"
say "ccache Ladybird      : $CCACHE ($CCACHE_DIR)"
# Preflight volontairement minuscule : il teste exactement la famille de syntaxe
# qui a casse AK::Optional au run #27. Si l'image runner fournit un Clang trop
# ancien, on echoue ici en quelques secondes plutot qu'apres la generation Ninja.
cat > "$BUILD/clang-explicit-this.cpp" <<'EOF_CLANG_TEST'
struct Probe {
    template<class Self>
    constexpr int value(this Self& self) { (void)self; return 0; }
};
int main() { Probe p; return p.value(); }
EOF_CLANG_TEST
"$CLANGXX" -std=c++23 -fsyntax-only "$BUILD/clang-explicit-this.cpp"

# Le depot Bouchaud possede volontairement une configuration Cargo bare-metal
# a sa racine : cible JSON x86_64-bouchaud_os + `build-std = core,alloc,...`.
# Les commandes Cargo lancees par CMake depuis un build situe sous ce depot
# remontent l'arborescence et heritent de cette configuration. Pour Ladybird,
# c'est incorrect : upstream demande son propre toolchain hote et doit utiliser
# la std precompilee de x86_64-unknown-linux-gnu. L'heritage de build-std faisait
# charger simultanement le `core` du toolchain et un `core` reconstruit, d'ou
# E0152 duplicate lang item `sized` dans LibUnicode.
#
# On epingle donc explicitement le toolchain declare par Ladybird et on masque
# temporairement UNIQUEMENT la config Cargo du noyau pendant configure/build.
# Un trap la restaure meme si CMake/Ninja/Cargo echoue.
LADYBIRD_RUST_TOOLCHAIN=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$SRC/rust-toolchain.toml" | awk 'NR<=1')
[ -n "$LADYBIRD_RUST_TOOLCHAIN" ] || {
    echo "toolchain Rust Ladybird introuvable dans $SRC/rust-toolchain.toml" >&2
    exit 1
}
say "Rust Ladybird : $LADYBIRD_RUST_TOOLCHAIN"
# P19_RUST_TOOLCHAIN_ADAPTIVE_V1
# WSL --exec bash does not load .profile; a user-installed rustup can be hidden.
export PATH="$HOME/.cargo/bin:$PATH"
if command -v rustup >/dev/null 2>&1; then
    if ! rustup run "$LADYBIRD_RUST_TOOLCHAIN" rustc --version >/dev/null 2>&1; then
        rustup toolchain install "$LADYBIRD_RUST_TOOLCHAIN" --profile minimal >/dev/null
    fi
    export RUSTUP_TOOLCHAIN="$LADYBIRD_RUST_TOOLCHAIN"
    say "P19_RUSTUP_TOOLCHAIN_VERIFIED=$LADYBIRD_RUST_TOOLCHAIN"
else
    # Ubuntu can provide the exact pinned compiler without rustup. Accept it
    # only with the correct host standard library and an available Cargo.
    installed_release=$(rustc -vV | sed -n 's/^release: //p' | awk 'NR<=1')
    if [ "$installed_release" != "$LADYBIRD_RUST_TOOLCHAIN" ]; then
        echo "P19_RUST_TOOLCHAIN_MISSING: rustup unavailable, rustc=$installed_release expected=$LADYBIRD_RUST_TOOLCHAIN" >&2
        echo 'Use the P19 preflight installer before re-running this build.' >&2
        exit 42
    fi
    command -v cargo >/dev/null 2>&1 || { echo 'P19_CARGO_MISSING' >&2; exit 42; }
    rust_host_libdir=$(rustc --print target-libdir)
    if ! compgen -G "$rust_host_libdir/libstd-*.rlib" >/dev/null; then
        echo "P19_RUST_HOST_STD_MISSING=$rust_host_libdir" >&2
        exit 42
    fi
    say "P19_SYSTEM_RUST_VERIFIED=$installed_release"
fi

ROOT_CARGO_CONFIG="$ROOT/.cargo/config.toml"
ROOT_CARGO_CONFIG_SAVED="$ROOT/.cargo/config.toml.bouchaud-kernel-saved"
restore_bouchaud_cargo_config() {
    if [ -f "$ROOT_CARGO_CONFIG_SAVED" ]; then
        mv -f "$ROOT_CARGO_CONFIG_SAVED" "$ROOT_CARGO_CONFIG"
    fi
}
report_ccache() {
    ccache --show-stats || true
}
trap 'report_ccache; restore_bouchaud_cargo_config' EXIT
if [ -f "$ROOT_CARGO_CONFIG" ]; then
    mv "$ROOT_CARGO_CONFIG" "$ROOT_CARGO_CONFIG_SAVED"
fi

# Preflight : le rustc vu par CMake/Cargo doit maintenant etre celui de
# Ladybird, et aucune cible Bouchaud ne doit etre injectee par l'environnement.
rustc -vV | tee "$BUILD/rustc-version.txt"
rustc -vV | grep -F "release: $LADYBIRD_RUST_TOOLCHAIN"
if env | grep '^CARGO_BUILD_TARGET=.*bouchaud' >/dev/null; then
    echo "CARGO_BUILD_TARGET Bouchaud fuit encore dans le build Ladybird" >&2
    exit 1
fi

# Plusieurs configs CMake produites par vcpkg (notamment harfbuzzConfig.cmake)
# ne sont pas totalement relocatables : elles reconstruisent leurs chemins avec
# VCPKG_INSTALLED_DIR/_VCPKG_INSTALLED_DIR + VCPKG_TARGET_TRIPLET. Comme nous
# consommons les archives vcpkg depuis un CMake Ladybird externe au toolchain
# vcpkg, ces variables seraient sinon vides et HarfBuzz annoncerait par exemple
# `//include/harfbuzz`.
#
# On fournit donc explicitement le contexte de l'install root sans activer le
# toolchain vcpkg ni son mode manifeste : la resolution/reconstruction des 78
# dependances reste entierement sous le controle de browser-vcpkg.sh.
[ -d "$VCPKG/include/harfbuzz" ] || {
    echo "headers HarfBuzz absents: $VCPKG/include/harfbuzz" >&2
    exit 1
}
[ -f "$VCPKG/lib/libharfbuzz.a" ] || {
    echo "archive HarfBuzz absente: $VCPKG/lib/libharfbuzz.a" >&2
    exit 1
}

# Certains outils generateurs de Lagom/Ladybird lient mimalloc par son nom
# (`-lmimalloc`) au lieu d'une archive absolue. CMAKE_PREFIX_PATH permet bien de
# trouver le package, mais n'ajoute pas a lui seul le repertoire a la recherche
# link-time de `ld.lld`. LIBRARY_PATH + CMAKE_LIBRARY_PATH donnent ce chemin aux
# outils hote sans leur imposer le format static-pie de Bouchaud.
MIMALLOC_ARCHIVE="$VCPKG/lib/libmimalloc.a"
[ -f "$MIMALLOC_ARCHIVE" ] || {
    echo "archive mimalloc absente: $MIMALLOC_ARCHIVE" >&2
    find "$VCPKG/lib" -maxdepth 1 -iname '*mimalloc*' -print >&2 || true
    exit 1
}
export LIBRARY_PATH="$VCPKG/lib${LIBRARY_PATH:+:$LIBRARY_PATH}"

say "== configure Ladybird services-only / Bouchaud =="
printf '  vcpkg install root : %s\n' "$VCPKG_INSTALLED_ROOT"
printf '  vcpkg triplet      : %s\n' "$VCPKG_TRIPLET"
printf '  rust toolchain     : %s\n' "$LADYBIRD_RUST_TOOLCHAIN"
printf '  C compiler         : %s\n' "$CLANG"
printf '  C++ compiler       : %s\n' "$CLANGXX"
cmake -S "$SRC" -B "$BUILD" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_C_COMPILER="$CLANG" \
    -DCMAKE_CXX_COMPILER="$CLANGXX" \
    -DCMAKE_C_COMPILER_LAUNCHER="$CCACHE" \
    -DCMAKE_CXX_COMPILER_LAUNCHER="$CCACHE" \
    -DCMAKE_AR="$LLVM_AR" \
    -DCMAKE_RANLIB="$LLVM_RANLIB" \
    -DCMAKE_LINKER="$LLD" \
    -DCMAKE_PREFIX_PATH="$VCPKG" \
    -DCMAKE_LIBRARY_PATH="$VCPKG/lib" \
    -DVCPKG_INSTALLED_DIR="$VCPKG_INSTALLED_ROOT" \
    -D_VCPKG_INSTALLED_DIR="$VCPKG_INSTALLED_ROOT" \
    -DVCPKG_TARGET_TRIPLET="$VCPKG_TRIPLET" \
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DCMAKE_CXX_FLAGS="-Wno-error=invalid-constexpr $TAILLE_CXX${PGO_FLAGS:+ $PGO_FLAGS}" \
    -DBUILD_SHARED_LIBS=OFF \
    -DBUILD_TESTING=OFF \
    -DENABLE_GUI_TARGETS=ON \
    -DBOUCHAUD_SERVICES_ONLY=ON \
    -DBOUCHAUD_PORT=ON \
    -DBOUCHAUD_VULKAN_COMPOSITOR="$VULKAN_COMPOSITOR" \
    -DENABLE_CLANG_PLUGINS=OFF \
    -DENABLE_LTO_FOR_RELEASE=OFF \
    -DENABLE_INSTALL_FREEDESKTOP_FILES=OFF \
    -DLADYBIRD_ENABLE_CPPTRACE=OFF \
    -DLAGOM_USE_LINKER=lld \
    -DCMAKE_EXE_LINKER_FLAGS="-L$VCPKG/lib $TAILLE_LIEN"

# Ladybird construit plusieurs executables uniquement pour LA MACHINE HOTE.
# Le run #39 a montre que generate_interpreter_layout se liait puis segfaultait
# car notre ancien -static-pie global contaminait aussi ce generateur Ubuntu.
# Valider explicitement la separation host/target avant de lancer les 2762 jobs.
say "== preflight generate_interpreter_layout (host Ubuntu) =="
cmake --build "$BUILD" --parallel "${BO_JOBS:-$(nproc)}" --target generate_interpreter_layout
GEN_LAYOUT="$BUILD/bin/generate_interpreter_layout"
[ -x "$GEN_LAYOUT" ] || { echo "generate_interpreter_layout non produit" >&2; exit 1; }
file "$GEN_LAYOUT" | tee "$BUILD/generate-interpreter-layout.file.txt"
if ! readelf -l "$GEN_LAYOUT" | grep 'INTERP' >/dev/null; then
    echo "ERREUR: generate_interpreter_layout n'est pas un executable hote dynamique; un flag Bouchaud fuit encore" >&2
    readelf -l "$GEN_LAYOUT" >&2 || true
    exit 1
fi
HOST_LAYOUT="$BUILD/generate-interpreter-layout-preflight.conf"
(ulimit -c 0; "$GEN_LAYOUT" > "$HOST_LAYOUT") || {
    status=$?
    echo "ERREUR: generate_interpreter_layout plante sur le runner (status=$status)" >&2
    ldd "$GEN_LAYOUT" >&2 || true
    exit "$status"
}
[ -s "$HOST_LAYOUT" ] || { echo "generate_interpreter_layout a produit un fichier vide" >&2; exit 1; }
grep -q '^const OBJECT_SIZE = ' "$HOST_LAYOUT" || {
    echo "sortie generate_interpreter_layout invalide (OBJECT_SIZE absent)" >&2
    head -n 40 "$HOST_LAYOUT" >&2 || true
    exit 1
}
ok "generateur LibJS hote valide"

if [[ "$VULKAN_COMPOSITOR" == ON ]]; then
    cmake --build "$BUILD" --parallel "${BO_JOBS:-$(nproc)}" --target BouchaudSurfaceTest
fi

say "== build WebContent + services =="
# Pendant le portage on veut decouvrir en un seul run toutes les incompatibilites
# independantes, au lieu de faire un cycle CI par fichier. Ninja -k 0 continue
# donc tant qu'il reste une cible qui peut etre construite. Le build reste en
# echec a la fin si des erreurs subsistent : on ne masque pas les vraies erreurs,
# on les collecte simplement en lot.
#
# invalid-constexpr est temporairement demote de -Werror ci-dessus : le run #30
# montre que ce diagnostic Clang touche AK::Optional<Utf16String> dans l'upstream
# epingle. Il reste visible comme warning, sans couper la traversee Ninja.
cmake --build "$BUILD" --parallel "${BO_JOBS:-$(nproc)}" \
    --target WebContent RequestServer ImageDecoder WebWorker Compositor WebDriver BouchaudBrowserHost \
    -- -k 0

# ImageDecoder n'est plus facultatif : c'est lui qui installe
# `Web::Platform::ImageCodecPlugin` dans WebContent, et sans greffon la
# premiere image d'un vrai site fait tomber `VERIFY(s_the)`. Un build qui ne le
# produit pas doit echouer ici, pas vingt-cinq minutes plus tard dans QEMU.
#
# Le target GPU upstream est `Compositor`, pas `WebContentCompositor` ; on ne le
# construit volontairement pas ici car Bouchaud vise Skia CPU -> surface
# partagee -> gestionnaire de fenetres, sans ANGLE/OpenGL.
# Compositor est construit mais **pas encore lance** : il debloque le canvas 2D
# (voir docs/ladybird/AUDIT_INTEGRATION.md section 4) et n'exige pas de GPU —
# `main.cpp` n'ouvre un contexte que si `--force-cpu-painting` est absent. Le
# construire ici donne sa taille reelle a l'etape suivante, qui devra decider
# de l'embarquer ou non dans un disque deja proche de son plafond.

OUT="$ROOT/third_party/native-browser-bouchaud"
if [[ "$VULKAN_COMPOSITOR" == ON ]]; then OUT="$OUT-vulkan"; fi
if [[ "${BO_PGO:-}" == genere ]]; then OUT="$OUT-pgo"; fi
rm -rf "$OUT"
mkdir -p "$OUT"
find "$BUILD" -type f \( -name WebContent -o -name RequestServer -o -name ImageDecoder -o -name WebWorker -o -name Compositor -o -name WebDriver -o -name BouchaudBrowserHost \) -perm -111 -exec cp -f {} "$OUT/" \;

[ -x "$OUT/WebContent" ] || { echo "WebContent non produit" >&2; exit 1; }

# BOUCHAUD_CRANELIFT_STATIQUE_V1 : l'auxiliaire du JIT WebAssembly de
# LibWasm. Celui que construit l'amont (cmake) est lie a glibc et vit dans
# $BUILD/bin, chemin fige dans l'executable : inutilisable sur Bouchaud. On
# construit le MEME crate (Libraries/LibWasm/Rust, binaire cranelift-compiler)
# avec la chaine Rust epinglee par Ladybird, en musl static-pie (aucun
# PT_INTERP, comme les services), et on le livre a cote de WebContent :
# LibWasm l'y trouve (« sibling-of-self »), le noyau n'autorise un moteur de
# rendu a lancer que ce chemin (BOUCHAUD_RENDU_AUXILIAIRE_WASM_V1).
say "== cranelift-compiler statique (musl, static-pie) =="
rustup target add --toolchain "$LADYBIRD_RUST_TOOLCHAIN" x86_64-unknown-linux-musl >/dev/null
( cd "$SRC" && CARGO_TARGET_DIR="$BUILD/cranelift-bouchaud" \
    RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=pie" \
    cargo +"$LADYBIRD_RUST_TOOLCHAIN" build --release --locked -p libwasm_cranelift \
      --bin cranelift-compiler --target x86_64-unknown-linux-musl )
cp -f "$BUILD/cranelift-bouchaud/x86_64-unknown-linux-musl/release/cranelift-compiler" "$OUT/cranelift-compiler"
if readelf -l "$OUT/cranelift-compiler" | grep INTERP >/dev/null; then
    echo "ERREUR: cranelift-compiler demande un interpreteur ELF dynamique" >&2
    exit 1
fi

# BOUCHAUD_SERVICES_UNIQUES_V2 -- l'executable multi-appels, EXPERIMENTAL.
#
# Construit APRES les services separes et sans pouvoir les casser : un echec
# est publie et l'artefact reste celui d'avant. Garde : deux services ne
# doivent definir aucun symbole global FORT commun (le lien
# `--allow-multiple-definition` en garderait un en silence). V2 examine, par
# service, TOUS ses objets (`bouchaud_<service>`) et sa bibliotheque propre
# `lib<service>service.a`, pas seulement l'enveloppe de `main.cpp` ; seuls
# les points d'entree renommes `bouchaud_main_*` sont propres a chacun.
bouchaud_symboles_forts() {
    nm --defined-only -g "$@" 2>/dev/null \
        | awk 'NF == 3 && $2 ~ /^[TDBR]$/ && $3 !~ /bouchaud_main_/ {print $3}' | sort -u
}
if cmake --build "$BUILD" --parallel "${BO_JOBS:-$(nproc)}" --target BouchaudServices; then
    UNIQUE=$(find "$BUILD" -type f -name BouchaudServices -perm -111 -print -quit)
    TOUS=""
    for bas in webcontent webworker compositor imagedecoder requestserver bouchaudbrowserhost; do
        mapfile -t fichiers < <(find "$BUILD" \( -path "*/bouchaud_${bas}.dir/*" -name '*.o' \) -o -name "lib${bas}service.a")
        [ "${#fichiers[@]}" -gt 0 ] || { TOUS="$TOUS objets_absents_$bas"; continue; }
        TOUS="$TOUS
$(bouchaud_symboles_forts "${fichiers[@]}")"
    done
    DOUBLONS=$(printf '%s\n' "$TOUS" | sed '/^$/d' | sort | uniq -d)
    case "$TOUS" in *objets_absents_*) DOUBLONS="$DOUBLONS $(printf '%s' "$TOUS" | grep -o 'objets_absents_[a-z]*')";; esac
    # Garde fonctionnelle (les binaires sont des ELF Linux static-pie) : chaque
    # service appele SOUS SON NOM via l'executable unique doit rendre la meme
    # sortie `--help` et le meme code que l'executable separe -- dispatch
    # argv[0], parseur d'arguments propre au service, initialisations
    # statiques. BrowserHost n'a pas de `--help` (il lancerait le navigateur) :
    # le smoke le couvre. Un nom inconnu doit rendre 127.
    ECARTS=""
    if [ -n "$UNIQUE" ] && [ -z "$DOUBLONS" ]; then
        GARDE=$(mktemp -d)
        mkdir -p "$GARDE/separe" "$GARDE/unique"
        for s in WebContent WebWorker Compositor RequestServer ImageDecoder; do
            ln -sf "$OUT/$s" "$GARDE/separe/$s"
            ln -sf "$UNIQUE" "$GARDE/unique/$s"
            a=$(cd "$GARDE/separe" && timeout 30 "./$s" --help 2>&1; echo "code=$?")
            b=$(cd "$GARDE/unique" && timeout 30 "./$s" --help 2>&1; echo "code=$?")
            if [ "$a" = "$b" ]; then
                echo "BOUCHAUD_SERVICES_UNIQUES_DISPATCH service=$s identique=1 $(printf '%s' "$b" | tail -1)"
            else
                ECARTS="$ECARTS $s"
                diff <(printf '%s\n' "$a") <(printf '%s\n' "$b") | head -10 >&2 || true
            fi
        done
        ln -sf "$UNIQUE" "$GARDE/unique/ServiceInconnu"
        # `set -e` : le 127 ATTENDU ne doit pas terminer le script (runs
        # 45461280743 et 45476169319 : binaire construit, 5/5 identiques, puis
        # sortie 127 du script lui-meme, avant BOUCHAUD_SERVICES_UNIQUES_CONSTRUIT).
        code=0
        (cd "$GARDE/unique" && timeout 30 ./ServiceInconnu >/dev/null 2>&1) || code=$?
        [ "$code" = 127 ] || ECARTS="$ECARTS inconnu_code=$code"
        rm -rf "$GARDE"
    fi
    if [ -n "$UNIQUE" ] && [ -z "$DOUBLONS" ] && [ -z "$ECARTS" ]; then
        cp -f "$UNIQUE" "$OUT/BouchaudServices"
        echo "BOUCHAUD_SERVICES_UNIQUES_CONSTRUIT octets=$(stat -c %s "$OUT/BouchaudServices") symboles_forts=$(printf '%s\n' "$TOUS" | sed '/^$/d' | wc -l) doublons=0 dispatch=5/5"
    elif [ -n "$ECARTS" ]; then
        echo "BOUCHAUD_SERVICES_UNIQUES_REFUSE dispatch_ecarts=$ECARTS" >&2
    else
        echo "BOUCHAUD_SERVICES_UNIQUES_REFUSE binaire=${UNIQUE:-absent} doublons=$(echo "$DOUBLONS" | head -20 | tr '\n' ' ')" >&2
    fi
else
    echo "BOUCHAUD_SERVICES_UNIQUES_ECHEC construction : artefact inchange" >&2
fi
# BOUCHAUD_C22_NATIVE_POSTGC_V20_BINARY_GUARD: fail-closed on emitted executable,
# not just on source strings or stale source-tree markers.
python3 - "$OUT/WebContent" <<'PY_C22_WEB_BINARY_GUARD'
from pathlib import Path
import hashlib,sys
p=Path(sys.argv[1])
if not p.is_file() or p.stat().st_size == 0:
    raise SystemExit('C22_NATIVE_BINARY_GUARD_FAIL WebContent missing')
s=p.read_bytes()
required=[b'after_discard_gc scheduled=1 version=V20',
          b'after_discard_gc deferred=0 completed=1 version=V20']
missing=[v.decode() for v in required if v not in s]
if missing:
    raise SystemExit('C22_NATIVE_BINARY_GUARD_FAIL missing=' + repr(missing))
print('C22_NATIVE_BINARY_GUARD_OK sha256='+hashlib.sha256(s).hexdigest())
PY_C22_WEB_BINARY_GUARD
[ -x "$OUT/RequestServer" ] || { echo "RequestServer non produit (reseau requis)" >&2; exit 1; }
[ -x "$OUT/ImageDecoder" ] || { echo "ImageDecoder non produit (images requises)" >&2; exit 1; }
[ -x "$OUT/BouchaudBrowserHost" ] || { echo "BouchaudBrowserHost non produit" >&2; exit 1; }
[ -x "$OUT/Compositor" ] || { echo "Compositor non produit (Browser Host requis)" >&2; exit 1; }
[ -x "$OUT/WebWorker" ] || { echo "WebWorker non produit (Browser Host requis)" >&2; exit 1; }
[ -x "$OUT/BouchaudBrowserHost" ] || { echo "BouchaudBrowserHost non produit" >&2; exit 1; }
printf 'Bouchaud Ladybird M9 capable
pinned=%s
' "$(git -C "$LB" rev-parse HEAD)" > "$OUT/M9_CAPABLE"
file "$OUT/WebContent" | tee "$OUT/file.txt"
if [ -d "$SRC/Base/res" ]; then
    mkdir -p "$OUT/resources"
    cp -a "$SRC/Base/res/." "$OUT/resources/"
fi

# La configuration fontconfig voyage avec les ressources : elle designe le
# repertoire de polices qu'on vient d'y copier, et les deux doivent arriver
# ensemble sur le disque Bouchaud. Voir tools/ladybird/fontconfig/fonts.conf.
mkdir -p "$OUT/resources/fontconfig"
cp -f "$ROOT/tools/ladybird/start.html" "$OUT/resources/bouchaud-start.html"
cp -f "$ROOT/tools/ladybird/fontconfig/fonts.conf" "$OUT/resources/fontconfig/fonts.conf"
# Listes du bloqueur de publicite (tools/ladybird/blocage/LISEZMOI.md).
mkdir -p "$OUT/resources/blocage"
for liste in easylist liste_fr; do
    gzip -dc "$ROOT/tools/ladybird/blocage/$liste.txt.gz" > "$OUT/resources/blocage/$liste.txt"
done

# Le DWARF des runtimes n'a aucun lecteur dans Bouchaud OS.
#
# Ladybird se construit avec ses informations de debogage meme en Release, et
# elles pesent l'essentiel du binaire : les sept runtimes non depouilles font
# ensemble ~1,41 Gio, soit une image de 1,50 Gio la ou `src/fs/tar.rs` n'indexe
# que les premiers 768 Mio du disque de donnees. Le run 32419136798 s'est arrete
# exactement la (« platform disk: 1613805568 bytes »).
#
# Rien dans le guest ne consomme ce DWARF : LADYBIRD_ENABLE_CPPTRACE est OFF, il
# n'y a pas de debogueur sous Bouchaud, et l'edition de liens statique-PIE ne
# resout aucun symbole a l'execution. `--strip-debug` retire donc uniquement les
# sections `.debug_*`, qui ne sont pas SHF_ALLOC : les segments PT_LOAD, PT_TLS,
# PT_DYNAMIC et les relocations que le demarrage static-pie s'applique a lui-meme
# restent intacts, et `.symtab` est conserve pour pouvoir encore nommer une
# adresse hors ligne.
#
# Les binaires non depouilles restent disponibles dans "$BUILD/bin" -- que la CI
# met en cache -- pour symboliser un plantage a posteriori.
# BO_KEEP_LADYBIRD_DEBUG=1 desactive volontairement ce depouillement.
STRIP=$(command -v "llvm-strip-${LLVM_VERSION}" || command -v llvm-strip || command -v strip || true)
if [ "${BO_KEEP_LADYBIRD_DEBUG:-0}" = "1" ]; then
    say "depouillement desactive (BO_KEEP_LADYBIRD_DEBUG=1) : image de disque probablement hors plafond"
elif [ -z "$STRIP" ]; then
    echo "ERREUR: aucun llvm-strip/strip disponible ; les runtimes non depouilles ne tiennent pas dans l'archive Bouchaud" >&2
    exit 1
else
    say "== depouillement DWARF des runtimes (${STRIP##*/}) =="
    for runtime in WebContent RequestServer ImageDecoder WebWorker Compositor WebDriver BouchaudBrowserHost cranelift-compiler; do
        [ -x "$OUT/$runtime" ] || continue
        avant=$(stat -c '%s' "$OUT/$runtime")
        "$STRIP" --strip-debug "$OUT/$runtime"
        apres=$(stat -c '%s' "$OUT/$runtime")
        printf '  %-20s %12s -> %12s octets\n' "$runtime" "$avant" "$apres"
    done
fi

# `file` peut varier selon la version du runner; readelf est l'invariant utile
# pour Bouchaud : aucun PT_INTERP ne doit demander ld-linux au demarrage.
for runtime in WebContent RequestServer ImageDecoder WebWorker Compositor WebDriver BouchaudBrowserHost cranelift-compiler; do
    [ -x "$OUT/$runtime" ] || continue
    file "$OUT/$runtime" | tee "$OUT/$runtime.file.txt"
    if readelf -l "$OUT/$runtime" | grep 'INTERP' >/dev/null; then
        if [[ "$VULKAN_COMPOSITOR" == OFF ]]; then
            echo "ERREUR: $runtime contient encore un interpreteur ELF dynamique" >&2
            readelf -l "$OUT/$runtime" >&2 || true
            exit 1
        fi
    elif [[ "$VULKAN_COMPOSITOR" == ON ]]; then
        echo "ERREUR: $runtime est incompatible avec le Vulkan Loader dynamique" >&2
        exit 1
    fi
done

# La charge utile doit tenir dans ce que le noyau sait indexer. On le verifie
# ici, ou la correction est possible, plutot que dans mkdisk.sh vingt minutes
# plus tard -- et avec les tailles exactes, jamais par troncature.
#
# Le plafond reel est MAX_ARCHIVE_DISK_SIZE (2 Gio, src/fs/tar.rs). On garde
# une marge de 64 Mio pour l'en-tete TAR, l'autorun, les certificats et le
# `webcontent-bootstrap` que l'etape suivante ajoutera.
CHARGE=$(du -sb "$OUT" | cut -f1)
PLAFOND=$(( (2048 - 64) * 1024 * 1024 ))
printf 'charge utile Bouchaud : %s octets (%s Mio), plafond %s octets (%s Mio)\n' \
    "$CHARGE" "$((CHARGE / 1024 / 1024))" "$PLAFOND" "$((PLAFOND / 1024 / 1024))"
if [ "$CHARGE" -gt "$PLAFOND" ]; then
    echo "ERREUR: la charge utile depasse ce que src/fs/tar.rs sait indexer sur hdb" >&2
    du -b "$OUT"/* | sort -rn | awk 'NR<=12' >&2 || true
    exit 1
fi

# Le masque Cargo n'est utile que pour le build Ladybird. Restaurer avant la
# sortie normale rend aussi l'etat du checkout explicite pour les etapes CI
# suivantes ; le trap reste la garantie en cas de sortie anticipee.
report_ccache
restore_bouchaud_cargo_config
trap - EXIT

ok "WebContent natif pret : $OUT/WebContent"
ls -lh "$OUT"
