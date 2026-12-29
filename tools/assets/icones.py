#!/usr/bin/env python3
"""Icones d'application « matiere douce » (BOUCHAUD_ICONES_MATIERE_V1).

Dessins originaux du projet, d'apres la planche validee par Arthur. Toutes les
tuiles partagent UNE matiere : meme carre arrondi, meme lumiere venue du haut,
meme ombre courte, une palette de cinq familles (blanc, creme, ardoise, bleu,
ambre ; vert pour le Moniteur). Pas de halo, pas de neon.

    tools/assets/icones.py            ecrit les SVG, les PNG et le manifeste
    tools/assets/icones.py planche F  planche de controle, sans toucher au depot

A 18 px une tuile a son propre trace (`petit`) : moins d'elements, traits plus
epais, aucune ombre interne. Dependances : `resvg-py`, `pillow`.
"""
import hashlib
import io
import json
import math
import sys
from pathlib import Path

RACINE = Path(__file__).resolve().parents[2]
SOURCES = RACINE / "assets/atelier/sources"
SORTIE = RACINE / "src/assets/atelier"
MANIFESTE = RACINE / "src/assets/atelier/MANIFEST.json"
TAILLES = (18, 48, 56, 64, 72, 104)
LICENCE = "icones-bouchaud"

# Degrades verticaux (haut, bas).
TEINTES = {
    "blanc":    ("#fbf9f7", "#ced6e5"),
    "creme":    ("#fdf7ee", "#eaddcc"),
    "ardoise":  ("#474d5a", "#1f242e"),
    "touche":   ("#5d6675", "#434a57"),
    "encre":    ("#525967", "#353b47"),
    "bleu":     ("#5b9fea", "#1b59b4"),
    "bleuvif":  ("#4b95f0", "#1f62d0"),
    "bleuclair": ("#8fd2ff", "#3f8fe6"),
    "bleunuit": ("#2f568f", "#14294f"),
    "marine":   ("#2a64b0", "#12376f"),
    "ambre":    ("#ffc24a", "#e8930f"),
    "foret":    ("#2c5f66", "#0f3b44"),
    "vert":     ("#62c79a", "#117063"),
    "papier":   ("#ffffff", "#dfe5ef"),
}


def defs(petit):
    d = "".join(f'<linearGradient id="{n}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{a}"/>'
                f'<stop offset="1" stop-color="{b}"/></linearGradient>' for n, (a, b) in TEINTES.items())
    x, y, c, r = cadre(petit)
    return f"""<defs>{d}
    <linearGradient id="arete" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#fff" stop-opacity=".75"/><stop offset=".3" stop-color="#fff" stop-opacity=".12"/>
      <stop offset=".75" stop-color="#0b1222" stop-opacity=".04"/><stop offset="1" stop-color="#0b1222" stop-opacity=".30"/>
    </linearGradient>
    <filter id="portee" x="-20%" y="-20%" width="140%" height="150%"><feGaussianBlur stdDeviation="4"/></filter>
    <filter id="relief" x="-30%" y="-30%" width="160%" height="170%">
      <feDropShadow dx="0" dy="4" stdDeviation="4" flood-color="#0b1222" flood-opacity=".30"/></filter>
    <clipPath id="tuile"><rect x="{x}" y="{y}" width="{c}" height="{c}" rx="{r}"/></clipPath></defs>"""


def cadre(petit):
    return (6, 6, 244, 60) if petit else (12, 8, 232, 58)


def tuile(matiere, contenu, petit, devant="", arete=.5):
    x, y, c, r = cadre(petit)
    boite = f'x="{x}" y="{y}" width="{c}" height="{c}" rx="{r}"'
    ombre = "" if petit else (f'<rect x="{x + 3}" y="{y + 7}" width="{c - 6}" height="{c - 3}" rx="{r}" '
                              'fill="#0b1222" opacity=".34" filter="url(#portee)"/>')
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
  <!-- Bouchaud OS, dessin original. Fabrique par tools/assets/icones.py. -->
  {defs(petit)}
  {ombre}<rect {boite} fill="url(#{matiere})"/>
  <g clip-path="url(#tuile)">{contenu}</g>
  <rect x="{x + 1.5}" y="{y + 1.5}" width="{c - 3}" height="{c - 3}" rx="{r - 1.5}" fill="none"
        stroke="url(#arete)" stroke-width="3" opacity="{arete}"/>
  {devant}
</svg>
"""


def pose(contenu, petit):
    """Un element en relief : ombre courte, sauf a 18 px ou elle salirait."""
    return contenu if petit else f'<g filter="url(#relief)">{contenu}</g>'


def bloc(x, y, l, h, r, fond, extra=""):
    return f'<rect x="{x}" y="{y}" width="{l}" height="{h}" rx="{r}" fill="{fond}" {extra}/>'


def trait(d, couleur, ep, extra=""):
    return (f'<path d="{d}" fill="none" stroke="{couleur}" stroke-width="{ep}" '
            f'stroke-linecap="round" stroke-linejoin="round" {extra}/>')


def fichiers(p):
    dos = '<path d="M36 72q0-22 22-22h42q12 0 18 10l6 10h74q22 0 22 22v60H36z" fill="url(#bleu)"/>'
    avant = ('<path d="M36 122q0-20 20-20h144q20 0 20 20v58q0 22-22 22H58q-22 0-22-22z" fill="url(#bleuvif)"/>'
             '<path d="M72 202c50-8 54-72 110-74 18-1 30 2 38 5v47q0 22-22 22z" fill="#0d3f8e" opacity=".42"/>')
    feuille = "" if p else bloc(58, 86, 140, 40, 12, "url(#papier)")
    lisere = trait("M37.500 121q1-17.500 18.500-17.500h144q17.500 0 18.500 17.500", "#bfe0ff", 2.5, 'opacity=".55"')
    return tuile("blanc", pose(dos, p) + feuille + pose(avant, p) + ("" if p else lisere), p)


def terminal(p):
    pli = ('<path d="M100 250c46-6 50-54 92-60 34-5 44-26 54-48v110z" fill="#59606d" opacity=".55"/>'
           + trait("M100 250c46-6 50-54 92-60 34-5 44-26 54-48", "#aab2c0", 1.8, 'opacity=".35"'))
    e = 26 if p else 18
    signe = trait("M70 84l42 40-42 40", "#f6f7fa", e) + trait("M134 164h48", "#f6f7fa", e)
    return tuile("ardoise", ("" if p else pli) + pose(signe, p), p, arete=.4)


# La coquille de Nautile, du coeur vers l'ouverture.
NACRE = ("#27b3b8", "#4a9fe0", "#7b86ee", "#a873e6", "#d366c4", "#f0669a", "#fb7a74", "#ff9a5c")


def coquille(cx, cy, cote, chambres, jeu=.05, tours=1.8, croissance=2.6, finesse=8):
    """Une spirale logarithmique coupee en chambres : [(trace SVG, couleur)].

    Centree en (cx, cy), `cote` : sa plus grande dimension. `jeu` : l'espace
    entre deux chambres ; `finesse` : segments par cloison. Sert a l'icone et a tools/ladybird/start.html."""
    b, fin = math.log(croissance) / math.tau, math.tau * tours
    r = lambda t: math.exp(b * (t - fin))
    # Une chambre s'appuie sur le tour precedent ; au coeur, sur le centre.
    bas = lambda t: max(0.0, r(t - math.tau) * (1 + .9 * jeu)) if t > math.tau * .95 else r(t) * .06
    debut, contours = -math.tau * .04, []
    # Des chambres qui grandissent avec la coquille, donc d'angle constant.
    pas = (fin - debut) / chambres
    for i in range(chambres):
        a, z = debut + i * pas, debut + (i + 1) * pas - jeu
        n = finesse * 3 // 2
        def cloison(t, creux):
            return [(t - creux * math.sin(math.pi * k / finesse), bas(t) + (r(t) - bas(t)) * k / finesse) for k in range(finesse + 1)]
        cote_a = cloison(a, .24 * pas)
        # L'ouverture est bombee ; les autres cloisons se creusent vers le coeur.
        cote_z = cloison(z, -.22 * pas if i == chambres - 1 else .24 * pas)
        dehors = [(a + (z - a) * k / n, r(a + (z - a) * k / n)) for k in range(1, n)]
        dedans = [(z + (a - z) * k / n, bas(z + (a - z) * k / n)) for k in range(1, n)]
        contours.append([(d * math.cos(t - fin + 4.03), d * math.sin(t - fin + 4.03)) for t, d in cote_a + dehors + cote_z[::-1] + dedans])
    xs, ys = [x for c in contours for x, _ in c], [y for c in contours for _, y in c]
    e = cote / max(max(xs) - min(xs), max(ys) - min(ys))
    mx, my = (max(xs) + min(xs)) / 2, (max(ys) + min(ys)) / 2
    sorties = []
    for i, contour in enumerate(contours):
        u = i / max(1, chambres - 1) * (len(NACRE) - 1)
        k = min(int(u), len(NACRE) - 2)
        teinte = [round(int(NACRE[k][c:c + 2], 16) * (1 - u + k) + int(NACRE[k + 1][c:c + 2], 16) * (u - k)) for c in (1, 3, 5)]
        sorties.append(("M" + "L".join(f"{cx + (x - mx) * e:.1f} {cy + (y - my) * e:.1f}" for x, y in contour) + "z",
                        "#%02x%02x%02x" % tuple(teinte)))
    return sorties


def navigateur(p):
    formes = coquille(128, 128, 196, 7, .12, 1.4) if p else coquille(128, 124, 178, 13, .075)
    dessin = "".join(f'<path d="{d}" fill="{c}"/>' for d, c in formes)
    return tuile("blanc", pose(dessin, p), p)


def notes(p):
    x, y, c, r = cadre(p)
    b = y + c
    coin = (f'<path d="M158 {b + 4}L{x + c + 4} 144v{b - 140}z" fill="url(#ambre)"/>')
    pli = (f'<path d="M156 {b + 2}C184 226 176 196 190 184c16-10 40-8 {x + c - 189}-44-4 46-42 88-89 {b - 138}z" '
           'fill="#ffd987"/>')
    g = "#aba297"
    e = 20 if p else 12
    lignes = (trait("M98 74h96", g, e) + trait("M98 116h96", g, e) + ("" if p else trait("M98 158h64", g, e)))
    anneaux = ""
    for yy in ((74, 128, 182) if p else (72, 122, 172)):
        if not p:
            anneaux += f'<circle cx="58" cy="{yy}" r="11" fill="#2b303a"/>'
        anneaux += trait(f"M{12 if p else 8} {yy}h{40 if p else 46}", "url(#ambreplat)", 18 if p else 13)
    # Un trait horizontal n'a pas de hauteur : le degrade se donne en absolu.
    plat = ('<defs><linearGradient id="ambreplat" gradientUnits="userSpaceOnUse" x1="0" y1="60" x2="0" y2="190">'
            '<stop offset="0" stop-color="#fbb63a"/><stop offset="1" stop-color="#eb9c1c"/></linearGradient></defs>')
    return tuile("creme", ("" if p else coin + pose(pli, p)) + lignes, p, plat + anneaux)


def calculatrice(p):
    t, s = "", ""
    cote, ecart, dx, dy = (88, 14, 33, 33) if p else (74, 14, 47, 43)
    for i in range(4):
        x, y = dx + (i % 2) * (cote + ecart), dy + (i // 2) * (cote + ecart)
        t += bloc(x, y, cote, cote, 22, "url(#ambre)" if i == 3 else "url(#touche)")
        cx, cy, e, k = x + cote / 2, y + cote / 2, 15 if p else 9, 22 if p else 17
        d = [f"M{cx - k} {cy}h{2 * k}M{cx} {cy - k}v{2 * k}", f"M{cx - k} {cy}h{2 * k}",
             f"M{cx - k * .75} {cy - k * .75}l{k * 1.5} {k * 1.5}m0-{k * 1.5}l-{k * 1.5} {k * 1.5}",
             f"M{cx - k} {cy - k * .5}h{2 * k}M{cx - k} {cy + k * .5}h{2 * k}"][i]
        s += trait(d, "#f8f9fb", e)
    return tuile("ardoise", pose(t, p) + s, p, arete=.4)


def roue(cx, cy, dents, ext, inte, trou):
    pts = []
    for i in range(dents):
        a = 2 * math.pi * i / dents - math.pi / 2
        for rr, da in ((inte, -.27), (ext, -.17), (ext, .17), (inte, .27)):
            pts.append(f"{cx + rr * math.cos(a + da):.1f} {cy + rr * math.sin(a + da):.1f}")
    return (f'<path fill-rule="evenodd" d="M{"L".join(pts)}z M{cx + trou} {cy}a{trou} {trou} 0 1 0 -{2 * trou} 0'
            f'a{trou} {trou} 0 1 0 {2 * trou} 0z" fill="url(#encre)" stroke="url(#encre)" stroke-width="8" '
            'stroke-linejoin="round"/>')


def reglages(p):
    r = roue(128, 128, 8, 92, 70, 36) if p else roue(128, 124, 8, 82, 61, 37)
    return tuile("blanc", pose(r, p), p)


def vague_vive(p):
    return ('<path d="M52 252c48-12 52-66 88-78 24-8 28 14 48-4 20-19 20-58 58-38v124z" fill="url(#bleuvif)"/>'
            + trait("M52 252c48-12 52-66 88-78 24-8 28 14 48-4 20-19 20-58 58-38", "#8cc3ff", 2.5, 'opacity=".7"'))


def taches(p):
    s = ""
    rangs = ((62, 200, "#eef4ff", "#86bbf2"), (106, 176, "#a6d1fb", "#6fa6e6"), (150, 142, "#8cc1f7", "#4c7fc6"))
    for y, fin, case, ligne in (rangs[:2] if p else rangs):
        if p:
            y = 70 + (y - 62) * 1.25
        s += bloc(48, y - 14, 28, 28, 8, case) + trait(f"M98 {y}H{fin}", ligne, 22 if p else 14)
    return tuile("bleunuit", pose(vague_vive(p), p) + s, p, arete=.4)


def moniteur(p):
    grille = "" if p else trait("M70 0v256M128 0v256M186 0v256M0 56h256M0 104h256M0 152h256M0 200h256",
                                "#7fd0c0", 1.6, 'opacity=".26"')
    c = "M0 170C44 172 44 130 74 130S104 154 122 148C150 136 152 66 184 66S214 116 256 122"
    courbe = f'<path d="{c}V256H0z" fill="url(#vert)"/>' + trait(c, "#a2ecc6", 12 if p else 3.5, 'opacity=".85"')
    return tuile("foret", (pose(courbe, p) + grille), p, arete=.4)


def journal(p):
    # Une chronologie : le fil, ses reperes, le dernier evenement en ambre.
    e = 20 if p else 13
    rangs = ((76, 190), (128, 166), (180, 182)) if p else ((72, 192), (124, 166), (176, 184))
    s = trait(f"M76 {rangs[0][0]}V{rangs[2][0]}", "#aab3c2", 12 if p else 7)
    for i, (y, fin) in enumerate(rangs):
        s += trait(f"M112 {y}H{fin}", "#59616f" if i == 0 else "#a3acbb", e)
    pts = "".join(f'<circle cx="76" cy="{y}" r="{22 if p else 16}" fill="url(#{"ambre" if i == 0 else "encre"})"/>'
                  for i, (y, _) in enumerate(rangs))
    return tuile("blanc", s + pose(pts, p), p)


def edition(p):
    page = bloc(54, 46, 124, 158, 20, "url(#papier)")
    g = "#a9b4c6"
    lignes = "" if p else trait("M78 80h76M78 108h76M78 136h44", g, 10)
    crayon = ('<g transform="rotate(45 160 142)"><path d="M144 66q0-10 10-10h12q10 0 10 10v104l-16 30-16-30z" '
              'fill="url(#ambre)"/><path d="M144 170h32l-16 30z" fill="#f7e3c4"/>'
              '<path d="M153.500 188h13l-6.500 12z" fill="#2b303a"/><path d="M144 66q0-10 10-10h12q10 0 10 10v14h-32z" '
              'fill="#f4f6fa"/></g>')
    if p:
        crayon = f'<g transform="translate(-42 -34) scale(1.28)">{crayon}</g>'
    return tuile("marine", pose(page, p) + lignes + pose(crayon, p), p, arete=.4)


def insights(p):
    # Trois mesures qui montent, la plus recente en ambre.
    b = ((54, 138, "bleuclair"), (108, 100, "bleuvif"), (162, 60, "ambre"))
    s = "".join(bloc(x - (4 if p else 0), y, 48 if p else 40, 202 - y, 13, f"url(#{f})") for x, y, f in b)
    return tuile("creme", pose(s, p), p)


def reseau(p):
    # Les couches du reseau, empilees ; celle du dessus en ambre.
    lignes = ((150, "marine"), (104, "bleuvif"), (58, "ambre")) if p else (
        (166, "marine"), (130, "bleuvif"), (94, "bleuclair"), (58, "ambre"))
    ep = 38 if p else 28
    s = "".join(bloc(50, y, 156, ep, 12, f"url(#{f})") for y, f in lignes)
    return tuile("blanc", pose(s, p), p)


def logiciels(p):
    # Un colis : couvercle, corps, ruban ambre.
    corps = '<path d="M52 108h152v70q0 22-22 22H74q-22 0-22-22z" fill="url(#bleuvif)"/>'
    haut = bloc(42, 66, 172, 50, 16, "url(#bleu)")
    ruban = bloc(112, 66, 32, 50, 0, "url(#ambre)") + '<path d="M112 116h32v38l-16-11-16 11z" fill="#e8930f"/>'
    return tuile("blanc", pose(corps, p) + pose(haut, p) + ruban, p)


def lanceur(p):
    s = ""
    n, cote, pas, d = (2, 78, 92, 43) if p else (3, 44, 58, 48)
    for i in range(n * n):
        x, y = d + (i % n) * pas, d + (i // n) * pas - (0 if p else 4)
        s += bloc(x, y, cote, cote, 22 if p else 14, "url(#ambre)" if i == n * n - 1 else "url(#papier)")
    return tuile("bleu", pose(s, p), p)


def doom(p):
    # Logiciel exterieur : le logo officiel, ni recolore ni ombre, sur tuile claire.
    texte = (SOURCES / "apps/doom-logo-officiel.svg").read_text(encoding="utf-8")
    trace = texte[texte.index("<g"):texte.rindex("</svg>")]
    largeur = 224 if p else 196
    e = largeur / 1680
    logo = f'<g transform="translate({128 - largeur / 2} {(128 if p else 126) - 869.2 * e / 2:.1f}) scale({e:.5f})">{trace}</g>'
    return tuile("blanc", logo, p)


def corbeille(p):
    e = 20 if p else 15
    c = "#3f4552"
    s = (trait("M62 78h132", c, e) + trait("M106 72V62q0-10 10-10h24q10 0 10 10v10", c, 11)
         + trait("M88 110l7 82M128 110v82M168 110l-7 82", c, e))
    return tuile("creme", pose(s, p), p)


def image(p):
    s = ('<circle cx="180" cy="66" r="25" fill="url(#ambre)"/>'
         + pose('<path d="M-20 214L84 100q18-18 36 0l110 120z" fill="url(#bleuvif)"/>', p)
         + pose('<path d="M110 220l62-72q14-14 28 0l66 70z" fill="url(#marine)"/>', p)
         + pose('<path d="M0 186c34-24 66-26 104-4 46 26 88 34 152 6v70H0z" fill="url(#bleuvif)"/>', p)
         + trait("M0 186c34-24 66-26 104-4 46 26 88 34 152 6", "#a6d3ff", 2.5, 'opacity=".6"'))
    return tuile("blanc", s, p)


def fonds(p):
    # Un paysage encadre, au soleil couchant.
    cadre = '<clipPath id="toile"><rect x="38" y="54" width="180" height="140" rx="18"/></clipPath>'
    s = (cadre + pose(bloc(26, 42, 204, 164, 28, "url(#papier)"), p) + '<g clip-path="url(#toile)">'
         + bloc(38, 54, 180, 140, 0, "url(#bleuclair)") + '<circle cx="166" cy="98" r="24" fill="url(#ambre)"/>'
         + '<path d="M20 200l66-84q12-14 24 0l70 84z" fill="url(#bleuvif)"/>'
         + '<path d="M96 200l54-60q12-12 24 0l60 66z" fill="url(#marine)"/></g>')
    return tuile("bleunuit", s, p, arete=.4)


def permissions(p):
    # Un bouclier, coche en ambre : la personne a decide.
    bouclier = '<path d="M128 40l76 26v58c0 48-32 78-76 96-44-18-76-48-76-96V66z" fill="url(#bleuvif)"/>'
    moitie = '<path d="M128 40l76 26v58c0 48-32 78-76 96z" fill="url(#marine)" opacity=".55"/>'
    return tuile("creme", pose(bouclier, p) + moitie + trait("M92 126l27 27 48-54", "#ffc24a", 26 if p else 19), p)


def assistant(p):
    # Une bulle de dialogue et une etincelle : on lui parle, il repond d'ici.
    bulle = '<path d="M66 58h124q30 0 30 30v64q0 30-30 30h-66l-42 34v-34H66q-30 0-30-30V88q0-30 30-30z" fill="url(#papier)"/>'
    etoile = '<path d="M128 72q8 40 48 48-40 8-48 48-8-40-48-48 40-8 48-48z" fill="url(#bleuvif)"/>'
    eclat = '<path d="M182 74q3 15 18 18-15 3-18 18-3-15-18-18 15-3 18-18z" fill="url(#ambre)"/>'
    return tuile("bleunuit", pose(bulle, p) + etoile + ("" if p else eclat), p, arete=.4)


def energie(p):
    # Un eclair d'ambre : ce que la machine consomme.
    eclair = '<path d="M146 38L70 140q-6 10 6 10h42l-14 66q-1 10 7 3l78-104q6-10-6-10h-42l14-64q1-10-9-3z" fill="url(#ambre)"/>'
    return tuile("foret", pose(eclair, p), p, arete=.4)


def stockage(p):
    # Un disque entame : la part occupee en bleu, le quartier d'ambre qui pese.
    s = ('<circle cx="128" cy="126" r="78" fill="url(#papier)"/>'
         '<path d="M128 126V48a78 78 0 1 1-67.550 117z" fill="url(#bleuvif)"/>'
         '<path d="M128 126L60.450 165A78 78 0 0 1 60.450 87z" fill="url(#ambre)"/>')
    trou = f'<circle cx="128" cy="126" r="{26 if p else 30}" fill="#fbf4ea"/>'
    return tuile("creme", pose(s, p) + trou, p)


def connexions(p):
    # La machine au centre, ses correspondants autour ; un seul parle, en ambre.
    e = 14 if p else 9
    pts = ((66, 74, "bleuclair"), (196, 82, "ambre"), (176, 190, "bleuclair"), (60, 172, "bleuclair"))
    s = "".join(trait(f"M128 128L{x} {y}", "#7fa8e6", e) for x, y, _ in pts)
    s += pose("".join(f'<circle cx="{x}" cy="{y}" r="{26 if p else 21}" fill="url(#{f})"/>' for x, y, f in pts), p)
    return tuile("bleunuit", s + pose(f'<circle cx="128" cy="128" r="{40 if p else 35}" fill="url(#papier)"/>', p), p, arete=.4)


def personnalisation(p):
    # Trois reglages poses a trois hauteurs : chacun met son bureau a sa main.
    e = 20 if p else 15
    s = ""
    for x, y, c in ((72, 160, "bleuvif"), (128, 88, "ambre"), (184, 140, "vert")):
        s += trait(f"M{x} 62V194", "#b9c2d3", e)
        s += pose(f'<circle cx="{x}" cy="{y}" r="{29 if p else 25}" fill="url(#{c})"/>', p)
    return tuile("creme", s, p)


APPS = {f.__name__: f for f in (navigateur, calculatrice, terminal, fichiers, edition, notes, insights,
                                moniteur, journal, taches, doom, lanceur, logiciels, reseau, fonds, permissions, assistant,
                                energie, stockage, connexions, personnalisation)}
APPS["services"] = reglages
# Types de fichiers qui partagent la matiere des tuiles (20 et 48 px).
FICHIERS = {"corbeille": corbeille, "image": image}


def rend(svg, cote):
    import resvg_py
    from PIL import Image
    im = Image.open(io.BytesIO(bytes(resvg_py.svg_to_bytes(svg_string=svg, width=cote, height=cote)))).convert("RGBA")
    assert im.size == (cote, cote), im.size
    return im


def fabrique(manifeste):
    manifeste["licences"][LICENCE] = {"licence": "projet Bouchaud OS",
                                      "source": "tools/assets/icones.py (dessins vectoriels originaux)"}
    for dossier, dessins, tailles in (("apps", APPS, TAILLES), ("fichiers", FICHIERS, (20, 48))):
        for nom, dessin in dessins.items():
            (SOURCES / dossier / f"{nom}.svg").write_text(dessin(False), encoding="utf-8")
            for cote in tailles:
                tampon = io.BytesIO()
                rend(dessin(cote < 32), cote).save(tampon, format="PNG", optimize=True)
                octets = tampon.getvalue()
                chemin = SORTIE / dossier / f"{nom}-{cote}.png"
                chemin.write_bytes(octets)
                manifeste["fichiers"][chemin.relative_to(RACINE).as_posix()] = {
                    "sha256": hashlib.sha256(octets).hexdigest(), "octets": len(octets),
                    "largeur": cote, "hauteur": cote, "alpha": True,
                    "licence": "logo-doom" if nom == "doom" else LICENCE}


def planche(sortie):
    from PIL import Image
    im = Image.new("RGBA", (8 * 220, 3 * 330), "#3b3aa8")
    im.paste("#d9d4d2", (0, 330, 8 * 220, 660))
    for i, dessin in enumerate([*APPS.values(), *FICHIERS.values()]):
        x, y = (i % 8) * 220, (i // 8) * 330
        for cote, dx, dy in ((200, 10, 10), (64, 10, 220), (48, 90, 228), (18, 160, 244)):
            t = rend(dessin(cote < 32), cote)
            im.alpha_composite(t, (x + dx, y + dy))
    im.save(sortie)


def main():
    if sys.argv[1:2] == ["planche"]:
        planche(sys.argv[2])
        return 0
    m = json.loads(MANIFESTE.read_text(encoding="utf-8"))
    fabrique(m)
    MANIFESTE.write_text(json.dumps(m, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"ICONES_FABRIQUEES {len(APPS)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
