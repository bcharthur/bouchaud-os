#!/usr/bin/env python3
"""BOUCHAUD_DALLES_RENDUES_V1 : la reserve par dalle tient ses invariants.

Compile et joue `tools/perf/test_reserve_dalles.rs` (le module du noyau, seul,
contre un modele) : aucun bloc servi deux fois ni perdu, une dalle n'est
rendue que si tous ses blocs sont revenus et qu'aucun n'est vivant, jamais
plus de dalles libres gardees que permis. Verifie aussi que le tas passe bien
par ce module (sinon le test ne prouverait rien du noyau).
"""
import pathlib
import subprocess
import sys
import tempfile

RACINE = pathlib.Path(__file__).resolve().parent.parent
TEST = RACINE / "tools/perf/test_reserve_dalles.rs"
TAS = RACINE / "src/kernel/memory/heap.rs"


def main() -> int:
    fautes = []
    tas = TAS.read_text(encoding="utf-8")
    for attendu in ("self.dalles.depose(", "self.dalles.retire(", "dalles_tas::retire(base)",
                    "pages_tas::libere(base, forme.octets)"):
        if attendu not in tas:
            fautes.append(f"heap.rs ne contient plus `{attendu}`")
    with tempfile.TemporaryDirectory() as d:
        binaire = pathlib.Path(d) / "test_reserve_dalles"
        c = subprocess.run(["rustc", "--edition", "2021", "--test", "-O", "-o", str(binaire), str(TEST)],
                           capture_output=True, text=True)
        if c.returncode != 0:
            fautes.append("compilation du test hote : " + c.stderr[-2000:])
        else:
            r = subprocess.run([str(binaire)], capture_output=True, text=True)
            if r.returncode != 0 or "test result: ok" not in r.stdout:
                fautes.append("test hote : " + (r.stdout + r.stderr)[-2000:])
    for f in fautes:
        print("ECHEC:", f)
    if fautes:
        return 1
    print("reserve par dalle : invariants tenus, tas branche")
    return 0


if __name__ == "__main__":
    sys.exit(main())
