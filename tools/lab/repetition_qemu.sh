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
#   - le reseau QEMU reproduit le LAN (192.168.1.0/24) et redirige l'adresse
#     du miroir gravee dans l'image (192.168.1.57:8765) vers `bplab servir`
#     local ; BRDP est joint par une redirection de port ;
#   - `bplab deployer COMMIT_CANDIDAT` construit, signe, publie, declenche,
#     attend la bascule et qualifie -- avec une configuration et un etat a part.
#
# Niveau de preuve : QEMU (KVM si /dev/kvm), JAMAIS PHYSICAL. Le controle
# RTL8168 n'a pas de sens sous e1000 : la qualification y est donc ECHEC ou
# INCOMPLET par construction ; la repetition juge la BASCULE et l'integrite.
# Verdict final : LAB_REPETITION_QEMU_OK ou LAB_REPETITION_QEMU_ECHEC.
set -euo pipefail
cd "$(dirname "$0")/../.."
IMAGE_DIR=$(cd "${1:?usage: repetition_qemu.sh IMAGE_DIR COMMIT [TRAVAIL]}" && pwd)
COMMIT=${2:?commit candidat}
TRAVAIL=${3:-$(mktemp -d)}
mkdir -p "$TRAVAIL"; TRAVAIL=$(cd "$TRAVAIL" && pwd)
[ -f "$IMAGE_DIR/disque-ab.img" ] || { echo "REPETITION_REFUSEE image_absente" >&2; exit 2; }
grep -q '"profil": "lab"' "$IMAGE_DIR/manifest-ab.json" || { echo "REPETITION_REFUSEE image_non_lab" >&2; exit 2; }

PORT_HTTP=${BO_LAB_PORT_HTTP:-18765}
PORT_BRDP=${BO_LAB_PORT_BRDP:-12222}
MIROIR=${BO_LAB_MIROIR:-192.168.1.57:8765}
DONNEES="$TRAVAIL/donnees"
mkdir -p "$DONNEES/journal"
export BOUCHAUD_LAB_DONNEES="$DONNEES"
export BOUCHAUD_LAB_JSON="$TRAVAIL/lab.json"
export BOUCHAUD_LAB_ARBRE="${BOUCHAUD_LAB_ARBRE:-$HOME/.local/share/bouchaud-lab/arbre}"
# L'etat de la repetition part de l'image : sa sequence est le plancher.
python3 - "$IMAGE_DIR" "$DONNEES/etat.json" "$TRAVAIL/lab.json" "$PORT_HTTP" "$PORT_BRDP" <<'PY'
import json, re, sys, pathlib
img, etat, conf, http, brdp = sys.argv[1:6]
seq = int(re.search(r"-s(\d+)-", pathlib.Path(img).name + "-").group(1)) if re.search(r"-s(\d+)-", pathlib.Path(img).name + "-") else 0
pathlib.Path(etat).write_text(json.dumps({"derniere_sequence": seq}) + "\n")
src = json.loads((pathlib.Path.home() / ".config/bouchaud-lab/lab.json").read_text())
src.update({"ecoute": ["127.0.0.1", int(http)], "cible": "127.0.0.1", "port_brdp": int(brdp),
            "alimentation": {"type": "manuel"},
            "delais": {"installation_s": 1500, "sante_s": 240, "gel_s": 600, "stabilite_s": 30, "brdp_s": 10}})
pathlib.Path(conf).write_text(json.dumps(src, indent=2) + "\n")
PY

cp "$IMAGE_DIR/disque-ab.img" "$TRAVAIL/cle.img"
python3 tools/ci/fabrique-disque-gpt.py "$TRAVAIL/nvme-temoin.img" --mio 64 >/dev/null
TEMOIN_AVANT=$(sha256sum "$TRAVAIL/nvme-temoin.img" | cut -d' ' -f1)
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$TRAVAIL/vars.fd"
ACCEL=(-accel tcg); [ -w /dev/kvm ] && ACCEL=(-accel kvm)

PIDS=()
nettoie() { for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done; wait 2>/dev/null || true; }
trap nettoie EXIT

python3 tools/lab/bplab.py servir > "$DONNEES/journal/servir.log" 2>&1 & PIDS+=($!)
qemu-system-x86_64 -machine q35 -m 4096 -smp 4 -cpu max "${ACCEL[@]}" \
  -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \
  -drive if=pflash,format=raw,unit=1,file="$TRAVAIL/vars.fd" \
  -device qemu-xhci,id=xhci \
  -drive if=none,id=cle,format=raw,file="$TRAVAIL/cle.img" \
  -device usb-storage,bus=xhci.0,drive=cle,removable=on,bootindex=0 \
  -drive if=none,id=nvme0,format=raw,file="$TRAVAIL/nvme-temoin.img" \
  -device nvme,drive=nvme0,serial=temoin-interne \
  -netdev "user,id=n0,net=192.168.1.0/24,host=192.168.1.1,dhcpstart=192.168.1.100,hostfwd=tcp:127.0.0.1:$PORT_BRDP-192.168.1.100:2222,guestfwd=tcp:$MIROIR-cmd:nc 127.0.0.1 $PORT_HTTP" \
  -device e1000,netdev=n0 \
  -display none -serial file:"$TRAVAIL/serie.log" 2>"$TRAVAIL/qemu.err" & PIDS+=($!)

echo "REPETITION travail=$TRAVAIL accel=${ACCEL[1]}"
# BRDP pret ? (cote hote ; la machine n'est jamais sondee autrement)
pret=0
for _ in $(seq 1 120); do
  if python3 - <<'PY' 2>/dev/null
import importlib.util, sys
s = importlib.util.spec_from_file_location("b", "tools/lab/bplab.py"); b = importlib.util.module_from_spec(s); s.loader.exec_module(b)
sys.exit(0 if b.interroge("update-status") else 1)
PY
  then pret=1; break; fi
  sleep 5
done
[ "$pret" = 1 ] || { echo "LAB_REPETITION_QEMU_ECHEC brdp_jamais_pret"; tail -40 "$TRAVAIL/serie.log" | tr -d '\r' >&2; exit 1; }
grep -aq "BOUCHAUD_UPDATE_CLES confiance=1 production=0 developpement=0 laboratoire=1" "$TRAVAIL/serie.log" \
  || { echo "LAB_REPETITION_QEMU_ECHEC cles_inattendues"; exit 1; }

set +e
python3 tools/lab/bplab.py deployer "$COMMIT" > "$TRAVAIL/deployer.json" 2> "$TRAVAIL/deployer.log"
set -e
cat "$TRAVAIL/deployer.json"
TEMOIN_APRES=$(sha256sum "$TRAVAIL/nvme-temoin.img" | cut -d' ' -f1)
python3 - "$TRAVAIL" "$TEMOIN_AVANT" "$TEMOIN_APRES" <<'PY'
import json, sys, pathlib
t, avant, apres = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
r = json.loads((t / "deployer.json").read_text())
ok = {"bascule_candidat_sain": r.get("bascule") == "CANDIDAT_SAIN", "nvme_temoin_intact": avant == apres}
run = pathlib.Path(r["run"]) if r.get("run") else None
q = json.loads((run / "qualification.json").read_text()) if run and (run / "qualification.json").exists() else {}
for c in q.get("controles", []):
    if c["controle"] in ("sha_demarre", "sante_services_critiques", "journal_sans_panique", "stabilite_meme_demarrage"):
        ok[c["controle"]] = c["verdict"] == "PASS"
print(json.dumps({"repetition": ok, "qualification_qemu": q.get("verdict")}, indent=2))
print("LAB_REPETITION_QEMU_OK" if all(ok.values()) and len(ok) == 6 else "LAB_REPETITION_QEMU_ECHEC")
sys.exit(0 if all(ok.values()) and len(ok) == 6 else 1)
PY
