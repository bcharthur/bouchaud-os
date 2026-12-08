#!/usr/bin/env python3
"""Vérifie l’admission CPU d’un hôte d’endurance TCG ou de qualification P13 KVM."""
from __future__ import annotations

import argparse
import fcntl
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path


def quota_cpus(text: str) -> float | None:
    words = text.split()
    if len(words) != 2:
        return 0.0
    try:
        period = int(words[1])
        if period <= 0:
            return 0.0
        if words[0] == "max":
            return None
        return max(0, int(words[0])) / period
    except ValueError:
        return 0.0


def quotas_parents(proc: Path, racine: Path = Path("/sys/fs/cgroup")) -> dict[str, str]:
    """Inspecte le groupe courant et tous ses parents sur cgroup v2 unifié."""
    montages = (proc / "mountinfo").read_text().splitlines()
    if not any(len(c := m.split()) > 6 and c[3:5] == ["/", str(racine)]
               and m.partition(" - ")[2].startswith("cgroup2 ") for m in montages):
        raise ValueError("hiérarchie cgroup v2 complète non visible")
    lignes = (proc / "cgroup").read_text().splitlines()
    if len(lignes) != 1 or not lignes[0].startswith("0::/"):
        raise ValueError("cgroup v2 unifié requis")
    chemin = Path(lignes[0][4:])
    if chemin.is_absolute() or ".." in chemin.parts:
        raise ValueError("chemin cgroup invalide")
    courant = racine / chemin
    if not courant.is_dir() or not (racine / "cgroup.controllers").is_file():
        raise ValueError("cgroup courant inaccessible")
    resultats = {}
    for groupe in (courant, *courant.parents):
        try:
            resultats[str(groupe / "cpu.max")] = (groupe / "cpu.max").read_text().strip()
        except FileNotFoundError:
            pass  # Contrôleur CPU sans limite configurée à ce niveau.
        if groupe == racine:
            break
    return resultats


def compte_coeurs_physiques(affinite: list[int], racine: Path = Path("/sys/devices/system/cpu")) -> int | None:
    """Compte les (package, core), pas les freres SMT; None si topologie absente."""
    coeurs: set[tuple[int, int]] = set()
    for cpu in affinite:
        topo = racine / f"cpu{cpu}" / "topology"
        try:
            package = int((topo / "physical_package_id").read_text().strip())
            core = int((topo / "core_id").read_text().strip())
        except (OSError, ValueError):
            return None  # Ne jamais declarer SMP8 sur 4 coeurs + SMT.
        if min(package, core) < 0:
            return None
        coeurs.add((package, core))
    return len(coeurs)



def controle(allowed: int, quota: float | None, min_cpus: int, kvm: bool, tools: list[str], dedicated: bool, load: float, max_load_ratio: float = 1.5) -> list[str]:
    errors = []
    if not dedicated:
        errors.append("hôte non explicitement dédié (BOUCHAUD_DEDICATED_HOST=YES requis)")
    if allowed < min_cpus:
        errors.append(f"affinité CPU insuffisante : {allowed} < {min_cpus}")
    if quota is not None and quota < min_cpus:
        errors.append(f"quota CPU insuffisant : {quota:g} < {min_cpus}")
    if not kvm:
        errors.append("/dev/kvm inexistant ou inaccessible en lecture/écriture")
    if tools:
        errors.append("outils absents : " + ", ".join(tools))
    effective = min(allowed, quota) if quota is not None else allowed
    if effective > 0 and load > effective * max_load_ratio:
        errors.append(f"charge hôte élevée au contrôle : {load:.2f} > {effective * max_load_ratio:.2f}")
    return errors


def exigences(tcg_endurance: bool, min_cpus: int, heberge: bool) -> dict:
    """PURE. Ce que l'hote doit prouver.

    - P13 KVM dedie et endurance SMP8 dediee : Linux natif, `min_cpus` coeurs
      PHYSIQUES distincts, hote declare dedie ;
    - endurance SMP4 hebergee : quatre CPU logiques ;
    - endurance SMP8 HEBERGEE (decision d'Arthur, 2026-12-03 : runner GitHub
      standard, sans frais, sans runner auto-heberge) : la topologie SMP8 du
      systeme invite sous TCG, sur les quatre CPU logiques d'un runner
      standard. C'est une preuve de CORRECTION SMP8 (huit coeurs invites,
      scenario, budgets inchanges), PAS une preuve de performance sur huit
      coeurs dedies : la classe publiee le dit (`SMP8_TCG_HEBERGE`), et la
      surreservation est chiffree.
    """
    if heberge and not (tcg_endurance and min_cpus == 8):
        raise ValueError("--heberge ne vaut que pour l'endurance TCG SMP8")
    if heberge:
        return {"natif": False, "capacite_min": 4, "dedie": False, "classe": "SMP8_TCG_HEBERGE"}
    natif = not tcg_endurance or min_cpus == 8
    return {"natif": natif, "capacite_min": min_cpus, "dedie": natif,
            "classe": ("SMP8_DEDIE" if tcg_endurance else f"P13_KVM_DEDIE_{min_cpus}") if natif else f"SMP{min_cpus}_TCG_HEBERGE"}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--min-cpus", type=int, default=8)
    ap.add_argument("--output", type=Path, default=Path("p13-host-preflight.json"))
    ap.add_argument("--tcg-endurance", action="store_true", help="admission TCG SMP4 ou SMP8")
    ap.add_argument("--cpu-pid", type=int, default=0, help="inspecter aussi l’affinité du PID du service")
    ap.add_argument("--heberge", action="store_true",
                    help="endurance TCG SMP8 sur runner GitHub standard (classe SMP8_TCG_HEBERGE)")
    ns = ap.parse_args()
    if ns.min_cpus < 1 or ns.cpu_pid < 0:
        ap.error("CPU minimal et PID invalides")
    if ns.tcg_endurance and ns.min_cpus not in (4, 8):
        ap.error("l’admission d’endurance vise SMP4 et SMP8")
    try:
        exige = exigences(ns.tcg_endurance, ns.min_cpus, ns.heberge)
    except ValueError as exc:
        ap.error(str(exc))

    errors = []
    try:
        affinity = os.sched_getaffinity(0)
        if ns.cpu_pid:
            affinity &= os.sched_getaffinity(ns.cpu_pid)
        affinity = sorted(affinity)
    except OSError as exc:
        affinity = []
        errors.append(f"affinité non vérifiable : {exc}")
    coeurs_physiques = compte_coeurs_physiques(affinity)
    quotas = {}
    try:
        quotas = quotas_parents(Path("/proc/self"))
        if ns.cpu_pid:
            quotas.update(quotas_parents(Path(f"/proc/{ns.cpu_pid}")))
    except (OSError, ValueError) as exc:
        errors.append(f"quota cgroup non vérifiable : {exc}")
    quota = min((q for texte in quotas.values() if (q := quota_cpus(texte)) is not None), default=None)

    try:
        virt = subprocess.run(["systemd-detect-virt"], text=True, capture_output=True, check=False)
        virtualisation = virt.stdout.strip()
    except OSError:
        virtualisation = ""
    natif_exige = exige["natif"]
    if natif_exige and virtualisation != "none":
        errors.append(f"exécution Linux native requise : {virtualisation or 'indéterminée'}")
    required = ["qemu-system-x86_64", "python3", "bash", "gcc", "git"]
    if ns.tcg_endurance and ns.min_cpus == 8:
        required.append("musl-gcc")
    missing = [t for t in required if not shutil.which(t)]
    kvm = None
    kvm_error = None
    if not ns.tcg_endurance:
        kvm = False
        try:
            # Les bits de mode seuls ne prouvent pas l’accès au noyau KVM.
            with open("/dev/kvm", "r+b", buffering=0) as device:
                if fcntl.ioctl(device, 0xAE00, 0) != 12:  # KVM_GET_API_VERSION
                    raise OSError("version API KVM inattendue")
                vm = fcntl.ioctl(device, 0xAE01, 0)  # KVM_CREATE_VM
                os.close(vm)
                kvm = True
        except OSError as error:
            kvm_error = str(error)
    load = os.getloadavg()[0]
    dedicated = os.environ.get("BOUCHAUD_DEDICATED_HOST") == "YES"
    # La classe SMP4 hébergée exige quatre CPU logiques et publie sa topologie.
    # L’endurance SMP8 et le P13 dédié exigent des cœurs distincts.
    capacite = (coeurs_physiques or 0) if natif_exige else len(affinity)
    if natif_exige and coeurs_physiques is None:
        errors.append("topologie CPU physique illisible")
    errors.extend(controle(capacite, quota, exige["capacite_min"], kvm is not False, missing,
                           dedicated or not exige["dedie"], load))
    try:
        sha = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, stderr=subprocess.DEVNULL).strip()
    except (OSError, subprocess.CalledProcessError):
        sha = None
        errors.append("Git HEAD absent, impossible de relier les preuves à un SHA")
    if (attendu := os.environ.get("GITHUB_SHA")) and sha != attendu:
        errors.append("SHA exécuté différent du SHA GitHub")
    info = {"sha": sha, "uname": platform.uname()._asdict(), "allowed_cpu_ids": affinity,
            "allowed_count": len(affinity), "physical_core_count": coeurs_physiques,
            "cpu_quota": quota, "cpu_quota_hierarchy": quotas, "host_load_1m": load,
            "virtualisation": virtualisation, "service_pid": ns.cpu_pid or None,
            "accelerator": "tcg" if ns.tcg_endurance else "kvm",
            "kvm_accessible": kvm, "kvm_error": kvm_error, "dedicated_confirmed_by_operator": dedicated,
            "minimum_cpu": ns.min_cpus, "classe": exige["classe"],
            "surreservation_invite_sur_hote": round(ns.min_cpus / len(affinity), 2) if affinity else None,
            "errors": errors, "status": "PRECHECK_OK" if not errors else "PRECHECK_REFUSED"}
    ns.output.parent.mkdir(parents=True, exist_ok=True)
    ns.output.write_text(json.dumps(info, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(info["status"] + " sha=" + str(sha) + " logical_cpus=" + str(len(affinity)) + " physical_cores=" + str(coeurs_physiques) + " quota=" + str(quota))
    for error in errors:
        print("  - " + error)
    return 0 if not errors else 2


if __name__ == "__main__":
    sys.exit(main())
