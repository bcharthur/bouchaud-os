#!/usr/bin/env python3
"""BOUCHAUD_NATIVE_CIMETIERE_V1 : une extremite fermee lache sa file, et la
destruction des chaines de canaux imbriques est iterative.

Compile et joue `tools/native/test_cimetiere.rs` (un million de maillons,
profondeur de destruction <= 2), et verifie que `ChannelEndpoint::drop`
detache sa file et la confie au cimetiere.
"""
import pathlib
import subprocess
import sys
import tempfile

RACINE = pathlib.Path(__file__).resolve().parent.parent


def main() -> int:
    fautes = []
    canal = (RACINE / "src/kernel/native/ipc/channel.rs").read_text(encoding="utf-8")
    for attendu in ("core::mem::take(&mut state.queues[self.side])", "CIMETIERE.enterre(orphelins)"):
        if attendu not in canal:
            fautes.append(f"channel.rs ne contient plus `{attendu}`")
    with tempfile.TemporaryDirectory() as d:
        b = pathlib.Path(d) / "test_cimetiere"
        c = subprocess.run(["rustc", "--edition", "2021", "--test", "-O", "-o", str(b),
                            str(RACINE / "tools/native/test_cimetiere.rs")], capture_output=True, text=True)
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
    print("canaux : file videe a la fermeture, destruction iterative")
    return 0


if __name__ == "__main__":
    sys.exit(main())
