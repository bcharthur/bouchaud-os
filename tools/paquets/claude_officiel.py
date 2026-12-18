#!/usr/bin/env python3
"""Le binaire officiel de Claude Code, verifie de bout en bout.

    claude_officiel.py DOSSIER_SORTIE [--version stable|latest|X.Y.Z] [--cache DIR]

Chaine de confiance, chaque maillon verifie avant le suivant (procedure
publiee : https://code.claude.com/docs/en/setup) :

  empreinte de la cle de publication, EPINGLEE ci-dessous
    -> cle publique telechargee
    -> signature OpenPGP de manifest.json
    -> SHA-256 et taille du binaire linux-x64-musl

Depuis la 2.1.113, Claude Code n'est plus un cli.js mais cet executable. Il est
pose tel quel dans usr/lib/claude-code/claude : jamais modifie. La signature est
verifiee avec openssl ; gpg n'est pas requis sur l'hote du laboratoire.
"""
import argparse
import hashlib
import json
import re
import struct
import subprocess
import tempfile
import urllib.request
from pathlib import Path

SOURCE = "https://downloads.claude.ai/claude-code-releases"
CLE = "https://downloads.claude.ai/keys/claude-code.asc"
EMPREINTE_CLE = "31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE"
PLATEFORME = "linux-x64-musl"
# L'API refuse les clients plus anciens pour Opus 5.5 (claude_code_version_too_old).
MINIMUM = (2, 1, 280)
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)")
RSA, SHA512, SHA256 = 1, 10, 8


class Refus(Exception):
    pass


def desarme(texte):
    """ASCII armor (RFC 4880, 6.2) -> octets ; deja binaire : tel quel."""
    import base64
    if not texte.startswith(b"-----BEGIN"):
        return texte
    lignes = texte.decode("ascii").strip().splitlines()
    corps = lignes[lignes.index("") + 1:-1]
    return base64.b64decode("".join(l for l in corps if not l.startswith("=")))


def paquets(d):
    """(type, corps) de chaque paquet OpenPGP."""
    i = 0
    while i < len(d):
        t = d[i]
        if not t & 0x80:
            raise Refus("openpgp_invalide")
        i += 1
        if t & 0x40:
            genre, n = t & 0x3F, d[i]
            i += 1
            if 192 <= n < 224:
                n = ((n - 192) << 8) + d[i] + 192
                i += 1
            elif n == 255:
                n = struct.unpack(">I", d[i:i + 4])[0]
                i += 4
            elif n >= 224:
                raise Refus("openpgp_longueur_partielle")
        else:
            genre, l = (t >> 2) & 15, t & 3
            if l == 3:
                raise Refus("openpgp_longueur_indeterminee")
            octets = 1 << l
            n = int.from_bytes(d[i:i + octets], "big")
            i += octets
        if i + n > len(d):
            raise Refus("openpgp_tronque")
        yield genre, d[i:i + n]
        i += n


def mpi(d, i):
    n = (int.from_bytes(d[i:i + 2], "big") + 7) // 8
    return d[i + 2:i + 2 + n], i + 2 + n


def cle_rsa(fichier, empreinte):
    """(n, e) de la cle primaire, si son empreinte est celle attendue."""
    for genre, c in paquets(desarme(fichier)):
        if genre == 6 and c[0] == 4 and c[5] == RSA \
                and hashlib.sha1(b"\x99" + struct.pack(">H", len(c)) + c).hexdigest().upper() == empreinte:
            n, i = mpi(c, 6)
            return n, mpi(c, i)[0]
    raise Refus("cle_inattendue")


def der(tag, contenu):
    n = len(contenu)
    l = bytes([n]) if n < 128 else bytes([0x80 | (n.bit_length() + 7) // 8]) + n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([tag]) + l + contenu


def verifie_signature(cle, signature, message):
    """Signature detachee v4, RSA, SHA-256 ou SHA-512, par la cle primaire."""
    n, e = cle
    entier = lambda b: der(2, (b"\0" if b[0] & 0x80 else b"") + b)
    rsa = der(0x30, entier(n) + entier(e))
    spki = der(0x30, der(0x30, der(6, bytes.fromhex("2a864886f70d010101")) + der(5, b"")) + der(3, b"\0" + rsa))
    for genre, s in paquets(desarme(signature)):
        if genre != 2 or s[0] != 4 or s[1] != 0 or s[2] != RSA or s[3] not in (SHA256, SHA512):
            continue
        haches = 6 + int.from_bytes(s[4:6], "big")
        i = haches + 2 + int.from_bytes(s[haches:haches + 2], "big")
        corps = message + s[:haches] + b"\x04\xff" + struct.pack(">I", haches)
        algo = "sha512" if s[3] == SHA512 else "sha256"
        valeur = mpi(s, i + 2)[0].rjust(len(n), b"\0")
        if hashlib.new(algo, corps).digest()[:2] != s[i:i + 2]:
            continue
        with tempfile.TemporaryDirectory() as d:
            for nom, contenu in (("cle", spki), ("sig", valeur), ("msg", corps)):
                Path(d, nom).write_bytes(contenu)
            r = subprocess.run(["openssl", "dgst", "-" + algo, "-verify", f"{d}/cle", "-keyform", "DER",
                                "-signature", f"{d}/sig", f"{d}/msg"], capture_output=True)
            if r.returncode == 0:
                return
    raise Refus("signature_du_manifeste_refusee")


def entree(manifeste, version):
    """(sha256, taille) du binaire musl dans un manifeste DEJA authentifie."""
    m = json.loads(manifeste)
    if m.get("version") != version:
        raise Refus(f"manifeste_d_une_autre_version {m.get('version')}")
    p = m["platforms"][PLATEFORME]
    if not re.fullmatch(r"[0-9a-f]{64}", p["checksum"]) or not 0 < p["size"] < 1 << 30:
        raise Refus("entree_invalide")
    return p["checksum"], p["size"]


def version_admise(version):
    v = VERSION.fullmatch(version)
    if not v:
        raise Refus(f"version_invalide {version[:40]!r}")
    if tuple(map(int, v.groups())) < MINIMUM:
        raise Refus(f"version_trop_ancienne {version} minimum={'.'.join(map(str, MINIMUM))}")
    return version


def telecharge(url):
    with urllib.request.urlopen(url, timeout=60) as r:
        return r.read()


def prepare(sortie, demande, cache):
    version = demande
    if demande in ("stable", "latest"):
        version = telecharge(f"{SOURCE}/{demande}").decode().strip()
    version_admise(version)
    manifeste = telecharge(f"{SOURCE}/{version}/manifest.json")
    verifie_signature(cle_rsa(telecharge(CLE), EMPREINTE_CLE),
                      telecharge(f"{SOURCE}/{version}/manifest.json.sig"), manifeste)
    somme, taille = entree(manifeste, version)
    cache.mkdir(parents=True, exist_ok=True)
    garde = cache / f"claude-{version}-{PLATEFORME}"
    if not garde.is_file() or garde.stat().st_size != taille:
        partiel = garde.with_suffix(".partiel")
        with urllib.request.urlopen(f"{SOURCE}/{version}/{PLATEFORME}/claude", timeout=60) as r, partiel.open("wb") as f:
            while bloc := r.read(1 << 20):
                f.write(bloc)
        partiel.replace(garde)
    with garde.open("rb") as f:
        trouve = hashlib.file_digest(f, "sha256").hexdigest()
    if trouve != somme or garde.stat().st_size != taille:
        garde.unlink()
        raise Refus(f"binaire_altere sha256={trouve}")
    dossier = sortie / "usr/lib/claude-code"
    dossier.mkdir(parents=True, exist_ok=True)
    cible = dossier / "claude"
    cible.unlink(missing_ok=True)
    cible.write_bytes(garde.read_bytes())
    cible.chmod(0o755)
    (dossier / "manifest.json").write_bytes(manifeste)
    print(f"OK claude-code {version} {PLATEFORME} sha256={somme}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("sortie", type=Path)
    p.add_argument("--version", default="stable")
    p.add_argument("--cache", type=Path, default=Path.home() / ".local/share/bouchaud-lab/runtimes")
    a = p.parse_args()
    try:
        prepare(a.sortie, a.version, a.cache)
    except Refus as e:
        raise SystemExit(f"CLAUDE_OFFICIEL_REFUS {e}")
