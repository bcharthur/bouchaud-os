#!/usr/bin/env python3
"""BOUCHAUD_VERROU_RAMFS_TEMPORAIRE_V1 : personne ne reprend le verrou du RAMFS qu'il tient.

    if let Some(n) = ramfs::fs().find_child(..) { ramfs::fs().libere_noeud(n); }

En Rust 2021, ce que cree l'examine d'un `if let`, `while let`, `match` ou `for`
vit jusqu'a la fin du corps : le verrou y est encore tenu, et le reprendre fige
tout le systeme de fichiers. La ligne se lit bien et ne se trompe que le jour ou
le corps s'execute (revue de #632, `epreuve::remet`).

`verifie-verrou-ramfs.py` suit, lui, les gardes nommees de `fs/persistance`.
"""
import re
import sys
from pathlib import Path

PRISE = r"(?<![\w.])(?:crate::fs::)?(?:ramfs::)?fs\(\)"
# Ce qui prend ce verrou sans le dire.
AUSSI = r"|(?<![\w.])(?:\w+::)*(?:copie_entiere|logical_len|dossier_d_avant|dossier_prive|dossier_applications|ecrit_tout)\("


def branche(t: str, i: int):
    """(examine, corps) de la construction qui commence en `i`."""
    p = 0
    for k in range(i, len(t)):
        c = t[k]
        if c in "([":
            p += 1
        elif c in ")]":
            p -= 1
        elif c == ";" and p == 0:
            return None
        elif c == "{" and p == 0:
            d = 1
            for j in range(k + 1, len(t)):
                d += (t[j] == "{") - (t[j] == "}")
                if d == 0:
                    return t[i:k], t[k:j]
            return None
    return None


def fautes(t: str):
    t = re.sub(r"//[^\n]*", lambda m: " " * len(m.group()), t)
    for m in re.finditer(r"\b(?:if let|while let|match|for)\b", t):
        b = branche(t, m.start())
        if b and re.search(PRISE + r"\s*\.", b[0]) and re.search(PRISE + AUSSI, b[1]):
            yield t.count("\n", 0, m.start()) + 1, " ".join(b[0].split())[:120]


# La garde se garde : le defaut trouve, puis ses formes saines.
MAUVAIS = ["if let Some(n) = ramfs::fs().find_child(p, &x) { ramfs::fs().libere_noeud(n); }",
           "match crate::fs::ramfs::fs().resolve(c, 0) { Some(n) => { copie_entiere(n, p, x)?; } None => {} }",
           "for n in fs().enfants(d) { let t = backing::logical_len(n); }"]
BONS = ["let mut fs = ramfs::fs(); if let Some(n) = fs.find_child(p, &x) { fs.libere_noeud(n); }",
        "let n = ramfs::fs().find_child(p, &x); if let Some(n) = n { ramfs::fs().libere_noeud(n); }",
        "if let Some(n) = ramfs::fs().resolve(c, 0) { v.push(n); }"]


def main() -> int:
    if not all(list(fautes(m)) for m in MAUVAIS) or any(list(fautes(b)) for b in BONS):
        print("VERROU_RAMFS_ECHEC la garde ne reconnait plus ses propres exemples")
        return 1
    racine = Path(__file__).resolve().parent.parent / "src"
    trouvees = [f"{f.relative_to(racine.parent)}:{n} : {quoi}" for f in sorted(racine.rglob("*.rs")) for n, quoi in fautes(f.read_text())]
    for t in trouvees:
        print("VERROU_RAMFS_REPRIS " + t)
    print(f"VERROU_RAMFS_{'ECHEC' if trouvees else 'OK'} fautes={len(trouvees)}")
    return bool(trouvees)


if __name__ == "__main__":
    sys.exit(main())
