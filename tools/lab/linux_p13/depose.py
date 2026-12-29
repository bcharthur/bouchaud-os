#!/usr/bin/env python3
"""depose.py SLOT.img COMMIT DOSSIER -- installe ce Linux en candidat LAB a UN essai et juge le retour.

Le slot sain n'est pas ecrit. Linux ne confirme jamais sa sante : au demarrage
suivant, le chargeur doit revenir seul au systeme d'avant (`juge_reprise`)."""
import functools
import http.server
import json
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import bplab as b  # noqa: E402

DELAI_INSTALLATION_S, DELAI_RETOUR_S = 600, 3 * 3600


def etat() -> dict:
    return b.interroge("update-status").get("update-status") or {}


def signe(image: Path, commit: str) -> Path:
    seq = b.nouvelle_sequence()
    b.note_etat(derniere_sequence=seq)
    release = b.DONNEES / "releases" / str(seq)
    subprocess.run([sys.executable, str(b.RACINE / "tools/release/fabrique_release.py"), "--image", str(image),
                    "--version", f"lab-linux-p13-s{seq}", "--sequence", str(seq), "--canal", "lab",
                    "--commit", commit, "--essais", "1", "--sortie", str(release),
                    "--cle-lab", str(b.CONF / "lab-ed25519.pem"), "--parties-mio", "4"], check=True)
    return release


def main() -> int:
    image, commit, dossier = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3])
    dossier.mkdir(parents=True, exist_ok=True)
    avant = etat()
    if not avant.get("health_confirmed"):
        print("DEPOT_REFUSE cible injoignable ou sante non confirmee")
        return 2
    release = signe(image, commit)
    c = b.config()
    adresse = b.adresse_vers(c["cible"])
    serveur = http.server.ThreadingHTTPServer((adresse, int(c["ecoute"][1])),
                                              functools.partial(b.Miroir, directory=str(b.DONNEES / "canal")))
    threading.Thread(target=serveur.serve_forever, daemon=True).start()
    parti = False
    try:
        b.publie(release)
        b.demande_ota()
        debut = time.monotonic()
        while time.monotonic() - debut < DELAI_INSTALLATION_S and not parti:
            time.sleep(6)
            parti = not etat() and not etat()
    finally:
        # Rien d'experimental ne reste en ligne, meme apres une interruption.
        serveur.shutdown()
        serveur.server_close()
        print("CANAL", b.sert_dernier_sain(), flush=True)
    print("DEPART", parti, b.horodatage(), flush=True)
    apres, debut = {}, time.monotonic()
    while parti and time.monotonic() - debut < DELAI_RETOUR_S:
        time.sleep(15)
        apres = etat()
        if apres.get("boot_id") not in (None, avant.get("boot_id")) and apres.get("health_confirmed"):
            break
    r = b.juge_reprise(avant, apres, b.juge_bascule(avant, apres, commit))
    b.ecrit_json(dossier / "reprise.json", {"avant": avant, "apres": apres, "reprise": r, "niveau": "PHYSICAL"})
    print("REPRISE", json.dumps(r, ensure_ascii=False), flush=True)
    return 0 if r["verdict"] == "REPRISE_DEMONTREE" else 1


if __name__ == "__main__":
    sys.exit(main())
