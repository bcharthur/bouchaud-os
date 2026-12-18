#!/bin/sh
# BOUCHAUD_VISUELS_ICONES_V1 : les symboles d'origine de BouchaudVisuels, si on les a.
#
# Elles ne sont PAS dans le depot : leur archive dit « usage personnel, ne pas
# distribuer » (SF Symbols d'Apple, packs d'icones tiers). On les lit dans
# $BOUCHAUD_VISUELS_ICONES (defaut ~/.local/share/bouchaud-os/visuels-icones) et on
# les depose dans le systeme construit pour CETTE machine. Absentes, le systeme
# garde ses symboles ; les icones d'application viennent toujours de
# `tools/assets/icones.py`.
#
# usage : prepare_icones.sh DESTINATION
set -eu
src=${BOUCHAUD_VISUELS_ICONES:-$HOME/.local/share/bouchaud-os/visuels-icones}
dest=$(realpath -m "$1")
if [ ! -d "$src/simbolos" ]; then
    echo "VISUELS_ICONES absentes ($src) : icones d'Atelier"
    exit 0
fi
mkdir -p "$dest/simbolos"
cp "$src"/simbolos/*.svg "$dest/simbolos/"
echo "VISUELS_ICONES symboles=$(ls "$dest/simbolos" | wc -l)"
