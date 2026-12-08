#!/usr/bin/env bash
# BOUCHAUD_INSTALL_AUTONOME_V1 -- de la cle live au NVMe, sans hote, sous QEMU.
#
#   tools/ci/run_installe_autonome_qemu.sh OUT_DIR
#
# OUT_DIR : sortie de `BO_PROFIL=ssd tools/release/build_trigkey_ab_image.sh`.
# L'image n'est JAMAIS modifiee : la « cle » est une COPIE posee sur un
# usb-storage virtuel, le « SSD » un FICHIER vierge de 2 Gio pose sur un NVMe
# virtuel (serie BANC0001). Aucun peripherique reel n'est ouvert.
#
#   demarrage 1 : cle + NVMe vierge, 'r' a l'invite du chargeur -> console
#     RECOVERY de la cle. Disque de demarrage = usb. `installe` montre
#     l'identite du NVMe ; une identite fausse puis une confirmation fausse
#     sont refusees et le NVMe reste vierge (empreinte) ; puis l'installation
#     confirmee : copie, SHA-256 relus, table en dernier.
#   hote        : la GPT du NVMe est relue ; ESP, META, SYS-A, SYS-B,
#     RECOVERY y sont octet pour octet ceux de la cle ; GUID neufs ; STATE
#     etendue jusqu'a la fin du disque.
#   demarrages 2 et 3 : NVMe SEUL (cle retiree). Disque de demarrage = nvme,
#     aucune ecriture refusee, sante confirmee par serviced, compteur de
#     demarrages persistant 1 puis 2 (STATE du NVMe).
#
# BO_QEMU_KVM=1 : sous KVM (defaut TCG). Niveau de preuve : QEMU, JAMAIS
# PHYSICAL.
set -euo pipefail
cd "$(dirname "$0")/../.."
OUT=$(cd "${1:?usage: run_installe_autonome_qemu.sh OUT_DIR}" && pwd)
OVMF=${BO_OVMF_DIR:-/usr/share/OVMF}
ACCEL=(-accel tcg -cpu max); NIVEAU=TCG
[ "${BO_QEMU_KVM:-0}" = 1 ] && { ACCEL=(-accel kvm -cpu host); NIVEAU=KVM; }
[ -f "$OUT/disque-ab.img" ] || { echo "INSTALL_AUTONOME_REFUSE image_absente" >&2; exit 2; }
(cd "$OUT" && sha256sum -c --quiet disque-ab.img.sha256) || { echo "INSTALL_AUTONOME_REFUSE empreinte" >&2; exit 2; }
grep -q '"profil": "ssd"' "$OUT/manifest-ab.json" || { echo "INSTALL_AUTONOME_REFUSE image_hors_profil_ssd" >&2; exit 2; }
J=$(mktemp -d)
pid=""
fin() { [ -n "$pid" ] && kill -KILL "$pid" 2>/dev/null; wait 2>/dev/null; rm -rf -- "$J"; }
trap fin EXIT
echec() { echo "INSTALL_AUTONOME_FAIL $*" >&2; exit 1; }
cp "$OUT/disque-ab.img" "$J/cle.img"
OCTETS=$((2048 * 1024 * 1024))
truncate -s "$OCTETS" "$J/ssd.img"
VIERGE=$(sha256sum "$J/ssd.img" | cut -c1-64)
cp "$OVMF/OVMF_VARS_4M.fd" "$J/vars.fd"
propre() { sed 's/\x1b\[[0-9;]*m//g' "$1" | tr -d '\r'; }
# Sans tube vers `grep -q` : sous pipefail, un SIGPIPE du producteur ferait
# passer une ligne presente pour absente.
contient() { local t; t=$(propre "$1"); grep -aqE -- "$2" <<< "$t"; }

# commande SOCK LOG LIGNE MOTIF [S] : envoie une ligne a la console, attend le
# motif dans la sortie produite APRES l'envoi.
commande() {
  python3 - "$@" <<'PY'
import re, socket, sys, time
chemin, journal, ligne, motif = sys.argv[1:5]
delai = int(sys.argv[5]) if len(sys.argv) > 5 else 60
ansi = re.compile(rb"\x1b\[[0-9;]*m")
attendu = re.compile(motif.encode())
with open(journal, "rb") as log, socket.socket(socket.AF_UNIX) as s:
    debut = log.seek(0, 2)
    s.connect(chemin)
    for c in (ligne + "\r").encode():
        s.sendall(bytes([c]))
        time.sleep(0.002)
    fin = time.monotonic() + delai
    while time.monotonic() < fin:
        log.seek(debut)
        if attendu.search(ansi.sub(b"", log.read()).replace(b"\r", b"")):
            sys.exit(0)
        s.settimeout(0.5)
        try:
            s.recv(4096)
        except socket.timeout:
            pass
sys.exit(1)
PY
}
envoie() { python3 -c 'import socket, sys
s = socket.socket(socket.AF_UNIX)
try:
    s.connect(sys.argv[1]); s.sendall(sys.argv[2].encode())
except OSError:
    pass' "$1" "$2" 2>/dev/null || true; }

# --- 1. La cle live, console RECOVERY ------------------------------------------
log="$OUT/autonome-boot-1.log"; sock="$J/serie.sock"; : > "$log"
qemu-system-x86_64 -machine q35 -m 2048 -smp 2 "${ACCEL[@]}" \
  -drive if=pflash,format=raw,unit=0,readonly=on,file="$OVMF/OVMF_CODE_4M.fd" \
  -drive if=pflash,format=raw,unit=1,file="$J/vars.fd" \
  -drive if=none,id=cle,format=raw,file="$J/cle.img" \
  -device qemu-xhci,id=xhci -device usb-storage,bus=xhci.0,drive=cle,removable=on,bootindex=0 \
  -drive if=none,id=ssd,format=raw,file="$J/ssd.img" -device nvme,drive=ssd,serial=BANC0001 \
  -display none -no-reboot \
  -chardev "socket,id=s0,path=$sock,server=on,wait=off,logfile=$log" -serial chardev:s0 \
  >/dev/null 2>"$OUT/autonome-qemu-1.err" &
pid=$!
limite=$((SECONDS + ${BO_AUTONOME_BOOT_S:-600}))
until contient "$log" "BOUCHAUD_RECOVERY_PRET"; do
  (( SECONDS < limite )) && kill -0 "$pid" 2>/dev/null || echec "demarrage=1 recovery_non_atteinte"
  contient "$log" "BOUCHAUD_AB_" || envoie "$sock" r   # 'r' tenu a l'invite du chargeur
  sleep 0.5
done
sleep 1
p1=$(propre "$log")
grep -aqF "image=disque-demarrage media_autorise=passage-meta" <<< "$p1" || echec "demarrage=1 regle_ssd_absente"
grep -aqF "BOUCHAUD_DISQUE_DEMARRAGE support=usb " <<< "$p1" || echec "demarrage=1 disque_demarrage_non_usb"
commande "$sock" "$log" "installe" "BOUCHAUD_INSTALL_AB_ETAT demarrage=usb cible=[^\n]+" 30 || echec "demarrage=1 etat"
ID=$(propre "$log" | grep -aoE "BOUCHAUD_INSTALL_AB_ETAT demarrage=usb cible=.*" | tail -1 | sed 's/.*cible=//')
[[ "$ID" == *"|BANC0001|$OCTETS" ]] || echec "demarrage=1 identite_lue=$ID"
echo "INSTALL_AUTONOME_CIBLE identite=$ID"
commande "$sock" "$log" "installe ${ID%|*}|$((OCTETS - 512)) --confirme EFFACER BANC0001" \
  "BOUCHAUD_INSTALL_AB_REFUS raison=identite_differente" 30 || echec "demarrage=1 identite_fausse_acceptee"
commande "$sock" "$log" "installe $ID --confirme EFFACER BANC0002" \
  "BOUCHAUD_INSTALL_AB_REFUS raison=confirmation_absente" 30 || echec "demarrage=1 confirmation_fausse_acceptee"
commande "$sock" "$log" "installe $ID" \
  "BOUCHAUD_INSTALL_AB_REFUS raison=confirmation_absente" 30 || echec "demarrage=1 sans_confirmation_acceptee"
[ "$(sha256sum "$J/ssd.img" | cut -c1-64)" = "$VIERGE" ] || echec "demarrage=1 nvme_modifie_par_un_refus"
commande "$sock" "$log" "installe $ID --confirme EFFACER BANC0001" \
  "BOUCHAUD_INSTALL_AB_(OK|REFUS)" "${BO_AUTONOME_COPIE_S:-1200}" || echec "demarrage=1 installation_sans_fin"
p1=$(propre "$log")
grep -aq "BOUCHAUD_INSTALL_AB_OK " <<< "$p1" || echec "demarrage=1 $(grep -ao 'BOUCHAUD_INSTALL_AB_REFUS.*' <<< "$p1" | tail -1)"
grep -aq "BOUCHAUD_INSTALL_CIBLE_DESARMEE" <<< "$p1" || echec "demarrage=1 cible_non_desarmee"
if grep -aq "BOUCHAUD_ECRITURE_INTERNE_REFUSEE" <<< "$p1"; then
  echec "demarrage=1 $(grep -ao -m1 'BOUCHAUD_ECRITURE_INTERNE_REFUSEE.*' <<< "$p1")"
fi
grep -aoE "BOUCHAUD_INSTALL_AB_(PARTITION|RELECTURE|OK) .*" <<< "$p1" | sed 's/^/  /'
kill -KILL "$pid"; wait "$pid" 2>/dev/null || true; pid=""

# --- 2. L'hote relit le NVMe ------------------------------------------------------
python3 - "$J/cle.img" "$J/ssd.img" <<'PY' || echec "hote disposition_nvme"
import hashlib, sys
sys.path.insert(0, "tools/install")
import installe_ssd as ins
cle, ssd = sys.argv[1:]
def lit(p):
    with open(p, "rb") as f:
        e, ent = ins.lit_gpt(f)
        guid = e["brut"][56:72]
        parts = []
        for i, t, prem, dern in ins.partitions(e, ent):
            o = i * e["t"]
            nom = bytes(ent[o + 56:o + 128]).decode("utf-16-le").rstrip("\0")
            parts.append((nom, t, bytes(ent[o + 16:o + 32]), prem, dern))
        return e, guid, parts
def sha(p, prem, dern):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        f.seek(prem * 512)
        reste = (dern + 1 - prem) * 512
        while reste:
            b = f.read(min(reste, 1 << 20)); h.update(b); reste -= len(b)
    return h.hexdigest()
ec, gc, pc = lit(cle)
es, gs, ps = lit(ssd)
fautes = []
if gc == gs: fautes.append("guid_disque_identique")
if [x[0] for x in pc] != [x[0] for x in ps]: fautes.append(f"noms {[x[0] for x in ps]}")
for (n, t, u, p, d), (n2, t2, u2, p2, d2) in zip(pc, ps):
    if t != t2 or p != p2: fautes.append(f"{n} type_ou_debut")
    if u == u2: fautes.append(f"{n} guid_partition_identique")
    if n == "BOUCHAUD-STATE":
        if d2 != es["dernier"]: fautes.append(f"STATE non etendue ({d2} != {es['dernier']})")
    elif n != "BOUCHAUD-BLACKBOX":
        if d != d2: fautes.append(f"{n} fin")
        elif sha(cle, p, d) != sha(ssd, p2, d2): fautes.append(f"{n} contenu_different")
        else: print(f"  HOTE {n} sha256={sha(ssd, p2, d2)[:16]} conforme")
for f in fautes: print("INSTALL_AUTONOME_FAIL hote", f, file=sys.stderr)
sys.exit(1 if fautes else 0)
PY

# --- 3. Le NVMe seul ---------------------------------------------------------------
for n in 2 3; do
  log="$OUT/autonome-boot-$n.log"; : > "$log"
  qemu-system-x86_64 -machine q35 -m 2048 -smp 2 "${ACCEL[@]}" \
    -drive if=pflash,format=raw,unit=0,readonly=on,file="$OVMF/OVMF_CODE_4M.fd" \
    -drive if=pflash,format=raw,unit=1,file="$J/vars.fd" \
    -drive if=none,id=ssd,format=raw,file="$J/ssd.img" -device nvme,drive=ssd,serial=BANC0001 \
    -display none -no-reboot -serial file:"$log" >/dev/null 2>"$OUT/autonome-qemu-$n.err" &
  pid=$!
  limite=$((SECONDS + ${BO_AUTONOME_BOOT_S:-600}))
  until contient "$log" "BOUCHAUD_PERSIST_DEMARRAGES" && contient "$log" "result=(committed|already_good|refused)"; do
    (( SECONDS < limite )) && kill -0 "$pid" 2>/dev/null || {
      propre "$log" | grep -aE "AB_BOOT|DISQUE_DEMARRAGE|PERSIST|SERVICED|PANIC|REFUSEE" | tail -8 >&2
      echec "demarrage=$n sans_compteur_ou_sante"; }
    sleep 1
  done
  kill -KILL "$pid"; wait "$pid" 2>/dev/null || true; pid=""
  p=$(propre "$log")
  for m in "BOUCHAUD_AB_BOOT slot=A" "BOUCHAUD_DISQUE_DEMARRAGE support=nvme " "BOUCHAUD_PERSIST_MONTAGE etat=$([ "$n" = 2 ] && echo neuf || echo restaure)"; do
    grep -aqF "$m" <<< "$p" || echec "demarrage=$n marqueur_absent=$m"
  done
  grep -aqE "BOUCHAUD_PERSIST_DEMARRAGES n=$((n - 1)) slot=A sync=[0-9]+" <<< "$p" || echec "demarrage=$n compteur_attendu=$((n - 1))"
  grep -aqE "result=(committed|already_good)" <<< "$p" || echec "demarrage=$n sante_non_confirmee"
  grep -aq "BOUCHAUD_ECRITURE_INTERNE_REFUSEE" <<< "$p" && echec "demarrage=$n $(grep -ao -m1 'BOUCHAUD_ECRITURE_INTERNE_REFUSEE.*' <<< "$p")"
  grep -aqF "*** KERNEL PANIC ***" <<< "$p" && echec "demarrage=$n panique"
  echo "INSTALL_AUTONOME_DEMARRAGE n=$n $(grep -aoE 'BOUCHAUD_PERSIST_DEMARRAGES n=[0-9]+ slot=[AB] sync=-?[0-9]+' <<< "$p" | head -1) $(grep -aoE 'result=(committed|already_good)' <<< "$p" | head -1)"
done
(cd "$OUT" && sha256sum -c --quiet disque-ab.img.sha256) || echec "image_originale_modifiee"
echo "INSTALL_AUTONOME_QEMU_OK niveau=$NIVEAU source=cle_usb_recovery cible=nvme identite=verifiee refus=identite,confirmation copie=sha256_relue hote=conforme demarrage_sans_cle=nvme compteur=1,2 PHYSICAL=NOT_RUN"
