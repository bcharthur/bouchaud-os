#!/usr/bin/env bash
# À exécuter par l’administrateur Linux de l’hôte réservé.
set -euo pipefail

usage() {
    echo "Usage : $0 installer | verifier {4|8} DEPOT SHA UNITE_SYSTEMD SORTIE_JSON" >&2
    exit 2
}

case ${1:-} in
    installer)
        [[ $# == 1 && $(id -u) != 0 ]] || usage
        . /etc/os-release
        [[ $ID == ubuntu && $VERSION_ID == 24.04 ]]
        [[ $(systemd-detect-virt || true) == none ]]
        # Réutiliser la même politique de signature que les runners hébergés.
        outils=$(cd "$(dirname "$0")" && pwd)
        "$outils/apt-installe-ubuntu.sh" qemu-system-x86 qemu-utils musl-tools \
            build-essential git python3 curl ca-certificates
        id bouchaud-runner >/dev/null 2>&1 || sudo adduser --disabled-password --gecos '' bouchaud-runner
        sudo usermod -aG kvm bouchaud-runner
        sudo modprobe kvm_amd
        test -c /dev/kvm
        test "$(stat -c %G /dev/kvm)" = kvm
        ;;
    verifier)
        [[ $# == 6 && ( $2 == 4 || $2 == 8 ) && $4 =~ ^[0-9a-f]{40}$ && $5 == actions.runner.*.service ]] || usage
        depot=$(realpath "$3")
        sortie=$(realpath -m "$6")
        systemctl is-active --quiet "$5"
        [[ $(systemctl show --value -p User "$5") == bouchaud-runner ]]
        pid=$(systemctl show --value -p MainPID "$5")
        [[ $pid =~ ^[1-9][0-9]*$ ]]
        tmp=$(sudo -Hu bouchaud-runner mktemp -d)
        trap 'sudo -Hu bouchaud-runner rm -f -- "$tmp/p13.json"; sudo -Hu bouchaud-runner rmdir -- "$tmp"' EXIT
        statut=0
        sudo -Hu bouchaud-runner bash -c '
            set -euo pipefail
            export PATH="$HOME/.cargo/bin:$PATH"
            cd "$1"
            test "$(git rev-parse HEAD)" = "$2"
            test -z "$(git status --porcelain)"
            rustup show active-toolchain
            cargo bootimage --version
            musl-gcc --version
            BOUCHAUD_DEDICATED_HOST=YES python3 tools/ci/p13_kvm_host_preflight.py \
                --min-cpus "$3" --cpu-pid "$4" --output "$5"
        ' bash "$depot" "$4" "$2" "$pid" "$tmp/p13.json" || statut=$?
        if sudo -Hu bouchaud-runner test -f "$tmp/p13.json"; then
            sudo -Hu bouchaud-runner cat "$tmp/p13.json" > "$sortie"
        fi
        exit "$statut"
        ;;
    *) usage ;;
esac
