/*
 * ENERGIE-GUI -- ce que la machine consomme, et qui la fait travailler (ring 3).
 *
 * La puissance est celle que le processeur mesure lui-meme (processeur et carte
 * graphique integree, dans la meme puce). L'ecran, le disque et l'alimentation
 * n'y sont pas : le compteur du mur affichera davantage, et la fenetre le dit.
 *
 * Aucun watt n'est attribue a un programme : le materiel ne le mesure pas. La
 * liste donne la part de la capacite de calcul que chacun occupe, premiere cause
 * de depense. Ce que le noyau fait hors de tout programme (dessiner le bureau,
 * servir le reseau) est la difference entre la machine et ses programmes.
 *
 * Sources : /proc/bouchaud/metrics (GPU_DEVICE, CPU_DEVICE, GPU_METRICS),
 * /proc/stat, /proc/<pid>/stat.
 *
 * Journal (lu par les bancs) :
 *   ENERGIE_RELEVE puissance=<W|NA> limite= temperature= programmes=
 */
#include "client_gui.h"
#include "mesures.h"
#include "courbe.h"
#include <dirent.h>

#define MAX_PROC 512
struct valeur { uint64_t v; int ok; };
struct part { char nom[32]; uint64_t ns; int pm; };
#define SYSTEME "Bureau et système"

static struct valeur watts, limite, temp, mhz, carte;
static struct mes_histo h_watts;
static struct mes_proc procs[MAX_PROC], avant[MAX_PROC];
static int n_procs, n_avant;
/* Le calcul depuis l'ouverture, par nom de programme. */
static struct part parts[MAX_PROC];
static int n_parts;
static struct mes_cpu machine;
static uint64_t debut_ns, dernier_ns, duree_ns;
static double joules;
static uint64_t pic_w;
static int centimes = 25; /* prix du kWh, reglable */
static int depuis_ouverture, defile;

static uint64_t maintenant_ns(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000ull + (uint64_t)t.tv_nsec;
}

static int lis(const char *chemin, char *tampon, size_t taille)
{
    FILE *f = fopen(chemin, "r");
    if (!f) return -1;
    size_t n = fread(tampon, 1, taille - 1, f);
    fclose(f);
    tampon[n] = 0;
    return (int)n;
}

static struct valeur champ(const char *ligne, const char *nom)
{
    struct valeur v;
    v.v = mes_valeur(ligne, nom, &v.ok);
    return v;
}

static struct part *part_de(const char *nom)
{
    for (int i = 0; i < n_parts; i++) if (!strcmp(parts[i].nom, nom)) return &parts[i];
    if (n_parts == MAX_PROC) return 0;
    struct part *p = &parts[n_parts++];
    memset(p, 0, sizeof *p);
    snprintf(p->nom, sizeof p->nom, "%s", nom);
    return p;
}

static int cmp_part(const void *a, const void *b)
{
    const struct part *x = a, *y = b;
    if (!depuis_ouverture && x->pm != y->pm) return y->pm - x->pm;
    if (x->ns != y->ns) return x->ns < y->ns ? 1 : -1;
    return strcmp(x->nom, y->nom);
}

static void releve(void)
{
    uint64_t t = maintenant_ns(), dt = dernier_ns ? t - dernier_ns : 0;
    if (dernier_ns && dt < 900000000ull) return;
    if (!debut_ns) debut_ns = t;
    static char tampon[16384];
    char ligne[1024];
    watts.ok = limite.ok = temp.ok = mhz.ok = carte.ok = 0;
    if (lis("/proc/bouchaud/metrics", tampon, sizeof tampon) > 0) {
        if (!mes_ligne(tampon, "GPU_DEVICE ", ligne, sizeof ligne)) {
            watts = champ(ligne, "package_power_w");
            limite = champ(ligne, "power_limit_w");
            temp = champ(ligne, "package_c");
        }
        if (!mes_ligne(tampon, "GPU_METRICS ", ligne, sizeof ligne)) carte = champ(ligne, "utilization_pct");
        if (!mes_ligne(tampon, "CPU_DEVICE ", ligne, sizeof ligne)) {
            mhz = champ(ligne, "mean_mhz");
            struct valeur c = champ(ligne, "temperature_c");
            if (c.ok) temp = c;
        }
    }
    uint64_t plafond = limite.ok && limite.v ? limite.v * 3 / 2 : 65;
    mes_histo_pousse(&h_watts, watts.ok ? (int)(watts.v * 1000 / plafond) : -1);
    if (watts.ok) {
        joules += (double)watts.v * (double)dt / 1e9;
        duree_ns += dt;
        if (watts.v > pic_w) pic_w = watts.v;
    }

    unsigned coeurs = (unsigned)sysconf(_SC_NPROCESSORS_ONLN);
    memcpy(avant, procs, sizeof procs);
    n_avant = n_procs;
    n_procs = 0;
    for (int i = 0; i < n_parts; i++) parts[i].pm = 0;
    uint64_t programmes_ns = 0;
    DIR *d = opendir("/proc");
    struct dirent *e;
    while (d && (e = readdir(d)) && n_procs < MAX_PROC) {
        if (e->d_name[0] < '0' || e->d_name[0] > '9') continue;
        char chemin[300];
        snprintf(chemin, sizeof chemin, "/proc/%s/stat", e->d_name);
        struct mes_proc *p = &procs[n_procs];
        if (lis(chemin, tampon, sizeof tampon) <= 0 || mes_parse_pid_stat(tampon, p)) continue;
        n_procs++;
        const struct mes_proc *a = 0;
        for (int i = 0; i < n_avant; i++) if (avant[i].pid == p->pid) { a = &avant[i]; break; }
        int pm = a ? mes_proc_pm(a, p, dt, coeurs) : -1;
        struct part *q = part_de(p->nom);
        if (!q) continue;
        if (pm > 0) {
            uint64_t ns = (p->user + p->system - a->user - a->system) * MES_TICK_NS;
            q->pm += pm;
            q->ns += ns;
            programmes_ns += ns;
        }
    }
    if (d) closedir(d);
    if (lis("/proc/stat", tampon, sizeof tampon) > 0) {
        static struct mes_cpu un[MES_MAX_COEURS];
        struct mes_cpu av = machine;
        mes_parse_stat(tampon, &machine, un, MES_MAX_COEURS);
        int pm = dt ? mes_charge_pm(&av, &machine) : -1;
        uint64_t total_ns = pm > 0 ? (uint64_t)pm * dt / 1000 * coeurs : 0;
        struct part *q = part_de(SYSTEME);
        if (q && total_ns > programmes_ns) {
            q->ns += total_ns - programmes_ns;
            q->pm = (int)((total_ns - programmes_ns) * 1000 / (dt * coeurs));
        }
    }
    qsort(parts, (size_t)n_parts, sizeof parts[0], cmp_part);
    static int dit;
    if (dernier_ns && !dit) {
        dit = 1;
        char w[16] = "NA";
        if (watts.ok) snprintf(w, sizeof w, "%llu", (unsigned long long)watts.v);
        fprintf(stderr, "ENERGIE_RELEVE puissance=%s limite=%llu temperature=%llu programmes=%d\n", w,
                (unsigned long long)limite.v, (unsigned long long)temp.v, n_parts);
    }
    dernier_ns = t;
}

static void virgule(char *s, size_t n, double v, int decimales, const char *unite)
{
    snprintf(s, n, "%.*f %s", decimales, v, unite);
    for (char *c = s; *c; c++) if (*c == '.') *c = ',';
}

static void tuile(int x, int y, int l, const char *nom, const char *valeur, const char *detail)
{
    at_carte(cg_toile(), x, y, l, 84);
    cg_texte(&cg_p12, x + 14, y + 11, nom, AT_DOUCE, 0, x + l - 10);
    cg_texte(&cg_p16, x + 14, y + 30, valeur, AT_ENCRE, 1, x + l - 10);
    cg_texte(&cg_p12, x + 14, y + 58, detail, AT_DOUCE, 0, x + l - 8);
}

static int Y_LISTE = 330;

static void dessine(uint32_t l, uint32_t h)
{
    releve();
    int W = (int)l, H = (int)h, m = 16;
    const struct at_toile *t = cg_toile();
    char s[96], d[96];
    cg_boite(0, 0, W, H, AT_CONTENU);

    /* La puissance, maintenant et depuis deux minutes. */
    at_carte(t, m, m, W - 2 * m, 172);
    cg_texte(&cg_p12, m + 16, m + 13, "Puissance du processeur et de la carte graphique", AT_DOUCE, 0, W - 180);
    if (watts.ok) snprintf(s, sizeof s, "%llu W", (unsigned long long)watts.v);
    else snprintf(s, sizeof s, "Non mesurée ici");
    cg_texte(&cg_p16, m + 16, m + 34, s, AT_ENCRE, 1, W - 180);
    if (watts.ok && limite.ok && limite.v) {
        const char *mot = watts.v * 4 < limite.v ? "Au repos" : watts.v < limite.v ? "Au travail" : "À sa limite";
        uint32_t c = watts.v * 4 < limite.v ? AT_SUCCES : watts.v < limite.v ? AT_ACCENT : AT_ALERTE;
        cg_texte_droite(&cg_p13, W - m - 16, m + 14, mot, c, 1);
        snprintf(d, sizeof d, "limite %llu W", (unsigned long long)limite.v);
        cg_texte_droite(&cg_p12, W - m - 16, m + 36, d, AT_DOUCE, 0);
    }
    courbe(m + 14, m + 64, W - 2 * m - 28, 94, &h_watts, AT_ACCENT);

    /* Ce que cela represente. */
    int y = m + 184, lt = (W - 2 * m - 30) / 4;
    double heures = (double)duree_ns / 3.6e12, moyenne = duree_ns ? joules * 1e9 / (double)duree_ns : 0;
    if (duree_ns) virgule(s, sizeof s, moyenne, 1, "W"); else snprintf(s, sizeof s, "N/A");
    snprintf(d, sizeof d, "pointe %llu W", (unsigned long long)pic_w);
    tuile(m, y, lt, "Moyenne", s, duree_ns ? d : "");
    if (duree_ns) virgule(s, sizeof s, joules / 3600, 2, "Wh"); else snprintf(s, sizeof s, "N/A");
    unsigned minutes = (unsigned)(heures * 60);
    snprintf(d, sizeof d, "en %u min de mesure", minutes);
    tuile(m + lt + 10, y, lt, "Consommé", s, duree_ns ? d : "");
    /* 24 h par jour a cette moyenne : 30,4 jours par mois. */
    if (duree_ns) virgule(s, sizeof s, moyenne * 24 * 30.4 / 1000 * centimes / 100, 2, "€/mois"); else snprintf(s, sizeof s, "N/A");
    tuile(m + 2 * (lt + 10), y, lt, "À ce rythme", s, duree_ns ? "allumé 24 h/24" : "");
    if (temp.ok) snprintf(s, sizeof s, "%llu °C", (unsigned long long)temp.v); else snprintf(s, sizeof s, "N/A");
    if (mhz.ok) virgule(d, sizeof d, (double)mhz.v / 1000, 2, "GHz en moyenne"); else d[0] = 0;
    tuile(m + 3 * (lt + 10), y, lt, "Température", s, d);

    /* Le tarif, reglable. */
    y += 96;
    snprintf(s, sizeof s, "Tarif : 0,%02d € le kWh", centimes);
    cg_texte(&cg_p12, m + 74, y + 6, s, AT_DOUCE, 0, W / 2);
    at_bouton(t, &cg_p13, m, y, 30, 26, "-", AT_NORMAL);
    at_bouton(t, &cg_p13, m + 34, y, 30, 26, "+", AT_NORMAL);
    static const char *const vues[] = { "Maintenant", "Depuis l'ouverture" };
    at_segments(t, &cg_p12, W - m - 300, y, 300, 26, vues, 2, depuis_ouverture);

    /* Qui travaille. */
    Y_LISTE = y + 38;
    int bas = H - 34;
    at_carte(t, m, Y_LISTE, W - 2 * m, bas - Y_LISTE);
    cg_texte(&cg_p13, m + 16, Y_LISTE + 10, "Qui fait travailler la machine", AT_ENCRE, 1, W - 200);
    if (carte.ok) {
        snprintf(s, sizeof s, "carte graphique occupée à %llu %%", (unsigned long long)carte.v);
        cg_texte_droite(&cg_p12, W - m - 16, Y_LISTE + 12, s, AT_DOUCE, 0);
    }
    /* Une jauge pleine vaut au moins 5 % de la machine : le repos ne se dessine pas plein. */
    uint64_t capacite = (dernier_ns - debut_ns) * (uint64_t)sysconf(_SC_NPROCESSORS_ONLN) / 1000, plus = depuis_ouverture ? capacite * 50 + 1 : 50;
    for (int i = 0; i < n_parts; i++) {
        uint64_t v = depuis_ouverture ? parts[i].ns : (uint64_t)parts[i].pm;
        if (v > plus) plus = v;
    }
    int visibles = (bas - Y_LISTE - 44) / 26, utiles = 0;
    for (int i = 0; i < n_parts; i++) utiles += (depuis_ouverture ? parts[i].ns : (uint64_t)parts[i].pm) > 0;
    if (defile > utiles - visibles) defile = utiles - visibles;
    if (defile < 0) defile = 0;
    if (!utiles) cg_texte(&cg_p13, m + 16, Y_LISTE + 44, "Presque rien : la machine se repose.", AT_DOUCE, 0, W - 40);
    for (int i = 0; i < visibles && i + defile < utiles; i++) {
        const struct part *p = &parts[i + defile];
        int yl = Y_LISTE + 40 + i * 26;
        uint64_t v = depuis_ouverture ? p->ns : (uint64_t)p->pm;
        cg_texte(&cg_p13, m + 16, yl, p->nom, AT_ENCRE, 0, m + 220);
        at_jauge(t, m + 232, yl + 6, W - 2 * m - 330, 6, (int)(v * 1000 / plus), AT_ACCENT);
        mes_pm(s, sizeof s, (int)(depuis_ouverture ? (capacite ? v / capacite : 0) : v));
        cg_texte_droite(&cg_p13, W - m - 16, yl, s, AT_ENCRE, 1);
    }
    cg_texte(&cg_p12, m, H - 24, "Mesure de la puce seule : l'écran, le disque et l'alimentation s'y ajoutent. "
             "100 % : tous les cœurs occupés.", AT_DOUCE, 0, W - m);
}

static void clic(int x, int y)
{
    int yt = 16 + 184 + 96, W = (int)cg_l;
    if (y >= yt && y < yt + 26) {
        if (x >= 16 && x < 46 && centimes > 1) centimes--;
        if (x >= 50 && x < 80 && centimes < 99) centimes++;
        if (x >= W - 316 && x < W - 16) { depuis_ouverture = x >= W - 166; defile = 0; qsort(parts, (size_t)n_parts, sizeof parts[0], cmp_part); }
    }
}

static void touche(uint32_t code, uint32_t u, uint32_t mods)
{
    (void)u; (void)mods;
    if (code == CG_T_TAB) { depuis_ouverture = !depuis_ouverture; defile = 0; qsort(parts, (size_t)n_parts, sizeof parts[0], cmp_part); }
    if (code == CG_T_BAS) defile++;
    if (code == CG_T_HAUT && defile) defile--;
}

static void molette(int delta, int x, int y) { (void)x; (void)y; defile -= delta; }

int main(void)
{
    struct cg_app app = {
        .titre = "Énergie", .largeur = 860, .hauteur = 640, .periode_ms = 1000,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
