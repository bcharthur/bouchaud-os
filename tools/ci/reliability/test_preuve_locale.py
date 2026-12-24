"""BOUCHAUD_ENDURANCE_PRECISION_SEPAREE_V1 : les refus de la preuve LOCALE."""
from __future__ import annotations

import hashlib
import io
import json
import sys
import tarfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from preuve_locale import verifie_paquet  # noqa: E402

SHA = "a" * 40
IMAGE = "b" * 64


def journal(passes=10, verdict="QUALIFIE_OK", hote="kvm-steal", fin=True, panique=False):
    lignes = ["+ echo ORDO_ATTRIBUTION_DEBUT"]
    for _ in range(passes):
        lignes += [f"  comptes {p} : preuve_hote={hote} prouves=0" for p in ("au repos", "sous charge (normal)", "sous charge (interactif)")]
        lignes.append(f"VERDICT_SONDE : {verdict} tentatives=1")
    if panique:
        lignes.append("KERNEL PANIC")
    if fin:
        lignes += ["+ echo ORDO_ATTRIBUTION_FIN", "ORDO_ATTRIBUTION_FIN"]
    return ("\n".join(lignes) + "\n").encode()


def preuve(serie: bytes, **change):
    p = {"sha": SHA, "niveau": "LOCAL_KVM", "independante": False, "smp": 8, "passes": 10,
         "accel": "kvm, -cpu host,kvm-steal-time=on", "image_sha256": IMAGE,
         "journal_sha256": hashlib.sha256(serie).hexdigest(), "verdict": "PASS",
         "bilan": "ORDONNANCEUR_ATTRIBUTION_OK passes=10 smp=8 accel=kvm",
         "hote": {"fils_dedies": "0,2,4,6,8,10,12,14", "kvm": True}}
    p.update(change)
    return p


def paquet(p=None, serie=None, membres=("preuve.json", "serie.log", "banc.txt"), extra=None):
    serie = journal() if serie is None else serie
    p = preuve(serie) if p is None else p
    contenu = {"preuve.json": json.dumps(p).encode(), "serie.log": serie, "banc.txt": b"banc\n"}
    if extra:
        contenu.update(extra)
    flux = io.BytesIO()
    with tarfile.open(fileobj=flux, mode="w:gz") as tar:
        for nom in list(membres) + list(extra or {}):
            info = tarfile.TarInfo(nom)
            info.size = len(contenu[nom])
            tar.addfile(info, io.BytesIO(contenu[nom]))
    octets = flux.getvalue()
    return octets, hashlib.sha256(octets).hexdigest()


class Refus(unittest.TestCase):
    def refuse(self, octets, empreinte, motif, sha=SHA, image=IMAGE, smp=8):
        raisons = verifie_paquet(octets, sha, empreinte, image, smp)
        self.assertTrue(raisons, "la preuve aurait du etre refusee")
        self.assertTrue(any(motif in r for r in raisons), raisons)

    def test_preuve_recevable(self):
        octets, e = paquet()
        self.assertEqual(verifie_paquet(octets, SHA, e, IMAGE, 8), [])
        serie = journal()
        octets, e = paquet(preuve(serie, smp=2), serie)
        self.assertEqual(verifie_paquet(octets, SHA, e, IMAGE, 2), [])

    def test_une_topologie_ne_vaut_pas_pour_l_autre(self):
        serie = journal()
        octets, e = paquet(preuve(serie, smp=2), serie)
        self.refuse(octets, e, "SMP2 au lieu de SMP8", smp=8)
        octets, e = paquet()
        self.refuse(octets, e, "SMP8 au lieu de SMP2", smp=2)

    def test_statut_sans_la_preuve_annoncee(self):
        octets, _ = paquet()
        self.refuse(octets, "0" * 64, "empreinte du paquet")

    def test_ancien_sha(self):
        octets, e = paquet()
        self.refuse(octets, e, "autre SHA", sha="c" * 40)

    def test_image_differente(self):
        octets, e = paquet()
        self.refuse(octets, e, "image differente", image="d" * 64)
        self.refuse(octets, e, "image differente", image="")

    def test_journal_absent(self):
        octets, e = paquet(membres=("preuve.json", "banc.txt"))
        self.refuse(octets, e, "membres absents")

    def test_journal_tronque(self):
        serie = journal(fin=False)
        octets, e = paquet(preuve(serie), serie)
        self.refuse(octets, e, "tronque")
        serie = journal(passes=7)
        octets, e = paquet(preuve(serie), serie)
        self.refuse(octets, e, "verdict(s) pour 10")

    def test_journal_remplace(self):
        octets, e = paquet(preuve(journal()), journal(passes=11))
        self.refuse(octets, e, "empreinte du journal")

    def test_non_jouee_ou_non_qualifiant_n_est_pas_pass(self):
        serie = journal()
        octets, e = paquet(preuve(serie, verdict="NON_JOUEE"), serie)
        self.refuse(octets, e, "verdict NON_JOUEE")
        serie = journal(verdict="NON_QUALIFIANT")
        octets, e = paquet(preuve(serie), serie)
        self.refuse(octets, e, "non qualifiees")

    def test_echec_qualifie_jamais_requalifie(self):
        serie = journal(verdict="QUALIFIE_ECHEC")
        octets, e = paquet(preuve(serie, verdict="PASS"), serie)
        self.refuse(octets, e, "non qualifiees ou en echec")

    def test_panique_masquee(self):
        serie = journal(panique=True)
        octets, e = paquet(preuve(serie), serie)
        self.refuse(octets, e, "panique")

    def test_ressources_insuffisantes(self):
        serie = journal()
        for change, motif in (({"smp": 4}, "SMP4 au lieu de SMP8"), ({"passes": 3}, "passes < 10"),
                              ({"hote": {"fils_dedies": "12,13,14,15", "kvm": True}}, "fils hote dedies"),
                              ({"hote": {"fils_dedies": "0,2,4,6,8,10,12,14", "kvm": False}}, "KVM"),
                              ({"accel": "tcg"}, "KVM")):
            with self.subTest(change=change):
                octets, e = paquet(preuve(serie, **change), serie)
                self.refuse(octets, e, motif)
        serie = journal(hote="absente")
        octets, e = paquet(preuve(serie), serie)
        self.refuse(octets, e, "temps vole")

    def test_independance_revendiquee(self):
        serie = journal()
        octets, e = paquet(preuve(serie, independante=True), serie)
        self.refuse(octets, e, "LOCAL_KVM")

    def test_membre_inattendu(self):
        octets, e = paquet(extra={"../evil": b"x"})
        self.refuse(octets, e, "membre inattendu")


if __name__ == "__main__":
    unittest.main()
