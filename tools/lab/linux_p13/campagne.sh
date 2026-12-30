#!/bin/bash
# Dans le Linux natif du Trigkey : les scripts OFFICIELS, criteres inchanges.
# La machine ne fait rien d'autre : l'attestation d'hote dedie est exacte ici.
HOTE=$1; export BOUCHAUD_DEDICATED_HOST=YES HOME=/root LC_ALL=C.UTF-8
cd /depot; P=/preuves; mkdir -p $P
BOOT=$PWD/target/x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin
etape() { local n=$1; shift; date -u +%FT%TZ > $P/$n.debut; "$@" > $P/$n.log 2>&1; echo "$n code=$?" | tee -a $P/resultats.txt; envoie; }
envoie() { tar -czf /tmp/p.tgz -C / preuves; curl -sf -m 120 -H "X-Sha256: $(sha256sum /tmp/p.tgz | cut -d' ' -f1)" --data-binary @/tmp/p.tgz "http://$HOTE/preuves" > /dev/null || echo ENVOI_RATE; }
# Une etape bloquee ne doit pas retenir la machine : personne n'est devant.
( sleep 9000; echo "delai_global code=124" >> $P/resultats.txt; envoie; echo b > /proc/sysrq-trigger ) &
{ uname -a; git rev-parse HEAD; sha256sum "$BOOT"; lscpu; free -m; systemd-detect-virt; } > $P/hote.txt 2>&1
# Un TSC mal etalonne au demarrage fait passer Linux sur HPET : a savoir pour
# juger des delais fins.
{ echo "clocksource=$(cat /sys/devices/system/clocksource/clocksource0/current_clocksource)"; dmesg | grep -iE 'tsc|clocksource'; } > $P/horloge.txt 2>&1
etape preflight python3 tools/ci/p13_kvm_host_preflight.py --min-cpus 8 --output $P/preflight-kvm8.json
grep -q '^preflight code=0' $P/resultats.txt || exit 2
P13_QUALIFICATION_OUT=$P/smp8 etape smp8 bash tools/ci/run_p13_dedicated_kvm.sh "$BOOT" smp8
for c in 1 2 3; do P13_QUALIFICATION_OUT=$P/campagne-$c etape campagne-$c bash tools/ci/run_p13_dedicated_kvm.sh "$BOOT" baseline; done
export PYTHONPATH=tools/ci/reliability
etape soak-smp8 python3 tools/ci/p13_kvm_soak.py "$BOOT" --disk endurance-scenario/endurance.img \
  --markers endurance-scenario/marqueurs-endurance.txt --minutes 30 --output $P/soak-smp8
if grep -v 'code=0$' $P/resultats.txt; then exit 1; fi
