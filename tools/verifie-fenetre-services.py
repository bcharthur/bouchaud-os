#!/usr/bin/env python3
"""Garde-fou : la fenetre Services affiche le REGISTRE, pas une liste de noms.

# Le defaut, releve en photo le 17 septembre 2026

Une passe entiere avait livre un registre de services, sa topologie, ses
tests verts et une commande `services` en ligne. Sur l'ecran de la TRIGKEY,
la fenetre Services montrait toujours exactement ceci :

    BouchaudBrowserHost   En cours   PID ...
    RequestServer         En cours   PID ...
    WebContent            En cours   PID ...
    ImageDecoder          ...
    Compositor            ...
    WebWorker             ...
    Reseau : pret

Six noms de processus Ladybird, codes en dur dans le peintre. Devant une page
qui ne charge pas, cette fenetre ne disait rien de la carte reseau, d'ARP, de
DHCP, de DNS, d'IPv4, de TCP, de TLS ni de l'ordonnanceur -- alors que le
registre, lui, savait.

Le backend n'etait pas le defaut. LE PEINTRE ETAIT LE DEFAUT : il n'ouvrait
jamais le registre.

# Pourquoi une garde et pas un test

Un test de modele visible (`tools/services/test_vue.rs`) prouve que le modele
sait produire l'arbre. Il ne prouve pas que la FENETRE s'en sert : le peintre
peut parfaitement ignorer le modele et repeindre ses six lignes. C'est
exactement ce qui s'est produit. Cette garde relie les deux.

# Ou elle vit

La fenetre etait dessinee par le noyau. C'est l'application Insights
(`userland/apps/insights`, BOUCHAUD_INSIGHTS_RING3_V1), et l'ancien ecran de
compteurs du meme nom n'en est plus qu'une ligne.

# Les invariants defendus

1. Le bureau lance `/bin/insights-gui` pour « Insights », et le noyau ne dessine
   plus aucune vue des services.
2. Le noyau publie un INSTANTANE du registre, en texte, sans tenir son verrou ;
   l'application passe par le modele visible.
3. L'application ne contient AUCUN nom de service en dur. La table des noms de
   processus Ladybird vit chez le PUBLICATEUR (`src/gui/services.rs`), qui
   alimente le registre -- jamais chez le peintre, qui le lit.
4. Il n'existe qu'UNE fenetre des services. Pas de `ServicesV2`, pas de
   fenetre d'observabilite parallele, pas de prototype non raccorde.
5. Le peintre dessine les colonnes de la pile, pas seulement un etat : au
   moins l'etat, le CPU, la RAM, le reseau et la latence.
"""

import re
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parents[1]
APPLICATION = RACINE / "userland/apps/insights/src"
PEINTRE = APPLICATION / "dessin.rs"
ETAT = APPLICATION / "etat.rs"
AIGUILLAGE = RACINE / "src/gui/window_manager.rs"
PUBLICATEUR = RACINE / "src/gui/services.rs"
FENETRE = RACINE / "src/gui/window.rs"
FACADE = RACINE / "src/gui/apps/releve.rs"

SIGNATURE_RELEVE = "pub(crate) fn services() -> Vec<u8> {"
SIGNATURE_ACTION = "pub fn action_de(id: &str, navigateur: u64) -> Option<(&'static str, bool)> {"
SIGNATURE_BARRE = "fn peins_la_barre(t: &mut Toile, arbre: Boite, e: &Etat) {"

# Les six lignes de la photo. Un peintre qui les nomme est retombe dans le
# defaut : ces noms appartiennent au publicateur.
NOMS_EN_DUR = [
    "BouchaudBrowserHost",
    "RequestServer",
    "WebContent",
    "ImageDecoder",
    "Compositor",
    "WebWorker",
]

# Les autres applications du bureau. Une Services bis porterait un de ces
# prefixes ; la liste est volontairement large.
SOSIES = ["ServicesV2", "Services2", "ServicesBis", "Observability", "Observabilite",
          "ServicesDebug", "ServicesNouveau"]


def code_seul(source):
    """Le code sans les commentaires.

    L'en-tete du peintre CITE la photo -- les six noms y figurent, c'est tout
    l'interet de l'explication. Une garde qui lit les commentaires
    s'accuserait elle-meme.
    """
    sans = re.sub(r"/\*.*?\*/", "", source, flags=re.S)
    return "\n".join(re.sub(r"//.*$", "", l) for l in sans.splitlines())


def corps(source, signature):
    """Le corps d'une fonction, jusqu'a la declaration suivante -- INDENTEE
    COMPRISE, sans quoi la regle se satisfait d'un jeton trouve plus bas."""
    d = source.find(signature)
    if d < 0:
        return None
    reste = source[d + len(signature):]
    fin = re.search(r"\n\s*(?:pub )?(?:pub\(crate\) )?(?:const |static |fn |struct |impl |enum |mod )", reste)
    return reste[: fin.start()] if fin else reste


def lit(chemin, fautes):
    try:
        return chemin.read_text(encoding="utf-8", errors="replace")
    except OSError:
        fautes.append("%s est illisible." % chemin.name)
        return None


def main():
    fautes = []

    brut_peintre = lit(PEINTRE, fautes)
    brut_aiguillage = lit(AIGUILLAGE, fautes)
    brut_publicateur = lit(PUBLICATEUR, fautes)
    brut_fenetre = lit(FENETRE, fautes)
    if fautes:
        for f in fautes:
            print("  - %s" % f)
        return 1

    peintre = code_seul(brut_peintre)
    aiguillage = code_seul(brut_aiguillage)
    publicateur = code_seul(brut_publicateur)
    fenetre = code_seul(brut_fenetre)

    etat = code_seul(lit(ETAT, fautes) or "")
    application = peintre + etat + code_seul(lit(APPLICATION / "main.rs", fautes) or "")

    # ------------------------------------------------------------------ 1
    #
    # Le bureau lance CETTE application. Sans cette arete, tout le reste peut
    # etre parfait sans qu'un pixel change a l'ecran.
    if 'CHEMIN_INSIGHTS: &str = "/bin/insights-gui"' not in aiguillage \
            or "window::KIND_INSIGHTS => Some((CHEMIN_INSIGHTS," not in aiguillage:
        fautes.append(
            "src/gui/window_manager.rs ne lance plus `/bin/insights-gui` pour "
            "`KIND_INSIGHTS` : la fenetre visible n'est plus cette application."
        )
    if "KIND_INSIGHTS" not in fenetre:
        fautes.append(
            "src/gui/window.rs ne propose plus Insights : l'icone du bureau "
            "n'ouvre plus rien."
        )
    for ancien in ("services.rs", "insights.rs"):
        if (RACINE / "src/gui/apps" / ancien).exists():
            fautes.append(
                "src/gui/apps/%s est revenu : le noyau dessine de nouveau une "
                "vue des services." % ancien
            )

    # ------------------------------------------------------------------ 2
    #
    # L'instantane est la difference entre lire le registre et le LIRE SANS LE
    # BLOQUER. Le verrou tenu pendant la mise en texte gelerait la carte
    # reseau, le navigateur et l'ordonnanceur.
    releve = code_seul(lit(FACADE, fautes) or "")
    corps_releve = corps(releve, SIGNATURE_RELEVE)
    if corps_releve is None:
        fautes.append("`%s` est introuvable : cette garde ne protege plus rien." % SIGNATURE_RELEVE)
        corps_releve = ""
    if "services::instantane(&mut entrees)" not in corps_releve or "ecris(&entrees[..n]" not in corps_releve:
        fautes.append(
            "`/proc/bouchaud/services` n'est plus ecrit depuis un instantane du "
            "registre : l'application montrerait un arbre fige, ou bloquerait "
            "les publications."
        )
    for interdit in ("REGISTRE", "avec_atelier("):
        if interdit in releve:
            fautes.append(
                "src/gui/apps/releve.rs passe par `%s` : la mise en texte doit "
                "travailler sur une copie, aucun verrou tenu." % interdit
            )
    # `SERVICES_MAX` entrees sur la pile noyau la font deborder.
    if re.search(r"(?<!vec!)\[Entree::vide\(\); SERVICES_MAX\]", releve):
        fautes.append(
            "src/gui/apps/releve.rs pose `SERVICES_MAX` entrees sur la pile : "
            "la pile noyau deborde."
        )
    if '"/proc/bouchaud/services"' not in etat or "texte::lis(" not in etat:
        fautes.append("Insights ne lit plus l'instantane du registre (`/proc/bouchaud/services`).")
    if "vue::lignes(" not in etat or "e.lignes" not in peintre:
        fautes.append(
            "Insights ne passe pas par le modele visible (`vue::lignes`) : "
            "l'arbre affiche n'est plus celui que les tests verifient."
        )

    # ------------------------------------------------------------------ 3
    #
    # LE DEFAUT DE LA PHOTO. Le peintre ne nomme personne.
    for nom in NOMS_EN_DUR:
        if nom in application:
            fautes.append(
                "userland/apps/insights cite « %s » dans son code : la "
                "fenetre est retombee sur une liste de noms en dur. Ces noms "
                "appartiennent au publicateur src/gui/services.rs." % nom
            )

    # Le publicateur, lui, DOIT garder la table : c'est lui qui traduit un
    # processus ring 3 en identifiant de service.
    manquants = [n for n in NOMS_EN_DUR if n not in publicateur]
    if manquants:
        fautes.append(
            "src/gui/services.rs ne publie plus %s vers le registre : "
            "les processus du navigateur disparaitraient de l'arbre."
            % ", ".join(manquants)
        )
    if "crate::kernel::services::" not in publicateur:
        fautes.append(
            "src/gui/services.rs ne publie rien dans le registre : il est "
            "redevenu un observateur prive au lieu d'une source."
        )

    # ------------------------------------------------------------------ 4
    #
    # Une seule application Services dans tout l'arbre.
    for chemin in sorted([*RACINE.joinpath("src").rglob("*.rs"), *RACINE.joinpath("userland/apps").rglob("*.rs")]):
        try:
            pur = code_seul(chemin.read_text(encoding="utf-8", errors="replace"))
        except OSError:
            continue
        for sosie in SOSIES:
            if sosie in pur:
                fautes.append(
                    "%s introduit « %s » : il ne doit exister qu'UNE fenetre "
                    "Services, celle que l'utilisateur voit." % (chemin.name, sosie)
                )

    # ------------------------------------------------------------------ 5
    #
    # Les colonnes de la pile. Une fenetre qui n'affiche qu'un etat ne dit
    # toujours pas pourquoi une page ne charge pas.
    for colonne in ["etat", "cpu", "ram", "disque", "reseau", "latence", "erreurs", "raison"]:
        if ("cols.%s" % colonne) not in peintre:
            fautes.append(
                "Insights n'affiche plus la colonne « %s » : "
                "la fenetre a perdu une mesure de la pile." % colonne
            )

    # ------------------------------------------------------------------ 6
    #
    # LES ACTIONS SONT CONTEXTUELLES.
    #
    # « Demarrer Ladybird / Arreter Ladybird » occupait la premiere ligne
    # d'une fenetre qui surveille l'ordonnanceur, la memoire, l'USB et la pile
    # reseau. Un moniteur systeme dont l'en-tete pilote une application est un
    # panneau d'application deguise -- c'est de la que cette fenetre vient, et
    # c'est la qu'elle retournerait sans une regle.
    corps_action = corps(etat, SIGNATURE_ACTION)
    if corps_action is None:
        fautes.append(
            "`%s` est introuvable : l'action contextuelle a disparu, et rien "
            "n'empeche plus un bouton fixe en tete de fenetre."
            % SIGNATURE_ACTION
        )
    elif "starts_with" not in corps_action:
        fautes.append(
            "`action_de` ne regarde plus a QUI l'action s'applique : une "
            "action qui ne depend pas de la selection est un bouton fixe."
        )
    corps_barre = corps(peintre, SIGNATURE_BARRE)
    if corps_barre is None:
        fautes.append("`%s` est introuvable." % SIGNATURE_BARRE)
    elif "selection" not in corps_barre:
        fautes.append(
            "la barre de la fenetre Services dessine une action sans "
            "consulter la selection : les boutons Ladybird sont revenus en "
            "en-tete fixe."
        )

    # ------------------------------------------------------------------ 7
    #
    # UNE CELLULE VIDE SE TAIT, ET NE MENT PAS.
    #
    # Ni « N/A » repete cent fois -- une colonne entiere de « N/A » ne se lit
    # plus --, ni un zero, qui est une mesure.
    if "N/A" in application:
        fautes.append(
            "Insights affiche encore « N/A » : une colonne "
            "entiere de « N/A » ne se lit plus, et le jour ou une vraie "
            "valeur y apparait l'oeil la saute aussi."
        )

    if fautes:
        print("FENETRE SERVICES : %d manquement(s)" % len(fautes))
        for f in fautes:
            print("  - %s" % f)
        return 1

    print("fenetre des services : registre -> instantane -> modele visible -> peinture.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
