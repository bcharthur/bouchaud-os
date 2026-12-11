#!/usr/bin/env python3
"""Rejoue LOCALEMENT un job GitHub Actions, étape par étape, tel qu'il est écrit.

# Pourquoi

Découvrir un défaut après plusieurs heures de CI, le corriger, recommencer :
la boucle est trop lente. Les bancs sont des scripts du dépôt ; le PC de
développement (WSL, KVM) les exécute en quelques minutes. Une liste tenue à
la main dérive (voir run_barriere_locale.sh) : ce rejoueur lit le workflow
lui-même, donc mêmes scripts, mêmes paramètres, mêmes seuils.

# Ce qu'il fait

* exécute chaque `run:` avec le shell d'Actions (`bash -e`), l'environnement
  du workflow, du job et de l'étape, `matrix.*` et `inputs.*` fournis ;
* `./.github/actions/fabric-bootimage` : compile la variante (features =
  variante) dans un répertoire cible PROPRE à la variante, publie et installe
  par tools/ci/fabric_bootimage.py (identité vérifiée) ; une image dont
  l'identité (arbre source, toolchain, Cargo.lock, cible, features) est déjà
  en cache n'est pas recompilée ;
* `actions/download-artifact` : un artefact est fourni par `--artefact
  NOM=REPERTOIRE` (par exemple l'artefact Ladybird local), sinon l'étape est
  NON_REJOUABLE ;
* écrit une preuve : SHA, arbre, état propre ou non, empreinte du workflow et
  de chaque commande, empreintes des images, versions des outils, matériel,
  durées, journaux, verdict.

# Ce qu'il ne fait pas

Il ne remplace pas une preuve GitHub indépendante. Une étape qu'il ne sait pas
rejouer est NOMMÉE (NON_REJOUABLE) et le verdict devient INCOMPLET, jamais
PASS. Un dépôt modifié non commité donne au mieux PASS_ARBRE_SALE.

Usage :
  tools/ci/rejoue_job_local.py WORKFLOW [JOB] [--matrix k=v] [--input k=v]
      [--artefact NOM=REP] [--etapes REGEX] [--liste]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

import yaml

RACINE = Path(__file__).resolve().parents[2]
PREUVES = Path(os.environ.get("BO_PREUVES_LOCALES",
                              Path.home() / ".local/share/bouchaud-lab/preuves-locales"))
CACHE_IMAGES = RACINE / "target/fabric-local"
SANS_EFFET = ("actions/checkout", "actions/cache", "actions/upload-artifact",
              "actions/setup-python", "dtolnay/rust-toolchain")


def sortie(cmd, **kw) -> str:
    try:
        return subprocess.check_output(cmd, text=True, stderr=subprocess.DEVNULL, **kw).strip()
    except (OSError, subprocess.CalledProcessError):
        return "indisponible"


def empreinte(chemin: Path) -> str:
    with chemin.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


class Expressions:
    """Le sous-ensemble des expressions Actions que nos workflows emploient."""

    def __init__(self, contexte: dict):
        self.c = contexte

    def valeur(self, terme: str):
        terme = terme.strip()
        if m := re.fullmatch(r"'([^']*)'", terme):
            return m.group(1)
        if terme in ("true", "false"):
            return terme == "true"
        if re.fullmatch(r"\d+", terme):
            return terme
        if terme in self.c:
            return self.c[terme]
        raise KeyError(terme)

    def evalue(self, expr: str):
        expr = expr.strip()
        if expr in ("always()", "success()", "!cancelled()"):
            return True
        if expr in ("failure()", "cancelled()"):
            return False
        if "||" not in expr and "&&" in expr:
            return all(self.evalue(partie) for partie in expr.split("&&"))
        if m := re.fullmatch(r"(.+?)\s*&&\s*(.+?)\s*\|\|\s*(.+)", expr):
            return self.valeur(m.group(2)) if self.evalue(m.group(1)) else self.valeur(m.group(3))
        if m := re.fullmatch(r"(.+?)\s*(==|!=)\s*(.+)", expr):
            egal = str(self.valeur(m.group(1))) == str(self.valeur(m.group(3)))
            return egal if m.group(2) == "==" else not egal
        return self.valeur(expr)

    def substitue(self, texte: str) -> str:
        def un(m):
            v = self.evalue(m.group(1))
            return ("true" if v else "false") if isinstance(v, bool) else str(v)
        return re.sub(r"\$\{\{\s*(.+?)\s*\}\}", un, texte)


class Rejoueur:
    def __init__(self, args, workflow: Path, job_id: str, job: dict, doc: dict):
        self.args, self.workflow, self.job_id, self.job, self.doc = args, workflow, job_id, job, doc
        self.sha = sortie(["git", "rev-parse", "HEAD"], cwd=RACINE)
        self.arbre = sortie(["git", "rev-parse", "HEAD^{tree}"], cwd=RACINE)
        self.sale = bool(sortie(["git", "status", "--porcelain", "--untracked-files=no"], cwd=RACINE))
        contexte = {"github.sha": self.sha, "github.workspace": str(RACINE),
                    "runner.os": "Linux", "runner.temp": str(RACINE / "target/runner-temp"),
                    "github.run_attempt": "1", "github.event_name": "local"}
        contexte.update({f"matrix.{k}": v for k, v in args.matrix.items()})
        entrees = (doc.get(True) or doc.get("on") or {}).get("workflow_call", {}) or {}
        # Une entrée sans défaut (nom d'artefact du run) reçoit un repère
        # local, consigné dans la preuve : l'image vient de fabric-bootimage.
        self.repères = {}
        for nom, decl in (entrees.get("inputs") or {}).items():
            if "default" in (decl or {}):
                contexte[f"inputs.{nom}"] = decl["default"]
            else:
                contexte[f"inputs.{nom}"] = self.repères[nom] = f"local-{nom}"
        contexte.update({f"inputs.{k}": v for k, v in args.input.items()})
        # Sorties d'autres jobs (`needs.X.outputs.Y`), fournies explicitement.
        contexte.update(args.contexte)
        self.expr = Expressions(contexte)
        horo = time.strftime("%Y%m%dT%H%M%S")
        suffixe = "".join(f"__{k}-{v}" for k, v in sorted(args.matrix.items()))
        self.dossier = PREUVES / self.sha[:12] / f"{workflow.stem}__{job_id}{suffixe}__{horo}"
        self.dossier.mkdir(parents=True, exist_ok=True)
        self.etapes: list[dict] = []
        self.images: dict[str, str] = {}

    # --- étapes particulières -------------------------------------------------
    def image_fabric(self, avec: dict) -> tuple[str, str]:
        variante = avec.get("variant", "default")
        ident = json.loads(sortie([sys.executable, "-c",
                                   "import json,sys; sys.path.insert(0,'tools/ci');"
                                   "import fabric_bootimage as f;"
                                   f"print(json.dumps(f.identity({variante!r})))"], cwd=RACINE))
        cle = hashlib.sha256(json.dumps(ident, sort_keys=True).encode()).hexdigest()[:16]
        publie = CACHE_IMAGES / "publie" / variante / cle
        manifeste = publie / "fabric-bootimage.json"
        if self.sale or not manifeste.is_file():
            cible = CACHE_IMAGES / f"target-{variante}"
            cmd = ["cargo", "bootimage", "--locked"] + ([] if variante == "default" else ["--features", variante])
            env = dict(os.environ, CARGO_TARGET_DIR=str(cible),
                       BOUCHAUD_BUILD_COMMIT=self.sha[:12])
            journal = self.dossier / f"compile-{variante}.log"
            with journal.open("w") as j:
                rc = subprocess.call(cmd, cwd=RACINE, env=env, stdout=j, stderr=subprocess.STDOUT)
            if rc:
                return "ECHEC", f"compilation {variante} rc={rc} ({journal})"
            image = cible / "x86_64-bouchaud_os/debug/bootimage-bouchaud-os.bin"
            shutil.rmtree(publie, ignore_errors=True)
            publie.mkdir(parents=True)
            # fabric_bootimage.publish lit BOOT : on lui présente l'image de la variante.
            code = ("import sys; sys.path.insert(0,'tools/ci'); from pathlib import Path;"
                    "import fabric_bootimage as f; f.BOOT=Path(sys.argv[1]);"
                    "f.publish(Path(sys.argv[2]), sys.argv[3])")
            subprocess.check_call([sys.executable, "-c", code, str(image), str(publie), variante], cwd=RACINE)
            etat = "compilee"
        else:
            etat = "cache"
        subprocess.check_call([sys.executable, "tools/ci/fabric_bootimage.py", "install", str(publie),
                               "--variant", variante], cwd=RACINE, stdout=subprocess.DEVNULL)
        self.images[variante] = json.loads(manifeste.read_text())["image_sha256"]
        return "OK", f"image {variante} {etat} sha256={self.images[variante][:16]}"

    def artefact(self, avec: dict) -> tuple[str, str]:
        nom = self.expr.substitue(str(avec.get("name", "")))
        if nom.startswith("fabric-bios-"):
            return "OK", "image Fabric : fournie par l'étape fabric-bootimage"
        source = self.args.artefact.get(nom)
        if not source:
            return "NON_REJOUABLE", f"artefact {nom!r} : fournir --artefact {nom}=REPERTOIRE"
        dest = RACINE / self.expr.substitue(str(avec.get("path", ".")))
        dest.mkdir(parents=True, exist_ok=True)
        shutil.copytree(source, dest, dirs_exist_ok=True, symlinks=True)
        return "OK", f"artefact {nom} <- {source}"

    def dependances(self, script: str) -> tuple[str, str] | None:
        if not re.match(r"\s*(tools/ci/apt-installe-ubuntu\.sh|sudo apt(-get)? )", script):
            return None
        paquets = [p for p in re.split(r"[\s\\]+", script)
                   if p and not p.startswith(("-", "tools/", "sudo", "apt", "install", "update", "&&"))]
        manquants = [p for p in paquets
                     if subprocess.call(["dpkg", "-s", p], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)]
        if manquants:
            return "NON_REJOUABLE", "paquets absents de l'hôte : " + " ".join(manquants)
        return "OK", "paquets présents : " + " ".join(paquets)

    # --- boucle ---------------------------------------------------------------
    def joue(self) -> int:
        env_base = dict(os.environ)
        for niveau in (self.doc.get("env") or {}, self.job.get("env") or {}):
            env_base.update({k: self.expr.substitue(str(v)) for k, v in niveau.items()})
        env_base.update(GITHUB_WORKSPACE=str(RACINE), GITHUB_SHA=self.sha, BO_REJEU_LOCAL="1")
        echec = False
        for i, etape in enumerate(self.job.get("steps", []), 1):
            nom = etape.get("name") or etape.get("uses") or (etape.get("run") or "").splitlines()[0]
            trace = {"n": i, "nom": nom}
            # Le filtre épargne les prérequis : actions, et étapes à `id`
            # (image, témoin) dont d'autres lisent le résultat.
            if (self.args.etapes and not re.search(self.args.etapes, nom)
                    and "uses" not in etape and "id" not in etape):
                trace.update(statut="FILTREE")
                self.etapes.append(trace)
                continue
            cond = etape.get("if")
            try:
                if cond is not None and not self.expr.evalue(str(cond).replace("${{", "").replace("}}", "")):
                    trace.update(statut="CONDITION_FAUSSE", condition=str(cond))
                    self.etapes.append(trace)
                    continue
                if echec and not (cond and "always()" in str(cond)):
                    trace.update(statut="NON_JOUEE_APRES_ECHEC")
                    self.etapes.append(trace)
                    continue
                debut = time.monotonic()
                statut, detail = self.une(etape, env_base, i, trace)
            except KeyError as e:
                statut, detail = "NON_REJOUABLE", f"expression inconnue : {e}"
                debut = time.monotonic()
            trace.update(statut=statut, detail=detail, duree_s=round(time.monotonic() - debut, 1))
            if etape.get("id"):
                issue = "failure" if statut in ("ECHEC", "NON_REJOUABLE") else "success"
                self.expr.c[f"steps.{etape['id']}.outcome"] = issue
                self.expr.c[f"steps.{etape['id']}.conclusion"] = issue
            self.etapes.append(trace)
            print(f"  {statut:<14} {trace['duree_s']:>7}s  {nom}" + (f"  -- {detail}" if statut != "OK" else ""),
                  flush=True)
            if statut == "ECHEC" and not etape.get("continue-on-error"):
                echec = True
        return self.bilan()

    def une(self, etape: dict, env_base: dict, i: int, trace: dict) -> tuple[str, str]:
        uses = etape.get("uses", "")
        if uses.startswith(SANS_EFFET):
            return "SANS_OBJET", "équivalent local : dépôt et caches de l'hôte"
        avec = {k: self.expr.substitue(str(v)) for k, v in (etape.get("with") or {}).items()}
        if uses == "./.github/actions/fabric-bootimage":
            return self.image_fabric(avec)
        if uses.startswith("actions/download-artifact"):
            return self.artefact(avec)
        if uses.startswith(SANS_EFFET):
            return "SANS_OBJET", "équivalent local : dépôt et caches de l'hôte"
        if uses:
            return "NON_REJOUABLE", f"action {uses}"
        script = self.expr.substitue(etape["run"])
        if (d := self.dependances(script)) is not None:
            return d
        if re.fullmatch(r"\s*sudo chmod 666 /dev/kvm\s*(\n\s*ls -l /dev/kvm\s*)?", script):
            return ("OK", "/dev/kvm accessible") if os.access("/dev/kvm", os.R_OK | os.W_OK) \
                else ("NON_REJOUABLE", "/dev/kvm inaccessible")
        env = dict(env_base)
        env.update({k: self.expr.substitue(str(v)) for k, v in (etape.get("env") or {}).items()})
        shell = etape.get("shell", self.job.get("defaults", {}).get("run", {}).get("shell"))
        cmd = ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script] if shell == "bash" \
            else ["bash", "-e", "-c", script]
        trace["commande_sha256"] = hashlib.sha256(script.encode()).hexdigest()
        journal = self.dossier / f"etape-{i:02d}.log"
        trace["journal"] = journal.name
        cwd = RACINE / etape.get("working-directory", ".")
        with journal.open("w") as j:
            rc = subprocess.call(cmd, cwd=cwd, env=env, stdout=j, stderr=subprocess.STDOUT)
        trace["rc"] = rc
        return ("OK", "") if rc == 0 else ("ECHEC", f"rc={rc}, journal {journal}")

    def bilan(self) -> int:
        statuts = {e["statut"] for e in self.etapes}
        if "ECHEC" in statuts:
            verdict = "FAIL"
        elif "NON_REJOUABLE" in statuts or "FILTREE" in statuts:
            verdict = "INCOMPLET"
        else:
            verdict = "PASS_ARBRE_SALE" if self.sale else "PASS"
        preuve = {
            "schema": 1, "nature": "preuve-locale", "substitut_ci": False,
            "sha": self.sha, "arbre": self.arbre, "arbre_sale": self.sale,
            "workflow": str(self.workflow.relative_to(RACINE)),
            "workflow_sha256": empreinte(self.workflow), "job": self.job_id,
            "matrix": self.args.matrix, "inputs": self.args.input, "contexte": self.args.contexte, "inputs_reperes": self.repères,
            "filtre_etapes": self.args.etapes, "images_sha256": self.images,
            "outils": {"rustc": sortie(["rustc", "-V"]), "cargo": sortie(["cargo", "-V"]),
                       "qemu": sortie(["qemu-system-x86_64", "--version"]).splitlines()[0],
                       "python": platform.python_version()},
            "hote": {"noyau": platform.release(), "machine": platform.machine(),
                     "cpu": sortie(["sh", "-c", "grep -m1 'model name' /proc/cpuinfo | cut -d: -f2"]),
                     "coeurs": os.cpu_count(), "kvm": os.access("/dev/kvm", os.R_OK | os.W_OK)},
            "etapes": self.etapes, "verdict": verdict,
            "duree_s": round(sum(e.get("duree_s", 0) for e in self.etapes), 1),
        }
        (self.dossier / "preuve.json").write_text(json.dumps(preuve, indent=2, ensure_ascii=False) + "\n")
        print(f"REJEU_LOCAL verdict={verdict} sha={self.sha[:12]} job={self.workflow.stem}/{self.job_id} "
              f"duree_s={preuve['duree_s']} preuve={self.dossier / 'preuve.json'}")
        return 0 if verdict.startswith("PASS") else 1


def paires(valeurs):
    resultat = {}
    for v in valeurs or []:
        k, _, val = v.partition("=")
        resultat[k] = val
    return resultat


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("workflow")
    ap.add_argument("job", nargs="?")
    ap.add_argument("--matrix", action="append")
    ap.add_argument("--input", action="append")
    ap.add_argument("--artefact", action="append")
    ap.add_argument("--contexte", action="append", help="cle=valeur, ex. needs.artefact.outputs.liaison=entrees")
    ap.add_argument("--etapes", help="ne joue que les étapes `run:` dont le nom correspond")
    ap.add_argument("--liste", action="store_true")
    args = ap.parse_args()
    args.matrix, args.input, args.artefact = paires(args.matrix), paires(args.input), paires(args.artefact)
    args.contexte = paires(args.contexte)
    chemin = Path(args.workflow)
    if not chemin.exists():
        chemin = RACINE / ".github/workflows" / args.workflow
    chemin = chemin.resolve()
    doc = yaml.safe_load(chemin.read_text())
    jobs = doc.get("jobs", {})
    if args.liste or not args.job:
        for jid, job in jobs.items():
            if "steps" in job:
                matrice = (job.get("strategy") or {}).get("matrix")
                print(f"{jid:<28} {job.get('name', '')}" + (f"  matrix={matrice}" if matrice else ""))
            else:
                print(f"{jid:<28} -> {job.get('uses', '?')}")
        return 0
    job = jobs[args.job]
    if "steps" not in job:
        print(f"{args.job} appelle {job.get('uses')} : rejouer ce workflow-là", file=sys.stderr)
        return 2
    return Rejoueur(args, chemin, args.job, job, doc).joue()


if __name__ == "__main__":
    sys.exit(main())
