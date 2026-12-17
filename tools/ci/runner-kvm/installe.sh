#!/usr/bin/env bash
# BOUCHAUD_PREUVE_KVM_RUNNER_DEDIE_V1 -- prepare un serveur x86 DEDIE (Debian/Ubuntu)
# pour la preuve KVM SMP8. A lancer en root sur une machine SANS secret, jamais sur
# un poste personnel. N'enregistre pas le runner : le jeton d'enregistrement est
# fourni par le proprietaire du depot (Settings > Actions > Runners).
set -euo pipefail
[ "$(id -u)" = 0 ] || { echo "root requis" >&2; exit 1; }
grep -qi microsoft /proc/version && { echo "WSL refuse" >&2; exit 1; }
[ -c /dev/kvm ] || { echo "/dev/kvm absent : machine sans virtualisation materielle" >&2; exit 1; }
apt-get update -qq
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq qemu-system-x86 ovmf musl-tools build-essential \
  python3 git curl jq util-linux unzip ca-certificates gh
cores=$(lscpu -p=CORE,CPU | grep -v '^#' | sort -t, -k1,1n -u | cut -d, -f2 | paste -sd, -)
n=$(echo "$cores" | tr ',' '\n' | wc -l)
echo "Coeurs physiques : $n  (un fil logique par coeur : $cores)"
[ "$n" -ge 8 ] || { echo "Il faut au moins 8 coeurs PHYSIQUES pour SMP8 (trouves : $n)" >&2; exit 1; }
cat <<EOT
Etapes restantes, par le proprietaire du depot :
  1. Creer un utilisateur sans privilege 'runner' (groupe kvm), non sudoer.
  2. Installer actions/runner, l'enregistrer avec les etiquettes : bouchaud-kvm-smp8
     et l'option --ephemeral, dans un groupe de runners restreint a ce depot.
  3. Definir pour ce runner :  BO_CPUS_HOTE=$(echo "$cores" | cut -d, -f1-8)
  4. Isoler ces coeurs (optionnel, recommande) : isolcpus=$(echo "$cores" | cut -d, -f1-8)
EOT
