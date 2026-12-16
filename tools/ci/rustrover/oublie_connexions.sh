#!/bin/sh
# Efface les jetons de connexion (Claude Code, GitHub CLI, Codex) de l'atelier.
# A lancer avant de laisser la machine a quelqu'un d'autre, depuis le terminal
# de l'IDE : `sh tools/ci/rustrover/oublie_connexions.sh`. Le disque n'est pas
# chiffre ; l'atelier est reecrit sur STATE a la prochaine synchronisation.
set -eu
cd "${HOME:-/home/atelier}"
for chemin in .claude/.credentials.json .claude.json .config/gh/hosts.yml .codex/auth.json .git-credentials .netrc; do
    if [ -e "$chemin" ]; then
        /bin/busybox rm -f "$chemin"
        echo "efface : $chemin"
    fi
done
/bin/busybox sync
echo "Connexions effacees : refaire 'claude auth login' et 'gh auth login'."
