#!/usr/bin/env python3
"""Aucune lecture de IA32_APIC_BASE sur le chemin IRQ/IPI apres la premiere
(P13_APIC_BASE_SANS_RDMSR_V1).

`local_apic()` relisait IA32_APIC_BASE par RDMSR a chaque `eoi_local()` et a
chaque `reschedule_cpu()` : une sortie de VM par IRQ et par IPI sous KVM, sur
le chemin echeance -> pret -> elu que mesure le P2.

Regles :

  1. `local_apic` ne lit le MSR que si la memo de CE coeur est absente ou
     sans bit d'activation, et memorise alors ce qu'il a lu (et active) ;
  2. la memo est indexee par coeur (`APIC_BASE_MEMO.get(cpu_index())`) : le
     mode xAPIC/x2APIC est par coeur ;
  3. la premisse : le noyau n'ecrit jamais IA32_APIC_BASE ailleurs que dans
     `local_apic` (activation), et ne bascule jamais le mode x2APIC ;
  4. `eoi_local` et `reschedule_cpu` passent par `local_apic`, sans RDMSR
     direct de IA32_APIC_BASE.

Fail-closed ; tests negatifs par mutation.
"""
import re
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parents[1]
SMP = RACINE / "src/arch/x86_64/smp.rs"
LECTURE = "usermode::read_msr(IA32_APIC_BASE)"
ECRITURE = "usermode::write_msr(IA32_APIC_BASE, apic_base);"


def corps(source: str, signature: str) -> str:
    debut = source.find(signature)
    if debut < 0:
        return ""
    ouverture = source.find("{", debut)
    profondeur = 0
    for i in range(ouverture, len(source)):
        if source[i] == "{":
            profondeur += 1
        elif source[i] == "}":
            profondeur -= 1
            if profondeur == 0:
                return source[ouverture:i + 1]
    return ""


def verifie(smp: str, autres: str) -> list:
    fautes = []
    apic = corps(smp, "unsafe fn local_apic()")
    test = apic.find("if connue & APIC_ENABLE != 0 {")
    sinon = apic.find("} else {", test)
    lecture = apic.find(LECTURE)
    memo = apic.find("memo.store(apic_base, Ordering::Relaxed);")
    if not 0 <= test < sinon < lecture < memo:
        fautes.append("local_apic : IA32_APIC_BASE relu sans consulter la memo, ou jamais memorise")
    if "APIC_BASE_MEMO.get(cpu_index())" not in apic:
        fautes.append("local_apic : la memo n'est pas indexee par coeur")
    # Toute ecriture de IA32_APIC_BASE est dans local_apic, AVANT la memo.
    ecritures = [i for i in range(len(apic)) if apic.startswith("write_msr(IA32_APIC_BASE", i)]
    if smp.count(LECTURE) != 1 or smp.count("write_msr(IA32_APIC_BASE") != len(ecritures) \
            or ECRITURE not in apic or not ecritures or any(not lecture < e < memo for e in ecritures):
        fautes.append("smp.rs : IA32_APIC_BASE lu ou ecrit hors de local_apic, ou apres la memo")
    if re.search(r"write_msr\(\s*(IA32_APIC_BASE|0x1[bB])\b", autres) or "X2APIC_ENABLE" in autres:
        fautes.append("le mode APIC est modifie hors de smp.rs : la memo serait perimee")
    # BOUCHAUD_X2APIC_HYPERVISEUR_V1 : la SEULE bascule x2APIC permise est
    # celle de la premiere lecture, avant la memo, et sous hyperviseur
    # seulement (materiel nu non qualifie). Toute autre forme rendrait la memo
    # perimee ou changerait le mode sur la machine reelle.
    BASCULE = "if apic_base & X2APIC_ENABLE == 0 && x2apic_sous_hyperviseur() {"
    usages = smp.replace("const X2APIC_ENABLE: u64 = 1 << 10;", "").replace("apic_base & X2APIC_ENABLE != 0", "")
    bascule = apic.find(BASCULE)
    usages = usages.replace(BASCULE, "", 1).replace("apic_base |= X2APIC_ENABLE;", "", 1)
    if "X2APIC_ENABLE" in usages or (bascule >= 0 and not lecture < bascule < memo):
        fautes.append("smp.rs : le noyau bascule le mode x2APIC hors de la premiere lecture : la memo serait perimee")
    hyperviseur = corps(smp, "fn x2apic_sous_hyperviseur()")
    if bascule >= 0 and "ecx & (1 << 31) != 0" not in hyperviseur:
        fautes.append("x2APIC bascule sans exiger un hyperviseur : materiel nu non qualifie")
    for fonction in ("pub fn eoi_local()", "pub fn reschedule_cpu("):
        f = corps(smp, fonction)
        if "local_apic()" not in f or "IA32_APIC_BASE" in f:
            fautes.append(f"{fonction} : RDMSR direct de IA32_APIC_BASE sur le chemin IRQ/IPI")
    # BOUCHAUD_ICR_XAPIC_ATOMIQUE_V1 : en xAPIC, destination (ICR haut) et
    # commande (ICR bas) s'ecrivent interruptions masquees, dans le SEUL
    # assistant `xapic_icr` ; une IRQ qui emet entre les deux detournerait
    # l'IPI interrompu vers son propre coeur.
    icr = corps(smp, "unsafe fn xapic_icr(lapic: *mut u8, haut: u32, bas: u32) {")
    masque, haut, bas = icr.find("without_interrupts("), icr.find("LAPIC_ICR_HIGH, haut"), icr.find("LAPIC_ICR_LOW, bas")
    if not 0 <= masque < haut < bas or smp.count("lapic_write(lapic, LAPIC_ICR_HIGH") != 1 \
            or smp.count("lapic_write(lapic, LAPIC_ICR_LOW") != 1 or "LAPIC_ICR_HIGH" in autres:
        fautes.append("ICR xAPIC ecrit hors de `xapic_icr` ou interruptions ouvertes : un IPI peut changer de destination")
    return fautes


def negatifs(smp: str, autres: str) -> list:
    mutations = [
        ("memo ignoree", "if connue & APIC_ENABLE != 0 {", "if false {"),
        ("memo jamais posee", "            memo.store(apic_base, Ordering::Relaxed);\n", ""),
        ("memo globale", "APIC_BASE_MEMO.get(cpu_index())", "APIC_BASE_MEMO.get(0)"),
        ("bascule x2APIC hors bascule permise", "            apic_base |= APIC_ENABLE;", "            apic_base |= APIC_ENABLE | X2APIC_ENABLE;"),
        ("bascule x2APIC apres la memo", "unsafe fn enable_local_apic() {\n",
         "unsafe fn enable_local_apic() {\n    usermode::write_msr(IA32_APIC_BASE, usermode::read_msr(0x1b) | X2APIC_ENABLE);\n"),
        ("bascule x2APIC sur materiel nu", "ecx & (1 << 21) != 0 && ecx & (1 << 31) != 0", "ecx & (1 << 21) != 0"),
        ("EOI relit le MSR", "            usermode::write_msr(X2APIC_EOI, 0);",
         "            let _ = usermode::read_msr(IA32_APIC_BASE);\n            usermode::write_msr(X2APIC_EOI, 0);"),
    ]
    mutations += [
        ("ICR xAPIC interruptions ouvertes", "    ::x86_64::instructions::interrupts::without_interrupts(|| unsafe {\n        lapic_write(lapic, LAPIC_ICR_HIGH, haut);\n        lapic_write(lapic, LAPIC_ICR_LOW, bas);\n        wait_xapic_delivery(lapic);\n    });",
         "    unsafe {\n        lapic_write(lapic, LAPIC_ICR_HIGH, haut);\n        lapic_write(lapic, LAPIC_ICR_LOW, bas);\n        wait_xapic_delivery(lapic);\n    }"),
        ("ICR xAPIC ecrit a la main", "            xapic_icr(lapic, (target.legacy_apic_id as u32) << 24, RESCHEDULE_VECTOR as u32);",
         "            lapic_write(lapic, LAPIC_ICR_HIGH, (target.legacy_apic_id as u32) << 24);\n            lapic_write(lapic, LAPIC_ICR_LOW, RESCHEDULE_VECTOR as u32);"),
    ]
    echecs = []
    for nom, avant, apres in mutations:
        if avant not in smp:
            echecs.append(f"mutation inapplicable : {nom}")
            continue
        if not verifie(smp.replace(avant, apres, 1), autres):
            echecs.append(f"mutation non detectee : {nom}")
    if not verifie(smp, autres + "\nfn x() { unsafe { write_msr(IA32_APIC_BASE, 0) } }\n"):
        echecs.append("mutation non detectee : ecriture hors de smp.rs")
    return echecs


def main() -> int:
    smp = SMP.read_text(encoding="utf-8")
    autres = "\n".join(p.read_text(encoding="utf-8") for p in sorted((RACINE / "src").rglob("*.rs")) if p != SMP)
    fautes = verifie(smp, autres) + negatifs(smp, autres)
    for faute in fautes:
        print(f"ECHEC {faute}")
    if fautes:
        return 1
    print("APIC base memorisee par coeur : ok (10 mutations detectees)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
