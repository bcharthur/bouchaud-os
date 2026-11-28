#!/usr/bin/env bash
# QEMU amont épinglé. Ce binaire sert uniquement au diagnostic TCG.
set -euo pipefail
rep=${1:?répertoire de compilation absent}
mkdir -p "$rep/src" "$rep/build"
rep=$(realpath "$rep")
git -C "$rep/src" init -q
git -C "$rep/src" fetch --depth=1 https://github.com/qemu/qemu.git refs/tags/v8.2.2
git -C "$rep/src" checkout -q --detach FETCH_HEAD
test "$(git -C "$rep/src" rev-parse HEAD)" = 11aa0b1ff115b86160c4d37e7c37e6a6b13b77ea
python3 - "$rep/src" <<'PY'
from pathlib import Path
import sys

racine = Path(sys.argv[1])


def remplace(fichier, avant, apres):
    p = racine / fichier
    contenu = p.read_text()
    if contenu.count(avant) != 1:
        raise ValueError(f'source QEMU inattendue dans {fichier}')
    p.write_text(contenu.replace(avant, apres))


def ajoute(fichier, traces):
    with (racine / fichier).open('a') as f:
        f.write('\n' + traces + '\n')


ajoute('hw/intc/trace-events', '''diag_apic_callback(int cpu, int vector, int masque, int64_t prevu, int64_t actuel) "cpu=%d vector=%d masque=%d prevu=%" PRId64 " actuel=%" PRId64
 diag_apic_request(int cpu, int vector) "cpu=%d vector=%d"
 diag_apic_accept(int cpu, int vector) "cpu=%d vector=%d"'''.replace('\n ', '\n'))
remplace('hw/intc/apic.c', '    apic_local_deliver(s, APIC_LVT_TIMER);', '''    uint32_t lvt = s->lvt[APIC_LVT_TIMER];
    trace_diag_apic_callback(CPU(s->cpu)->cpu_index, lvt & 0xff,
                             !!(lvt & APIC_LVT_MASKED), s->next_time,
                             qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL));
    apic_local_deliver(s, APIC_LVT_TIMER);''')
remplace('hw/intc/apic.c', '    kvm_report_irq_delivered(!apic_get_bit(s->irr, vector_num));', '''    trace_diag_apic_request(CPU(s->cpu)->cpu_index, vector_num);
    kvm_report_irq_delivered(!apic_get_bit(s->irr, vector_num));''')
remplace('hw/intc/apic.c', '    apic_reset_bit(s->irr, intno);', '''    trace_diag_apic_accept(CPU(s->cpu)->cpu_index, intno);
    apic_reset_bit(s->irr, intno);''')
remplace('hw/char/debugcon.c', '#include "qemu/osdep.h"', '#include "qemu/osdep.h"\n#include "trace.h"')
remplace('hw/char/debugcon.c', '    qemu_chr_fe_write_all(&s->chr, &ch, 1);', '''    if (ch == 'R') {
        trace_diag_horloge_debugcon((unsigned char)ch);
    }
    qemu_chr_fe_write_all(&s->chr, &ch, 1);''')
ajoute('hw/char/trace-events', 'diag_horloge_debugcon(unsigned valeur) "valeur=%u"')
PY
cd "$rep/build"
"$rep/src/configure" --target-list=x86_64-softmmu --disable-docs --disable-werror \
  --disable-gtk --disable-sdl --disable-vnc --disable-curses --enable-slirp \
  --enable-trace-backends=simple
ninja -j 4 qemu-system-x86_64 trace/trace-events-all
test -s trace/trace-events-all
./qemu-system-x86_64 --version
