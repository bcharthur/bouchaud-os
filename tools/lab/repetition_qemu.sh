#!/usr/bin/env bash
# BOUCHAUD_LAB_PHYSIQUE_V1 -- REPETITION du laboratoire physique sous QEMU.
#
#   tools/lab/repetition_qemu.sh IMAGE_DIR COMMIT_CANDIDAT [TRAVAIL]
#
# Rejoue, sur cette machine, exactement le cycle que `bplab deployer` fera sur
# le Trigkey, avec l'image LAB INITIALE (bplab image) :
#   - la cle USB (usb-storage, xHCI) porte une COPIE de disque-ab.img ;
#   - un NVMe TEMOIN tient le role du NVMe interne : son empreinte doit etre
#     identique avant et apres (cle-usb-test) ;
#   - un VRAI segment L2 (TAP), dans un espace de noms reseau SANS PRIVILEGE
#     (`unshare -Urn`) : l'hote y porte 169.254.254.1/16 (BRDP n'ecoute que
#     sur l'adresse LAB de sa pile de diagnostic) ET l'adresse du miroir gravee
#     dans l'image (192.168.1.57/24) ; tools/lab/dhcp_banc.py y donne le bail
#     DHCP qu'attend l'agent OTA. Rien ne sort de l'espace de noms, rien
#     n'exige root ;
#   - `bplab deployer COMMIT_CANDIDAT` construit, signe, publie, declenche,
#     attend la bascule et qualifie -- avec une configuration et un etat a part.
#
# BO_LAB_QEMU_CLE_OPTS : options QEMU de la cle (ex. throttling.bps-write=1048576
# pour une cle flash lente, comme une vraie : BOUCHAUD_USB_BOT_BUDGET_ECRITURE_V1).
#
# BO_LAB_NVME_DISQUE=disque.img (BOUCHAUD_LAB_NVME_V1) : la cible est un
# systeme `lab-nvme` DEJA INSTALLE (le disque laisse par
# `run_installation_qemu.py --lab-nvme`, ou par une repetition precedente).
# Aucune cle USB ; le disque est modifie sur place, d'une repetition a l'autre ;
# le temoin reste un second NVMe qui ne doit pas changer.
#
# BO_LAB_REPETITION_COUPURE=1 (avec BO_LAB_NVME_DISQUE) : le courant est coupe
# PENDANT l'ecriture du nouveau systeme ; au redemarrage, l'ancien slot doit
# demarrer sain, la mise a jour n'ayant laisse aucune trace active.
#
# Niveau de preuve : QEMU (KVM si /dev/kvm), JAMAIS PHYSICAL. Le controle
# RTL8168 n'a pas de sens sous e1000 : la qualification y est donc ECHEC par
# construction ; la repetition juge la BASCULE et l'integrite.
# Verdict final : LAB_REPETITION_QEMU_OK ou LAB_REPETITION_QEMU_ECHEC.
set -euo pipefail
cd "$(dirname "$0")/../.."
IMAGE_DIR=$(cd "${1:?usage: repetition_qemu.sh IMAGE_DIR COMMIT [TRAVAIL]}" && pwd)
COMMIT=${2:?commit candidat}
# BOUCHAUD_LAB_CANDIDAT_DEFAILLANT_V1 : BO_LAB_REPETITION_PANIQUE=1 repete la
# reprise -- candidat qui panique a chaque demarrage, retour attendu au slot
# sain. Lu ici (les DEUX phases, l'espace de noms herite de l'environnement).
PANIQUE=${BO_LAB_REPETITION_PANIQUE:-0}
COUPURE=${BO_LAB_REPETITION_COUPURE:-0}
[ "$COUPURE" != 1 ] || [ -n "${BO_LAB_NVME_DISQUE:-}" ] || { echo "REPETITION_REFUSEE coupure_sans_disque" >&2; exit 2; }
TRAVAIL=${3:-$(mktemp -d)}
mkdir -p "$TRAVAIL"; TRAVAIL=$(cd "$TRAVAIL" && pwd)
[ -f "$IMAGE_DIR/disque-ab.img" ] || { echo "REPETITION_REFUSEE image_absente" >&2; exit 2; }
DISQUE=${BO_LAB_NVME_DISQUE:-}
CANAL=lab; [ -z "$DISQUE" ] || CANAL=lab-nvme
grep -q "\"profil\": \"$CANAL\"" "$IMAGE_DIR/manifest-ab.json" || { echo "REPETITION_REFUSEE image_non_$CANAL" >&2; exit 2; }
[ -z "$DISQUE" ] || [ -f "$DISQUE" ] || { echo "REPETITION_REFUSEE disque_installe_absent" >&2; exit 2; }
export BO_NVME_SERIE_BANC=${BO_NVME_SERIE_BANC:-BO_INTERNE}

DONNEES="$TRAVAIL/donnees"
mkdir -p "$DONNEES/journal"
export BOUCHAUD_LAB_DONNEES="$DONNEES"
export BOUCHAUD_LAB_JSON="$TRAVAIL/lab.json"
export BOUCHAUD_LAB_ARBRE="${BOUCHAUD_LAB_ARBRE:-$HOME/.local/share/bouchaud-lab/arbre}"

if [ -z "${BO_LAB_DANS_NS:-}" ]; then
# --- phase 1, sur l'hote : configuration, etat, candidat construit et publie ----
# (la construction telecharge les binaires du chargeur : elle a besoin du reseau,
# que l'espace de noms isole n'a pas)
python3 - "$IMAGE_DIR" "$DONNEES/etat.json" "$TRAVAIL/lab.json" <<'PY'
import json, re, sys, pathlib
img, etat, conf = sys.argv[1:4]
m = re.search(r"-s(\d+)-", pathlib.Path(img).name + "-")
etat_reel = pathlib.Path.home() / ".local/share/bouchaud-lab/etat.json"
complet = (json.loads(etat_reel.read_text()) if etat_reel.is_file() else {}).get("dernier_sain_complet")
nouvel = {"derniere_sequence": int(m.group(1)) if m else 0}
# Le contrat produit de la repetition est CELUI du laboratoire : meme
# reference complete (sa construction est liee, jamais copiee ni modifiee).
if complet:
    nouvel["dernier_sain_complet"] = complet
    nom = f"s{complet['sequence']}-{complet['commit'][:12]}"
    ref = etat_reel.parent / "constructions" / nom
    lien = pathlib.Path(etat).parent / "constructions" / nom
    lien.parent.mkdir(parents=True, exist_ok=True)
    if ref.is_dir() and not lien.exists():
        lien.symlink_to(ref)
pathlib.Path(etat).write_text(json.dumps(nouvel) + "\n")
src = json.loads((pathlib.Path.home() / ".config/bouchaud-lab/lab.json").read_text())
src.update({"ecoute": ["0.0.0.0", 8765], "cible": None, "source_ip": None, "port_brdp": 2222, "alimentation": {"type": "manuel"},
            "delais": {"installation_s": 1500, "sante_s": 240, "gel_s": 600, "stabilite_s": 30, "brdp_s": 10}})
import os
if os.environ.get("BO_LAB_NVME_DISQUE"):
    src.update({"profil": "lab-nvme", "nvme_serie": os.environ["BO_NVME_SERIE_BANC"]})
else:
    src.pop("profil", None)
pathlib.Path(conf).write_text(json.dumps(src, indent=2) + "\n")
PY
[ "$PANIQUE" = 1 ] && export BO_BANC_AB=banc-ab-panique
python3 tools/lab/bplab.py candidat "$COMMIT" 2> "$TRAVAIL/candidat.log" \
  || { echo "LAB_REPETITION_QEMU_ECHEC candidat"; tail -3 "$TRAVAIL/candidat.log"; exit 1; }
# Construit et signe, mais PAS encore visible : l'agent OTA le prendrait des
# le premier demarrage, avant que `deployer` ait releve l'etat initial.
mv "$DONNEES/canal/$CANAL" "$DONNEES/canal/$CANAL.prepare"
exec unshare -Urn env BO_LAB_DANS_NS=1 bash "$0" "$IMAGE_DIR" "$COMMIT" "$TRAVAIL"
fi
# --- phase 2, dans l'espace de noms isole -----------------------------------------

# --- le segment L2 ---------------------------------------------------------------
ip link set lo up
ip tuntap add dev lab0 mode tap
ip addr add 169.254.254.1/16 dev lab0
# Chaque source OTA gravee dans l'image devient une adresse de l'hote ici.
MIROIRS=$(tar -xOf "$IMAGE_DIR/slot-a/ramdisk" etc/bouchaud/ota.conf | sed -n 's|^source=http://\([0-9.]*\):.*|\1|p')
for m in $MIROIRS; do ip addr add "$m/24" dev lab0; done
ip link set lab0 up
PREMIER=$(echo "$MIROIRS" | head -1)

SUPPORT=(-drive if=none,id=cle,format=raw,file="$TRAVAIL/cle.img"${BO_LAB_QEMU_CLE_OPTS:+,$BO_LAB_QEMU_CLE_OPTS}
         -device usb-storage,bus=xhci.0,drive=cle,removable=on,bootindex=0)
# Le temoin d'abord sur le bus : le systeme installe doit le passer.
INTERNE=()
if [ -n "$DISQUE" ]; then
  SUPPORT=()
  # Ecritures bridees pour la coupure : l'installation dure alors assez
  # longtemps pour etre interrompue au milieu.
  BRIDE=""; [ "$COUPURE" != 1 ] || BRIDE=",throttling.bps-write=4194304"
  INTERNE=(-drive if=none,id=interne,format=raw,file="$DISQUE$BRIDE"
           -device nvme,drive=interne,serial="$BO_NVME_SERIE_BANC",addr=0x6,bootindex=0)
fi
cp "$IMAGE_DIR/disque-ab.img" "$TRAVAIL/cle.img"
python3 tools/ci/fabrique-disque-gpt.py "$TRAVAIL/nvme-temoin.img" --mio 64 >/dev/null
TEMOIN_AVANT=$(sha256sum "$TRAVAIL/nvme-temoin.img" | cut -d' ' -f1)
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$TRAVAIL/vars.fd"
ACCEL=(-accel tcg); [ -w /dev/kvm ] && ACCEL=(-accel kvm)

PIDS=()
nettoie() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  wait 2>/dev/null || true
}
trap nettoie EXIT

python3 tools/lab/dhcp_banc.py lab0 "$PREMIER" "${PREMIER%.*}.100" "$TRAVAIL/dhcp.log" & PIDS+=($!)
python3 tools/lab/bplab.py servir > "$DONNEES/journal/servir.log" 2>&1 & PIDS+=($!)
lance_qemu() {
  rm -f "$TRAVAIL/serie.log"
  qemu-system-x86_64 -machine q35 -m 4096 -smp 4 -cpu max "${ACCEL[@]}" \
    -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
    -drive if=pflash,format=raw,unit=1,file="$TRAVAIL/vars.fd" \
    -device qemu-xhci,id=xhci \
    "${SUPPORT[@]}" \
    -drive if=none,id=nvme0,format=raw,file="$TRAVAIL/nvme-temoin.img" \
    -device nvme,drive=nvme0,serial=temoin-interne,addr=0x5 \
    "${INTERNE[@]}" \
    -netdev tap,id=n0,ifname=lab0,script=no,downscript=no -device e1000,netdev=n0,romfile= -boot strict=on \
    -display none -monitor none -serial file:"$TRAVAIL/serie.log" </dev/null 2>"$TRAVAIL/qemu.err" & QEMU=$!; PIDS+=($QEMU)
}
# BOUCHAUD_REPETITION_FIRMWARE_FIGE_V1 : sous KVM/WSL, OVMF reste parfois
# suspendu AVANT de lire notre chargeur. On relance (trois fois au plus), et
# seulement tant qu'aucune ligne a nous n'est sortie : passe ce point, un
# blocage est le notre et reste un echec.
for essai in 1 2 3 4; do
  lance_qemu
  for _ in $(seq 1 30); do
    grep -aq "BOUCHAUD_" "$TRAVAIL/serie.log" 2>/dev/null && break 2
    sleep 2
  done
  [ "$essai" = 4 ] && { echo "LAB_REPETITION_QEMU_ECHEC firmware_fige essais=4"; exit 1; }
  echo "REPETITION_FIRMWARE_FIGE relance=$essai"
  kill "$QEMU" 2>/dev/null || true; wait "$QEMU" 2>/dev/null || true
  cp "$IMAGE_DIR/disque-ab.img" "$TRAVAIL/cle.img"; cp /usr/share/OVMF/OVMF_VARS_4M.fd "$TRAVAIL/vars.fd"
done
echo "REPETITION travail=$TRAVAIL accel=${ACCEL[1]} miroirs=$(echo $MIROIRS)"

# L'adresse BRDP est derivee de la MAC : on la lit dans ce que la machine dit.
cible=""
for _ in $(seq 1 120); do
  [ -f "$TRAVAIL/serie.log" ] || { sleep 2; continue; }
  cible=$(tr -d '\r' < "$TRAVAIL/serie.log" | grep -aoE "BOUCHAUD_BRDP_ECOUTE ip=[0-9.]+" | tail -1 | sed 's/.*ip=//' || true)
  [ -n "$cible" ] && break
  sleep 2
done
[ -n "$cible" ] || { echo "LAB_REPETITION_QEMU_ECHEC brdp_jamais_annonce"; exit 1; }
python3 - "$TRAVAIL/lab.json" "$cible" <<'PY'
import json, sys, pathlib
p = pathlib.Path(sys.argv[1]); c = json.loads(p.read_text()); c["cible"] = sys.argv[2]
p.write_text(json.dumps(c, indent=2) + "\n")
PY
pret=0
for _ in $(seq 1 60); do
  if python3 - <<'PY' 2>/dev/null
import importlib.util, sys
s = importlib.util.spec_from_file_location("b", "tools/lab/bplab.py"); b = importlib.util.module_from_spec(s); s.loader.exec_module(b)
sys.exit(0 if b.interroge("update-status") else 1)
PY
  then pret=1; break; fi
  sleep 5
done
[ "$pret" = 1 ] || { echo "LAB_REPETITION_QEMU_ECHEC brdp_injoignable cible=$cible"; exit 1; }
grep -aq "BOUCHAUD_UPDATE_CLES confiance=1 production=0 developpement=0 laboratoire=1" "$TRAVAIL/serie.log" \
  || { echo "LAB_REPETITION_QEMU_ECHEC cles_inattendues"; exit 1; }
echo "BRDP_PRET cible=$cible"
mv "$DONNEES/canal/$CANAL.prepare" "$DONNEES/canal/$CANAL"   # publication, maintenant

if [ "$COUPURE" = 1 ]; then
  slot_de() { awk 'match($0, /BOUCHAUD_AB_BOOT slot=[AB]/) { print substr($0, RSTART + RLENGTH - 1, 1); exit }' "$TRAVAIL/serie.log"; }
  AVANT=$(slot_de)
  python3 tools/lab/bplab.py deployer --deja-publie "$COMMIT" > "$TRAVAIL/deployer.json" 2> "$TRAVAIL/deployer.log" & DEP=$!; PIDS+=($DEP)
  vu=0
  for _ in $(seq 1 3000); do
    grep -aq "UPDATED_PROGRESS written=33554432" "$TRAVAIL/serie.log" && { vu=1; break; }
    sleep 0.2
  done
  [ "$vu" = 1 ] || { echo "LAB_REPETITION_QEMU_ECHEC coupure_ecriture_jamais_vue"; exit 1; }
  kill -9 "$QEMU"; wait "$QEMU" 2>/dev/null || true
  kill "$DEP" 2>/dev/null || true
  ! grep -aq "UPDATED_INSTALL_OK" "$TRAVAIL/serie.log" || { echo "LAB_REPETITION_QEMU_ECHEC coupure_trop_tardive"; exit 1; }
  cp "$TRAVAIL/serie.log" "$TRAVAIL/serie-avant-coupure.log"
  # Le miroir est retire : on juge le redemarrage, pas une seconde tentative.
  mv "$DONNEES/canal/$CANAL" "$DONNEES/canal/$CANAL.prepare"
  lance_qemu
  sain=0
  for _ in $(seq 1 150); do
    grep -aq "SERVICED_HEALTH_COMMIT" "$TRAVAIL/serie.log" 2>/dev/null && { sain=1; break; }
    sleep 2
  done
  APRES=$(slot_de)
  TEMOIN_APRES=$(sha256sum "$TRAVAIL/nvme-temoin.img" | cut -d' ' -f1)
  echo "coupure slot_avant=$AVANT slot_apres=$APRES sain=$sain"
  if [ "$sain" = 1 ] && [ "$AVANT" = "$APRES" ] && [ "$TEMOIN_AVANT" = "$TEMOIN_APRES" ]; then
    echo "LAB_REPETITION_QEMU_OK coupure_pendant_mise_a_jour"; exit 0
  fi
  echo "LAB_REPETITION_QEMU_ECHEC coupure"; exit 1
fi

set +e
if [ "$PANIQUE" = 1 ]; then
  python3 tools/lab/bplab.py deployer --deja-publie --banc-ab-panique "$COMMIT" > "$TRAVAIL/deployer.json" 2> "$TRAVAIL/deployer.log"
else
  python3 tools/lab/bplab.py deployer --deja-publie "$COMMIT" > "$TRAVAIL/deployer.json" 2> "$TRAVAIL/deployer.log"
fi
set -e
cat "$TRAVAIL/deployer.json"
# BOUCHAUD_RADIO_PILOTAGE_V1 : sans radio sous QEMU, chaque action doit
# CONCLURE (FAIL ou NOT_RUN) par BRDP, noyau toujours vivant ensuite.
if [ "$PANIQUE" != 1 ]; then
  python3 tools/lab/bplab.py radio tout > "$TRAVAIL/radio.log" 2>&1 || true
  python3 tools/lab/bplab.py radio etat >> "$TRAVAIL/radio.log" 2>&1 || echo RADIO_CIBLE_PERDUE >> "$TRAVAIL/radio.log"
fi
TEMOIN_APRES=$(sha256sum "$TRAVAIL/nvme-temoin.img" | cut -d' ' -f1)
python3 - "$TRAVAIL" "$TEMOIN_AVANT" "$TEMOIN_APRES" "$PANIQUE" <<'PY'
import json, sys, pathlib
t, avant, apres = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
r = json.loads((t / "deployer.json").read_text() or "{}")
if sys.argv[4] == "1":
    ok = {"reprise_demontree": r.get("qualification") == "REPRISE_DEMONTREE", "nvme_temoin_intact": avant == apres}
    print(json.dumps({"repetition_reprise": ok, "reprise": r.get("reprise")}, indent=2))
    print("LAB_REPETITION_QEMU_OK" if all(ok.values()) else "LAB_REPETITION_QEMU_ECHEC")
    sys.exit(0 if all(ok.values()) else 1)
ok = {"bascule_candidat_sain": r.get("bascule") == "CANDIDAT_SAIN", "nvme_temoin_intact": avant == apres}
run = pathlib.Path(r["run"]) if r.get("run") else None
q = json.loads((run / "qualification.json").read_text()) if run and (run / "qualification.json").exists() else {}
for c in q.get("controles", []):
    if c["controle"] in ("sha_demarre", "sante_services_critiques", "journal_sans_panique", "stabilite_meme_demarrage"):
        ok[c["controle"]] = c["verdict"] == "PASS"
radio = (t / "radio.log").read_text()
ok["pilotage_radio"] = (radio.count("\n== ") == 8 and "pas de conclusion" not in radio
                        and "RADIO_CIBLE_PERDUE" not in radio)
print(json.dumps({"repetition": ok, "qualification_qemu": q.get("verdict"),
                  "controles": [(c["controle"], c["verdict"]) for c in q.get("controles", [])]}, indent=2))
print("LAB_REPETITION_QEMU_OK" if all(ok.values()) and len(ok) == 7 else "LAB_REPETITION_QEMU_ECHEC")
sys.exit(0 if all(ok.values()) and len(ok) == 7 else 1)
PY
