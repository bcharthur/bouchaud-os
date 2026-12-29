#!/usr/bin/env python3
"""Serie de demarrages consecutifs du Trigkey (BOUCHAUD_SERIE_DEMARRAGES_V1).

    BOUCHAUD_LAB_JSON=... BOUCHAUD_LAB_DONNEES=... demarrages.py --nombre 50 --sortie DOSSIER

Redemarre la machine par BRDP, attend un NOUVEAU demarrage dont la sante est
confirmee, le laisse vivre `--tenue` secondes, le releve, recommence. Rien
n'est installe. Ce sont des redemarrages A CHAUD : une serie verte ne dit rien
d'une mise sous tension. Les criteres sont dans `juge`, pas dans le rapport.
"""
import argparse
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bplab  # noqa: E402

RELEVES = ("update-status", "status", "usb-status", "radio-status")


def juge(avant: dict, vu: dict, serie: str, reference: dict) -> list[str]:
    """PURE. Les raisons d'echec d'un demarrage ; liste vide = PASS.

    Une donnee absente est un echec : un silence n'est pas une preuve."""
    u, s, usb = vu.get("update-status") or {}, vu.get("status") or {}, vu.get("usb-status") or {}
    ru = reference.get("update-status") or {}
    attendus = [
        ("nouveau_demarrage", u.get("boot_id") not in (None, avant.get("boot_id"))),
        ("meme_build", bool(u.get("build_commit")) and u.get("build_commit") == ru.get("build_commit")),
        ("meme_slot", bool(u.get("slot")) and u.get("slot") == ru.get("slot")),
        ("raison_actif", u.get("boot_reason") == "actif"),
        ("sans_recovery", u.get("recovery") is False),
        ("sante_confirmee", u.get("health_confirmed") is True),
        ("aucune_mort_de_service", s.get("service_deaths") == 0),
        ("aucune_sortie_anormale", s.get("process_abnormal_exits") == 0),
        ("auditeur_sain", (s.get("audit") or {}).get("sain") is True),
        ("clavier_vu", int(usb.get("claviers") or 0) >= 1),
        ("journal_lu", bool(serie)),
        ("sans_panique", not any(p in serie for p in bplab.SIGNES_DE_PANIQUE)),
    ]
    return [nom for nom, ok in attendus if not ok]


def resume(essais: list[dict], demandes: int) -> dict:
    """PURE. PASS seulement si TOUS les demarrages demandes ont ete joues et reussis."""
    rates = [e for e in essais if e["echecs"]]
    durees = sorted(e["sante_s"] for e in essais if e.get("sante_s") is not None)
    souris = [e.get("souris") for e in essais]
    return {
        "demandes": demandes, "joues": len(essais), "reussis": len(essais) - len(rates),
        "verdict": "FAIL" if rates else ("PASS" if len(essais) == demandes else "INCOMPLET"),
        "echecs": [{"n": e["n"], "raisons": e["echecs"]} for e in rates],
        "sante_s": {"min": durees[0], "mediane": durees[len(durees) // 2], "max": durees[-1]} if durees else None,
        # Constate, pas juge : on ignore d'ici si une souris est branchee.
        "souris_vues": {str(k): souris.count(k) for k in set(souris)},
        "wifi_reconnecte": sum(1 for e in essais if e.get("wifi") is True),
    }


def redemarre() -> None:
    lab = bplab.brdp()
    with bplab.client_brdp() as client:
        try:
            client.commande("system-reboot")
        except (lab.ErreurLab, OSError) as e:
            # La machine peut couper avant d'acquitter : le boot_id tranchera.
            bplab.journal("REDEMARRAGE_SANS_ACQUIT", str(e)[:120])


def attend_sante(ancien_boot, delai_s: float) -> tuple[dict, float | None]:
    debut, vu = time.monotonic(), {}
    while time.monotonic() - debut < delai_s:
        time.sleep(3)
        u = bplab.interroge("update-status").get("update-status") or {}
        if u.get("boot_id") not in (None, ancien_boot):
            vu = u
            if u.get("health_confirmed"):
                return vu, round(time.monotonic() - debut, 1)
    return vu, None


def releve(dossier: Path) -> tuple[dict, str]:
    dossier.mkdir(parents=True, exist_ok=True)
    vu = bplab.interroge(*RELEVES)
    bplab.ecrit_json(dossier / "brdp.json", vu)
    lab = bplab.brdp()
    try:
        with bplab.client_brdp(30.0) as client:
            lab.capture_serial_snapshot(client, dossier / "serie.log", 512 * 1024)
    except (lab.ErreurLab, OSError, bplab.CibleIntrouvable) as e:
        (dossier / "serie.erreur").write_text(str(e) + "\n")
    return vu, bplab.lit_serie(dossier)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--nombre", type=int, default=50)
    p.add_argument("--tenue", type=float, default=45.0, help="secondes de vie apres la sante (graphismed efface sa marque a 30 s)")
    p.add_argument("--delai", type=float, default=300.0, help="secondes accordees a un demarrage")
    p.add_argument("--sortie", type=Path, required=True)
    a = p.parse_args()
    a.sortie.mkdir(parents=True, exist_ok=False)
    reference = bplab.interroge(*RELEVES)
    if not (reference.get("update-status") or {}).get("health_confirmed"):
        print("SERIE_REFUSEE cible injoignable ou sante non confirmee", file=sys.stderr)
        return 2
    bplab.ecrit_json(a.sortie / "reference.json", reference)
    avant, essais = reference["update-status"], []
    for n in range(1, a.nombre + 1):
        debut = bplab.horodatage()
        redemarre()
        _, sante_s = attend_sante(avant.get("boot_id"), a.delai)
        if sante_s is not None:
            time.sleep(a.tenue)
        vu, serie = releve(a.sortie / f"{n:03d}")
        essai = {"n": n, "debut": debut, "sante_s": sante_s, "echecs": juge(avant, vu, serie, reference),
                 "boot_id": (vu.get("update-status") or {}).get("boot_id"),
                 "souris": (vu.get("usb-status") or {}).get("souris"),
                 "wifi": (vu.get("radio-status") or {}).get("wifi_connecte")}
        essais.append(essai)
        bplab.ecrit_json(a.sortie / "rapport.json", {"build": avant.get("build_commit"), "niveau": "PHYSICAL",
                         "redemarrage": "a chaud (BRDP)", "resume": resume(essais, a.nombre), "essais": essais})
        print(json.dumps(essai, ensure_ascii=False), flush=True)
        if not vu.get("update-status"):
            print("SERIE_ARRETEE cible muette : intervention requise", flush=True)
            break
        avant = vu["update-status"]
    r = resume(essais, a.nombre)
    print("SERIE_DEMARRAGES", json.dumps(r, ensure_ascii=False), flush=True)
    return 0 if r["verdict"] == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
