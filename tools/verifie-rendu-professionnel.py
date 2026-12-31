#!/usr/bin/env python3
"""Invariants du rendu professionnel et du demarrage graphique Trigkey."""

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# BOUCHAUD_CALCULATRICE_RING3_V1 : `src/gui/apps/calculator.rs` n'existe plus
# (la Calculatrice est l'application ring 3 `userland/apps/calculatrice`), ni
# Notes, le Journal, le Moniteur, Fichiers et Insights, sortis de meme du noyau. La
# regle vaut pour les interfaces que le NOYAU dessine encore.
interfaces = [
    "src/gui/power_screen.rs",
]
erreurs: list[str] = []
for relatif in interfaces:
    texte = (ROOT / relatif).read_text(encoding="utf-8")
    for ancien in ("fb::draw_text(", "fb::draw_text_rgb("):
        if ancien in texte:
            erreurs.append(f"{relatif}: ancien moteur bitmap encore utilise ({ancien})")
    moteur = "draw_text_prop"
    if moteur not in texte:
        erreurs.append(f"{relatif}: aucun rendu TrueType ({moteur})")
police = (ROOT / "src/gui/font.rs").read_text(encoding="utf-8")
mono = police[police.index("pub fn glyphe_mono("):police.index("BOUCHAUD_ATLAS_POLICE_V1")]
if "raster_glyph(" not in mono or "Famille::Mono" not in mono:
    erreurs.append("font.rs: la chasse fixe ne vient plus de la police TrueType Mono")
# Bouchaud Commande (anneau 3) aligne des colonnes : TrueType aussi, a chasse fixe,
# par l'atlas que le noyau publie.
if "font::glyphe_mono(c, MONO)" not in (ROOT / "src/gui/atlas_police.rs").read_text(encoding="utf-8"):
    erreurs.append("atlas_police.rs: la chasse fixe n'est plus publiee aux applications")
if ".case(" not in (ROOT / "userland/apps/commande/src/dessin.rs").read_text(encoding="utf-8"):
    erreurs.append("Bouchaud Commande: aucun rendu TrueType a chasse fixe (Toile::case)")

bochs = (ROOT / "src/drivers/display/dessin.rs").read_text(encoding="utf-8")
debut_prop = bochs.index("pub fn draw_text_prop")
fin_prop = bochs.index("/// Largeur en pixels", debut_prop)
if "draw_char_bmp" in bochs[debut_prop:fin_prop]:
    erreurs.append("dessin.rs: le texte proportionnel peut encore retomber en bitmap")

faute = (ROOT / "src/platform/pc/ecran_faute.rs").read_text(encoding="utf-8")
if "FAULT_FONT_6" not in faute or 'include_bytes!(concat!(env!("OUT_DIR")' not in faute:
    erreurs.append("ecran_faute.rs: atlas TrueType statique absent")
if "gfx::font::glyph" in faute:
    erreurs.append("ecran_faute.rs: retour a la police bitmap 8x8")
if "etat_ansi" not in faute or "sequence_ansi" in faute:
    erreurs.append("ecran_faute.rs: analyseur CSI/ANSI incomplet")
if "EXCEPTION INITIALE" not in faute or "PISTE PRINCIPALE" not in faute:
    erreurs.append("ecran_faute.rs: diagnostic causal incomplet")
if "point_silencieux" not in faute:
    erreurs.append("ecran_faute.rs: jalons de commutation absents")

build = (ROOT / "build.rs").read_text(encoding="utf-8")
if "DejaVuSans.ttf" not in build or "font.rasterize" not in build:
    erreurs.append("build.rs: atlas de faute non genere depuis la police TTF")

stage2 = (ROOT / "src/platform/pc/stage2.rs").read_text(encoding="utf-8")
checkpoint = stage2[stage2.index("fn point_de_controle"):stage2.index("\n}", stage2.index("fn point_de_controle"))]
if "boot_step" in checkpoint:
    erreurs.append("stage2.rs: un point critique dessine encore dans le framebuffer")

# BOUCHAUD_ATELIER_ASSETS_V1 : l'icone Services n'est plus un dessin vectoriel
# sur-echantillonne au runtime. Comme toutes les icones applicatives, c'est une
# tuile RENDUE depuis le vecteur (resvg) a chaque taille posee : l'exigence
# « pas d'icone pixelisee » se verifie donc sur les assets, taille par taille,
# et `verifie-assets-atelier.py` en garde les empreintes.
icones = (ROOT / "src/gui/icones.rs").read_text(encoding="utf-8")
for taille in ("18", "48", "56", "72"):
    if not (ROOT / f"src/assets/atelier/apps/services-{taille}.png").is_file():
        erreurs.append(f"assets: tuile Services {taille} px absente")
if 'tuile!("services")' not in icones or "icone_image::rend" not in icones:
    erreurs.append("icones.rs: Services n'est plus une tuile rendue, ou plus de repli par reduction")
# Icones de l'explorateur (BOUCHAUD_ATELIER_FICHIERS_V1) : elles etaient
# dessinees au runtime avec une couverture sur-echantillonnee
# (`couverture_icone` + `blend_rgb`). Ce sont maintenant des ASSETS rendus
# depuis le vecteur (resvg) a chaque taille posee -- 20 px pour la liste,
# 48 px pour la grille -- et poses alpha compris. L'exigence « pas d'icone
# pixelisee » se verifie donc sur les assets, et `verifie-assets-atelier.py`
# en garde les empreintes.
# Fichiers est une application ring 3 (BOUCHAUD_FICHIERS_RING3_V1).
explorateur = (ROOT / "userland/apps/fichiers/src/vue.rs").read_text(encoding="utf-8")
for genre in ("dossier", "fichier", "texte", "image", "code", "archive", "executable"):
    for taille in ("20", "48"):
        if not (ROOT / f"src/assets/atelier/fichiers/{genre}-{taille}.png").is_file():
            erreurs.append(f"assets: icone de fichier {genre}-{taille} absente")
    if f'type_fichier!("{genre}")' not in explorateur:
        erreurs.append(f"fichiers/vue.rs: icone de fichier {genre} non embarquee")
if "TYPES_FICHIERS" not in explorateur or "self.t.image(&types[" not in explorateur:
    erreurs.append("fichiers/vue.rs: icones fichier/dossier qui ne sont plus des assets rendus")

creation = (ROOT / "src/kernel/process/thread/creation.rs").read_text(encoding="utf-8")
if "adresse de retour fictive" not in creation or "(task.ctx.rsp + 8 * 8) & 0xF" not in creation:
    erreurs.append("creation.rs: pile initiale sans alignement ABI SysV")

exceptions = (ROOT / "src/arch/x86_64/idt/exceptions.rs").read_text(encoding="utf-8")
if exceptions.count("entre_exception") < 5 or "sort_exception_resolue" not in exceptions:
    erreurs.append("exceptions.rs: premiere exception non memorisee")

# BOUCHAUD_ECRAN_AU_LIEU_DU_LOGO_V1
#
# Cette garde EXIGEAIT un logo lisse, dans les deux etages. Elle protegeait
# contre un « B » pixelise, et elle a tenu -- mais l'invariant a change : un
# logo, si beau soit-il, reste FIGE pendant tout l'amorcage, et devant un ecran
# fige on ne sait ni si la machine travaille, ni ou elle est lente. C'est
# exactement ce que l'utilisateur a rapporte deux fois.
#
# Ce qui est exige maintenant est l'inverse, et il faut le verifier des DEUX
# cotes : le prechargeur UEFI peint le premier ecran, le noyau prend la suite,
# et laisser un logo dans l'un des deux suffit a le remettre a l'ecran.
gop = (ROOT / "src/platform/pc/reference_gop.rs").read_text(encoding="utf-8")
preboot = (ROOT / "tools/reference/uefi-preboot-probe/src/main.rs").read_text(encoding="utf-8")
for relatif, source in (("reference_gop.rs", gop), ("uefi-preboot-probe", preboot)):
    if "logo_alpha" in source or "draw_boot_logo" in source or "logo_lisse" in source:
        erreurs.append(
            f"{relatif}: le logo fige est revenu. Un ecran immobile ne dit ni "
            "que la machine travaille ni ou elle est lente ; l'ecran de "
            "demarrage (titre, barre, ligne d'etat) le remplace."
        )

# BOUCHAUD_AUCUNE_POLICE_BITMAP_AU_PREBOOT_V1
#
# Cette garde a exige successivement deux choses opposees, et les deux
# etaient mauvaises : d'abord un logo lisse, puis un ecran de progression
# dessine avec une police BITMAP 8x8 -- la seule rendable avant
# ExitBootServices, faute de rasteriseur TrueType.
#
# Verdict de l'utilisateur, sans appel : « des caracteres de polices en
# pixels [...] non ca c'est non ». Et il a raison au-dela de l'esthetique :
# le noyau a un atlas TrueType pre-rasterise, son ecran de demarrage est
# deja beau, et le faire preceder d'une version pixelisee du MEME ecran
# n'ajoute rien tout en abimant ce qu'on voit en premier.
#
# Ce qui est exige maintenant : le prechargeur ne dessine AUCUN texte. Le
# premier texte de la machine est celui du noyau, dans sa vraie police.
for jeton, pourquoi in (
    ("const POLICE", "une table de police bitmap"),
    ("fn glyphe(", "un rendu de glyphe"),
    ("fn texte(", "un rendu de texte"),
    ("BltRegion", "un transfert de tampon, dont un rendu de texte a besoin"),
):
    if jeton in preboot:
        erreurs.append(
            f"uefi-preboot-probe: {pourquoi} est revenu. Avant "
            "ExitBootServices il n'y a pas de rasteriseur TrueType : tout "
            "texte dessine ici sera pixelise, et precedera le bel ecran du "
            "noyau au lieu de l'annoncer."
        )

# La palette doit rester celle du noyau : un ecart de teinte au passage de
# relais se verrait comme un clignotement au milieu de l'amorcage.
faute = (ROOT / "src/platform/pc/ecran_faute.rs").read_text(encoding="utf-8")
decor = (ROOT / "src/platform/pc/decor.rs").read_text(encoding="utf-8")
if "0D1117" not in decor.replace("_", "") or "FOND_DEMARRAGE" not in faute:
    erreurs.append("decor.rs: la teinte de fond a change")
# L'arrivee et le depart du bureau reprennent le decor du demarrage, pas une
# copie : memes fonctions pour le degrade, la marque et la jauge.
accueil = (ROOT / "src/gui/accueil.rs").read_text(encoding="utf-8")
for commun in ("fond_a", "place_marque", "place_jauge"):
    if f"pub fn {commun}(" not in decor or commun not in faute or accueil.count(commun) < 2:
        erreurs.append(f"accueil.rs: {commun} n'est plus partage avec l'ecran de demarrage")
if "0x0D, 0x11, 0x17" not in preboot:
    erreurs.append(
        "uefi-preboot-probe: la teinte de fond ne correspond plus a celle du "
        "noyau ; le passage de relais clignoterait au milieu de l'amorcage."
    )

if erreurs:
    raise SystemExit("\n".join(erreurs))
print("rendu professionnel: TrueType, icones AA et checkpoints sans dessin")
