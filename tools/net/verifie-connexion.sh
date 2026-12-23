#!/bin/bash
# Connexions TCP non bloquantes et lectures longues : la meme sonde sous Linux,
# puis sur le noyau dans QEMU.
#
#   tools/net/verifie-connexion.sh IMAGE_BOOT      (BO_QEMU_KVM=1 impose KVM)
set -euo pipefail
cd "$(dirname "$0")/../.."
# Un reseau a part : un port ferme y refuse vraiment (sous WSL, il se tait), et
# 192.0.2.1 y existe sans jamais repondre.
# Les machines d'Ubuntu 24.04 (GitHub) refusent les espaces de noms sans
# privilege : l'isolement y passe par sudo.
if [ -z "${CONNEXION_ISOLEE:-}" ]; then
  export CONNEXION_ISOLEE=1
  if unshare -rn true 2>/dev/null; then exec unshare -rn "$0" "$@"; fi
  exec sudo -n --preserve-env unshare -n "$0" "$@"
fi
ip link set lo up; ip link add muet type dummy; ip addr add 192.0.2.2/24 dev muet; ip link set muet up
T=$(mktemp -d)
python3 -u - > "$T/serveur.log" <<'PY' & SERVEUR=$!
# Recoit un chiffre n, attend n secondes, le renvoie ; « f » ferme.
import socket, threading, time
def sert(c):
    with c:
        while (o := c.recv(1)) and o != b"f":
            time.sleep(int(o)); c.sendall(o)
def echo():
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); u.bind(("127.0.0.1", 18458))
    while True: u.sendto(*u.recvfrom(64))
threading.Thread(target=echo, daemon=True).start()
s = socket.create_server(("127.0.0.1", 18458)); print("ECOUTE", flush=True)
while True: threading.Thread(target=sert, args=(s.accept()[0],), daemon=True).start()
PY
trap 'kill $SERVEUR 2>/dev/null || true; rm -rf "$T"' EXIT
for _ in $(seq 50); do grep -q ECOUTE "$T/serveur.log" && break; sleep 0.1; done
gcc -O2 -Wall -Wextra -Werror tools/userland/connexion-probe.c -o "$T/sonde"
echo "== Linux =="; "$T/sonde" 127.0.0.1
[ -n "${1:-}" ] || exit 0
echo "== Bouchaud OS =="; tools/ci/run_sonde_noyau.sh "$1" tools/userland/connexion-probe.c CONNEXION_PROBE_OK 4
