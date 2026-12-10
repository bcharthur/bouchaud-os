#!/usr/bin/env python3
"""BOUCHAUD_FUSEAU_PARIS_V1 : l'heure affichee suit Europe/Paris (ete compris).

Compile et joue `tools/perf/test_fuseau.rs`, et verifie qu'aucun decalage
constant ne revient dans l'affichage (UTC+2 fige : une heure d'avance l'hiver).
"""
import pathlib
import subprocess
import sys
import tempfile

RACINE = pathlib.Path(__file__).resolve().parent.parent


def main() -> int:
    fautes = []
    for f in ("src/arch/x86_64/rtc.rs", "src/kernel/debug/journal.rs"):
        if "LOCAL_UTC_OFFSET_HOURS" in (RACINE / f).read_text(encoding="utf-8"):
            fautes.append(f"{f} : decalage constant revenu")
    with tempfile.TemporaryDirectory() as d:
        b = pathlib.Path(d) / "test_fuseau"
        c = subprocess.run(["rustc", "--edition", "2021", "--test", "-o", str(b),
                            str(RACINE / "tools/perf/test_fuseau.rs")], capture_output=True, text=True)
        if c.returncode:
            fautes.append("compilation : " + c.stderr[-1500:])
        else:
            r = subprocess.run([str(b)], capture_output=True, text=True)
            if r.returncode or "test result: ok" not in r.stdout:
                fautes.append("test : " + (r.stdout + r.stderr)[-1500:])
    for f in fautes:
        print("ECHEC:", f)
    if fautes:
        return 1
    print("fuseau Europe/Paris : bascules d'ete et d'hiver tenues")
    return 0


if __name__ == "__main__":
    sys.exit(main())
