#!/usr/bin/env python3
"""Verifie que l'attente d'acquittement du shootdown TLB peut PROGRESSER.

CE QUI S'EST PASSE
------------------
L'emetteur diffusait le vecteur une seule fois, puis attendait :

    send_all_excluding_self(TLB_SHOOTDOWN_VECTOR);
    while slot.acknowledgements.load(Acquire) & targets != targets {
        spin_loop();
    }

Sans borne, sans reemission, sans trace. Cette boucle suppose que l'IPI
arrive toujours. Il ne l'est pas : un CPU dans sa fenetre `cli`
d'endormissement, ou deux IPI de meme vecteur fusionnes par l'APIC, et
l'acquittement ne vient jamais.

La machine s'est figee 285 secondes dans un `munmap`, sans gros verrou, sans
faute de page, sans un seul message -- jusqu'a ce qu'on aille lire les trois
nombres du creneau :

    cpu=0 tlb_cibles=0x2 tlb_acks=0x0 idle=false
    cpu=1                             idle=true

CE QUI EST VERIFIE
------------------
  1. La boucle d'attente REEMET vers les cibles manquantes. Reemettre est
     sur -- le gestionnaire ignore un creneau deja acquitte --, tandis que ne
     pas reemettre coute la machine.
  2. La reemission VISE un CPU precis. Rediffuser a tous reveillerait ceux
     qui ont deja repondu, et masquerait quel coeur manque.

  3. Une panne persistante est FAIL-CLOSED : panique explicite avec le masque
     manquant. Le noyau ne continue jamais avec une traduction perimee, mais il
     ne se fige pas non plus sans diagnostic pendant des minutes.

Code de retour : 0 si l'attente peut progresser.
"""

import re
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
SMP = RACINE / "src" / "arch" / "x86_64" / "smp.rs"
VIRTUEL = RACINE / "src" / "kernel" / "memory" / "virtual.rs"


def sans_commentaires(texte: str) -> str:
    return "\n".join(ligne.split("//")[0] for ligne in texte.splitlines())


def main() -> int:
    if not SMP.exists():
        print(f"ECHEC  {SMP} introuvable : ce garde-fou ne verifie plus rien.")
        return 1
    texte = sans_commentaires(SMP.read_text(encoding="utf-8"))

    # La zone d'attente va de la prise de l'emission (`attend_shootdown`) a la
    # liberation du creneau. On l'ancre sur ces deux bornes plutot que sur la forme de la
    # boucle : cette forme doit pouvoir changer, l'exigence non.
    attente = re.search(
        r"fn attend_shootdown\(emission: Emission\)(.{0,2500}?)slot\.sequence\.store\(0",
        texte,
        re.S,
    )
    if not attente:
        print("ECHEC  zone d'attente des acquittements introuvable entre\n"
              "       `attend_shootdown` et la liberation du creneau.\n"
              "       Mets ce garde-fou a jour plutot que de le laisser passer\n"
              "       sur du code qu'il ne lit plus.")
        return 1
    if "acknowledgements" not in attente.group(1):
        print("ECHEC  la zone d'attente ne lit plus les acquittements.")
        return 1

    fautes = []
    corps = attente.group(1)
    if "renvoie_shootdown" not in corps:
        fautes.append(
            "l'attente ne reemet rien.\n"
            "    Un seul IPI perdu et l'emetteur y reste pour toujours, en\n"
            "    silence. C'est exactement la regression mm-ng6."
        )
    if not (
        "ECHEC_SHOOTDOWN_NS" in texte
        and "[TLB-SHOOTDOWN-ECHEC]" in texte
        and "panic!(" in corps
    ):
        fautes.append(
            "l'absence persistante d'ACK n'est plus fail-closed.\n"
            "    Il faut paniquer avec le masque manquant, jamais continuer\n"
            "    avec un TLB perime ni tourner indefiniment en silence."
        )

    # BOUCHAUD_SHOOTDOWN_SANS_FENETRE_V1 : le coeur exclu des cibles est lu et
    # le creneau publie sans commutation possible entre les deux. Chaque appel
    # de `publie_shootdown` se fait donc sous `without_interrupts`.
    publie = re.search(r"fn publie_shootdown\((.*?)\n}", texte, re.S)
    if not publie or "envoie_shootdown(targets" not in publie.group(1) \
            or "debug_assert!(!x86_64::instructions::interrupts::are_enabled());" not in publie.group(1):
        fautes.append("`publie_shootdown` n'exige plus les interruptions masquees.")
    appels = [(nom, m.start(), source) for nom, source in
              (("smp.rs", texte), ("virtual.rs", sans_commentaires(VIRTUEL.read_text(encoding="utf-8"))))
              for m in re.finditer(r"(?<!fn )publie_shootdown\(", source)]
    if len(appels) < 2:
        fautes.append("les appels de `publie_shootdown` ont disparu : ce controle ne lit plus rien.")
    for nom, ou, source in appels:
        debut = source.rfind("without_interrupts(|| {", 0, ou)
        if debut < 0 or re.search(r"\n\s*\}\);", source[debut:ou]):
            fautes.append(f"{nom} : `publie_shootdown` appele interruptions ouvertes.\n"
                          "    Une commutation apres la lecture du coeur exclurait le mauvais coeur.")

    emission = re.search(r"fn renvoie_shootdown\(cpu: usize\)(.*?)\n}", texte, re.S)
    if not emission:
        fautes.append("`renvoie_shootdown` a disparu : plus rien ne peut reemettre.")
    elif "send_all_excluding_self" in emission.group(1):
        fautes.append(
            "`renvoie_shootdown` rediffuse a tous au lieu de viser un CPU.\n"
            "    Cela reveille ceux qui ont deja repondu et masque lequel manque."
        )

    # BOUCHAUD_SHOOTDOWN_CIBLE_V1 : l'emission initiale ne vise que les
    # cibles ; la diffusion n'est permise que si TOUS les autres coeurs sont
    # vises, ou en repli quand un APIC cible est inconnu.
    unitaire = re.search(r"unsafe fn ipi_shootdown_vers\(cpu: usize\) -> bool(.*?)\n}", texte, re.S)
    if not unitaire or "send_all_excluding_self" in unitaire.group(1):
        fautes.append("`ipi_shootdown_vers` doit viser UN coeur, jamais diffuser.")
    envoi = re.search(r"unsafe fn envoie_shootdown\(cibles: u64, autres_en_ligne: u64\)(.*?)\n}", texte, re.S)
    if not envoi:
        fautes.append("`envoie_shootdown` a disparu : l'emission initiale n'est plus ciblee.")
    else:
        corps_envoi = envoi.group(1)
        diffusions = corps_envoi.count("send_all_excluding_self(TLB_SHOOTDOWN_VECTOR")
        if "if cibles == autres_en_ligne" not in corps_envoi or diffusions != 2 \
                or "if !ipi_shootdown_vers(cpu) {" not in corps_envoi:
            fautes.append(
                "`envoie_shootdown` diffuse hors des deux cas permis (tous vises,\n"
                "    APIC inconnu) : chaque invalidation reveillerait tous les coeurs.")
        if texte.count("send_all_excluding_self(TLB_SHOOTDOWN_VECTOR") != diffusions:
            fautes.append(
                "une diffusion du vecteur de shootdown existe hors de `envoie_shootdown`.")

    # BOUCHAUD_SHOOTDOWN_MASQUE_ORDONNE_V1 : le masque des cibles est lu
    # APRES une barriere complete (les PTE ecrites sont visibles), et un
    # coeur qui active l'espace pose son bit par RMW AVANT d'ecrire CR3.
    virtuel = sans_commentaires(VIRTUEL.read_text(encoding="utf-8"))
    inv = re.search(r"fn invalidation\(&self, start: u64, len: u64\) -> TlbInvalidation \{(.*?)\n    \}", virtuel, re.S)
    if not inv or not re.search(r"fence\(Ordering::SeqCst\);\s*TlbInvalidation \{", inv.group(1)) \
            or "active_cpus: self.active_cpus()" not in inv.group(1):
        fautes.append("`invalidation` lit le masque des cibles sans barriere apres les PTE :\n"
                      "    un coeur qui active l'espace peut manquer au masque ET voir l'ancienne PTE.")
    act = re.search(r"unsafe fn try_activate\(&self\) -> bool \{(.*?)\n    \}", virtuel, re.S)
    marque = re.search(r"fn mark_active\(&self, cpu: usize\) \{(.*?)\n    \}", virtuel, re.S)
    if not act or not marque or "fetch_or(" not in marque.group(1) \
            or not 0 <= act.group(1).find("self.mark_active(cpu);") < act.group(1).find("Cr3::write("):
        fautes.append("l'activation n'annonce plus son coeur (RMW) avant d'ecrire CR3.")

    # BOUCHAUD_INVALIDATION_EN_VOL_V1 : une invalidation n'est evitee que si
    # aucune de cet espace n'attend encore ses ACK ; le decompte n'est rendu
    # qu'apres l'execution (Drop de l'invalidation, porte par la retraite).
    if "&& self.identity.invalidations_en_vol.load(Ordering::Acquire) == 0" not in virtuel \
            or "self.identity.invalidations_en_vol.fetch_add(1, Ordering::AcqRel);" not in (inv.group(1) if inv else "") \
            or virtuel.count("invalidations_en_vol.fetch_sub(") != 1 \
            or not re.search(r"impl Drop for TlbInvalidation \{.*?invalidations_en_vol\.fetch_sub\(1, Ordering::Release\)", virtuel, re.S):
        fautes.append("une invalidation est evitee alors qu'une autre de l'espace peut etre en vol :\n"
                      "    une PTE absente n'y prouve pas l'absence de traduction ailleurs.")

    if fautes:
        print("ECHEC  l'attente d'acquittement du shootdown TLB ne peut pas progresser\n")
        for faute in fautes:
            print(f"  {faute}\n")
        return 1

    print("ok  shootdown TLB : emission et reemission ciblees, echec persistant fail-closed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
