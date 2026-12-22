#!/usr/bin/env bash
set -euo pipefail
source "$(dirname "$0")/run_coupure_persistance.sh"
log=$(mktemp)
trap 'rm -f "$log"' EXIT
for fin in '' $'\033[90m' '+ ' 'COUPURE_ACQUITTE version=53' $'\r'; do
  printf 'COUPURE_ACQUITTE version=532\r\n\033[0mCOUPURE_ACQUITTE version=533\r\n%s' "$fin" > "$log"
  [[ $(lignes_completes "$log") == $'COUPURE_ACQUITTE version=532\nCOUPURE_ACQUITTE version=533' ]]
done
printf 'COUPURE_ACQUITTE version=53' > "$log"
[[ -z $(lignes_completes "$log") ]]
echo COUPURE_SERIE_OK
