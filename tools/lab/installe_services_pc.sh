#!/usr/bin/env bash
# BOUCHAUD_LAB_RESEAU_AUTONOME_V1 -- le laboratoire reprend SEUL apres un
# redemarrage du PC (WSL2 + systemd).
#
#   tools/lab/installe_services_pc.sh [REF]      (defaut : HEAD de cet arbre)
#   tools/lab/installe_services_pc.sh --retire   (tout desinstaller)
#
# - Un arbre d'OUTILS stable (~/.local/share/bouchaud-lab/outils, detache sur
#   REF) : les services ne tournent jamais depuis un worktree de travail qui
#   change de branche.
# - Services systemd UTILISATEUR, relances en cas d'echec :
#     bouchaud-lab-miroir      bplab servir      (miroir OTA, TCP 8765)
#     bouchaud-lab-collecteur  bplab telemetrie  (annonces signees -> cible.json, evenements)
#     bouchaud-lab-veille      bplab veille      (timer : au demarrage puis toutes les 5 min)
#   « linger » : ils demarrent avec WSL, sans session ouverte.
# - Cote Windows, une tache planifiee A L'OUVERTURE DE SESSION garde WSL
#   allume (`wsl.exe --exec sleep infinity`, sans fenetre). Sans elle, WSL
#   ne demarre qu'a la premiere console ouverte.
# Rien n'ouvre de port supplementaire : les regles Hyper-V TCP 8765 / UDP
# 2223 existent deja ; le pare-feu reste actif.
set -euo pipefail
cd "$(dirname "$0")/../.."
OUTILS=${BOUCHAUD_LAB_OUTILS:-$HOME/.local/share/bouchaud-lab/outils}
UNITES=$HOME/.config/systemd/user
TACHE=BouchaudLab-WSL
DISTRO=${WSL_DISTRO_NAME:-Ubuntu}

if [ "${1:-}" = --retire ]; then
  systemctl --user disable --now bouchaud-lab-miroir.service bouchaud-lab-collecteur.service bouchaud-lab-veille.timer 2>/dev/null || true
  rm -f "$UNITES"/bouchaud-lab-*.service "$UNITES"/bouchaud-lab-*.timer
  systemctl --user daemon-reload
  powershell.exe -NoProfile -Command "Unregister-ScheduledTask -TaskName '$TACHE' -Confirm:\$false" 2>/dev/null || true
  echo "SERVICES_PC_RETIRES (l'arbre d'outils $OUTILS est garde)"
  exit 0
fi

REF=$(git rev-parse "${1:-HEAD}")
if [ -d "$OUTILS/.git" ] || [ -f "$OUTILS/.git" ]; then
  [ -z "$(git -C "$OUTILS" status --porcelain)" ] || { echo "ARBRE_OUTILS_SALE $OUTILS" >&2; exit 2; }
  git -C "$OUTILS" checkout -q --detach "$REF"
else
  git worktree add -q --detach "$OUTILS" "$REF"
fi
echo "OUTILS $OUTILS @ $(git -C "$OUTILS" rev-parse --short=12 HEAD)"

mkdir -p "$UNITES"
service() { # nom description commande [type]
  cat > "$UNITES/bouchaud-lab-$1.service" <<EOF
[Unit]
Description=Bouchaud Lab -- $2
After=network-online.target
Wants=network-online.target

[Service]
Type=${4:-simple}
WorkingDirectory=$OUTILS
ExecStart=/usr/bin/python3 $OUTILS/tools/lab/bplab.py $3
$( [ "${4:-simple}" = simple ] && printf 'Restart=always\nRestartSec=10' )

[Install]
WantedBy=default.target
EOF
}
service miroir "miroir OTA (bplab servir)" servir
service collecteur "annonces et telemetrie (bplab telemetrie)" telemetrie
service veille "releve d'autonomie (bplab veille)" veille oneshot
cat > "$UNITES/bouchaud-lab-veille.timer" <<EOF
[Unit]
Description=Bouchaud Lab -- releve d'autonomie toutes les 5 min

[Timer]
OnBootSec=2min
OnUnitActiveSec=5min

[Install]
WantedBy=timers.target
EOF

# Les instances lancees a la main avant les services : une seule ecoute.
pkill -f "tools/lab/bplab.py (servir|telemetrie)$" 2>/dev/null || true
sleep 1
systemctl --user daemon-reload
systemctl --user enable --now bouchaud-lab-miroir.service bouchaud-lab-collecteur.service bouchaud-lab-veille.timer
loginctl enable-linger "$USER" 2>/dev/null || sudo -n loginctl enable-linger "$USER" 2>/dev/null \
  || echo "LINGER_NON_ACTIVE : lancer une fois « sudo loginctl enable-linger $USER »" >&2

# Windows : garder WSL allume des l'ouverture de session.
powershell.exe -NoProfile -Command "
\$a = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument '--headless wsl.exe -d $DISTRO --exec /usr/bin/sleep infinity'
\$t = New-ScheduledTaskTrigger -AtLogOn -User \$env:USERNAME
\$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0 -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName '$TACHE' -Action \$a -Trigger \$t -Settings \$s -Description 'Bouchaud Lab : garde WSL allume (miroir OTA, decouverte, telemetrie)' -Force | Out-Null
(Get-ScheduledTask -TaskName '$TACHE').State" | tr -d '\r' | sed 's/^/TACHE_WINDOWS /'

systemctl --user --no-pager --plain list-units 'bouchaud-lab-*' | sed -n '1,6p'
echo "SERVICES_PC_OK linger=$(loginctl show-user "$USER" -p Linger --value 2>/dev/null)"
