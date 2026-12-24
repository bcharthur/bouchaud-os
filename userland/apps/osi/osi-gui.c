/*
 * OSI-GUI -- le Tableau OSI de Bouchaud OS (ring 3, BOUCHAUD_OSI_RING3_V1).
 *
 * Le systeme couche par couche : la machine (0) puis les sept couches du
 * reseau. Pour chacune : a quoi elle sert, son etat, son activite des deux
 * dernieres minutes, toutes ses mesures, et une console qui ecrit en clair ce
 * qui vient de changer -- un cable retire, un casque branche, des paquets.
 *
 * Source unique : /proc/bouchaud/osi, relu chaque seconde (format decrit dans
 * src/net/releve_osi.rs). Rien n'est invente : une mesure absente du releve
 * n'apparait pas.
 */
#include "client_gui.h"
#include "mesures.h"
#include "pictos.h"

#ifndef SOURCE_OSI
#define SOURCE_OSI "/proc/bouchaud/osi"
#endif
#define BLANC AT_ENCRE
#define GRIS AT_DOUCE
#define VERT AT_SUCCES
#define BLEU AT_CYAN
#define OR AT_ALERTE
#define ROUGE AT_DANGER

#define COUCHES 8
#define MESURES 96
#define JOURNAL 200

static const char *const ROLE[COUCHES] = {
    "La machine : processeur, mémoire, disques, écran et tout ce qui est branché.",
    "Le câble et la carte réseau : le signal passe-t-il ?",
    "Les trames entre cet ordinateur et sa box, reconnues par adresse MAC.",
    "Les adresses IP : trouver le chemin jusqu'à l'autre machine.",
    "TCP et UDP : livrer les données entières, dans l'ordre, et renvoyer les pertes.",
    "Ouvrir, garder et réutiliser une conversation avec un service.",
    "Chiffrer et mettre en forme : TLS, HTTP/2, compression.",
    "Ce que les programmes utilisent : noms de sites, pages, adresses automatiques.",
};

struct mesure { char nom[64], valeur[64]; uint64_t a, b; int nombres, vive; long long delta; };
struct couche {
    char nom[32], etat[12], resume[64];
    struct mesure m[MESURES];
    int n;
    uint64_t activite;
    uint64_t courbe[MES_HISTO];
    int n_courbe;
};
static struct couche couches[COUCHES], avant[COUCHES];
static struct { char heure[12], texte[160]; int couche; uint32_t couleur; } journal[JOURNAL];
static unsigned long n_journal;
static int choix, defile, console_tout = 1, releves, refus;
static uint64_t dernier_ns;
/* La couche 0 a deux courbes : le processeur, et la carte graphique. */
static struct couche carte;
static int carte_mesuree;

static void note(int c, uint32_t couleur, const char *texte)
{
    unsigned long i = n_journal++ % JOURNAL;
    time_t t = time(0);
    struct tm h;
    localtime_r(&t, &h);
    strftime(journal[i].heure, sizeof journal[i].heure, "%H:%M:%S", &h);
    snprintf(journal[i].texte, sizeof journal[i].texte, "%s", texte);
    journal[i].couche = c;
    journal[i].couleur = couleur;
}

/* « 12 » ou « 12 / 34 » : des compteurs. Rend combien, 0 pour tout le reste. */
static int compteurs(const char *s, uint64_t *a, uint64_t *b)
{
    char *fin;
    if (*s < '0' || *s > '9') return 0;
    *a = strtoull(s, &fin, 10);
    if (!*fin) return 1;
    while (*fin == ' ') fin++;
    if (*fin++ != '/') return 0;
    while (*fin == ' ') fin++;
    if (*fin < '0' || *fin > '9') return 0;
    *b = strtoull(fin, &fin, 10);
    return *fin ? 0 : 2;
}

static const struct mesure *cherche(const struct couche *c, const char *nom)
{
    for (int i = 0; i < c->n; i++) if (!strcmp(c->m[i].nom, nom)) return &c->m[i];
    return 0;
}

/* Une valeur en mots qui change est un evenement ; un age ou un debit, non. */
static int parle(const char *v)
{
    return !strstr(v, " ms") && !strstr(v, " %") && !strstr(v, "io") && !strstr(v, " o") && !strstr(v, "0x")
        && !strstr(v, "Hz") && !strstr(v, "°C") && !strstr(v, " W") && !strstr(v, " par s");
}

static void compare(int k)
{
    struct couche *c = &couches[k];
    const struct couche *p = &avant[k];
    char t[160], suite[160] = "";
    int cites = 0;
    c->activite = 0;
    if (strcmp(c->etat, p->etat)) {
        snprintf(t, sizeof t, "%s : %s", c->nom, !strcmp(c->etat, "ok") ? "en service" : !strcmp(c->etat, "alerte") ? "à surveiller" : "à l'arrêt");
        note(k, !strcmp(c->etat, "ok") ? VERT : !strcmp(c->etat, "alerte") ? OR : ROUGE, t);
    }
    for (int i = 0; i < c->n; i++) {
        struct mesure *m = &c->m[i];
        const struct mesure *q = cherche(p, m->nom);
        if (!q || !strcmp(m->valeur, q->valeur)) continue;
        m->vive = 1;
        if (m->nombres && m->nombres == q->nombres) {
            m->delta = (long long)(m->a - q->a) + (m->nombres == 2 ? (long long)(m->b - q->b) : 0);
            if (m->delta <= 0 || !strncmp(m->nom, "Octets", 6)) continue;
            c->activite += (uint64_t)m->delta;
            if (cites++ < 3) {
                size_t n = strlen(suite);
                snprintf(suite + n, sizeof suite - n, "%s%s +%lld", n ? "  ·  " : "", m->nom, m->delta);
            }
        } else if (parle(m->valeur) && parle(q->valeur)) {
            snprintf(t, sizeof t, "%s : %s → %s", m->nom, q->valeur, m->valeur);
            note(k, OR, t);
        }
    }
    if (*suite) note(k, GRIS, suite);
}

static void releve(void)
{
    static char texte[65536];
    FILE *f = fopen(SOURCE_OSI, "r");
    if (!f) { refus = 1; return; }
    size_t n = fread(texte, 1, sizeof texte - 1, f);
    fclose(f);
    texte[n] = 0;
    refus = 0;
    memcpy(avant, couches, sizeof avant);
    for (int k = 0; k < COUCHES; k++) couches[k].n = 0;
    uint64_t rx = 0, tx = 0;
    for (char *l = strtok(texte, "\n"); l; l = strtok(0, "\n")) {
        char *c[5] = { l };
        int nc = 1;
        for (char *p = l; nc < 5 && (p = strchr(p, '\t')); ) { *p++ = 0; c[nc++] = p; }
        if (!strcmp(c[0], "couche") && nc == 5) {
            int k = atoi(c[1]);
            if (k < 0 || k >= COUCHES) continue;
            snprintf(couches[k].nom, sizeof couches[k].nom, "%s", c[2]);
            snprintf(couches[k].etat, sizeof couches[k].etat, "%s", c[3]);
            snprintf(couches[k].resume, sizeof couches[k].resume, "%s", c[4]);
        } else if (!strcmp(c[0], "debit") && nc == 4) {
            rx = strtoull(c[2], 0, 10);
            tx = strtoull(c[3], 0, 10);
        } else if (c[0][0] >= '0' && c[0][0] < '0' + COUCHES && !c[0][1] && nc == 3) {
            struct couche *k = &couches[c[0][0] - '0'];
            if (k->n == MESURES) continue;
            struct mesure *m = &k->m[k->n++];
            memset(m, 0, sizeof *m);
            snprintf(m->nom, sizeof m->nom, "%s", c[1]);
            snprintf(m->valeur, sizeof m->valeur, "%s", c[2]);
            m->nombres = compteurs(m->valeur, &m->a, &m->b);
        }
    }
    static uint64_t octets;
    if (releves++) {
        for (int k = 0; k < COUCHES; k++) compare(k);
        /* La liaison a une vraie grandeur : les octets par seconde. */
        couches[2].activite = rx + tx >= octets ? rx + tx - octets : 0;
        const struct mesure *cpu = cherche(&couches[0], "Charge du processeur");
        couches[0].activite = cpu ? strtoull(cpu->valeur, 0, 10) : 0;
        const struct mesure *gpu = cherche(&couches[0], "Occupation graphique");
        carte_mesuree = gpu && gpu->valeur[0] >= '0' && gpu->valeur[0] <= '9';
        carte.activite = carte_mesuree ? strtoull(gpu->valeur, 0, 10) : 0;
        for (int k = 0; k <= COUCHES; k++) {
            struct couche *c = k == COUCHES ? &carte : &couches[k];
            if (c->n_courbe == MES_HISTO) memmove(c->courbe, c->courbe + 1, sizeof c->courbe - sizeof *c->courbe);
            else c->n_courbe++;
            c->courbe[c->n_courbe - 1] = c->activite;
        }
    } else note(0, VERT, "Relevé ouvert : une ligne par changement");
    octets = rx + tx;
}

/* --- dessin ---------------------------------------------------------------- */

static uint32_t teinte(const char *etat)
{
    return !strcmp(etat, "ok") ? VERT : !strcmp(etat, "alerte") ? OR : ROUGE;
}

static void picto(int x, int y, int cote, int k, uint32_t couleur)
{
    for (int j = 0; j < cote && y + j < (int)cg_h; j++) {
        uint32_t *ligne = (uint32_t *)((uint8_t *)cg_surf + (size_t)(y + j) * cg_pas);
        for (int i = 0; i < cote && x + i < (int)cg_l; i++) {
            /* Moyenne de la zone source : le trait reste lisse en petit. */
            int x0 = i * PICTO_COTE / cote, x1 = (i + 1) * PICTO_COTE / cote;
            int y0 = j * PICTO_COTE / cote, y1 = (j + 1) * PICTO_COTE / cote, s = 0, n = 0;
            for (int v = y0; v < y1 || v == y0; v++) for (int u = x0; u < x1 || u == x0; u++) {
                char c = PICTOS[k][v * PICTO_COTE + u];
                s += c <= '9' ? c - '0' : c - 'a' + 10;
                n++;
            }
            uint32_t a = (uint32_t)(s * 17 / n), r = 0;
            for (int d = 0; d < 24; d += 8)
                r |= ((((couleur >> d) & 255) * a + ((ligne[x + i] >> d) & 255) * (255 - a)) / 255) << d;
            ligne[x + i] = r;
        }
    }
}

static void courbe(int x, int y, int l, int h, const struct couche *c, uint32_t couleur, uint64_t plafond)
{
    uint64_t max = plafond;
    for (int i = 0; i < c->n_courbe; i++) if (!plafond && c->courbe[i] > max) max = c->courbe[i];
    const struct at_toile *t = cg_toile();
    at_pave(t, x, y, l, h, 6, AT_VOILE, 14);
    for (int g = 1; g < 4; g++) at_pave(t, x, y + h * g / 4, l, 1, 0, AT_VOILE, 14);
    if (!max) return;
    for (int px = 0; px < l; px++) {
        int i = c->n_courbe - MES_HISTO + (int)((int64_t)px * MES_HISTO / l);
        if (i < 0) continue;
        int v = (int)(c->courbe[i] * (uint64_t)(h - 2) / max);
        if (v > h - 2) v = h - 2;
        at_pave(t, x + px, y + h - 1 - v, 1, v + 1, 0, couleur, 46);
        at_pave(t, x + px, y + h - 1 - v, 1, 2, 0, couleur, 235);
    }
}

static const int LISTE = 262, ENTETE = 48;
static int rangees_visibles, y_console;

static void dessine(uint32_t l, uint32_t h)
{
    int W = (int)l, H = (int)h;
    char s[200];
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    uint64_t t = (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
    if (!dernier_ns || t - dernier_ns >= 900000000ull) { releve(); dernier_ns = t; }
    const struct at_toile *toile = cg_toile();
    cg_boite(0, 0, W, H, AT_CONTENU);
    cg_texte(&cg_p16, 16, 14, "Le système, couche par couche", BLANC, 1, W);
    cg_texte_droite(&cg_p12, W - 16, 18, refus ? "Relevé refusé" : "En direct, chaque seconde", refus ? ROUGE : GRIS, 0);

    int pas = (H - ENTETE - 10) / COUCHES;
    for (int k = 0; k < COUCHES; k++) {
        const struct couche *c = &couches[k];
        int y = ENTETE + k * pas, hc = pas - 6;
        int dessus = at_zone(12, y, LISTE - 12, hc);
        if (k == choix) at_pave(toile, 12, y, LISTE - 12, hc, AT_RAYON_CARTE, AT_ACCENT, at__claire ? 70 : 200);
        else at_carte(toile, 12, y, LISTE - 12, hc);
        if (dessus && k != choix) at_pave(toile, 12, y, LISTE - 12, hc, AT_RAYON_CARTE, AT_VOILE, 12);
        at_pave(toile, LISTE - 18, y + 10, 8, 8, 4, teinte(c->etat), 255);
        int cote = hc - 16 > 40 ? 40 : hc - 16;
        if (cote > 8) picto(24, y + (hc - cote) / 2, cote, k, k == choix ? BLANC : BLEU);
        snprintf(s, sizeof s, "%d  %s", k, c->nom);
        cg_texte(&cg_p14, 76, y + hc / 2 - 18, s, BLANC, 1, LISTE - 22);
        at_ecrit_court(toile, &cg_p12, 76, y + hc / 2 + 2, c->resume, k == choix ? BLANC : GRIS, 0, LISTE - 8);
    }

    const struct couche *c = &couches[choix];
    int x = LISTE + 12, larg = W - x - 12, y = ENTETE;
    if (larg < 200) return;
    at_carte(toile, x, y, larg, 132);
    picto(x + 14, y + 14, PICTO_COTE, choix, teinte(c->etat));
    cg_texte(&cg_p16, x + 86, y + 14, c->nom, BLANC, 1, x + larg - 120);
    cg_texte_droite(&cg_p13, x + larg - 14, y + 16, !strcmp(c->etat, "ok") ? "En service" : !strcmp(c->etat, "alerte") ? "À surveiller" : "À l'arrêt", teinte(c->etat), 1);
    cg_texte(&cg_p13, x + 86, y + 40, ROLE[choix], GRIS, 0, x + larg - 12);
    int deux = choix == 0 && carte_mesuree, lcb = deux ? (larg - 112) / 2 : larg - 100;
    courbe(x + 86, y + 66, lcb, 40, c, BLEU, choix == 0 ? 100 : 0);
    if (deux) {
        const struct mesure *nom = cherche(c, "Carte graphique");
        courbe(x + 98 + lcb, y + 66, lcb, 40, &carte, OR, 100);
        snprintf(s, sizeof s, "%s : %llu %%", nom ? nom->valeur : "Carte graphique", (unsigned long long)carte.activite);
        cg_texte(&cg_p12, x + 98 + lcb, y + 111, s, BLANC, 0, x + larg - 12);
    }
    if (choix == 0) snprintf(s, sizeof s, "Charge du processeur : %llu %%", (unsigned long long)c->activite);
    else if (choix == 2) { char o[24]; mes_octets(o, sizeof o, c->activite); snprintf(s, sizeof s, "Débit reçu et émis : %s/s", o); }
    else snprintf(s, sizeof s, "Activité : %llu opérations par seconde", (unsigned long long)c->activite);
    cg_texte(&cg_p12, x + 86, y + 111, s, BLANC, 0, deux ? x + 86 + lcb : x + larg - 160);
    if (!deux) cg_texte_droite(&cg_p12, x + larg - 14, y + 111, "2 dernières minutes", GRIS, 0);

    /* Les mesures, sur une ou deux colonnes ; ce qui vient de bouger s'eclaire. */
    int hj = H / 4 < 130 ? 130 : H / 4;
    y_console = H - hj - 10;
    y += 142;
    int colonnes = larg > 620 ? 2 : 1, lc = (larg - 12 * (colonnes - 1)) / colonnes;
    rangees_visibles = (y_console - 8 - y) / 21;
    int rangees = (c->n + colonnes - 1) / colonnes;
    if (defile > rangees - rangees_visibles) defile = rangees - rangees_visibles;
    if (defile < 0) defile = 0;
    for (int r = 0; r < rangees_visibles; r++) for (int k = 0; k < colonnes; k++) {
        int i = (r + defile) * colonnes + k;
        if (i >= c->n) continue;
        const struct mesure *m = &c->m[i];
        int mx = x + k * (lc + 12), my = y + r * 21;
        at_pave(toile, mx, my, lc, 20, 5, AT_VOILE, (r & 1) ? 14 : 7);
        if (m->vive) at_pave(toile, mx, my, lc, 20, 5, AT_SUCCES, 22);
        if (m->vive && m->nombres && m->delta > 0) snprintf(s, sizeof s, "%s  (+%lld)", m->valeur, m->delta);
        else snprintf(s, sizeof s, "%s", m->valeur);
        int lv = atelier_largeur(&cg_p12, s);
        cg_texte(&cg_p12, mx + 8, my + 3, m->nom, GRIS, 0, mx + lc - lv - 16);
        cg_texte_droite(&cg_p12, mx + lc - 8, my + 3, s, m->vive ? VERT : BLANC, 0);
    }

    at_carte(toile, x, y_console, larg, hj);
    at_zone(x, y_console, larg, 28);
    cg_texte(&cg_p13, x + 10, y_console + 7, "Console", BLANC, 1, x + larg);
    cg_texte_droite(&cg_p12, x + larg - 10, y_console + 8, console_tout ? "Toutes les couches (cliquer pour filtrer)" : "Cette couche (cliquer pour tout voir)", BLEU, 0);
    int ly = y_console + hj - 20;
    for (unsigned long i = n_journal; i-- > 0 && n_journal - i <= JOURNAL && ly > y_console + 24; ) {
        unsigned long j = i % JOURNAL;
        if (!console_tout && journal[j].couche != choix) continue;
        cg_texte(&cg_p12, x + 10, ly, journal[j].heure, GRIS, 0, x + 80);
        cg_texte(&cg_p12, x + 74, ly, couches[journal[j].couche].nom, BLEU, 0, x + 160);
        cg_texte(&cg_p12, x + 166, ly, journal[j].texte, journal[j].couleur, 0, x + larg - 8);
        ly -= 17;
    }
}

static void choisit(int k)
{
    if (k < 0 || k >= COUCHES) return;
    choix = k;
    defile = 0;
}

static void clic(int x, int y)
{
    int pas = ((int)cg_h - ENTETE - 10) / COUCHES;
    if (x < LISTE) { if (y >= ENTETE && pas > 0) choisit((y - ENTETE) / pas); }
    else if (y >= y_console && y < y_console + 28) console_tout = !console_tout;
}

static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    (void)mods;
    if (code == CG_T_CAR && u >= '0' && u < '0' + COUCHES) choisit((int)(u - '0'));
    if (code == CG_T_CAR && (u == 'c' || u == 'C')) console_tout = !console_tout;
    if (code == CG_T_HAUT) choisit(choix - 1);
    if (code == CG_T_BAS) choisit(choix + 1);
    if (code == CG_T_PAGE_HAUT) defile -= rangees_visibles;
    if (code == CG_T_PAGE_BAS) defile += rangees_visibles;
}

static void molette(int delta, int x, int y) { (void)x; (void)y; defile += delta > 0 ? -2 : 2; }

int main(void)
{
    struct cg_app app = {
        .titre = "Tableau OSI", .largeur = 1080, .hauteur = 760, .periode_ms = 1000,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
