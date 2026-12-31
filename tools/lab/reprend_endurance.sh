#!/bin/sh
# Même commande au démarrage et après interruption de l'hôte.
# Le bureau, le navigateur et la scène 3D doivent déjà tourner.
set -eu
[ "$#" -ge 3 ] || { echo "usage: $0 DOSSIER NOM_NAVIGATEUR NOM_3D [AUTRES_PROGRAMMES...]" >&2; exit 2; }
sortie=$1
shift
umask 077
mkdir -p "$sortie"
exec 9>"$sortie/superviseur.lock"
flock -n 9 || exit 2
for nom do
    [ -n "$nom" ] || exit 2
    shift
    set -- "$@" --programme "$nom"
done
banc=$(dirname "$0")/endurance.py
essais=0
while :; do
    if [ -f "$sortie/etat.json" ]; then
        reprise=--reprendre
    else
        reprise=
    fi
    if python3 "$banc" --heures 24 --sortie "$sortie" $reprise "$@" >>"$sortie/suivi.log" 2>&1; then
        exit 0
    fi
    # Une conclusion négative reste définitive. Seule une interruption
    # avec point de reprise valide autorise un redémarrage du collecteur.
    [ -f "$sortie/etat.json" ] || exit 1
    python3 -c 'import json,sys; sys.exit(int(json.load(open(sys.argv[1]))["termine"]))' "$sortie/etat.json" || exit 1
    essais=$((essais+1))
    [ "$essais" -le 3 ] || exit 1
    sleep 10
done
