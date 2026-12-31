/*
 * PERSONNALISATION-GUI -- tout ce que la personne regle dans son bureau (ring 3).
 *
 * L'application ne garde rien : elle lit les choix en cours dans
 * /proc/bouchaud/personnalisation et demande un changement au bureau par le titre
 * « perso:cle=valeur ». Le bureau verifie, applique aussitot et ecrit le choix
 * dans l'espace durable. L'apercu est donc le bureau lui-meme.
 *
 * Aucun reglage n'est montre s'il ne commande rien.
 *
 * Journal (lu par les bancs) : PERSO_PAGE rang=<n>, puis une ligne par commande
 * dessinee : PERSO_ZONE cle=<cle> valeur=<v> x= y= l= h= (repere de la fenetre).
 */
#include "client_gui.h"

#define N(t) ((int)(sizeof(t) / sizeof *(t)))
#define COLONNE 190
#define MARGE 20

static struct { const char *cle; char v[40]; } choix[] = {
    { "sombre", "1" }, { "animations", "0" }, { "accent", "fond" }, { "verre", "62" }, { "flou", "1" },
    { "ombres", "100" }, { "contour", "1" }, { "coins", "100" }, { "souple", "1" }, { "vitesse", "1" },
    { "loupe", "100" }, { "bond", "1" }, { "processeur", "1" }, { "memoire", "1" }, { "date", "1" },
    { "controle", "1" }, { "calendrier", "1" }, { "machine", "1" }, { "maj", "1" }, { "zoom", "0" }, { "contraste", "0" }, { "veille", "0" }, { "barre", "" },
};

static const char *const pages[] = { "Apparence", "Verre", "Mouvement", "Barre et bureau", "Accessibilité", "Applications", "Veille" };
#define BARRE_MAX 12 /* `personnalisation::Barre::MAX` */
static struct { int kind; char nom[32]; } apps[40];
static int n_apps;

/* Ce que le dernier dessin a rendu cliquable. */
enum genre { PAGE, VALEUR, BASCULE, CURSEUR, FONDS, ORIGINE, EPINGLE };
static struct zone { enum genre genre; const char *cle; int x, y, l, h, a, b; } zones[64];
static int n_zones, page, tenu = -1, confirme, dite = -1;

static char *valeur(const char *cle)
{
    for (int i = 0; i < N(choix); i++) if (!strcmp(choix[i].cle, cle)) return choix[i].v;
    return choix[0].v;
}
static int entier(const char *cle) { return atoi(valeur(cle)); }

static void relis(void)
{
    char t[512];
    FILE *f = fopen("/proc/bouchaud/personnalisation", "r");
    if (!f) return;
    n_apps = 0;
    while (fgets(t, sizeof t, f)) {
        char *v = strchr(t, '=');
        if (!v) continue;
        *v++ = 0;
        v[strcspn(v, "\n")] = 0;
        char *nom = strchr(v, ':');
        if (!strcmp(t, "app") && nom && n_apps < N(apps)) {
            apps[n_apps].kind = atoi(v);
            snprintf(apps[n_apps++].nom, sizeof apps[0].nom, "%s", nom + 1);
            continue;
        }
        for (int i = 0; i < N(choix); i++)
            if (!strcmp(choix[i].cle, t) && strlen(v) < sizeof choix[i].v) strcpy(choix[i].v, v);
    }
    fclose(f);
}

static void demande(const char *quoi)
{
    char t[80];
    int n = snprintf(t, sizeof t, "perso:%s", quoi);
    cg__envoie(CG_TITLE, t, (uint32_t)n);
}

static void pose(const char *cle, const char *v)
{
    char t[64];
    char *ou = valeur(cle);
    if (!strcmp(ou, v)) return;
    snprintf(ou, sizeof choix[0].v, "%s", v);
    snprintf(t, sizeof t, "%s=%s", cle, v);
    demande(t);
}

static void retiens(enum genre g, const char *cle, int x, int y, int l, int h, int a, int b)
{
    if (n_zones == N(zones)) return;
    zones[n_zones++] = (struct zone){ g, cle, x, y, l, h, a, b };
    if (dite != page)
        fprintf(stderr, "PERSO_ZONE cle=%s valeur=%d x=%d y=%d l=%d h=%d\n", cle ? cle : "-", a, x, y, l, h);
}

/* --- commandes ---------------------------------------------------------------- */

static int droite; /* bord droit des commandes */

static void titre(int y, const char *s) { cg_texte(&cg_p13, COLONNE + MARGE + 2, y, s, AT_DOUCE, 1, droite); }

static void libelle(int y, const char *nom, const char *detail)
{
    int x = COLONNE + MARGE + 16;
    cg_texte(&cg_p14, x, y + (detail ? 9 : 17), nom, AT_ENCRE, 0, droite - 150);
    if (detail) cg_texte(&cg_p12, x, y + 30, detail, AT_DOUCE, 0, droite - 150);
}

static void trait(int y) { at_pave(cg_toile(), COLONNE + MARGE + 16, y, droite - COLONNE - MARGE - 16, 1, 0, AT_VOILE, 20); }

static void segments_de(int y, const char *cle, const char *const *textes, int n, int large)
{
    int l = n * large, x = droite - l;
    at_segments(cg_toile(), &cg_p12, x, y + 12, l, 28, textes, n, entier(cle));
    for (int i = 0; i < n; i++) retiens(VALEUR, cle, x + l * i / n, y + 12, l / n, 28, i, 0);
}

static void segments(int y, const char *cle, const char *const *textes, int n) { segments_de(y, cle, textes, n, 92); }

static void interrupteur(int x, int y, int oui)
{
    const struct at_toile *t = cg_toile();
    int dessus = at_zone(x, y, 44, 24);
    at_pave(t, x, y, 44, 24, 12, oui ? AT_ACCENT : AT_VOILE, oui ? 255 : dessus ? 70 : 50);
    at_pave(t, oui ? x + 22 : x + 2, y + 2, 20, 20, 10, AT_POIGNEE, 255);
}

static void bascule(int y, const char *cle)
{
    int x = droite - 44, oui = entier(cle);
    interrupteur(x, y + 14, oui);
    retiens(BASCULE, cle, x, y + 14, 44, 24, !oui, 0);
}

static void curseur(int y, const char *cle, int a, int b)
{
    const struct at_toile *t = cg_toile();
    int l = 220, x = droite - l - 56, v = entier(cle);
    int place = (l - 18) * (v - a) / (b - a);
    char s[16];
    at_zone(x - 6, y + 12, l + 12, 28);
    at_pave(t, x, y + 23, l, 6, 3, AT_VOILE, 40);
    at_pave(t, x, y + 23, place + 9, 6, 3, AT_ACCENT, 255);
    at_pave(t, x + place, y + 17, 18, 18, 9, AT_POIGNEE, 255);
    at_contour(t, x + place, y + 17, 18, 18, 9, AT_POIGNEE_TRAIT, 60);
    snprintf(s, sizeof s, "%d %%", v);
    cg_texte_droite(&cg_p13, droite, y + 18, s, AT_ENCRE, 0);
    retiens(CURSEUR, cle, x - 6, y + 12, l + 12, 28, a, b);
}

/* Un petit bureau : fond, fenetre et barre. */
static void apercu(int x, int y, int sombre)
{
    const struct at_toile *t = cg_toile();
    int l = 172, h = 104, choisi = entier("sombre") == sombre;
    const struct at_palette *p = AT_DE(sombre);
    uint32_t verre = p->contenu, encre = p->encre;
    int dessus = at_zone(x, y, l, h);
    at_pave(t, x, y, l, h, 12, p->contenu, 255);
    at_pave(t, x, y, l, h, 12, p->accent, sombre ? 90 : 130);
    at_pave(t, x + 26, y + 18, 104, 52, 6, verre, 255);
    at_pave(t, x + 34, y + 28, 56, 4, 2, encre, 170);
    at_pave(t, x + 34, y + 38, 76, 4, 2, encre, 80);
    at_pave(t, x + 34, y + 50, 30, 10, 5, AT_ACCENT, 255);
    at_pave(t, x + 36, y + h - 22, 100, 14, 7, verre, 225);
    for (int i = 0; i < 4; i++) at_pave(t, x + 56 + i * 16, y + h - 19, 8, 8, 3, i ? encre : AT_ACCENT, i ? 120 : 255);
    if (choisi) { at_contour(t, x - 3, y - 3, l + 6, h + 6, 15, AT_ACCENT, 255); at_contour(t, x - 4, y - 4, l + 8, h + 8, 16, AT_ACCENT, 255); }
    else if (dessus) at_contour(t, x - 3, y - 3, l + 6, h + 6, 15, AT_VOILE, 90);
    const char *nom = sombre ? "Sombre" : "Clair";
    cg_texte(&cg_p13, x + (l - atelier_largeur(&cg_p13, nom)) / 2, y + h + 10, nom, choisi ? AT_ENCRE : AT_DOUCE, choisi, x + l);
    retiens(VALEUR, "sombre", x, y, l, h, sombre, 0);
}

/* --- pages -------------------------------------------------------------------- */

static void page_apparence(int y)
{
    const struct at_toile *t = cg_toile();
    int x = COLONNE + MARGE;
    titre(y, "Apparence");
    apercu(x + 4, y + 28, 0);
    apercu(x + 200, y + 28, 1);
    y += 182;
    titre(y, "Couleur");
    at_carte(t, x, y + 24, droite + 16 - x, 104);
    char *a = valeur("accent");
    int auto_ = !strcmp(a, "fond");
    at_bouton(t, &cg_p13, x + 16, y + 38, 200, 30, "Suivre le fond d'écran", auto_ ? AT_PRINCIPAL : AT_NORMAL);
    retiens(VALEUR, "accent", x + 16, y + 38, 200, 30, -1, 0);
    for (int i = 0; i < N(at_accents); i++) {
        char h[8];
        int cx = x + 16 + i * 40, cy = y + 82;
        snprintf(h, sizeof h, "%06x", at_accents[i]);
        int dessus = at_zone(cx, cy, 30, 30), choisi = !strcmp(a, h);
        if (choisi) at_contour(t, cx - 1, cy - 1, 32, 32, 16, AT_ENCRE, 255);
        at_pave(t, cx + (choisi ? 3 : 1), cy + (choisi ? 3 : 1), choisi ? 24 : 28, choisi ? 24 : 28, 14, at_accents[i], dessus || choisi ? 255 : 225);
        retiens(VALEUR, "accent", cx, cy, 30, 30, (int)at_accents[i], 0);
    }
    y += 144;
    titre(y, "Fond d'écran");
    at_carte(t, x, y + 24, droite + 16 - x, 54);
    libelle(y + 24, "Images et fonds animés", 0);
    at_bouton(t, &cg_p13, droite - 130, y + 36, 130, 30, "Choisir", AT_NORMAL);
    retiens(FONDS, "fonds", droite - 130, y + 36, 130, 30, 0, 0);
}

static void page_verre(int y)
{
    static const char *const flou[] = { "Léger", "Normal", "Fort" }, *const contour[] = { "Aucun", "Normal", "Marqué" };
    int x = COLONNE + MARGE;
    titre(y, "Îlots et panneaux");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 270);
    y += 25;
    libelle(y, "Opacité", "Bas : le fond se voit davantage"); curseur(y, "verre", 30, 95); trait(y += 54);
    libelle(y, "Flou", "Ce qui est derrière le verre"); segments(y, "flou", flou, 3); trait(y += 54);
    libelle(y, "Ombres", 0); curseur(y, "ombres", 0, 100); trait(y += 54);
    libelle(y, "Reflet du bord", 0); segments(y, "contour", contour, 3); trait(y += 54);
    libelle(y, "Coins arrondis", 0); curseur(y, "coins", 0, 100);
}

static void page_mouvement(int y)
{
    static const char *const mode[] = { "Complètes", "Réduites", "Aucune" }, *const vite[] = { "Posée", "Normale", "Vive" };
    int x = COLONNE + MARGE, tout = entier("animations") == 0;
    titre(y, "Animations");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, tout ? 216 : 54);
    y += 25;
    libelle(y, "Animations", 0); segments(y, "animations", mode, 3);
    if (!tout) {
        cg_texte(&cg_p12, x + 2, y + 66, "La vitesse, la souplesse et le saut des icônes se règlent quand elles sont complètes.", AT_DOUCE, 0, droite + 16);
        return;
    }
    trait(y += 54);
    libelle(y, "Vitesse", 0); segments(y, "vitesse", vite, 3); trait(y += 54);
    libelle(y, "Souplesse", "Les panneaux dépassent un peu, puis se posent"); bascule(y, "souple"); trait(y += 54);
    libelle(y, "Saut des icônes", "Quand une application s'ouvre"); bascule(y, "bond");
}

static void page_barre(int y)
{
    int x = COLONNE + MARGE;
    titre(y, "Barre");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 216);
    y += 25;
    libelle(y, "Agrandir les icônes", "Sous le pointeur"); curseur(y, "loupe", 0, 100); trait(y += 54);
    libelle(y, "Processeur", 0); bascule(y, "processeur"); trait(y += 54);
    libelle(y, "Mémoire", 0); bascule(y, "memoire"); trait(y += 54);
    libelle(y, "Date", "À côté de l'heure"); bascule(y, "date");
    y += 74;
    titre(y, "Widgets du bureau");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 162);
    y += 25;
    libelle(y, "Réglages rapides", 0); bascule(y, "controle"); trait(y += 54);
    libelle(y, "Calendrier", 0); bascule(y, "calendrier"); trait(y += 54);
    libelle(y, "État de la machine", 0); bascule(y, "machine");
}

static void page_accessibilite(int y)
{
    static const char *const zoom[] = { "Non", "125 %", "150 %", "200 %", "300 %", "400 %" };
    static const char *const mode[] = { "Complètes", "Réduites", "Aucune" };
    int x = COLONNE + MARGE;
    titre(y, "Voir");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 162);
    y += 25;
    libelle(y, "Loupe", "Tout l'écran, autour du pointeur"); segments_de(y, "zoom", zoom, 6, 58); trait(y += 54);
    libelle(y, "Contraste renforcé", "Textes et traits plus nets, panneaux opaques"); bascule(y, "contraste"); trait(y += 54);
    libelle(y, "Animations", 0); segments(y, "animations", mode, 3);
    cg_texte(&cg_p12, x + 2, y + 66, "Au clavier, partout : Ctrl+Alt et + agrandit, Ctrl+Alt et - réduit, Ctrl+Alt et 0 revient à la taille normale.", AT_DOUCE, 0, droite + 16);
    titre(y += 108, "Sans souris");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 162);
    y += 25;
    libelle(y, "Déplacer le pointeur", "Ctrl+Alt et les flèches ; tenues, il va plus vite"); trait(y += 54);
    libelle(y, "Cliquer", "Ctrl+Alt et Entrée ; avec Maj, le bouton droit ; Entrée tenue, glisser"); trait(y += 54);
    libelle(y, "Faire défiler", "Ctrl+Alt et Page haut ou Page bas");
}

/* La place de l'application dans la barre, ou -1 ; `*n` : combien y sont. */
static int place(int kind, int *n)
{
    int ou = -1;
    const char *p = valeur("barre");
    for (*n = 0; *p; ++*n) {
        char *fin;
        if (strtol(p, &fin, 10) == kind) ou = *n;
        if (fin == p) break;
        p = *fin == ',' ? fin + 1 : fin;
    }
    return ou;
}

/* Retire l'application de la barre, ou l'y ajoute a la fin. */
static void epingle(int kind)
{
    char v[40] = "", *fin;
    int n, ou = place(kind, &n), l = 0;
    if (ou < 0 && n >= BARRE_MAX) return;
    for (const char *p = valeur("barre"); *p; p = *fin == ',' ? fin + 1 : fin) {
        long k = strtol(p, &fin, 10);
        if (fin == p) break;
        if (k != kind) l += snprintf(v + l, sizeof v - (size_t)l, "%s%ld", l ? "," : "", k);
    }
    if (ou < 0) snprintf(v + l, sizeof v - (size_t)l, "%s%d", l ? "," : "", kind);
    pose("barre", v);
}

static void page_applications(int y)
{
    int x = COLONNE + MARGE, n, rangees = (n_apps + 1) / 2, moitie = (droite - x) / 2;
    char s[64];
    titre(y, "Mises à jour");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 54);
    libelle(y + 25, "Les installer toutes seules", "Jamais si l'application demande un nouvel accès"); bascule(y + 25, "maj");
    y += 92;
    place(-1, &n);
    snprintf(s, sizeof s, "Dans la barre : %d sur %d", n, BARRE_MAX);
    titre(y, s);
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, rangees * 42 + 2);
    for (int i = 0; i < n_apps; i++) {
        int xx = x + 16 + i / rangees * moitie, yy = y + 25 + i % rangees * 42, dedans = place(apps[i].kind, &n) >= 0;
        int b = xx + moitie - 64;
        cg_texte(&cg_p13, xx, yy + 12, apps[i].nom, dedans || n < BARRE_MAX ? AT_ENCRE : AT_TENUE, 0, b - 8);
        interrupteur(b, yy + 9, dedans);
        retiens(EPINGLE, "barre", b, yy + 9, 44, 24, apps[i].kind, 0);
    }
}

static void page_veille(int y)
{
    static const char *const delai[] = { "Jamais", "5 min", "15 min", "30 min", "1 h" }; /* `personnalisation::VEILLE_MIN` */
    int x = COLONNE + MARGE;
    titre(y, "Mise en veille");
    at_carte(cg_toile(), x, y + 24, droite + 16 - x, 54);
    libelle(y + 25, "Délai", 0); segments(y + 25, "veille", delai, 5);
    cg_texte(&cg_p12, x + 2, y + 112, "Jamais seul pendant un son, ni avec une fenêtre en plein écran.", AT_DOUCE, 0, droite + 16);
    cg_texte(&cg_p12, x + 2, y + 92, "Tout reste ouvert. Une touche ou un clic réveille l'ordinateur ; bouger la souris ne suffit pas.", AT_DOUCE, 0, droite + 16);
}

static void dessine(uint32_t l, uint32_t h)
{
    const struct at_toile *t = cg_toile();
    int W = (int)l, H = (int)h;
    if (tenu < 0) relis();
    n_zones = 0;
    droite = W - MARGE - 16;
    if (dite != page) fprintf(stderr, "PERSO_PAGE rang=%d\n", page);
    cg_boite(0, 0, W, H, AT_CONTENU);
    cg_boite(0, 0, COLONNE, H, AT_LATERAL);
    for (int i = 0; i < N(pages); i++) {
        int y = 18 + i * 38, dessus = at_zone(12, y, COLONNE - 24, 32);
        if (i == page) at_choisie(t, 12, y, COLONNE - 24, 32);
        else if (dessus) at_pave(t, 12, y, COLONNE - 24, 32, 6, AT_VOILE, 18);
        cg_texte(&cg_p14, 26, y + 7, pages[i], i == page && !at__claire ? AT_SUR_ACCENT : AT_ENCRE, i == page, COLONNE - 14);
        retiens(PAGE, "page", 12, y, COLONNE - 24, 32, i, 0);
    }
    switch (page) {
    case 0: page_apparence(20); break;
    case 1: page_verre(20); break;
    case 2: page_mouvement(20); break;
    case 3: page_barre(20); break;
    case 4: page_accessibilite(20); break;
    case 5: page_applications(20); break;
    default: page_veille(20);
    }
    at_bouton(t, &cg_p12, 12, H - 46, COLONNE - 24, 30, confirme ? "Confirmer ?" : "Remettre d'origine", confirme ? AT_DESTRUCTIF : AT_NORMAL);
    retiens(ORIGINE, "origine", 12, H - 46, COLONNE - 24, 30, 0, 0);
    dite = page;
}

/* --- entrees ------------------------------------------------------------------ */

static void tire(const struct zone *z, int x)
{
    char v[8];
    int p = x - z->x - 15, l = z->l - 30;
    p = p < 0 ? 0 : p > l ? l : p;
    snprintf(v, sizeof v, "%d", z->a + ((z->b - z->a) * p + l / 2) / l);
    pose(z->cle, v);
}

static void clic(int x, int y)
{
    int vu = confirme;
    confirme = 0;
    tenu = -1;
    for (int i = 0; i < n_zones; i++) {
        const struct zone *z = &zones[i];
        char v[12];
        if (x < z->x || y < z->y || x >= z->x + z->l || y >= z->y + z->h) continue;
        switch (z->genre) {
        case PAGE: page = z->a; break;
        case CURSEUR: tenu = i; tire(z, x); break;
        case FONDS: demande("fonds"); break;
        case ORIGINE: if (vu) demande("origine=1"); else confirme = 1; break;
        case EPINGLE: epingle(z->a); break;
        case BASCULE: pose(z->cle, z->a ? "1" : "0"); break;
        case VALEUR:
            if (strcmp(z->cle, "accent")) snprintf(v, sizeof v, "%d", z->a);
            else if (z->a < 0) strcpy(v, "fond");
            else snprintf(v, sizeof v, "%06x", (unsigned)z->a);
            pose(z->cle, v);
        }
        return;
    }
}

/* Le bouton reste enfonce : le curseur suit, meme hors de sa piste. */
static void glisse(int x, int y, int appuye)
{
    (void)y;
    if (!appuye) tenu = -1;
    else if (tenu >= 0) tire(&zones[tenu], x);
}

static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    (void)u; (void)mods;
    if (code == CG_T_BAS && page + 1 < N(pages)) page++;
    if (code == CG_T_HAUT && page) page--;
    if (code == CG_T_ECHAP) confirme = 0;
}

int main(void)
{
    struct cg_app app = {
        .titre = "Personnalisation", .largeur = 820, .hauteur = 600, .periode_ms = 1000,
        .dessine = dessine, .clic = clic, .glisse = glisse, .touche = touche,
    };
    return cg_lance(&app);
}
