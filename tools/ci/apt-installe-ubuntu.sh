#!/usr/bin/env bash
# Installe uniquement les paquets des sources Ubuntu signées.
#
# Les sources viennent du runner (`/etc/apt/sources.list.d/ubuntu.sources`) quand elles y sont.
# L'image runner ubuntu-24.04 20261129 ne les a plus à cet endroit (run 48341664211, job
# 148439633464 : APT_SOURCE_UBUNTU_ABSENTE) : le script les RECONSTRUIT alors, à l'identique
# de la configuration d'Ubuntu — archives officielles, suite du système, trousseau
# `ubuntu-archive-keyring` verrouillé par `Signed-By`. Aucune source tierce, aucun dépôt non signé,
# jamais `[trusted=yes]` : la sécurité et la reproductibilité sont celles d'avant.
set -uo pipefail
[ "$#" -ge 1 ] || { echo "usage: apt-installe-ubuntu.sh PAQUET..." >&2; exit 2; }
ubuntu_sources=${APT_UBUNTU_SOURCES:-/etc/apt/sources.list.d/ubuntu.sources}
keyring=${APT_UBUNTU_KEYRING:-/usr/share/keyrings/ubuntu-archive-keyring.gpg}
temp=""
trap '[ -z "$temp" ] || rm -f "$temp"' EXIT

if [ ! -s "$ubuntu_sources" ]; then
  echo "APT_SOURCE_UBUNTU_RECONSTRUITE absente=$ubuntu_sources (contenu de /etc/apt : $(ls /etc/apt/sources.list.d 2>/dev/null | tr '\n' ' '))" >&2
  [ -s "$keyring" ] || { echo "APT_TROUSSEAU_UBUNTU_ABSENT $keyring" >&2; exit 1; }
  # shellcheck disable=SC1091
  codename=$(. /etc/os-release && echo "${UBUNTU_CODENAME:-${VERSION_CODENAME:-}}")
  case "$codename" in
    [a-z]*) ;;
    *) echo "APT_SUITE_UBUNTU_INCONNUE '$codename'" >&2; exit 1 ;;
  esac
  arch=$(dpkg --print-architecture)
  if [ "$arch" = amd64 ] || [ "$arch" = i386 ]; then
    archive=http://archive.ubuntu.com/ubuntu security=http://security.ubuntu.com/ubuntu
  else
    archive=http://ports.ubuntu.com/ubuntu-ports security=http://ports.ubuntu.com/ubuntu-ports
  fi
  temp=$(mktemp /tmp/ubuntu-sources.XXXXXX.sources)
  {
    printf 'Types: deb\nURIs: %s\nSuites: %s %s-updates %s-backports\nComponents: main universe restricted multiverse\nSigned-By: %s\n\n' \
      "${archive%% *}" "$codename" "$codename" "$codename" "$keyring"
    printf 'Types: deb\nURIs: %s\nSuites: %s-security\nComponents: main universe restricted multiverse\nSigned-By: %s\n' \
      "${security#security=}" "$codename" "$keyring"
  } > "$temp"
  ubuntu_sources=$temp
fi

opts=(-o "Dir::Etc::sourcelist=$ubuntu_sources" -o Dir::Etc::sourceparts=-
      -o APT::Update::Error-Mode=any -o Acquire::Retries=3
      -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30 -o DPkg::Lock::Timeout=120)
for essai in 1 2 3; do
  if sudo timeout 300 apt-get "${opts[@]}" update \
    && sudo timeout 900 apt-get "${opts[@]}" install -y --no-install-recommends "$@"; then
    exit 0
  fi
  echo "APT_UBUNTU_ESSAI_ECHEC essai=$essai paquets=$*" >&2
  if (( essai < 3 )); then sleep "$((essai * 15))"; fi
done
exit 1
