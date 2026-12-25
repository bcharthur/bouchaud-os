/*
 * CONNEXIONS-GUI -- quel programme parle a qui sur Internet (ring 3).
 *
 * Une ligne par programme et par correspondant, depuis le demarrage. Le nom
 * vient des reponses DNS vues par la machine ; sans lui, l'adresse est montree
 * telle quelle. Rien n'est envoye, rien n'est ecrit.
 *
 * Source : /proc/bouchaud/connexions (src/net/connexions.rs).
 * Pour couper Internet a une application : la fenetre Permissions.
 *
 * Journal (lu par les bancs) : CONNEXIONS_RELEVE lignes= ouvertes= nommees=
 */
#include "client_gui.h"
#include "mesures.h"

#define MAX 256
struct ligne {
    char prog[72], ip[16], nom[256];
    int tcp, pid, port;
    unsigned ouvertes, total;
    uint64_t recus, emis, debut, dernier, debit;
};
static struct ligne lignes[MAX], avant[MAX];
static int n, n_avant, defile, vue, lu, visibles_n;
static uint64_t horloge, horloge_avant;

static char *champ(char **s)
{
    char *d = *s, *t = strchr(d, '\t');
    if (t) { *t = 0; *s = t + 1; } else *s = d + strlen(d);
    return d;
}

static int cmp(const void *a, const void *b)
{
    const struct ligne *x = a, *y = b;
    if (!x->ouvertes != !y->ouvertes) return !x->ouvertes - !y->ouvertes;
    if (x->dernier / 5000 != y->dernier / 5000) return x->dernier < y->dernier ? 1 : -1;
    if (x->recus != y->recus) return x->recus < y->recus ? 1 : -1;
    return strcmp(x->ip, y->ip);
}

static void releve(void)
{
    static char t[131072];
    FILE *f = fopen("/proc/bouchaud/connexions", "r");
    if (!f) { lu = 0; return; }
    size_t taille = fread(t, 1, sizeof t - 1, f);
    fclose(f);
    t[taille] = 0;
    lu = 1;
    memcpy(avant, lignes, sizeof lignes);
    n_avant = n;
    horloge_avant = horloge;
    n = 0;
    char *s = t;
    if (!strncmp(s, "connexions 1 ", 13)) horloge = strtoull(s + 13, 0, 10);
    s = strchr(s, '\n');
    s = s ? s + 1 : t + taille;
    while (*s && n < MAX) {
        char *fin = strchr(s, '\n'), *l = s;
        if (fin) { *fin = 0; s = fin + 1; } else s += strlen(s);
        struct ligne *c = &lignes[n];
        memset(c, 0, sizeof *c);
        char *prog = champ(&l), *court = strrchr(prog, '/');
        snprintf(c->prog, sizeof c->prog, "%s", court ? court + 1 : prog);
        c->pid = atoi(champ(&l)); c->tcp = !strcmp(champ(&l), "tcp");
        snprintf(c->ip, sizeof c->ip, "%s", champ(&l)); c->port = atoi(champ(&l));
        snprintf(c->nom, sizeof c->nom, "%s", champ(&l));
        c->ouvertes = (unsigned)atoi(champ(&l)); c->total = (unsigned)atoi(champ(&l));
        c->recus = strtoull(champ(&l), 0, 10); c->emis = strtoull(champ(&l), 0, 10);
        c->debut = strtoull(champ(&l), 0, 10); c->dernier = strtoull(champ(&l), 0, 10);
        if (!c->ip[0]) continue;
        for (int i = 0; i < n_avant; i++) {
            const struct ligne *a = &avant[i];
            if (a->port != c->port || a->tcp != c->tcp || strcmp(a->ip, c->ip) || strcmp(a->prog, c->prog)) continue;
            uint64_t o = c->recus + c->emis, p = a->recus + a->emis, dt = horloge - horloge_avant;
            c->debit = dt && o >= p ? (o - p) * 1000 / dt : 0;
            break;
        }
        n++;
    }
    qsort(lignes, (size_t)n, sizeof lignes[0], cmp);
    static int dit = -1;
    int ouvertes = 0, nommees = 0;
    for (int i = 0; i < n; i++) { ouvertes += lignes[i].ouvertes > 0; nommees += lignes[i].nom[0] != 0; }
    if (n != dit) {
        dit = n;
        fprintf(stderr, "CONNEXIONS_RELEVE lignes=%d ouvertes=%d nommees=%d\n", n, ouvertes, nommees);
    }
}

/* Ce que le port annonce. Le contenu, lui, n'est pas regarde. */
static const char *service(const struct ligne *c, uint32_t *couleur)
{
    *couleur = AT_DOUCE;
    switch (c->port) {
    case 443: *couleur = AT_SUCCES; return "chiffré";
    case 853: *couleur = AT_SUCCES; return "annuaire chiffré";
    case 22: *couleur = AT_SUCCES; return "SSH, chiffré";
    case 80: *couleur = AT_ALERTE; return "en clair";
    case 53: return "annuaire (DNS)";
    case 67: return "adresse (DHCP)";
    case 123: return "heure (NTP)";
    default: return c->tcp ? "TCP" : "UDP";
    }
}

static void age(char *s, size_t t, uint64_t ms)
{
    uint64_t sec = ms / 1000;
    if (sec < 5) snprintf(s, t, "à l'instant");
    else if (sec < 60) snprintf(s, t, "il y a %llu s", (unsigned long long)sec);
    else if (sec < 3600) snprintf(s, t, "il y a %llu min", (unsigned long long)(sec / 60));
    else snprintf(s, t, "il y a %llu h", (unsigned long long)(sec / 3600));
}

static void dessine(uint32_t l, uint32_t h)
{
    static uint64_t dernier;
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    uint64_t m = (uint64_t)ts.tv_sec * 1000 + (uint64_t)ts.tv_nsec / 1000000;
    if (!dernier || m - dernier >= 900) { releve(); dernier = m; }
    int W = (int)l, H = (int)h;
    const struct at_toile *t = cg_toile();
    char s[96], o[32], p[32];
    cg_boite(0, 0, W, H, AT_CONTENU);
    at_barre(t, 0, 50, 0);
    static const char *const vues[] = { "En ce moment", "Depuis le démarrage" };
    at_segments(t, &cg_p13, 16, 11, 330, 28, vues, 2, vue);
    uint64_t recus = 0, emis = 0;
    int ouvertes = 0, clair = 0;
    for (int i = 0; i < n; i++) {
        recus += lignes[i].recus; emis += lignes[i].emis;
        ouvertes += lignes[i].ouvertes > 0; clair += lignes[i].port == 80;
    }
    mes_octets(o, sizeof o, recus); mes_octets(p, sizeof p, emis);
    snprintf(s, sizeof s, "%d en cours · reçu %s · envoyé %s", ouvertes, o, p);
    cg_texte_droite(&cg_p12, W - 16, 18, s, AT_DOUCE, 0);

    int montrees = 0;
    for (int i = 0; i < n; i++) montrees += vue || lignes[i].ouvertes;
    int y0 = 62, bas = H - 34, pas = 54;
    visibles_n = (bas - y0) / pas;
    if (defile > montrees - visibles_n) defile = montrees - visibles_n;
    if (defile < 0) defile = 0;
    if (!montrees)
        cg_texte(&cg_p14, 24, y0 + 24, !lu ? "Le relevé des connexions n'est pas disponible."
                 : vue ? "Aucun programme n'a encore parlé à Internet." : "Aucun programme ne parle à Internet en ce moment.",
                 AT_DOUCE, 0, W - 20);
    int rang = -1, y = y0;
    for (int i = 0; i < n && y + pas <= bas; i++) {
        const struct ligne *c = &lignes[i];
        if (!(vue || c->ouvertes) || ++rang < defile) continue;
        at_carte(t, 16, y, W - 32, pas - 6);
        at_pave(t, 30, y + 20, 8, 8, 4, c->ouvertes ? AT_SUCCES : AT_TENUE, 255);
        cg_texte(&cg_p13, 50, y + 8, c->prog, AT_ENCRE, 1, 216);
        uint32_t couleur;
        const char *quoi = service(c, &couleur);
        cg_texte(&cg_p12, 50, y + 27, quoi, couleur, 0, 216);
        cg_texte(&cg_p13, 226, y + 8, c->nom[0] ? c->nom : c->ip, AT_ENCRE, 0, W - 250);
        snprintf(s, sizeof s, "%s, port %d", c->nom[0] ? c->ip : "sans nom connu", c->port);
        cg_texte(&cg_p12, 226, y + 27, s, AT_DOUCE, 0, W - 250);
        mes_octets(o, sizeof o, c->recus); mes_octets(p, sizeof p, c->emis);
        snprintf(s, sizeof s, "reçu %s · envoyé %s", o, p);
        cg_texte_droite(&cg_p12, W - 30, y + 9, s, AT_ENCRE, 0);
        if (c->debit) { mes_octets(o, sizeof o, c->debit); snprintf(s, sizeof s, "%s/s", o); }
        else age(s, sizeof s, horloge > c->dernier ? horloge - c->dernier : 0);
        cg_texte_droite(&cg_p12, W - 30, y + 27, s, c->debit ? AT_ACCENT : AT_DOUCE, 0);
        y += pas;
    }
    if (clair && vue) {
        snprintf(s, sizeof s, "%d correspondant%s joint%s en clair (port 80) : lisible sur le trajet.", clair, clair > 1 ? "s" : "", clair > 1 ? "s" : "");
        cg_texte(&cg_p12, 16, H - 24, s, AT_ALERTE, 0, W - 16);
    } else {
        cg_texte(&cg_p12, 16, H - 24, "Pour couper Internet à une application, ouvrez Permissions.", AT_DOUCE, 0, W - 16);
    }
}

static void clic(int x, int y)
{
    if (y >= 11 && y < 39 && x >= 16 && x < 346) { vue = x >= 181; defile = 0; }
}
static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    (void)u; (void)mods;
    if (code == CG_T_TAB) { vue = !vue; defile = 0; }
    if (code == CG_T_BAS) defile++;
    if (code == CG_T_HAUT) defile--;
    if (code == CG_T_PAGE_BAS) defile += visibles_n;
    if (code == CG_T_PAGE_HAUT) defile -= visibles_n;
}
static void molette(int delta, int x, int y) { (void)x; (void)y; defile -= delta; }

int main(void)
{
    struct cg_app app = {
        .titre = "Connexions", .largeur = 900, .hauteur = 600, .periode_ms = 1000,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
