#!/usr/bin/env python3
"""Rapproche les P95/P99 des callbacks APIC, de l'acceptation et de l'entrée IRQ."""
import argparse
from bisect import bisect_right
from collections import defaultdict
import csv
import json
from pathlib import Path

from simpletrace import Analyzer2, process
from trace_hote_reveil import PERTE, ancres, borne_hote, residu_raccord, trace_linux


class EvenementsApic(Analyzer2):
    def __init__(self):
        self.evenements = defaultdict(list)
        self.ancres = []

    def catchall(self, *args, event, timestamp_ns, **kwargs):
        if event.name in {'dropped', 'Dropped_Event'}:
            raise ValueError('Perte simpletrace QEMU')
        if event.name == 'diag_horloge_debugcon':
            self.ancres.append(timestamp_ns)
        elif event.name.startswith('diag_apic_'):
            self.evenements[(event.name, *args[:2])].append((timestamp_ns, *args[2:]))


def intervalle(t, points, residu):
    for g, d in zip(points, points[1:]):
        if g[1] <= t <= d[0]:
            a, b = borne_hote(t, g, d)
            return a - residu, b + residu
    return None


def traite(ligne, evenements, points, residu):
    if ligne['raccord_irq'] != 'ok':
        return (ligne['raccord_irq'], '', '', '', '')
    bornes = intervalle(int(ligne['irq_invite_ns']), points, residu)
    if not bornes:
        return ('irq_hors_ancres', '', '', '', '')
    cpu = int(ligne['cpu_scan_plus_un']) - 1
    vector = 0xf1  # unique voie qui appelle sert_echeances_au_vecteur_local
    acceptes = evenements[('diag_apic_accept', cpu, vector)]
    i = bisect_right(acceptes, bornes[1], key=lambda evt: evt[0]) - 1
    if i <= 0:
        return ('acceptation_absente', '', '', '', '')
    accept = acceptes[i][0]
    if accept > bornes[0]:
        return ('acceptation_dans_incertitude', '', '', '', '')
    precedente = acceptes[i - 1][0]
    demandes = evenements[('diag_apic_request', cpu, vector)]
    a = bisect_right(demandes, precedente, key=lambda evt: evt[0])
    b = bisect_right(demandes, accept, key=lambda evt: evt[0])
    if b - a != 1:
        return ('demande_ambigue', '', '', '', '')
    callbacks = evenements[('diag_apic_callback', cpu, vector)]
    debut = bisect_right(callbacks, precedente, key=lambda evt: evt[0])
    fin = bisect_right(callbacks, demandes[a][0], key=lambda evt: evt[0])
    if fin - debut != 1 or callbacks[debut][1]:
        return ('callback_absent_ou_ambigu', '', '', '', '')
    callback, _, prevu, actuel = callbacks[debut]
    return ('raccorde', actuel - prevu, accept - callback, bornes[0] - accept, bornes[1] - accept)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('trace_events', type=Path)
    parser.add_argument('preuve', type=Path)
    args = parser.parse_args()
    rep = args.preuve
    with (rep / 'hote-vcpu.jsonl').open() as f:
        mapping = {c['thread-id']: c['cpu-index'] for c in json.loads(next(f))['cpu_map']}
    with (rep / 'hote.trace').open() as f:
        marques, _ = trace_linux(f, mapping)
    if PERTE.search((rep / 'hote-stats.txt').read_text()):
        raise ValueError('Trace Linux tronquée')
    points = ancres(rep, marques)
    apic = EvenementsApic()
    process(str(args.trace_events), str(rep / 'qemu-apic.trace'), apic)
    if len(apic.ancres) != len(marques) or any(q > h + 999 for q, h in zip(apic.ancres, marques)):
        raise ValueError('Ancres Linux et QEMU incompatibles')
    for liste in apic.evenements.values():
        liste.sort()
    mesures = ('raccord_apic', 'callback_moins_programme_ns', 'callback_vers_accept_ns',
               'accept_vers_irq_min_ns', 'accept_vers_irq_max_ns')
    with (rep / 'raccord-hote.csv').open() as f, (rep / 'raccord-apic.csv').open('w', newline='') as g:
        source = csv.DictReader(f)
        sortie = csv.DictWriter(g, fieldnames=[*source.fieldnames, *mesures])
        sortie.writeheader()
        residu = residu_raccord(points)
        for ligne in source:
            resultat = traite(ligne, apic.evenements, points, residu)
            sortie.writerow({**ligne, **dict(zip(mesures, resultat))})
    print(f'APIC ancres={len(marques)} ecart_max_ns={max(h - q for q,h in zip(apic.ancres, marques))}')


if __name__ == '__main__':
    main()
