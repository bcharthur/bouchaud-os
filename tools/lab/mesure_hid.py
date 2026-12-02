#!/usr/bin/env python3
"""BOUCHAUD_HID_ECARTS_V1 -- latence d'entree HID mesuree sur la cible, au repos
et sous charge de stockage REELLE (BRDP, lecture seule ou point de controle).

    mesure_hid.py [--charge relue|checkpoint|aucune] [--repetitions N] [--repos S]

Lit `usb status` (seaux des ecarts entre tours HID servis) avant et apres la
fenetre ; la DIFFERENCE est la distribution de la fenetre. Quantiles a la
resolution des seaux (borne haute). Ecrit le JSON sur stdout.
"""
import argparse
import importlib.util
import json
import time
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
BORNES = [250, 500, 1000, 2000, 4000, 8000, 16000, 32000, 64000, 128000, 256000, 512000, 1024000, 2048000, None]


def bplab():
    s = importlib.util.spec_from_file_location("bplab", RACINE / "tools/lab/bplab.py")
    m = importlib.util.module_from_spec(s)
    s.loader.exec_module(m)
    return m


def quantile(seaux, pm):
    total = sum(seaux)
    if not total:
        return None
    rang = max(1, -(-total * pm // 1000))
    cumul = 0
    for i, n in enumerate(seaux):
        cumul += n
        if cumul >= rang:
            return BORNES[i]
    return None


def resume(avant, apres):
    d = [b - a for a, b in zip(avant["hid_ecarts"], apres["hid_ecarts"])]
    return {
        "tours": sum(d),
        "p50_us": quantile(d, 500), "p95_us": quantile(d, 950), "p99_us": quantile(d, 990),
        "max_borne_us": next((BORNES[i] for i in range(len(d) - 1, -1, -1) if d[i]), None),
        "seaux": d,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--charge", choices=("relue", "checkpoint", "aucune"), default="relue")
    ap.add_argument("--repetitions", type=int, default=3)
    ap.add_argument("--repos", type=float, default=10.0)
    a = ap.parse_args()
    b = bplab()
    c = b.config()
    lab = b.brdp()
    with lab.ClientBrdp(c["cible"], b.secret("jeton-brdp"), port=int(c["port_brdp"]), delai=120.0,
                        source_ip=c.get("source_ip")) as cl:
        r0 = cl.commande("usb-status")
        time.sleep(a.repos)
        r1 = cl.commande("usb-status")
        charges = []
        t0 = time.monotonic()
        for _ in range(a.repetitions):
            if a.charge == "relue":
                x = cl.commande("blackbox-relue")
                charges.append({k: x.get(k) for k in ("emplacements", "valides", "lots_illisibles")})
            elif a.charge == "checkpoint":
                x = cl.commande("checkpoint")
                charges.append({k: x.get(k) for k in ("poses", "duree_us", "sync")})
            else:
                time.sleep(a.repos)
        duree = time.monotonic() - t0
        r2 = cl.commande("usb-status")
    print(json.dumps({
        "repos": resume(r0, r1),
        "charge": dict(resume(r1, r2), genre=a.charge, duree_s=round(duree, 2), operations=charges),
        "controleurs": r2.get("controleurs"),
        "bot": {k: r2.get(k) for k in ("bot_etat", "echeances", "reprises", "duree_max_ns", "commandes_lentes")},
        "hid_ecart_max_us_depuis_boot": r2.get("hid_ecart_max_us"),
    }, indent=1, ensure_ascii=False))


if __name__ == "__main__":
    main()
