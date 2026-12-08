#!/usr/bin/env python3
"""BOUCHAUD_C22_PURGE_10MS_V1 -- bilan de qualification de la purge mimalloc a 10 ms.

Lit les `c22-purge.txt` des lots du job `memoire-c22-purge` (un dossier par
artefact) et rend UN verdict. Le banc C22, ses criteres et ses seuils ne
changent pas : un essai est vert si le banc l'a rendu vert (rc=0, WebContent
`verdict=borne`, `LADYBIRD_MEMOIRE_OK`). Ce bilan ajoute seulement les
conditions d'ADOPTION du delai 10 ms, a image egale :

  * bras 10 ms : 24/24 essais verts a memoire normale (lots 1 a 4) ;
  * bras 10 ms : 6/6 sous pression memoire (lot `pression`) ;
  * bras 0 ms  : 24 essais presents (reference a image egale ; ses echecs
    sont rapportes, ils invalident la comparaison sans juger le 10 ms) ;
  * restitution effective : mediane du RSS WebContent apres la seconde phase
    (m2) a 10 ms <= 110 % de celle a 0 ms, a memoire normale. Une purge
    differee qui ne rendrait plus ses pages se voit ici, meme si chaque essai
    reste sous le seuil de croissance du banc.

Sortie : une ligne `C22_PURGE_BILAN ...` puis `C22_PURGE_ADOPTABLE` (code 0)
ou `C22_PURGE_REFUSE raison=...` (code 1). Rien n'est suppose : un essai
absent est un essai manquant, jamais un vert.
"""
from __future__ import annotations

import re
import statistics
import sys
from pathlib import Path

LOTS_NORMAUX = ("1", "2", "3", "4")
ESSAIS_PAR_LOT = 6
TOLERANCE_RESTITUTION = 1.10

ESSAI = re.compile(r"^C22_PURGE delai=(\d+) lot=(\w+) essai=(\d+) rc=(\d+) vert=([01])$")
MESURE = re.compile(r"^C22_MESURE delai=(\d+) lot=(\w+) essai=(\d+) .*image=WebContent .*m2_kio=(\d+)")


def lit(dossier: Path) -> tuple[dict, dict]:
    """(essais, mesures) : clef (delai, lot, essai) -> vert (bool) / m2_kio."""
    essais, mesures = {}, {}
    for f in sorted(dossier.rglob("c22-purge.txt")):
        for ligne in f.read_text(errors="replace").splitlines():
            if m := ESSAI.match(ligne.strip()):
                essais[(m[1], m[2], int(m[3]))] = m[4] == "0" and m[5] == "1"
            elif m := MESURE.match(ligne.strip()):
                mesures[(m[1], m[2], int(m[3]))] = int(m[4])
    return essais, mesures


def bilan(essais: dict, mesures: dict) -> tuple[bool, list[str]]:
    def compte(delai, lots):
        cles = [(delai, lot, e) for lot in lots for e in range(1, ESSAIS_PAR_LOT + 1)]
        return sum(1 for c in cles if c in essais), sum(1 for c in cles if essais.get(c))

    def m2(delai):
        return [v for (d, lot, _), v in mesures.items() if d == delai and lot in LOTS_NORMAUX]

    attendu = len(LOTS_NORMAUX) * ESSAIS_PAR_LOT
    p10, v10 = compte("10", LOTS_NORMAUX)
    pp, vp = compte("10", ("pression",))
    p0, v0 = compte("0", LOTS_NORMAUX)
    p0p, v0p = compte("0", ("pression",))
    m10, m0 = m2("10"), m2("0")
    med10 = int(statistics.median(m10)) if m10 else None
    med0 = int(statistics.median(m0)) if m0 else None
    lignes = [f"C22_PURGE_BILAN delai10={v10}/{p10}/{attendu} pression10={vp}/{pp}/{ESSAIS_PAR_LOT} "
              f"delai0={v0}/{p0}/{attendu} pression0={v0p}/{p0p}/{ESSAIS_PAR_LOT} "
              f"m2_mediane_kio_10={med10} m2_mediane_kio_0={med0}"]
    raisons = []
    if p10 != attendu or v10 != attendu:
        raisons.append(f"delai10_{v10}_sur_{attendu}")
    if pp != ESSAIS_PAR_LOT or vp != ESSAIS_PAR_LOT:
        raisons.append(f"pression10_{vp}_sur_{ESSAIS_PAR_LOT}")
    if p0 != attendu:
        raisons.append(f"reference0_incomplete_{p0}_sur_{attendu}")
    elif v0 != attendu:
        raisons.append(f"reference0_en_echec_{v0}_sur_{attendu}")
    if med10 is None or med0 is None:
        raisons.append("restitution_non_mesuree")
    elif med10 > med0 * TOLERANCE_RESTITUTION:
        raisons.append(f"restitution_insuffisante_{med10}_contre_{med0}")
    if raisons:
        lignes.append("C22_PURGE_REFUSE raison=" + ",".join(raisons))
        return False, lignes
    lignes.append("C22_PURGE_ADOPTABLE")
    return True, lignes


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print("usage: c22_purge_bilan.py DOSSIER_ARTEFACTS", file=sys.stderr)
        return 2
    ok, lignes = bilan(*lit(Path(argv[1])))
    print("\n".join(lignes))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
