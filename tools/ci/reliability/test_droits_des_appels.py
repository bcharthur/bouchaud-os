"""BOUCHAUD_CI_DROITS_DES_APPELS_V1 : un appel accorde les droits que l'appele demande.

GitHub refuse de demarrer un workflow (`startup_failure`, aucun job, aucun
journal) quand un job d'un workflow appele demande un droit que l'appelant n'a
pas. Le 23/12/2026, « Bouchaud CI » est reste ainsi muet pendant 36 campagnes.
"""
import re
import unittest
from pathlib import Path

DOSSIER = Path(__file__).resolve().parents[3] / ".github" / "workflows"
RANG = {"none": 0, "read": 1, "write": 2}


def droits(lignes, retrait):
    """Bloc `permissions:` a ce retrait exact ; None s'il est absent."""
    for i, ligne in enumerate(lignes):
        m = re.fullmatch(rf" {{{retrait}}}permissions:\s*(.*?)\s*(#.*)?", ligne)
        if not m:
            continue
        if m.group(1) == "{}":
            return {}
        if m.group(1):
            raise ValueError(f"forme non geree : {ligne.strip()}")
        trouve = {}
        for suite in lignes[i + 1:]:
            if not suite.strip() or suite.lstrip().startswith("#"):
                continue
            n = re.fullmatch(rf" {{{retrait + 2}}}([a-z-]+):\s*(none|read|write)\s*(#.*)?", suite)
            if not n:
                break
            trouve[n.group(1)] = n.group(2)
        return trouve
    return None


def lis(texte):
    """(droits par defaut, {job: (droits, workflow local appele)})."""
    lignes = texte.splitlines()
    debut = next(i for i, l in enumerate(lignes) if re.fullmatch(r"jobs:\s*(#.*)?", l))
    jobs, nom = {}, None
    for ligne in lignes[debut + 1:]:
        if ligne and not ligne[0].isspace() and not ligne.startswith("#"):
            break
        m = re.fullmatch(r"  ([A-Za-z0-9_-]+):\s*(#.*)?", ligne)
        if m:
            nom = m.group(1)
            jobs[nom] = []
        elif nom:
            jobs[nom].append(ligne)
    rendu = {}
    for nom, bloc in jobs.items():
        appel = [re.fullmatch(r"    uses:\s*\./\.github/workflows/(\S+)\s*(#.*)?", l) for l in bloc]
        rendu[nom] = (droits(bloc, 4), next((a.group(1) for a in appel if a), None))
    return droits(lignes[:debut], 0) or droits(lignes, 0), rendu


def fautes(textes):
    lus = {nom: lis(texte) for nom, texte in textes.items()}
    trouve = []

    def suit(fichier, accordes, chemin):
        defaut, jobs = lus[fichier]
        for job, (propres, appele) in jobs.items():
            demande = propres if propres is not None else defaut
            ici = f"{chemin} > {fichier}:{job}"
            if accordes is not None and demande is not None:
                for droit, niveau in demande.items():
                    if RANG[niveau] > RANG[accordes.get(droit, "none")]:
                        trouve.append(f"{ici} demande {droit}: {niveau}, non accorde")
            if appele:
                suit(appele, demande if demande is not None else accordes, ici)

    for fichier in lus:
        suit(fichier, None, "")
    return trouve


def charge():
    return {p.name: p.read_text(encoding="utf-8") for p in DOSSIER.glob("*.yml")}


class DroitsDesAppels(unittest.TestCase):
    def test_chaque_appel_accorde_les_droits_demandes(self):
        self.assertEqual(fautes(charge()), [])

    def test_la_panne_du_23_decembre_est_vue(self):
        textes = charge()
        bon = ("    permissions:\n      contents: read\n      actions: read\n"
               "    uses: ./.github/workflows/ci.yml\n")
        self.assertEqual(textes["bouchaud-ci.yml"].count(bon), 1)
        textes["bouchaud-ci.yml"] = textes["bouchaud-ci.yml"].replace(
            bon, "    uses: ./.github/workflows/ci.yml\n")
        self.assertTrue(any("ci.yml:changes demande actions: read" in f for f in fautes(textes)))

    def test_tous_les_appels_locaux_sont_lus(self):
        textes = charge()
        ecrits = sum(len(re.findall(r"^\s*uses:\s*\./\.github/workflows/", t, re.M)) for t in textes.values())
        lus = sum(1 for t in textes.values() for _, appele in lis(t)[1].values() if appele)
        self.assertEqual(lus, ecrits)


if __name__ == "__main__":
    unittest.main()
