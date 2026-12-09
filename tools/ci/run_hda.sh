#!/usr/bin/env bash
#
# BOUCHAUD_HDA_V1 -- le pilote Intel HDA joue un son dans QEMU.
#
# QEMU emule `intel-hda` + `hda-duplex` ; son `-audiodev wav` ecrit ce que le
# codec recoit dans un fichier. La commande `bip 880 400` du shell joue 400 ms
# a 880 Hz PAR LE MEME CHEMIN que `/dev/dsp` ; le script verifie ensuite, sur
# le WAV, que le signal existe (energie non nulle) et que sa frequence est la
# bonne (passages par zero) -- un son qui joue la moitie de la vitesse ou
# a l'envers ne passe pas.
#
# Usage : run_hda.sh BOOTIMAGE [REPERTOIRE]
set -uo pipefail
cd "$(dirname "$0")/../.."
BOOT=${1:?usage: run_hda.sh BOOTIMAGE [REPERTOIRE]}
SORTIE=${2:-target/hda-ci}
mkdir -p "$SORTIE"; rm -f "$SORTIE"/*.log "$SORTIE"/*.wav "$SORTIE"/*.img "$SORTIE"/autorun

python3 - "$SORTIE" <<'PY'
import sys, tarfile
from pathlib import Path
d = Path(sys.argv[1]); image = d / "scenario.img"; autorun = d / "autorun"
autorun.write_text("journal off\necho HDA_BANC_DEBUT\nbip 880 400\necho HDA_BANC_FIN\npoweroff\n", encoding="ascii")
with tarfile.open(image, "w", format=tarfile.USTAR_FORMAT) as tar:
    info = tar.gettarinfo(str(autorun), arcname="./autorun")
    info.uid = info.gid = 0; info.uname = info.gname = "root"; info.mode = 0o644
    with autorun.open("rb") as src: tar.addfile(info, src)
with image.open("ab") as out: out.write(b"\0" * (4 * 1024 * 1024))
PY

timeout 240 qemu-system-x86_64 \
  -drive format=raw,file="$BOOT" -drive format=raw,file="$SORTIE/scenario.img" \
  -m 2048 -smp 2 -display none -no-reboot \
  -audiodev wav,id=snd0,path="$SORTIE/sortie.wav" \
  -device intel-hda -device hda-output,audiodev=snd0 \
  -serial file:"$SORTIE/serie.log"
sed -E -e 's/\x1b\[[0-9;]*m//g' -e 's/\r//g' "$SORTIE/serie.log" > "$SORTIE/serie.propre.log"

python3 - "$SORTIE" <<'PY'
import sys, wave, struct
from pathlib import Path
d = Path(sys.argv[1])
log = (d / "serie.propre.log").read_text(errors="replace")
echecs = []
for motif in ("hda: sortie audio prete", "HDA_BANC_FIN", "bip: 880 Hz, 400 ms joues"):
    if motif not in log:
        echecs.append(f"journal : « {motif} » absent")
try:
    w = wave.open(str(d / "sortie.wav"))
    n, taux, voies = w.getnframes(), w.getframerate(), w.getnchannels()
    brut = w.readframes(n)
except Exception as e:
    print(f"HDA_QEMU_ECHEC wav illisible : {e}"); sys.exit(1)
echantillons = struct.unpack("<%dh" % (len(brut) // 2), brut)[::voies]
actifs = [i for i, v in enumerate(echantillons) if abs(v) > 500]
if not actifs:
    echecs.append("WAV : aucun signal")
else:
    a, b = actifs[0], actifs[-1]
    seg = echantillons[a:b]
    duree_ms = len(seg) * 1000 / taux
    passages = sum(1 for x, y in zip(seg, seg[1:]) if x < 0 <= y)
    freq = passages * taux / max(len(seg), 1)
    crete = max(abs(v) for v in seg)
    print(f"HDA_MESURE taux={taux} duree_ms={duree_ms:.0f} frequence_hz={freq:.0f} crete={crete}")
    if not (330 <= duree_ms <= 520): echecs.append(f"duree {duree_ms:.0f} ms (attendu ~400)")
    if not (840 <= freq <= 920): echecs.append(f"frequence {freq:.0f} Hz (attendu 880)")
    if crete < 4000: echecs.append(f"crete {crete} trop faible")
if echecs:
    print("HDA_QEMU_ECHEC " + " ; ".join(echecs)); sys.exit(1)
print("HDA_QEMU_OK")
PY
