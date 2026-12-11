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
# BOUCHAUD_HDA_CHOIX_V1 : un premier controleur SANS sortie precede le bon,
# comme le HDMI precede la prise casque sur le Trigkey. Un pilote qui prend le
# premier controleur echoue ici.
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
autorun.write_text("journal off\necho HDA_BANC_DEBUT\nvolume 100\nbip 880 400\nvolume 20\nbip 880 400\nvolume\necho HDA_BANC_FIN\npoweroff\n", encoding="ascii")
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
  -device intel-hda,id=leurre \
  -device intel-hda,id=prise -device hda-output,bus=prise.0,audiodev=snd0 \
  -serial file:"$SORTIE/serie.log"
sed -E -e 's/\x1b\[[0-9;]*m//g' -e 's/\r//g' "$SORTIE/serie.log" > "$SORTIE/serie.propre.log"

python3 - "$SORTIE" <<'PY'
import sys, wave, struct
from pathlib import Path
d = Path(sys.argv[1])
log = (d / "serie.propre.log").read_text(errors="replace")
echecs = []
for motif in ("hda: sortie audio prete", "HDA_BANC_FIN", "volume: 20 %"):
    if motif not in log:
        echecs.append(f"journal : « {motif} » absent")
try:
    w = wave.open(str(d / "sortie.wav"))
    n, taux, voies = w.getnframes(), w.getframerate(), w.getnchannels()
    brut = w.readframes(n)
except Exception as e:
    print(f"HDA_QEMU_ECHEC wav illisible : {e}"); sys.exit(1)
echantillons = struct.unpack("<%dh" % (len(brut) // 2), brut)[::voies]
seuil = 200
actifs = [i for i, v in enumerate(echantillons) if abs(v) > seuil]
if not actifs:
    echecs.append("WAV : aucun signal")
else:
    # Segments d'activite separes par au moins 80 ms de silence.
    segments, debut, dernier = [], actifs[0], actifs[0]
    for i in actifs[1:]:
        if i - dernier > taux * 0.08:
            segments.append((debut, dernier)); debut = i
        dernier = i
    segments.append((debut, dernier))
    segments = [x for x in segments if x[1] - x[0] > taux * 0.1]
    mesures = []
    for a, b in segments:
        seg = echantillons[a:b]
        duree_ms = len(seg) * 1000 / taux
        passages = sum(1 for x, y in zip(seg, seg[1:]) if x < 0 <= y)
        freq = passages * taux / max(len(seg), 1)
        crete = max(abs(v) for v in seg)
        mesures.append((duree_ms, freq, crete))
        print(f"HDA_MESURE taux={taux} duree_ms={duree_ms:.0f} frequence_hz={freq:.0f} crete={crete}")
    if len(segments) < 1:
        echecs.append("aucun segment sonore")
    else:
        # Deux bips de 400 ms a la suite (volume 100 puis 20), meme segment ou
        # deux segments : on compare la crete de chaque moitie.
        a0 = segments[0][0]
        def crete_fenetre(debut_s, fin_s):
            return max((abs(v) for v in echantillons[a0 + int(debut_s * taux): a0 + int(fin_s * taux)]), default=0)
        fort, faible = crete_fenetre(0.06, 0.34), crete_fenetre(0.50, 0.78)
        for duree_ms, freq, crete in mesures:
            if not (840 <= freq <= 920): echecs.append(f"frequence {freq:.0f} Hz (attendu 880)")
        total = (segments[-1][1] - a0) * 1000 / taux
        if not (700 <= total <= 950): echecs.append(f"duree totale {total:.0f} ms (attendu ~800)")
        if fort < 4000: echecs.append(f"crete {fort} trop faible")
        if not fort >= 2 * faible: echecs.append(f"volume 100 -> 20 : cretes {fort} -> {faible}, attendu au moins un facteur 2")
        else: print(f"HDA_VOLUME crete_100={fort} crete_20={faible} rapport={fort/max(faible,1):.1f}")
if echecs:
    print("HDA_QEMU_ECHEC " + " ; ".join(echecs)); sys.exit(1)
print("HDA_QEMU_OK")
PY
