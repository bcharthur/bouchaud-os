#!/usr/bin/env bash
# Stage du volume RustRover, reconstruit depuis les distributions officielles.
#   prepare_atelier_ide.sh TRAVAIL SORTIE_NEUVE [SHA_MAIN]
# TRAVAIL garde les archives verifiees. SORTIE reste hors du depot.
set -euo pipefail
ici=$(cd "$(dirname "$0")" && pwd)
travail=$(mkdir -p "$1" && cd "$1" && pwd)
out=${2:?sortie neuve}
sha=${3:-}
version=2026.3.2
somme_rr=6ad687d620a4
alpine=https://dl-cdn.alpinelinux.org/alpine/v3.23
cle=alpine-devel@lists.alpinelinux.org-6165ee59.rsa.pub
codex=rust-v0.177.4
somme_codex=ce7f935d57c42f85e579062da33705e99bd1f88dd174d2abd866db077e63d22c
mkdir "$out"
out=$(cd "$out" && pwd)
cd "$travail"

telecharge() { [ -f "$2" ] || { curl -fsSL --proto '=https' -o "$2.partiel" "$1" && mv "$2.partiel" "$2"; }; }

# --- racine Alpine, chaque paquet verifie par apk contre la cle officielle
mkdir -p cles apk
telecharge "https://alpinelinux.org/keys/$cle" "cles/$cle"
# Alpine ne garde que la derniere revision d'une branche : son nom se lit dans la
# liste. La signature, elle, reste verifiee plus bas.
apk=$(curl -fsSL --proto '=https' "$alpine/main/x86_64/" | grep -oE 'apk-tools-static-[0-9][0-9A-Za-z.-]*\.apk' | sort -uV | tail -1)
[ -n "$apk" ] || { echo "outil apk introuvable dans $alpine/main/x86_64/" >&2; exit 1; }
telecharge "$alpine/main/x86_64/$apk" "apk/$apk"
[ -x apk.static ] || { tar -xzf "apk/$apk" -C apk sbin/apk.static 2>/dev/null; cp apk/sbin/apk.static .; }
./apk.static --keys-dir "$travail/cles" verify "apk/$apk" >/dev/null
if [ ! -d alpine/usr/lib/jvm ]; then
  mkdir -p alpine
  ./apk.static --arch x86_64 -X "$alpine/main" -X "$alpine/community" --keys-dir "$travail/cles" \
    --root "$travail/alpine" --initdb --usermode --no-scripts --no-chown add \
    openjdk25-jre xvfb xkbcomp xkeyboard-config font-misc-misc font-cursor-misc font-dejavu \
    fontconfig libxtst libxi libxrender busybox-binsh ca-certificates-bundle \
    git less ripgrep github-cli jq bash
fi
(cd alpine && tar --exclude=./etc/apk --exclude=./lib/apk --exclude=./var --exclude=./proc --exclude=./dev -cf - .) | tar -xf - -C "$out"

# --- magasin Java : les ancres du paquet ca-certificates, rien d'autre
cacerts=$out/usr/lib/jvm/java-25-openjdk/lib/security/cacerts
rm -f "$cacerts"
python3 - "$out/etc/ssl/certs/ca-certificates.crt" "$cacerts" <<'P'
import hashlib, pathlib, re, struct, ssl, sys, time
# JKS : magic, version, entrees de confiance, puis SHA-1 du magasin sale par le mot de passe.
pems = re.findall(r"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----", pathlib.Path(sys.argv[1]).read_text(), re.S)
utf = lambda s: struct.pack(">H", len(s)) + s.encode()
o = struct.pack(">III", 0xFEEDFEED, 2, len(pems))
for i, p in enumerate(pems):
    der = ssl.PEM_cert_to_DER_cert(p)
    o += struct.pack(">I", 2) + utf(f"ca{i}") + struct.pack(">Q", int(time.time() * 1000)) + utf("X.509") + struct.pack(">I", len(der)) + der
mdp = "changeit".encode("utf-16-be")
pathlib.Path(sys.argv[2]).write_bytes(o + hashlib.sha1(mdp + b"Mighty Aphrodite" + o).digest())
print("CACERTS", len(pems))
P

# --- RustRover, somme publiee par JetBrains ; seuls les plugins retenus
tgz=runtimes/RustRover-$version.tar.gz
telecharge "https://download.jetbrains.com/rustrover/RustRover-$version.tar.gz" "$tgz"
telecharge "https://download.jetbrains.com/rustrover/RustRover-$version.tar.gz.sha256" "$tgz.sha256"
[ "$(cut -d' ' -f1 "$tgz.sha256")" = "$(sha256sum "$tgz" | cut -d' ' -f1)" ]
case "$(sha256sum "$tgz")" in "$somme_rr"*) ;; *) echo "RUSTROVER_SOMME_INATTENDUE" >&2; exit 1;; esac
[ -d "rr/RustRover-$version" ] || { mkdir -p rr; tar -xzf "$tgz" -C rr; }
ide=$out/opt/rustrover
mkdir -p "$ide/plugins"
for d in bin lib license modules product-info.json build.txt; do cp -rL "rr/RustRover-$version/$d" "$ide/"; done
cp "rr/RustRover-$version/plugins/plugin-classpath.txt" "$ide/plugins/"
while read -r p; do cp -rL "rr/RustRover-$version/plugins/$p" "$ide/plugins/"; done < "$ici/rustrover.plugins"
# Moteur Chromium et caches regenerables : hors du budget memoire du volume.
rm -rf "$ide/bin/gdb" "$ide/bin/lldb" "$ide/plugins/jcef-plugin/jcef" "$ide/jbr" "$ide/plugins/intellij-rust/caches/crates-local-index.zip"

# --- Codex statique musl
telecharge "https://github.com/openai/codex/releases/download/$codex/codex-x86_64-unknown-linux-musl.tar.gz" runtimes/codex.tgz
echo "$somme_codex  runtimes/codex.tgz" | sha256sum -c --quiet -
tar -xzf runtimes/codex.tgz -C "$out/usr/bin" codex-x86_64-unknown-linux-musl
mv "$out/usr/bin/codex-x86_64-unknown-linux-musl" "$out/usr/bin/codex"

"$ici/materialise_liens.sh" "$out"
# Les deux copies versionnees d'une bibliotheque chargent le meme contenu : garder le SONAME.
find "$out/usr/lib" -maxdepth 1 -type f -name '*.so.*' | while read -r f; do
  so=$(readelf -d "$f" 2>/dev/null | sed -n 's/.*SONAME.*\[\(.*\)\]/\1/p')
  [ -n "$so" ] && [ "$so" != "$(basename "$f")" ] && cmp -s "$f" "$out/usr/lib/$so" && rm "$f" || true
done
rm -rf "$out/usr/lib/llvm21" "$out/usr/lib/libLLVM-21.so"
rm -f "$out"/lib/ld-musl* "$out"/lib/libc.musl* "$out"/usr/lib/jvm/java-25-openjdk/lib/server/*.jsa
[ -z "$sha" ] || "$ici/../ci/rustrover/prepare.sh" "$out" "$sha"
python3 "$ici/prepare_rustrover.py" "$out" --jit-c1
du -sm "$out" | sed 's/^/STAGE_IDE_Mo /'
