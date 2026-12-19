#!/usr/bin/env python3
"""A development release key must never reach a shipped image
(BOUCHAUD_CLE_DEV_GARDE_V1).

Fail-closed static guard, run with the architecture guards:
  * `banc-cle-dev` is not in Cargo.toml `default`;
  * no shipping path (release workflow, Trigkey image script, installer
    payload) names the feature or BOUCHAUD_CLE_VERSION_DEV;
  * only the A/B bench sets BOUCHAUD_CLE_VERSION_DEV, and it does so from a
    key generated in a temporary directory;
  * no private key (PEM "PRIVATE KEY" block) is committed anywhere.
The kernel side of the guard is a const assertion in src/kernel/update/mod.rs:
the variable without the feature fails the build.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
errors = []

cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
m = re.search(r"^default\s*=\s*\[(.*?)\]", cargo, re.M | re.S)
if m and "banc-cle-dev" in m.group(1):
    errors.append("Cargo.toml: banc-cle-dev est dans default")
# BOUCHAUD_CA_BANC_V1 : la CA de banc (OTA HTTPS sous QEMU), memes regles.
if m and "banc-ca-dev" in m.group(1):
    errors.append("Cargo.toml: banc-ca-dev est dans default")
if "banc-ca-dev = []" not in cargo:
    errors.append("Cargo.toml: feature banc-ca-dev absente (le garde des racines en depend)")
if "banc-cle-dev = []" not in cargo:
    errors.append("Cargo.toml: feature banc-cle-dev absente (le garde noyau en depend)")
# BOUCHAUD_LAB_PHYSIQUE_V1 : la cle du laboratoire physique, memes regles.
if m and "cle-lab" in m.group(1):
    errors.append("Cargo.toml: cle-lab est dans default")
if "cle-lab = []" not in cargo:
    errors.append("Cargo.toml: feature cle-lab absente (le garde noyau en depend)")

SHIPPING = [
    ".github/workflows/release.yml",
    ".github/workflows/release-trigkey.yml",
    "tools/release/build_trigkey_image.sh",
    "tools/release/build_trigkey_ab_image.sh",
]
# Les chemins de PUBLICATION ne connaissent pas le laboratoire : ni sa
# feature, ni sa cle, ni son profil d'image, ni son canal. (Le script d'image
# A/B les porte, mais seulement sous BO_PROFIL=lab, et il refuse ces
# variables hors de ce profil ; verifie_artefacts_release.py refuse une image
# de profil lab.)
for rel in (".github/workflows/release.yml", ".github/workflows/release-trigkey.yml",
            "tools/release/garde_release.py"):
    p = ROOT / rel
    if p.exists():
        t = p.read_text(encoding="utf-8", errors="replace")
        for needle in ("cle-lab", "BOUCHAUD_CLE_LAB", "BO_PROFIL", "--cle-lab", "canal lab"):
            if needle in t:
                errors.append(f"{rel}: chemin de publication qui mentionne {needle}")
ab = (ROOT / "tools/release/build_trigkey_ab_image.sh").read_text(encoding="utf-8")
if "TRIGKEY_AB_REFUSE $v pose hors profil lab" not in ab:
    errors.append("build_trigkey_ab_image.sh: refus des variables lab hors profil lab absent")
if "image_de_profil_" not in (ROOT / "tools/release/verifie_artefacts_release.py").read_text(encoding="utf-8"):
    errors.append("verifie_artefacts_release.py: refus d'une image de profil lab absent")

for rel in SHIPPING:
    p = ROOT / rel
    if p.exists():
        t = p.read_text(encoding="utf-8", errors="replace")
        for needle in ("banc-cle-dev", "BOUCHAUD_CLE_VERSION_DEV", "--cle-dev", "banc-ca-dev", "BOUCHAUD_CA_BANC_DEV"):
            if needle in t:
                errors.append(f"{rel}: chemin de livraison qui mentionne {needle}")

# BOUCHAUD_RELEASE_V1: the signing workflow is MANUAL only -- a push (even
# to main) or a pull request must never reach the production secret.
rel = ROOT / ".github/workflows/release-trigkey.yml"
if not rel.exists():
    errors.append("release-trigkey.yml absent")
else:
    # Text parse (no PyYAML on every runner): top-level `on:` keys, then jobs.
    lignes = rel.read_text(encoding="utf-8").splitlines()
    def bloc(cle):
        i = next((k for k, l in enumerate(lignes) if l.rstrip() == f"{cle}:"), None)
        if i is None:
            return []
        fin = next((k for k in range(i + 1, len(lignes)) if lignes[k][:1] not in ("", " ", "#")), len(lignes))
        return lignes[i + 1:fin]
    declencheurs = {l.strip().rstrip(":") for l in bloc("on") if re.match(r"^  [A-Za-z_]", l)}
    if declencheurs != {"workflow_dispatch"}:
        errors.append(f"release-trigkey.yml: declencheurs {sorted(declencheurs)} (workflow_dispatch seul)")
    jobs, courant = {}, None
    for l in bloc("jobs"):
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", l)
        if m:
            courant = m.group(1)
            jobs[courant] = []
        elif courant:
            jobs[courant].append(l)
    for nom, corps in jobs.items():
        texte = "\n".join(corps)
        env = re.search(r"^    environment:\s*(\S+)", texte, re.M)
        if "secrets." in texte and (not env or env.group(1) not in ("trigkey-testing", "trigkey-stable")):
            errors.append(f"release-trigkey.yml: job {nom} lit un secret hors environnement protege")
        if "self-hosted" in texte:
            errors.append(f"release-trigkey.yml: job {nom} sur un runner non maitrise")
    if not jobs:
        errors.append("release-trigkey.yml: aucun job lu")

tracked = subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.split()
setters = []
for rel in tracked:
    p = ROOT / rel
    if not p.is_file() or p.stat().st_size > 2_000_000:
        continue
    try:
        t = p.read_text(encoding="utf-8")
    except (UnicodeDecodeError, OSError):
        continue
    if re.search(r"-----BEGIN [A-Z ]*PRIVATE KEY-----", t) and rel != "tools/verifie-cle-dev.py":
        errors.append(f"{rel}: bloc PEM de cle privee commite")
    if re.search(r"(export\s+|^\s*)BOUCHAUD_(CLE_VERSION|CA_BANC)_DEV=", t, re.M) and rel.endswith((".sh", ".yml", ".yaml")):
        setters.append(rel)
# BOUCHAUD_OTA_ANNEAU3_V1 : le test hote du TLS de l'agent OTA pose la CA de
# banc pour construire l'agent de banc ; meme regle que le banc A/B : la CA
# nait et meurt dans un repertoire temporaire.
SETTERS_PERMIS = {"tools/ci/run_ab_rollback.sh", "tools/ci/test_bo_ota_tls.sh"}
for rel in setters:
    if rel not in SETTERS_PERMIS:
        errors.append(f"{rel}: pose BOUCHAUD_CLE_VERSION_DEV (seul le banc A/B le peut)")
tls_agent = (ROOT / "tools/ci/test_bo_ota_tls.sh")
if tls_agent.is_file():
    t = tls_agent.read_text(encoding="utf-8")
    if "T=$(mktemp -d)" not in t or 'rm -rf "$T"' not in t or "BOUCHAUD_CLE_VERSION_DEV" in t:
        errors.append("tools/ci/test_bo_ota_tls.sh: la CA de banc doit naitre et mourir dans un repertoire temporaire (et aucune cle de version)")
banc = (ROOT / "tools/ci/run_ab_rollback.sh").read_text(encoding="utf-8")
if "CLES=$(mktemp -d)" not in banc or 'rm -rf "$TRAVAIL" "$CLES"' not in banc:
    errors.append("tools/ci/run_ab_rollback.sh: la cle de banc doit naitre et mourir dans un repertoire temporaire")

racines = (ROOT / "src/net/security/tls/roots.rs").read_text(encoding="utf-8")
if 'cfg(not(feature = "banc-ca-dev"))' not in racines or "refusing to build" not in racines:
    errors.append("src/net/security/tls/roots.rs: garde de construction de la CA de banc absent")

mod = (ROOT / "src/kernel/update/mod.rs").read_text(encoding="utf-8")
if 'cfg(not(feature = "banc-cle-dev"))' not in mod or "refusing to build" not in mod:
    errors.append("src/kernel/update/mod.rs: garde de construction de la cle de dev absent")
if ('cfg(not(feature = "cle-lab"))' not in mod or "BOUCHAUD_CLE_LAB is set but feature cle-lab is not" not in mod
        or 'cfg(all(feature = "cle-lab", feature = "banc-cle-dev"))' not in mod):
    errors.append("src/kernel/update/mod.rs: garde de construction de la cle lab absent")

# BOUCHAUD_CANAL_ATELIER_V1 : manuel ; la cle privee dans le seul job `signe`,
# sous l'environnement protege ; image publique sans jeton ; cle inconnue hors
# d'une image lab-nvme.
wf = (ROOT / ".github/workflows/trigkey-atelier.yml").read_text(encoding="utf-8")
corps_jobs = re.split(r"(?m)^  (?=[a-z-]+:$)", wf.split("\njobs:\n", 1)[1])
porteurs = [j for j in corps_jobs if "BOUCHAUD_ATELIER_ED25519_PEM" in j]
if re.findall(r"(?m)^  ([a-z_]+):", wf.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]) != ["workflow_dispatch"]:
    errors.append("trigkey-atelier.yml: declencheur autre que workflow_dispatch")
if len(porteurs) != 1 or not porteurs[0].startswith("signe:") or "    environment: trigkey-testing\n" not in porteurs[0]:
    errors.append("trigkey-atelier.yml: cle privee hors du job signe protege")
if "BO_IMAGE_PUBLIQUE=1" not in wf or "BOUCHAUD_DEBUG_TOKEN" in wf or "BOUCHAUD_RELEASE_ED25519_PEM" in wf or "self-hosted" in wf:
    errors.append("trigkey-atelier.yml: image non publique, jeton BRDP, cle de production ou runner non maitrise")
if 'Some(h) if cfg!(feature = "lab-nvme")' not in mod:
    errors.append("src/kernel/update/mod.rs: cle atelier reconnue hors de lab-nvme")

for e in errors:
    print("CLE_DEV_GARDE_ECHEC", e)
if errors:
    sys.exit(1)
print("CLE_DEV_GARDE_OK")
