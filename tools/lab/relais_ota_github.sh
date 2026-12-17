#!/bin/sh
# BOUCHAUD_RELAIS_OTA_V1 -- OTA sans le PC : une release signee, recuperee par
# `gh` (deja connecte dans le terminal de l'IDE), servie sur la boucle locale
# a l'agent `bo-ota` de CE Trigkey.
#
#   sh tools/lab/relais_ota_github.sh release <etiquette>
#   sh tools/lab/relais_ota_github.sh run <numero-de-run> <nom-de-l-artefact>
#
# Puis, dans un autre terminal : `bo-update verifier`.
#
# Ce relais n'est qu'un TRANSPORT, non fiable : rien n'est installe ici. L'agent
# verifie la signature Ed25519 du manifeste contre les cles de confiance du
# noyau, l'anti-retour (sequence) et chaque partie par SHA-256 ; `updated` et le
# noyau revérifient avant d'ecrire un slot. Un fichier altere ou inconnu est
# refuse au telechargement ou a la signature. Aucun secret n'est lu, ecrit ni
# servi : le jeton de `gh` reste dans `gh`.
#
# Exige une image construite avec BO_OTA_SOURCE contenant
# `http://127.0.0.1:8099/rel` (voir docs/current/AUTO_DEVELOPPEMENT.md).
set -eu
DEPOT=bcharthur/bouchaud-os
PORT=${BO_RELAIS_PORT:-8099}
DIR=${BO_RELAIS_DIR:-/tmp/relais-ota}
NODE=${BO_NODE:-/usr/lib/node/bin/node}
SHA=${BO_SHA256SUM:-/bin/busybox sha256sum}
cas=${1:-}
rm -rf "$DIR"
mkdir -p "$DIR/rel"
case "$cas" in
    release)
        [ $# -eq 2 ] || { echo "usage : $0 release <etiquette>" >&2; exit 2; }
        gh release download "$2" -R "$DEPOT" -D "$DIR/rel" ;;
    run)
        [ $# -eq 3 ] || { echo "usage : $0 run <numero> <artefact>" >&2; exit 2; }
        gh run download "$2" -R "$DEPOT" -n "$3" -D "$DIR/rel" ;;
    *) echo "usage : $0 release <etiquette> | run <numero> <artefact>" >&2; exit 2 ;;
esac
cd "$DIR/rel"
[ -f SHA256SUMS ] && [ -f manifest ] && [ -f manifest.sig ] || { echo "RELAIS_REFUS release incomplete (SHA256SUMS, manifest, manifest.sig)" >&2; exit 1; }
# Controle de transport (l'integrite reelle est la signature, verifiee plus loin).
$SHA -c SHA256SUMS >/dev/null || { echo "RELAIS_REFUS SHA256SUMS ne correspond pas" >&2; exit 1; }
# Serveur de fichiers en lecture seule : GET sur un nom listé dans SHA256SUMS, rien d'autre.
exec "$NODE" --jitless -e '
const http = require("http"), fs = require("fs");
const noms = new Set(fs.readFileSync("SHA256SUMS", "utf8").split("\n")
  .map(l => l.trim().split(/\s+/).pop().replace(/^\*/, "")).filter(Boolean));
noms.add("SHA256SUMS");
http.createServer((rq, rs) => {
  const m = /^\/rel\/([A-Za-z0-9._-]+)$/.exec(rq.url || "");
  if (rq.method !== "GET" || !m || !noms.has(m[1]) || !fs.existsSync(m[1])) { rs.writeHead(404).end(); return; }
  const taille = fs.statSync(m[1]).size;
  rs.writeHead(200, {"Content-Length": taille, "Content-Type": "application/octet-stream"});
  fs.createReadStream(m[1]).pipe(rs);
}).listen(Number(process.argv[1]), "127.0.0.1", () => console.log("RELAIS_PRET " + noms.size + " fichiers ; ecoute sur 127.0.0.1:" + process.argv[1] + "/rel/"));
' "$PORT"
