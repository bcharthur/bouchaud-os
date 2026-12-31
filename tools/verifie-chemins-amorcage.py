#!/usr/bin/env python3
"""BOUCHAUD_CHEMINS_AMORCAGE_V1 -- le Trigkey amorce par stage2, pas par main.

`src/main.rs::kernel_main` bifurque vers `platform::pc::stage2::run` (UEFI,
materiel reel) et n'y revient jamais ; QEMU/BIOS continue dans `main.rs`.
Tout ce que `main.rs` initialise APRES cette bifurcation doit donc exister
aussi dans `stage2::run`, ou figurer ci-dessous avec sa raison. Deux defauts
reels sont nes de cette divergence, prouves sur le Trigkey : le fil
services-metrics absent (#401) et le vDSO jamais installe (bcddbb99).

  python3 tools/verifie-chemins-amorcage.py     (rejoue aussi ses mutations)
"""
import re
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parents[1]
MAIN = "src/main.rs"
STAGE2 = "src/platform/pc/stage2.rs"
BIFURCATION = "platform::pc::stage2::run(boot_info);"

# Appel de main.rs (apres la bifurcation) -> raison de son absence de stage2.
EXCEPTIONS = {
    "arch::x86_64::init": "stage2 appelle gdt, idt, interrupts, usermode et pci::init un a un (verifie ci-dessous)",
    "kernel::vol_hote::active_ce_coeur": "paravirtualisation KVM du BSP, sans effet sur le materiel ; les AP la demandent dans smp.rs sur les deux chemins",
    "arch::x86_64::eoi_pv::active_ce_coeur": "EOI paravirtualise KVM du BSP, sans effet sur le materiel ; AP : smp.rs",
    "platform::pc::bringup::complete_legacy_foundation_and_halt": "banc BIOS historique",
    "platform::pc::bringup::complete_uefi_stage1_and_halt": "branche sans stage2 de la meme bifurcation (stage 1 seul)",
    "kernel::native::affichage::lance_compositeur": "aucune image livree ne contient /bin/composited ; le bureau stage2 possede l'affichage",
    "kernel::autorun::run_if_present": "stage2 exporte son propre profil (set_exported_for_boot) et lance le bureau",
    "kernel::prechauffage::demarre": "DIVERGENCE CONNUE : sur le Trigkey le navigateur part a l'amorcage ; effet du prechauffage a mesurer physiquement avant de l'ajouter",
}
# Composantes exigees en lieu et place de arch::x86_64::init.
COMPOSANTES_ARCH = ["arch::x86_64::gdt::init", "arch::x86_64::idt::init", "arch::x86_64::interrupts::init",
                    "arch::x86_64::usermode::init", "arch::x86_64::pci::init"]
IGNORES = re.compile(r"^(kernel::dmesg::log|kernel::services::(etat|phase|carte_active)|drivers::e1000::|vga::|alloc::)")
APPEL = re.compile(r"\b((?:crate|super)::)?([a-z_][a-z_0-9]*(?:::[a-z_][a-z_0-9]*)+)\s*\(")


def sans_commentaires(texte: str) -> str:
    return "\n".join(l.split("//", 1)[0] for l in texte.splitlines())


def appels(texte: str, prefixe_super: str) -> set:
    vus = set()
    for m in APPEL.finditer(sans_commentaires(texte)):
        chemin = m.group(2)
        if m.group(1) == "super::":
            chemin = prefixe_super + chemin
        vus.add(chemin)
    return vus


def corps(texte: str, debut: str) -> str:
    i = texte.index(debut)
    j = texte.index("{", i)
    profondeur = 0
    for k in range(j, len(texte)):
        profondeur += {"{": 1, "}": -1}.get(texte[k], 0)
        if profondeur == 0:
            return texte[j:k + 1]
    raise ValueError(debut)


def verifie(main: str, stage2: str) -> list:
    fautes = []
    km = corps(main, "fn kernel_main(")
    if BIFURCATION not in km:
        return [f"{MAIN} : bifurcation vers stage2 introuvable"]
    apres = km.split(BIFURCATION, 1)[1]
    attendus = {a for a in appels(apres, "") if not IGNORES.match(a)}
    run = corps(stage2, "pub fn run(")
    # Les entrees PS/2 se decident apres l'inventaire USB, dans une fonction que run() confie.
    if "apres_l_inventaire(decide_des_entrees)" in run:
        run += corps(stage2, "fn decide_des_entrees(")
    presents = appels(run, "platform::pc::")
    for a in sorted(attendus - presents):
        if a not in EXCEPTIONS:
            fautes.append(f"{a} : initialise par main.rs, absent de stage2::run (ajouter, ou justifier dans EXCEPTIONS)")
    for a in sorted(EXCEPTIONS):
        if a in presents:
            fautes.append(f"{a} : present dans stage2, retirer l'exception perimee")
    if "arch::x86_64::init" in attendus:
        for c in COMPOSANTES_ARCH:
            if c not in presents:
                fautes.append(f"{c} : composante de arch::x86_64::init absente de stage2")
    return fautes


def main() -> int:
    m = (RACINE / MAIN).read_text(encoding="utf-8")
    s = (RACINE / STAGE2).read_text(encoding="utf-8")
    fautes = verifie(m, s)
    mutations = {
        "vDSO retire de stage2": s.replace("crate::kernel::vdso::init();", ""),
        "services-metrics retire de stage2": s.replace("crate::gui::services::demarre_fil_mesures_processus();", ""),
        "fil diagnostic retire de stage2": s.replace("crate::kernel::task::demarre_fil_diagnostic();", ""),
        "pci::init retire de stage2": s.replace("crate::arch::x86_64::pci::init();", ""),
    }
    for nom, mute in mutations.items():
        if mute == s:
            fautes.append(f"mutation sans effet (motif introuvable) : {nom}")
        elif not verifie(m, mute):
            fautes.append(f"mutation non detectee : {nom}")
    nouvel = m.replace("kernel::vdso::init();", "kernel::vdso::init();\n    kernel::nouveau::service_oublie();", 1)
    if not verifie(nouvel, s):
        fautes.append("mutation non detectee : nouvelle initialisation main.rs absente de stage2")
    if fautes:
        print("CHEMINS_AMORCAGE : regle violee")
        for f in fautes:
            print("  " + f)
        return 1
    print(f"CHEMINS_AMORCAGE_OK exceptions={len(EXCEPTIONS)} mutations={len(mutations) + 1}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
