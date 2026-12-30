#!/usr/bin/env bash
# BOUCHAUD_PYTHON_ANNEAU3_V1 -- `python3` est le vrai CPython, en anneau 3.
#
#   run_python_disque.sh BOOTIMAGE
#
# Le noyau a longtemps porte son propre Python (RustPython en WebAssembly,
# interprete par wasmi en anneau 0). La commande interne masquait en plus le
# vrai `python3` des paquets. Il n'y en a plus qu'un : le programme trouve dans
# PATH. Ce banc prouve les deux faces, sur le disque de donnees :
#
#   avec : CPython calcule, ecrit et relit un fichier, son code de sortie
#          arrive au shell, `pip` repond ;
#   sans : refus nomme (« commande inconnue »), la session continue.
#
# PYTHON_RACINE : une racine deja preparee (usr/bin/python3...) ; sinon les
# paquets Alpine sont telecharges et verifies contre la cle officielle.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_python_disque.sh BOOTIMAGE}
OUT=${OUT:-python-disque}
rm -rf "$OUT"
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)

taille_boot=$(stat -c %s "$BOOT")
echo "bootimage : $taille_boot octets"
if [ "$taille_boot" -ge $((20 * 1024 * 1024)) ]; then
  echo "PYTHON_ECHEC bootimage de $taille_boot octets : un gros binaire y est revenu" >&2
  exit 1
fi

prepare_racine() {  # paquets Alpine, signatures verifiees par apk
  local alpine=https://dl-cdn.alpinelinux.org/alpine/v3.23 travail="$OUT/alpine"
  # La version de cet outil change dans la branche stable : son nom est lu.
  local apk; apk=$(curl -fsSL --retry 5 --retry-all-errors "$alpine/main/x86_64/" | grep -oE 'apk-tools-static-[0-9][0-9A-Za-z.-]*\.apk' | sort -uV | tail -1)
  [ -n "$apk" ] || { echo "PYTHON_ECHEC outil apk introuvable" >&2; exit 1; }
  local cle=alpine-devel@lists.alpinelinux.org-6165ee59.rsa.pub
  mkdir -p "$travail/cles"
  curl -fsSL --retry 5 --retry-all-errors -o "$travail/cles/$cle" "https://alpinelinux.org/keys/$cle"
  curl -fsSL --retry 5 --retry-all-errors -o "$travail/$apk" "$alpine/main/x86_64/$apk"
  tar -xzf "$travail/$apk" -C "$travail" sbin/apk.static 2>/dev/null
  "$travail/sbin/apk.static" --keys-dir "$travail/cles" verify "$travail/$apk" >/dev/null
  "$travail/sbin/apk.static" --arch x86_64 -X "$alpine/main" -X "$alpine/community" \
    --keys-dir "$travail/cles" --root "$travail/racine" --initdb --usermode --no-scripts --no-chown \
    add python3 py3-pip >/dev/null
  PYTHON_RACINE=$travail/racine
}
[ -n "${PYTHON_RACINE:-}" ] || prepare_racine
test -e "$PYTHON_RACINE/usr/bin/python3" || { echo "PYTHON_ECHEC pas de python3 dans $PYTHON_RACINE" >&2; exit 1; }

cat > "$OUT/autorun" <<'FIN'
echo PYTHON_DEBUT
type python3
python3 -c "print('PYTHON_SOMME', sum(x*x for x in range(5)))"
python3 /essai.py un deux ; echo PYTHON_STATUT_ESSAI $?
python3 -c "raise SystemExit(42)" ; echo PYTHON_STATUT_42 $?
python3 -m pip --version
echo PYTHON_SESSION_VIVANTE
FIN
cat > "$OUT/essai.py" <<'FIN'
import hashlib, json, os, sys
assert sys.argv[1:] == ["un", "deux"], sys.argv
chemin = "/tmp/essai.json"
with open(chemin, "w") as f:
    json.dump({"valeur": [1, 2, 3]}, f)
with open(chemin) as f:
    assert json.load(f)["valeur"] == [1, 2, 3]
os.unlink(chemin)
print("PYTHON_ESSAI", sys.implementation.name, hashlib.sha256(b"bouchaud").hexdigest()[:16])
sys.exit(7)
FIN

fabrique() {  # fabrique IMAGE AVEC(0|1)
  python3 - "$1" "$2" "$PYTHON_RACINE" "$OUT" <<'PY'
import io, pathlib, sys, tarfile
image, avec, racine, sortie = sys.argv[1], sys.argv[2] == "1", pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4])
def ajoute(tar, nom, octets, mode=0o644):
    info = tarfile.TarInfo("./" + nom)
    info.size = len(octets); info.mode = mode
    tar.addfile(info, io.BytesIO(octets))
vus = set()
def dossiers(tar, nom):
    for d in reversed(pathlib.PurePosixPath(nom).parents):
        d = str(d)
        if d != "." and d not in vus:
            vus.add(d)
            info = tarfile.TarInfo("./" + d); info.type = tarfile.DIRTYPE; info.mode = 0o755
            tar.addfile(info)
with tarfile.open(image, "w", format=tarfile.USTAR_FORMAT) as tar:
    for nom in ("autorun", "essai.py"):
        ajoute(tar, nom, (sortie / nom).read_bytes())
    if avec:
        for f in sorted(racine.rglob("*")):
            nom = f.relative_to(racine).as_posix()
            garde = nom.startswith(("lib/", "usr/lib/")) or nom in (
                "usr/bin/python3", "usr/bin/pip3")
            if not garde or not f.is_file() or "__pycache__" in nom or "/apk/" in nom:
                continue
            dossiers(tar, nom)  # les liens sont suivis : le disque porte des fichiers
            ajoute(tar, nom, f.read_bytes(), 0o755 if f.stat().st_mode & 0o111 else 0o644)
with open(image, "ab") as f:
    f.write(b"\0" * ((-f.tell()) % 512 + 8 * 1024 * 1024))
PY
}

joue() {  # joue NOM
  local nom=$1 code
  set +e
  # Sans carte reseau : le DHCP du noyau ecrivait au milieu des lignes attendues.
  timeout 900 qemu-system-x86_64 ${QEMU_ACCEL:-} -nic none \
    -drive format=raw,file="$BOOT",snapshot=on \
    -drive format=raw,file="$OUT/$nom.img" \
    -m 2048 -display none -no-reboot \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    -serial file:"$OUT/$nom.log"
  code=$?
  set -e
  echo "[$nom] qemu exit=$code"
  if grep -aqE 'KERNEL PANIC|panicked at' "$OUT/$nom.log"; then
    echo "PYTHON_ECHEC panique noyau ($nom)" >&2
    grep -aE 'KERNEL PANIC|panicked at' "$OUT/$nom.log" >&2 || true
    exit 1
  fi
  exige "$nom" "PYTHON_SESSION_VIVANTE"
}
exige() {  # exige NOM TEXTE : la SORTIE de la commande, pas son echo « + ... »
  grep -aF "$2" "$OUT/$1.log" | grep -avF "+ " | tail -1 | grep -aF "$2" || {
    echo "PYTHON_ECHEC ($1) : « $2 » absent" >&2
    tail -40 "$OUT/$1.log" >&2
    exit 1
  }
}

fabrique "$OUT/avec.img" 1
fabrique "$OUT/sans.img" 0
joue avec
joue sans

exige avec "PYTHON_SOMME 30"
exige avec "PYTHON_ESSAI cpython $(printf bouchaud | sha256sum | cut -c1-16)"
exige avec "PYTHON_STATUT_ESSAI 7"
exige avec "PYTHON_STATUT_42 42"
exige avec "/site-packages/pip (python 3"
exige sans "python3: commande inconnue"
if grep -aqF "PYTHON_SOMME 30" "$OUT/sans.log"; then
  echo "PYTHON_ECHEC : Python a calcule sans etre sur le disque ?" >&2
  exit 1
fi
rm -rf "$OUT/alpine" "$OUT"/*.img
echo PYTHON_OK
