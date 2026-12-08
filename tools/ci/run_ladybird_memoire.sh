#!/usr/bin/env bash
# MEMOIRE APRES DES ONGLETS FERMES (BOUCHAUD_MEMOIRE_ONGLETS_V1, P2/P9).
#
#   tools/ci/run_ladybird_memoire.sh BOOTIMAGE NATIVE_DIR [N_PAR_PHASE]
#
# Le RSS du Compositor monte de 38 a 102 Mio en 10 min d'endurance (run
# 37667817559). Fuite, ou cache borne ? Ce banc tient tout le reste constant :
# deux phases IDENTIQUES de N onglets autre site (ouverture, relais, nouveau
# WebContent, fermeture), chacune suivie de 20 s de stabilisation, reperes M0,
# M1, M2. tools/ci/analyse_memoire.py rend le verdict par processus (une fuite
# croit autant en phase 2 qu'en phase 1, un cache borne non) et, pour le
# Compositor, les objets vivants ([LB:MEM]) aux trois reperes.
#
# Verdict : stabilite (aucune panique, assertion, faute) ET memoire bornee.
set -euo pipefail
cd "$(dirname "$0")/../.."

BOOT=${1:?usage: run_ladybird_memoire.sh BOOTIMAGE NATIVE_DIR [N_PAR_PHASE]}
OUT=${2:?usage: run_ladybird_memoire.sh BOOTIMAGE NATIVE_DIR [N_PAR_PHASE]}
N=${3:-10}

SCENARIO=scenario-memoire
IMAGE=ladybird-memoire.img
LOG=serie-memoire.log
rm -rf "$SCENARIO" "$IMAGE" "$LOG" fixture-memoire.log

python3 tools/health/browser_host_fixture.py > fixture-memoire.log 2>&1 &
FIXTURE=$!
trap 'rc=$?; kill "$FIXTURE" 2>/dev/null || true; tools/ci/extrait_panique.sh "$LOG" "$OUT"; exit "$rc"' EXIT
sleep 1
kill -0 "$FIXTURE"

mkdir -p "$SCENARIO/usr/libexec/ladybird" "$SCENARIO/usr/share/ladybird" "$SCENARIO/etc/ssl/certs"
for f in BouchaudBrowserHost WebContent RequestServer ImageDecoder WebWorker Compositor WebDriver; do
  cp "$OUT/$f" "$SCENARIO/usr/libexec/ladybird/$f"
  chmod 755 "$SCENARIO/usr/libexec/ladybird/$f"
done
cp "$OUT/BouchaudBrowserHost" "$SCENARIO/bo-navigateur"
chmod 755 "$SCENARIO/bo-navigateur"
if [ -d "$OUT/resources" ]; then
  cp -a "$OUT/resources/." "$SCENARIO/usr/share/ladybird/"
fi
cp /etc/ssl/certs/ca-certificates.crt "$SCENARIO/etc/ssl/certs/ca-certificates.crt"

URL="http://10.0.2.2:18082/memoire.html?n=$N"
GC_RETENTION_GUEST_EXPORT=""
# C22, VALIDATION SEULEMENT : BO_C22_TEMOIN=1 retablit le comportement
# d'origine des tas partitionnes dans le meme binaire (temoin negatif).
C22_TEMOIN_GUEST_EXPORT=""
if [ "${BO_C22_TEMOIN:-0}" = 1 ]; then
  C22_TEMOIN_GUEST_EXPORT="export BOUCHAUD_LB_C22_TEMOIN_HISTORIQUE=1"
fi
if [ "${BO_GC_RETENTION_PROOF:-0}" = 1 ]; then
  GC_RETENTION_GUEST_EXPORT="export BOUCHAUD_GC_RETENTION_PROOF=1"
fi
# C22 A/B : verifier une hypothese de purge mimalloc sans recompiler
# le navigateur. Ce profil est EXPERIMENTAL, pas une qualification produit.
# Interdit cote temoin historique : il doit rester un temoin negatif intact.
C22_PURGE_GUEST_EXPORT=""
if [ "${BO_C22_MIMALLOC_PURGE:-0}" = 1 ] && [ "${BO_C22_TEMOIN:-0}" != 1 ]; then
  C22_PURGE_GUEST_EXPORT='export MIMALLOC_PURGE_DELAY=0
export MIMALLOC_PURGE_DECOMMITS=1'
fi
# BOUCHAUD_PERF_SESSION_V1 : A/B de PERFORMANCE de la purge mimalloc. Le
# delai exporte remplace celui du profil produit (src/gui/client.rs) ; le
# banc et ses seuils sont INCHANGES -- c'est la question posee : la memoire
# reste-t-elle bornee avec ce delai ? Interdit cote temoin historique.
if [ -n "${BO_C22_MIMALLOC_DELAI:-}" ] && [ "${BO_C22_TEMOIN:-0}" != 1 ]; then
  case "$BO_C22_MIMALLOC_DELAI" in
    ''|*[!0-9-]*) echo "BO_C22_MIMALLOC_DELAI invalide : $BO_C22_MIMALLOC_DELAI" >&2; exit 2 ;;
  esac
  C22_PURGE_GUEST_EXPORT="export MIMALLOC_PURGE_DELAY=$BO_C22_MIMALLOC_DELAI"
fi
C22_GC_LOG_LEVEL=1
C22_AZ_NATIVE_EXPORT=""
if [ "${BO_C22_AZ_DIAGNOSTIC:-0}" = 1 ] && [ "${BO_C22_TEMOIN:-0}" != 1 ]; then
  C22_GC_LOG_LEVEL=2
  C22_AZ_NATIVE_EXPORT='export BOUCHAUD_LB_C22_V9_STATS=1
export BOUCHAUD_C22_DOC_ROOT_PROOF=1'
fi
cat > "$SCENARIO/autorun" <<AUTORUN
echo "=== Bouchaud memoire ==="
export BO_AUTOSTART_BROWSER=1
export BOUCHAUD_M9=1
export BOUCHAUD_BROWSER_HOST=1
export BOUCHAUD_M11=1
export BOUCHAUD_TIME_ZONE=Europe/Paris
export BOUCHAUD_ALLOW_POPUPS=1
export BOUCHAUD_LB_MEMORY_PROOF=1
export BOUCHAUD_LB_MEMORY_TRIM_TAIL=1
export LIBGC_LOG_LEVEL=${C22_GC_LOG_LEVEL}
${GC_RETENTION_GUEST_EXPORT}
${C22_TEMOIN_GUEST_EXPORT}
${C22_PURGE_GUEST_EXPORT}
${C22_AZ_NATIVE_EXPORT}
export BOUCHAUD_M9_URL='$URL'
desktop
AUTORUN
(cd tools/userland && IMAGE="$PWD/../../$IMAGE" ./mkdisk.sh "$PWD/../../$SCENARIO" >/dev/null)

: > "$LOG"
ACCEL="-cpu max"
if [ "${BO_QEMU_KVM:-0}" = 1 ]; then
  [ -w /dev/kvm ] || { echo "BO_QEMU_KVM=1 mais /dev/kvm inaccessible" >&2; exit 1; }
  ACCEL="-enable-kvm -cpu host"
fi
# BOUCHAUD_C22_PURGE_10MS_V1 : memoire de l'invite, 8192 Mio par defaut (le
# C22 contractuel ne change pas). Un banc de PRESSION la reduit ; banc,
# analyse et seuils restent identiques.
MEMOIRE_MIO=${BO_C22_MEMOIRE_MIO:-8192}
case "$MEMOIRE_MIO" in ''|*[!0-9]*) echo "BO_C22_MEMOIRE_MIO invalide : $MEMOIRE_MIO" >&2; exit 2 ;; esac
echo "MEMOIRE_ACCEL ${ACCEL} n_par_phase=$N memoire_mio=$MEMOIRE_MIO purge=${BO_C22_MIMALLOC_DELAI:-produit}"
qemu-system-x86_64 \
  -drive format=raw,file="$BOOT" \
  -drive format=raw,file="$IMAGE" \
  -m "$MEMOIRE_MIO" -smp 4 $ACCEL -display none -no-reboot \
  -netdev "user,id=net0,guestfwd=tcp:10.0.2.100:18082-cmd:nc 127.0.0.1 18082" -device e1000,netdev=net0 \
  -audiodev none,id=muet -device AC97,audiodev=muet \
  -serial file:"$LOG" &
PID=$!

# Plafond : 2 phases x N onglets x (garde 15 s + 1 s) + 2 x 20 s + demarrage,
# large. Le banc s'arrete des que la page a fini.
PLAFOND=$(( 2 * N * 16 + 40 + 600 ))
DEBUT=$SECONDS
verdict=inconnu
while kill -0 "$PID" 2>/dev/null; do
  if grep -aq 'HOST_MEMOIRE_FIN' "$LOG"; then verdict=fini; break; fi
  # Fail-closed : un enfant qui n'a jamais charge le site B n'est PAS
  # un swap. Ne pas attendre tout le plafond sur un banc deja invalide.
  if grep -aq 'HOST_MEMOIRE_ECHEC' "$LOG"; then verdict=enfant_non_prouve; break; fi
  if grep -aq 'exec-world-writable' "$LOG"; then verdict=permissions_exec; break; fi
  if grep -aq 'Could not launch any of' "$LOG"; then verdict=ladybird_lancement; break; fi
  if grep -aq 'KERNEL PANIC' "$LOG"; then verdict=panique; break; fi
  if (( SECONDS - DEBUT > PLAFOND )); then verdict=plafond; break; fi
  sleep 5
done
[ "$verdict" = inconnu ] && verdict=vm_morte
sleep 6   # un dernier [PERF-PROC] apres le repere M2
kill -TERM "$PID" 2>/dev/null || true
sleep 1
kill -KILL "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
echo "MEMOIRE_BOUCLE $verdict duree_reelle_s=$((SECONDS - DEBUT))"

P="$LOG.propre"
sed -E 's/\x1b\[[0-9;]*m//g' "$LOG" | tr -d '\r' > "$P"
grep -aoE 'HOST_MEMOIRE_(REPERE|ONGLET) [^"]*' "$P" | awk 'NR <= 60' || true
swaps=$(grep -ac '\[LB\] PROCESS_SWAP onglet=[0-9]* raison=autre_site' "$P" || true)
echo "  marqueurs ponctuels de swap lisibles : $swaps pour $((2 * N)) onglets (diagnostic)"
# BOUCHAUD_ECHANGE_PROCESSUS_V1 : la page laissee dans l'ancien processus
# a chaque changement est fermee, pas seulement oubliee par l'UI.
fermees=$(grep -ac '\[LB\] PROCESS_SWAP_CLOSE_OLD_PAGE' "$P" || true)
echo "  anciennes pages fermees au changement de processus : $fermees"
echo "  pages jetees par l'ancien WebContent (PAGE_DISCARD) : $(grep -ac '\[LB\] PAGE_DISCARD' "$P" || true)"
# Ou restent les contextes : par connexion WebContent du Compositor, crees
# (CONTEXT_CREATE), detruits un par un (CONTEXT_DESTROY), ou tous a la fermeture
# du pair (PEER_CLOSE). Seules les connexions qui en gardent sont imprimees.
python3 - "$P" <<'PY' || true
import re, sys
crees, detruits, ferme, ctx_conn = {}, {}, set(), {}
for l in open(sys.argv[1], errors="replace"):
    if m := re.search(r"\[LB\] CONTEXT_CREATE ctx=(\d+) page=(\d+) conn=(\d+)", l):
        crees[m[3]] = crees.get(m[3], 0) + 1; ctx_conn[m[1]] = (m[3], m[2])
    elif m := re.search(r"\[LB\] CONTEXT_DESTROY ctx=(\d+) conn=(\d+)", l):
        detruits[m[2]] = detruits.get(m[2], 0) + 1
    elif m := re.search(r"\[LB\] PEER_CLOSE conn=(\d+)", l):
        ferme.add(m[1])
restes = {c: n - detruits.get(c, 0) for c, n in crees.items() if c not in ferme and n - detruits.get(c, 0) > 0}
print(f"  CONTEXTES_PAR_CONNEXION connexions={len(crees)} fermees={len(ferme)} crees={sum(crees.values())} detruits_un_par_un={sum(detruits.values())}")
for c, n in sorted(restes.items(), key=lambda kv: -kv[1])[:8]:
    print(f"  CONTEXTES_RESTANTS conn={c} restants={n} crees={crees[c]} detruits={detruits.get(c, 0)}")
PY

echo "== verdict =="
echecs=()
exige() { local quoi=$1; shift; if "$@"; then echo "  ok      $quoi"; else echo "  ECHEC   $quoi"; echecs+=("$quoi"); fi; }
exige "la page a fini (HOST_MEMOIRE_FIN), boucle sur ${verdict}" test "$verdict" = fini
exige "exactement $((2 * N)) swaps distincts, onglets fermes et nouveaux WebContent recoltes" python3 tools/ci/preuve_swaps.py "$LOG" "$N"
exige "aucune panique noyau" bash -c "! grep -aq 'KERNEL PANIC' '$P'"
exige "aucune assertion, aucun MUST() ni ASSERT en echec" bash -c "! grep -aqE 'VERIFICATION FAILED|UNEXPECTED ERROR|ASSERTION FAILED' '$P'"
exige "aucune faute de processus" bash -c "! grep -aq 'PROCESS_FAULT pid=' '$P'"
if python3 tools/ci/analyse_memoire.py "$LOG"; then
  echo "  ok      memoire bornee apres deux phases identiques"
else
  echo "  ECHEC   memoire : croissance ou reperes absents (voir ci-dessus)"
  echecs+=("memoire")
fi
# BOUCHAUD_P13_GC_RETENTION_V3 : la preuve GC appartient UNIQUEMENT au
# troisieme run diagnostic. Les deux runs de benchmark restent purs.
if [ "${BO_GC_RETENTION_PROOF:-0}" = 1 ]; then
  if python3 tools/ci/analyse_gc_retention.py "$LOG"; then
    echo "  ok      retention PageClient attribuee par resumes GC redondants"
  else
    echo "  ECHEC   preuve GC retention absente, tronquee ou incoherente"
    echecs+=("preuve_gc_retention")
  fi
else
  echo "  info    preuve GC retention non demandee sur ce run de mesure"
fi
if [ ${#echecs[@]} -eq 0 ]; then
  echo "LADYBIRD_MEMOIRE_OK n_par_phase=$N"
else
  echo "LADYBIRD_MEMOIRE_ECHEC n=${#echecs[@]}"
  exit 1
fi
