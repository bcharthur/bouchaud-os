/*
 * COMPOSANTS.H -- les elements d'interface d'Atelier pour les applications
 * ring 3 (BOUCHAUD_ATELIER_COMPOSANTS_V1).
 *
 * Les memes couleurs que `src/gui/atelier/theme.rs` et les
 * memes formes que `src/gui/atelier/composants.rs` : une application ne choisit
 * ni teinte ni rayon, elle demande un role. Tout est peint anticrenele, sans
 * allocation.
 *
 * Boutons : `at_bouton` retient la place de chaque bouton peint ; l'application
 * passe les mouvements du pointeur a `at_survol`, qui dit s'il faut repeindre.
 */
#ifndef BOUCHAUD_ATELIER_COMPOSANTS_H
#define BOUCHAUD_ATELIER_COMPOSANTS_H

#include "atelier.h"

/* L'apparence du bureau, relue a chaque dessin (`at_debut`) : les couleurs que le
 * noyau publie (`reglages::publie`), ou a defaut celles-ci. */
#define AT__COULEURS 15
struct at_palette { uint32_t encre, douce, tenue, contenu, lateral, champ, carte, voile, accent, danger, succes, alerte, violet, cyan, sur_accent,
    corail, surligne; /* pas publiees : celles-ci, toujours */ };
static struct at_palette at__palettes[2] = {
    { 0xf5f5f7, 0xb4b4ba, 0x7c7c82, 0x1e1e1f, 0x28282a, 0x39393c, 0x2a2a2c, 0xffffff,
      0x8c7bff, 0xf2555a, 0x30d158, 0xffb340, 0xbf5af2, 0x64d2ff, 0x101014, 0xf08a5d, 0x264f78 },
    { 0x1d1d1f, 0x55555a, 0x8e8e93, 0xffffff, 0xf2f2f5, 0xffffff, 0xf7f7f9, 0x000000,
      0x7a5af0, 0xe5484d, 0x248a3d, 0xb25000, 0x8944ab, 0x0071a4, 0xffffff, 0xc2491d, 0xadd6ff },
};
static int at__claire;
#define AT_(c)         (at__palettes[at__claire].c)
#define AT_ENCRE       AT_(encre)
#define AT_DOUCE       AT_(douce)
#define AT_TENUE       AT_(tenue)
#define AT_CONTENU     AT_(contenu)
#define AT_LATERAL     AT_(lateral)
#define AT_CHAMP       AT_(champ)
#define AT_CARTE       AT_(carte)
/* Ce qu'on pose a faible opacite : traits, survol, alternance. */
#define AT_VOILE       AT_(voile)
#define AT_ACCENT      AT_(accent)
/* Ce qu'on pose sur l'accent. */
#define AT_SUR_ACCENT  AT_(sur_accent)
#define AT_DANGER      AT_(danger)
#define AT_SUCCES      AT_(succes)
#define AT_ALERTE      AT_(alerte)
#define AT_VIOLET      AT_(violet)
#define AT_CYAN        AT_(cyan)
#define AT_CORAIL      AT_(corail)
/* Fond d'un texte selectionne. */
#define AT_SURLIGNE    AT_(surligne)
/* La poignee d'un curseur ou d'un interrupteur, et son trait. */
#define AT_POIGNEE     0xffffff
#define AT_POIGNEE_TRAIT 0x000000
/* Les couleurs que la personne peut prendre pour accent. */
static const uint32_t at_accents[] __attribute__((unused)) = {
    0x4b95f0, 0x7a5af0, 0xd457c8, 0xf0566a, 0xf0883e, 0xe0b020, 0x3cba6c, 0x25b5b5,
};
/* La palette d'une apparence, meme si ce n'est pas celle en cours. */
#define AT_DE(sombre)  (&at__palettes[!(sombre)])

#define AT_RAYON       7
#define AT_RAYON_CARTE 11

struct at_toile { uint32_t *px; uint32_t pas; int l, h; };

enum at_style { AT_NORMAL, AT_PRINCIPAL, AT_DESTRUCTIF, AT_INACTIF };

static inline uint32_t *at__ligne(const struct at_toile *t, int y)
{ return (uint32_t *)((uint8_t *)t->px + (size_t)y * t->pas); }

static inline void at__point(const struct at_toile *t, int x, int y, uint32_t rgb, uint32_t a)
{
    if (x < 0 || y < 0 || x >= t->l || y >= t->h || !a) return;
    uint32_t *p = at__ligne(t, y) + x;
    *p = a >= 255 ? rgb : atelier_melange(*p, rgb, a);
}

static inline uint32_t at__racine(uint32_t n)
{
    uint32_t r = 0, b = 1u << 30;
    while (b > n) b >>= 2;
    for (; b; b >>= 2) { if (n >= r + b) { n -= r + b; r = (r >> 1) + b; } else r >>= 1; }
    return r;
}

/* Couverture (0..255) du pixel (i, j) d'un rectangle arrondi de l x h. */
static inline uint32_t at__couverture(int i, int j, int l, int h, int r)
{
    if (i < 0 || j < 0 || i >= l || j >= h) return 0;
    int dx = i < r ? 2 * (r - i) - 1 : i >= l - r ? 2 * (i - (l - r)) + 1 : 0;
    int dy = j < r ? 2 * (r - j) - 1 : j >= h - r ? 2 * (j - (h - r)) + 1 : 0;
    if (!dx || !dy) return 255;
    /* Distance au centre du coin, en 1/256 de pixel. */
    int d = (int)at__racine((uint32_t)(dx * dx + dy * dy) << 14);
    int c = r * 256 + 128 - d;
    return c <= 0 ? 0 : c >= 256 ? 255 : (uint32_t)c;
}

/* Rectangle arrondi plein, a l'opacite `a`. */
static inline void at_pave(const struct at_toile *t, int x, int y, int l, int h, int r, uint32_t rgb, uint32_t a)
{
    if (l <= 0 || h <= 0) return;
    if (r > l / 2) r = l / 2;
    if (r > h / 2) r = h / 2;
    for (int j = y < 0 ? -y : 0; j < h && y + j < t->h; j++)
        for (int i = x < 0 ? -x : 0; i < l && x + i < t->l; i++)
            at__point(t, x + i, y + j, rgb, at__couverture(i, j, l, h, r) * a / 255);
}

/* Contour d'un pixel. */
static inline void at_contour(const struct at_toile *t, int x, int y, int l, int h, int r, uint32_t rgb, uint32_t a)
{
    if (l < 3 || h < 3) return;
    if (r > l / 2) r = l / 2;
    if (r > h / 2) r = h / 2;
    for (int j = 0; j < h; j++) {
        int coin = j < r + 1 || j >= h - r - 1;
        for (int i = 0; i < l; i++) {
            if (!coin && i == 1) i = l - 1;
            uint32_t c = at__couverture(i, j, l, h, r), d = at__couverture(i - 1, j - 1, l - 2, h - 2, r > 0 ? r - 1 : 0);
            if (c > d) at__point(t, x + i, y + j, rgb, (c - d) * a / 255);
        }
    }
}

static inline void at_bande(const struct at_toile *t, int x, int y, int l, int h, uint32_t rgb)
{ at_pave(t, x, y, l, h, 0, rgb, 255); }

static inline void at_ecrit(const struct at_toile *t, const struct atelier_police *p, int x, int y,
                            const char *s, uint32_t rgb, int gras, int x_max)
{ atelier_texte_n(p, t->px, t->pas, (uint32_t)t->l, (uint32_t)t->h, x, y, s, strlen(s), rgb, gras, x_max); }

/* Le meme, termine par « … » s'il depasse `x_max`. */
static inline void at_ecrit_court(const struct at_toile *t, const struct atelier_police *p, int x, int y,
                                  const char *s, uint32_t rgb, int gras, int x_max)
{
    if (x + atelier_largeur(p, s) <= x_max) { at_ecrit(t, p, x, y, s, rgb, gras, x_max); return; }
    int fin = x_max - atelier_largeur(p, "...");
    int x2 = atelier_texte_n(p, t->px, t->pas, (uint32_t)t->l, (uint32_t)t->h, x, y, s, strlen(s), rgb, gras, fin);
    at_ecrit(t, p, x2, y, "...", rgb, gras, x_max);
}

/* Barre d'outils en haut (`en_bas` = 0) ou barre d'etat en bas. */
static inline void at_barre(const struct at_toile *t, int y, int h, int en_bas)
{
    at_bande(t, 0, y, t->l, h, AT_LATERAL);
    at_bande(t, 0, en_bas ? y : y + h - 1, t->l, 1, AT_LATERAL);
    at_pave(t, 0, en_bas ? y : y + h - 1, t->l, 1, 0, AT_VOILE, 28);
}

static inline void at_carte(const struct at_toile *t, int x, int y, int l, int h)
{
    at_pave(t, x, y, l, h, AT_RAYON_CARTE, AT_CARTE, 255);
    at_contour(t, x, y, l, h, AT_RAYON_CARTE, AT_VOILE, 20);
}

/* Assombrit toute la fenetre derriere une question : le reste n'est plus
 * cliquable. */
static inline void at_estompe(const struct at_toile *t)
{ at_pave(t, 0, 0, t->l, t->h, 0, 0x000000, 115); }

/* Ligne choisie d'une liste. */
static inline void at_choisie(const struct at_toile *t, int x, int y, int l, int h)
{ at_pave(t, x, y, l, h, 6, AT_ACCENT, at__claire ? 70 : 200); }

/* Champ de saisie ; `actif` : il recoit le clavier. */
static inline void at_champ(const struct at_toile *t, int x, int y, int l, int h, int actif)
{
    at_pave(t, x, y, l, h, AT_RAYON, AT_CHAMP, 255);
    if (actif) {
        at_contour(t, x - 2, y - 2, l + 4, h + 4, AT_RAYON + 2, AT_ACCENT, 70);
        at_contour(t, x - 1, y - 1, l + 2, h + 2, AT_RAYON + 1, AT_ACCENT, 150);
    } else at_contour(t, x, y, l, h, AT_RAYON, AT_VOILE, 26);
}

/* Jauge en gelule, `pm` / 1000 ; negatif : rien de connu. */
static inline void at_jauge(const struct at_toile *t, int x, int y, int l, int h, int pm, uint32_t rgb)
{
    at_pave(t, x, y, l, h, h / 2, AT_VOILE, 28);
    if (pm > 1000) pm = 1000;
    int plein = pm > 0 ? (int)((int64_t)l * pm / 1000) : 0;
    if (pm > 0 && plein < h) plein = h;
    at_pave(t, x, y, plein, h, h / 2, rgb, 255);
}

/* --- boutons ----------------------------------------------------------------- */

struct at_place { int x, y, l, h; };
static struct at_place at__boutons[48];
static int at__nombre, at__dessus = -1, at__sx = -1, at__sy = -1;

/* Au debut de chaque dessin. */
static inline void at_debut(void)
{
    char t[160];
    int fd = open("/proc/bouchaud/apparence", O_RDONLY | O_CLOEXEC);
    if (fd >= 0) {
        int n = (int)read(fd, t, sizeof t);
        close(fd);
        if (n > 0) at__claire = t[0] == 'c';
        /* "claire\n", puis quinze "rrggbb\n" ; sinon les valeurs d'origine. */
        if (n == 7 + 7 * AT__COULEURS) {
            uint32_t lues[AT__COULEURS];
            int bon = 1;
            for (int i = 0; i < AT__COULEURS; i++) {
                lues[i] = 0;
                for (int j = 0; j < 6; j++) {
                    char c = t[7 + 7 * i + j];
                    int v = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
                    if (v < 0) { bon = 0; v = 0; }
                    lues[i] = lues[i] << 4 | (uint32_t)v;
                }
            }
            if (bon) memcpy(&at__palettes[at__claire], lues, sizeof lues);
        }
    }
    at__nombre = 0; at__dessus = -1;
}

static inline int at__contient(const struct at_place *b, int x, int y)
{ return x >= b->x && y >= b->y && x < b->x + b->l && y < b->y + b->h; }

/* Le pointeur a bouge : vrai si un bouton gagne ou perd le survol. */
static inline int at_survol(int x, int y)
{
    int n = -1;
    at__sx = x; at__sy = y;
    for (int i = 0; i < at__nombre; i++) if (at__contient(&at__boutons[i], x, y)) n = i;
    return n != at__dessus;
}

/* Retient une zone cliquable ; vrai si le pointeur est dessus. */
static inline int at_zone(int x, int y, int l, int h)
{
    struct at_place b = { x, y, l, h };
    int dessus = at__contient(&b, at__sx, at__sy);
    if (at__nombre < (int)(sizeof at__boutons / sizeof *at__boutons)) {
        if (dessus) at__dessus = at__nombre;
        at__boutons[at__nombre++] = b;
    }
    return dessus;
}

static inline void at_bouton(const struct at_toile *t, const struct atelier_police *p, int x, int y, int l, int h,
                             const char *texte, enum at_style style)
{
    int dessus = at_zone(x, y, l, h) && style != AT_INACTIF;
    uint32_t encre = style == AT_NORMAL ? AT_ENCRE : style == AT_INACTIF ? AT_TENUE : AT_SUR_ACCENT;
    if (style == AT_PRINCIPAL) at_pave(t, x, y, l, h, AT_RAYON, AT_ACCENT, 255);
    else if (style == AT_DESTRUCTIF) { at_pave(t, x, y, l, h, AT_RAYON, AT_DANGER, dessus ? 255 : 46); encre = dessus ? AT_SUR_ACCENT : AT_DANGER; }
    else at_pave(t, x, y, l, h, AT_RAYON, AT_VOILE, style == AT_INACTIF ? 12 : 30);
    if (dessus && style != AT_DESTRUCTIF) at_pave(t, x, y, l, h, AT_RAYON, AT_VOILE, 28);
    if (style != AT_INACTIF) at_contour(t, x, y, l, h, AT_RAYON, AT_VOILE, 24);
    int w = atelier_largeur(p, texte), tx = x + (l - w) / 2;
    if (tx < x + 6) tx = x + 6;
    at_ecrit_court(t, p, tx, y + (h - p->px - 3) / 2, texte, encre, 0, x + l - 4);
}

/* Choix exclusif dans une gelule commune : `n` libelles de largeur egale. */
static inline void at_segments(const struct at_toile *t, const struct atelier_police *p, int x, int y, int l, int h,
                               const char *const *textes, int n, int choisi)
{
    at_pave(t, x, y, l, h, AT_RAYON + 1, AT_VOILE, 22);
    for (int i = 0; i < n; i++) {
        int sx = x + l * i / n, sl = x + l * (i + 1) / n - sx;
        int dessus = at_zone(sx, y, sl, h);
        if (i == choisi) { at_pave(t, sx + 2, y + 2, sl - 4, h - 4, AT_RAYON - 1, AT_VOILE, 52); }
        else if (dessus) at_pave(t, sx + 2, y + 2, sl - 4, h - 4, AT_RAYON - 1, AT_VOILE, 16);
        int w = atelier_largeur(p, textes[i]);
        at_ecrit(t, p, sx + (sl - w) / 2, y + (h - p->px - 3) / 2, textes[i], i == choisi ? AT_ENCRE : AT_DOUCE, 0, sx + sl);
    }
}

/* Etat en gelule teintee ; rend sa largeur. */
static inline int at_etat(const struct at_toile *t, const struct atelier_police *p, int x, int y, const char *texte, uint32_t rgb)
{
    int l = atelier_largeur(p, texte) + 18, h = p->px + 8;
    at_pave(t, x, y, l, h, h / 2, rgb, 44);
    at_ecrit(t, p, x + 9, y + 2, texte, rgb, 0, x + l);
    return l;
}

#endif
