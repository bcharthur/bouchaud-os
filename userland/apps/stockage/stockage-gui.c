/*
 * STOCKAGE-GUI -- ce qui prend la place, dossier par dossier (ring 3).
 *
 * Un fil parcourt le dossier ouvert et additionne la taille des fichiers sous
 * chacun de ses elements ; la fenetre se remplit au fur et a mesure. Les liens
 * ne sont pas suivis, et les dossiers fabriques par le noyau (/proc, /dev, /sys)
 * sont ignores : ils ne prennent pas de place.
 *
 * LECTURE SEULE : rien n'est efface d'ici. Supprimer se fait dans Fichiers.
 *
 * Journal (lu par les bancs) :
 *   STOCKAGE_FINI chemin= octets= fichiers= elements=
 */
#include "client_gui.h"
#include "mesures.h"
#include <dirent.h>
#include <pthread.h>
#include <sys/stat.h>
#include <sys/statvfs.h>

#define MAX 512
#define GROS 40
#define CHEMIN 1024
struct element { char nom[256]; uint64_t octets, fichiers; int dossier; };
struct gros { char chemin[CHEMIN]; uint64_t octets; };

static pthread_mutex_t verrou = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t change = PTHREAD_COND_INITIALIZER;
static struct element elements[MAX];
static struct gros gros[GROS];
static int n, n_gros, fini, illisibles;
static char courant[CHEMIN] = "/";
static unsigned generation = 1; /* change a chaque dossier ouvert */

static int defile, vue;
static struct { int y, i; } rangees[64];
static int n_rangees;

static int virtuel(const char *c) { return !strcmp(c, "/proc") || !strcmp(c, "/dev") || !strcmp(c, "/sys"); }

static int joint(char *sortie, const char *a, const char *b)
{
    return snprintf(sortie, CHEMIN, "%s%s%s", a, a[1] ? "/" : "", b) < CHEMIN;
}

/* Sous le verrou : un fichier parmi les plus gros. */
static void retient_gros(const char *chemin, uint64_t octets)
{
    int i = n_gros;
    if (n_gros == GROS) { if (gros[GROS - 1].octets >= octets) return; i = GROS - 1; } else n_gros++;
    while (i > 0 && gros[i - 1].octets < octets) { gros[i] = gros[i - 1]; i--; }
    snprintf(gros[i].chemin, CHEMIN, "%s", chemin);
    gros[i].octets = octets;
}

/* Rend 0 si un autre dossier a ete ouvert entre-temps. */
static int parcourt(const char *chemin, int element, unsigned g, int profondeur)
{
    if (virtuel(chemin) || profondeur > 48) return 1;
    DIR *d = opendir(chemin);
    if (!d) {
        pthread_mutex_lock(&verrou);
        if (g == generation) illisibles++;
        pthread_mutex_unlock(&verrou);
        return 1;
    }
    char *enfant = malloc(CHEMIN);
    int suite = enfant != 0;
    struct dirent *e;
    while (suite && (e = readdir(d))) {
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        struct stat st;
        if (!joint(enfant, chemin, e->d_name) || lstat(enfant, &st)) continue;
        int dossier = S_ISDIR(st.st_mode), i = element;
        pthread_mutex_lock(&verrou);
        suite = g == generation;
        if (suite && i < 0) {
            /* Premier niveau : un element de la liste ; au-dela, on additionne au dernier. */
            i = n < MAX ? n++ : MAX - 1;
            if (!elements[i].nom[0]) {
                snprintf(elements[i].nom, sizeof elements[i].nom, "%s", e->d_name);
                elements[i].dossier = dossier;
            }
        }
        if (suite && S_ISREG(st.st_mode)) {
            elements[i].octets += (uint64_t)st.st_size;
            elements[i].fichiers++;
            retient_gros(enfant, (uint64_t)st.st_size);
        }
        pthread_mutex_unlock(&verrou);
        if (suite && dossier) suite = parcourt(enfant, i, g, profondeur + 1);
    }
    free(enfant);
    closedir(d);
    return suite;
}

static void *fil(void *rien)
{
    (void)rien;
    unsigned faite = 0;
    for (;;) {
        char chemin[CHEMIN];
        pthread_mutex_lock(&verrou);
        while (generation == faite) pthread_cond_wait(&change, &verrou);
        faite = generation;
        memset(elements, 0, sizeof elements);
        n = n_gros = fini = illisibles = 0;
        memcpy(chemin, courant, sizeof chemin);
        pthread_mutex_unlock(&verrou);
        if (!parcourt(chemin, -1, faite, 0)) continue;
        pthread_mutex_lock(&verrou);
        if (faite == generation) {
            uint64_t o = 0, f = 0;
            for (int i = 0; i < n; i++) { o += elements[i].octets; f += elements[i].fichiers; }
            fini = 1;
            fprintf(stderr, "STOCKAGE_FINI chemin=%s octets=%llu fichiers=%llu elements=%d\n", chemin,
                    (unsigned long long)o, (unsigned long long)f, n);
        }
        pthread_mutex_unlock(&verrou);
    }
    return 0;
}

/* Sous le verrou. */
static void ouvre(const char *chemin)
{
    char c[CHEMIN];
    snprintf(c, sizeof c, "%s", chemin);
    memcpy(courant, c, sizeof c);
    generation++;
    n = n_gros = fini = 0;
    defile = 0;
    pthread_cond_signal(&change);
}

static void remonte(void)
{
    char c[CHEMIN];
    snprintf(c, sizeof c, "%s", courant);
    char *b = strrchr(c, '/');
    if (!b || !c[1]) return;
    if (b == c) b[1] = 0; else *b = 0;
    ouvre(c);
}

static int cmp(const void *a, const void *b)
{
    const struct element *x = &elements[*(const int *)a], *y = &elements[*(const int *)b];
    if (x->octets != y->octets) return x->octets < y->octets ? 1 : -1;
    return strcmp(x->nom, y->nom);
}

/* Ce que contient un dossier du systeme, en clair. */
static const char *explication(const char *nom)
{
    static const char *const t[][2] = {
        { "usr", "programmes et bibliothèques" }, { "bin", "programmes du système" }, { "lib", "bibliothèques" },
        { "home", "vos dossiers" }, { "root", "vos dossiers" }, { "tmp", "fichiers temporaires" }, { "etc", "réglages" },
        { "var", "données des programmes" }, { "opt", "applications installées" }, { "boot", "démarrage" },
        { "data", "vos données" }, { "applications", "applications installées" }, { "wine", "programmes Windows" },
    };
    if (courant[1]) return "";
    for (size_t i = 0; i < sizeof t / sizeof *t; i++) if (!strcmp(t[i][0], nom)) return t[i][1];
    return "";
}

static void dessine(uint32_t l, uint32_t h)
{
    int W = (int)l, H = (int)h;
    const struct at_toile *t = cg_toile();
    char s[160], o[32], q[32];
    cg_boite(0, 0, W, H, AT_CONTENU);
    at_barre(t, 0, 50, 0);
    pthread_mutex_lock(&verrou);
    at_bouton(t, &cg_p13, 16, 11, 90, 28, "Remonter", courant[1] ? AT_NORMAL : AT_INACTIF);
    cg_texte(&cg_p14, 120, 16, courant[1] ? courant : "Tout le disque", AT_ENCRE, 1, W - 290);
    static const char *const vues[] = { "Dossiers", "Gros fichiers" };
    at_segments(t, &cg_p12, W - 266, 11, 250, 28, vues, 2, vue);

    /* La place de la zone sauvegardee, seule ou le systeme ecrit durablement. A la
     * racine, `statvfs` rend la memoire vive : ce n'est pas un disque. */
    struct statvfs v;
    int y = 62;
    at_carte(t, 16, y, W - 32, 66);
    uint64_t total = 0, fichiers = 0;
    for (int i = 0; i < n; i++) { total += elements[i].octets; fichiers += elements[i].fichiers; }
    mes_octets(o, sizeof o, total);
    snprintf(s, sizeof s, "%s dans %llu fichier%s%s", o, (unsigned long long)fichiers, fichiers > 1 ? "s" : "",
             fini ? "" : ", calcul en cours…");
    cg_texte(&cg_p14, 30, y + 11, s, AT_ENCRE, 1, W / 2);
    if (!statvfs("/persist", &v) && v.f_blocks) {
        uint64_t bloc = v.f_frsize ? v.f_frsize : v.f_bsize;
        mes_octets(o, sizeof o, v.f_bavail * bloc); mes_octets(q, sizeof q, v.f_blocks * bloc);
        snprintf(s, sizeof s, "Zone sauvegardée : %s libres sur %s", o, q);
        cg_texte_droite(&cg_p12, W - 30, y + 14, s, AT_DOUCE, 0);
        int pm = (int)((v.f_blocks - v.f_bfree) * 1000 / v.f_blocks);
        at_jauge(t, 30, y + 44, W - 60, 8, pm, pm > 900 ? AT_DANGER : pm > 750 ? AT_ALERTE : AT_ACCENT);
    }

    y += 78;
    int bas = H - 34, pas = 34, visibles = (bas - y) / pas;
    static int ordre[MAX];
    int nb = vue ? n_gros : n;
    if (!vue) { for (int i = 0; i < n; i++) ordre[i] = i; qsort(ordre, (size_t)n, sizeof ordre[0], cmp); }
    uint64_t plus = vue ? (n_gros ? gros[0].octets : 1) : (n ? elements[ordre[0]].octets : 1);
    if (!plus) plus = 1;
    if (defile > nb - visibles) defile = nb - visibles;
    if (defile < 0) defile = 0;
    n_rangees = 0;
    for (int r = 0; r < visibles && r + defile < nb && n_rangees < 64; r++, y += pas) {
        int i = vue ? r + defile : ordre[r + defile];
        uint64_t octets = vue ? gros[i].octets : elements[i].octets;
        int ouvrable = !vue && elements[i].dossier;
        if (ouvrable && at_zone(16, y, W - 32, pas)) at_choisie(t, 16, y, W - 32, pas - 2);
        rangees[n_rangees].y = y; rangees[n_rangees++].i = ouvrable ? i : -1;
        mes_octets(o, sizeof o, octets);
        if (vue) {
            cg_texte(&cg_p13, 30, y + 8, gros[i].chemin, AT_ENCRE, 0, W - 130);
        } else {
            cg_texte(&cg_p13, 30, y + 8, elements[i].nom, AT_ENCRE, ouvrable, 250);
            cg_texte(&cg_p12, 262, y + 9, explication(elements[i].nom), AT_DOUCE, 0, 450);
            at_jauge(t, 460, y + 13, W - 460 - 180, 6, (int)(octets * 1000 / plus), AT_ACCENT);
            snprintf(s, sizeof s, "%llu %%", (unsigned long long)(total ? (octets * 100 + total / 2) / total : 0));
            cg_texte_droite(&cg_p12, W - 128, y + 9, s, AT_DOUCE, 0);
        }
        cg_texte_droite(&cg_p13, W - 30, y + 8, o, AT_ENCRE, 1);
    }
    if (!nb) cg_texte(&cg_p13, 30, y + 10, fini ? "Ce dossier ne contient aucun fichier." : "Lecture du dossier…", AT_DOUCE, 0, W - 30);
    if (illisibles) snprintf(s, sizeof s, "%d dossier%s illisible%s, non compté%s.", illisibles, illisibles > 1 ? "s" : "",
                             illisibles > 1 ? "s" : "", illisibles > 1 ? "s" : "");
    else snprintf(s, sizeof s, "Cliquez sur un dossier pour l'ouvrir. Rien n'est effacé d'ici.");
    cg_texte(&cg_p12, 16, H - 24, s, illisibles ? AT_ALERTE : AT_DOUCE, 0, W - 16);
    pthread_mutex_unlock(&verrou);
}

static void clic(int x, int y)
{
    int W = (int)cg_l;
    pthread_mutex_lock(&verrou);
    if (y >= 11 && y < 39) {
        if (x >= 16 && x < 106) remonte();
        else if (x >= W - 266 && x < W - 16) { vue = x >= W - 141; defile = 0; }
    }
    for (int r = 0; r < n_rangees; r++) {
        int i = rangees[r].i;
        if (y < rangees[r].y || y >= rangees[r].y + 34 || i < 0 || i >= n || x < 16 || x >= W - 16) continue;
        char c[CHEMIN];
        if (joint(c, courant, elements[i].nom) && !virtuel(c)) ouvre(c);
        break;
    }
    pthread_mutex_unlock(&verrou);
}

static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    (void)u; (void)mods;
    if (code == CG_T_RETOUR) { pthread_mutex_lock(&verrou); remonte(); pthread_mutex_unlock(&verrou); }
    if (code == CG_T_TAB) { vue = !vue; defile = 0; }
    if (code == CG_T_BAS) defile++;
    if (code == CG_T_HAUT) defile--;
}
static void molette(int delta, int x, int y) { (void)x; (void)y; defile -= delta; }

int main(int argc, char **argv)
{
    if (argc > 1 && argv[1][0] == '/') snprintf(courant, sizeof courant, "%s", argv[1]);
    pthread_t f;
    if (pthread_create(&f, 0, fil, 0)) return 1;
    struct cg_app app = {
        .titre = "Stockage", .largeur = 900, .hauteur = 620, .periode_ms = 400,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
