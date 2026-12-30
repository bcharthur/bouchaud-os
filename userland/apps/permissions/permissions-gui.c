/*
 * PERMISSIONS-GUI -- ce que chaque application a le droit de faire (ring 3).
 *
 * Une ligne par application installee, un interrupteur par permission, et le
 * journal de ce qu'elles ont demande, utilise ou tente.
 *
 * Source : /proc/bouchaud/permissions (src/kernel/security/permissions.rs) :
 *   application=numero installee nom, puis pour chaque permission : etat fois,
 *   puis les octets qu'elle a ranges dans son dossier prive, et son editeur
 *   (systeme, cle:…, empreinte:…, ou « - » avant son premier lancement), et 1
 *   si la personne a coupe ses avis
 *   journal=il_y_a_s permission evenement fois application objet
 *
 * Action : message ActionPermission (13) au bureau, qui n'obeit qu'a ce
 * programme et seulement s'il a le foyer : numero (u16), permission, accordee.
 * accordee = 0 et la permission 0xFF : supprime les donnees de l'application ;
 * 0xFE : la desinstalle, donnees et acces compris (si installee = 2).
 * 0xFD : ses avis, montres (1) ou non (0).
 *
 * Journal (lu par les bancs) :
 *   PERMISSIONS_RELEVE applications= journal=
 *   PERMISSIONS_BOUTON application= permission= etat= x= y=
 *   PERMISSIONS_DONNEES application= octets= sure= x= y=
 *   PERMISSIONS_RETRAIT application= sure= x= y=   (desinstaller)
 *   PERMISSIONS_AVIS application= montres= x= y=
 *   PERMISSIONS_DEMANDE application= permission= accordee=
 */
#include "client_gui.h"

#define ACTION_PERMISSION 13u
#define N_PERM 5
#define VOISINAGE (N_PERM - 1) /* applications natives seulement ; en fin de ligne du releve */
/* Zones d'une ligne qui ne sont pas des permissions. */
enum { SES_AVIS = N_PERM, SES_DONNEES, ELLE_MEME };
#define N_COL (N_PERM + 1) /* les permissions, puis les avis */
#define G 360 /* la part gauche d'une ligne : nom, etat, boutons */

static const char *const cles[N_PERM] = { "reseau", "fichiers", "cles", "graphique", "voisinage" };
static const char *const titres[N_COL] = { "Internet", "Mes fichiers", "Clés USB", "Carte 3D", "Réseau local", "Avis et son" };

enum etat { DEMANDER, PERMISE, REFUSEE };
struct appli { unsigned numero; int installee, native, muette; char nom[72], editeur[24]; enum etat etat[N_PERM]; unsigned long long fois[N_PERM], octets; };
struct ligne { unsigned long long age; int perm; char quoi[16], nom[72], objet[200]; unsigned fois; };
/* Une application native est un fichier `NOM.bo` : la personne connait NOM. */
static int sans_suffixe(char *nom) { size_t n = strlen(nom); int bo = n > 3 && !strcmp(nom + n - 3, ".bo"); if (bo) nom[n - 3] = 0; return bo; }

static struct appli applis[128];
static struct ligne lignes[200];
static int n_applis, n_lignes, page, defile, lu;

struct zone { int x, y, l, h, page, appli, perm; };
static struct zone zones[160];
static int n_zones;

static char *champ(char **s)
{
    char *d = *s, *t = strchr(d, '\t');
    if (t) { *t = 0; *s = t + 1; } else *s = d + strlen(d);
    return d;
}
#define COPIE(dest, s) snprintf(dest, sizeof dest, "%s", s)

static void droit(struct appli *a, int p, char **l)
{
    char *e = champ(l);
    a->etat[p] = !strcmp(e, "permise") ? PERMISE : !strcmp(e, "refusee") ? REFUSEE : DEMANDER;
    a->fois[p] = strtoull(champ(l), 0, 10);
}

static void releve(void)
{
    static char t[131072];
    FILE *f = fopen("/proc/bouchaud/permissions", "r");
    if (!f) return;
    size_t n = fread(t, 1, sizeof t - 1, f);
    fclose(f);
    t[n] = 0;
    lu = 1;
    n_applis = n_lignes = 0;
    for (char *s = t; *s;) {
        char *fin = strchr(s, '\n'), *l = s;
        if (fin) { *fin = 0; s = fin + 1; } else s += strlen(s);
        if (!strncmp(l, "application=", 12) && n_applis < 128) {
            struct appli *a = &applis[n_applis++]; l += 12;
            a->numero = (unsigned)strtoul(champ(&l), 0, 10); a->installee = atoi(champ(&l)); COPIE(a->nom, champ(&l)); a->native = sans_suffixe(a->nom);
            for (int p = 0; p < VOISINAGE; p++) droit(a, p, &l);
            a->octets = strtoull(champ(&l), 0, 10);
            COPIE(a->editeur, champ(&l));
            a->muette = atoi(champ(&l));
            droit(a, VOISINAGE, &l);
        } else if (!strncmp(l, "journal=", 8) && n_lignes < 200) {
            struct ligne *j = &lignes[n_lignes]; l += 8;
            j->age = strtoull(champ(&l), 0, 10);
            char *p = champ(&l);
            for (j->perm = 0; j->perm < N_PERM && strcmp(cles[j->perm], p); j->perm++) { }
            COPIE(j->quoi, champ(&l)); j->fois = (unsigned)strtoul(champ(&l), 0, 10);
            COPIE(j->nom, champ(&l)); sans_suffixe(j->nom); COPIE(j->objet, champ(&l));
            if (j->perm < N_PERM) n_lignes++;
        }
    }
    static int va = -1, vl = -1;
    if (va != n_applis || vl != n_lignes) {
        fprintf(stderr, "PERMISSIONS_RELEVE applications=%d journal=%d\n", n_applis, n_lignes);
        va = n_applis; vl = n_lignes;
    }
}

static void demande(const struct appli *a, int perm, int accordee)
{
    uint8_t c[4] = { (uint8_t)a->numero, (uint8_t)(a->numero >> 8), (uint8_t)perm, (uint8_t)accordee };
    cg__envoie(ACTION_PERMISSION, c, sizeof c);
    fprintf(stderr, "PERMISSIONS_DEMANDE application=%u permission=%s accordee=%d\n", a->numero, cles[perm], accordee);
}

static void regle_avis(const struct appli *a)
{
    uint8_t c[4] = { (uint8_t)a->numero, (uint8_t)(a->numero >> 8), 0xFD, (uint8_t)a->muette };
    cg__envoie(ACTION_PERMISSION, c, sizeof c);
}

/* Supprimer se confirme sur place : le premier clic arme le bouton, un second,
 * distinct, l'exécute. Armé, il se désarme seul. */
#define ENTETE 118 /* fin des titres de colonnes */
#define ARME_MIN_MS 500
#define ARME_MAX_MS 5000
static unsigned arme;
static int arme_quoi;
static long long arme_ms;
static long long instant(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000LL + t.tv_nsec / 1000000; }

static int armee(const struct appli *a, int quoi) { return arme && arme == a->numero && arme_quoi == quoi && instant() - arme_ms < ARME_MAX_MS; }

static void supprime(const struct appli *a, int quoi)
{
    if (!armee(a, quoi)) { arme = a->numero; arme_quoi = quoi; arme_ms = instant(); return; }
    if (instant() - arme_ms < ARME_MIN_MS) return;
    arme = 0;
    uint8_t c[4] = { (uint8_t)a->numero, (uint8_t)(a->numero >> 8), quoi == ELLE_MEME ? 0xFE : 0xFF, 0 };
    cg__envoie(ACTION_PERMISSION, c, sizeof c);
    fprintf(stderr, "PERMISSIONS_%s_DEMANDE application=%u\n", quoi == ELLE_MEME ? "RETRAIT" : "DONNEES", a->numero);
}

static void taille(char *s, size_t n, unsigned long long o)
{
    if (o < 1000) snprintf(s, n, "%llu o", o);
    else if (o < 1000000) snprintf(s, n, "%llu Ko", (o + 500) / 1000);
    else snprintf(s, n, "%llu,%llu Mo", o / 1000000, o / 100000 % 10);
}

/* --- dessin ------------------------------------------------------------------ */

static void zone(int x, int y, int l, int h, int pg, int a, int p)
{ if (n_zones < 160) zones[n_zones++] = (struct zone){ x, y, l, h, pg, a, p }; }

/* Vert : permis. Rouge : refuse. Gris : jamais decide, donc refuse, et la
 * question se posera. */
static void interrupteur(int cx, int y, enum etat e)
{
    const struct at_toile *t = cg_toile();
    int x = cx - 21, allume = e == PERMISE;
    at_pave(t, x, y, 42, 22, 11, allume ? AT_SUCCES : AT_VOILE, allume ? 255 : 46);
    at_pave(t, allume ? x + 22 : x + 2, y + 2, 18, 18, 9, allume ? AT_SUR_ACCENT : e == REFUSEE ? AT_DANGER : AT_TENUE, 255);
}

static void bouton_sur(int x, int y, int l, const struct appli *a, int i, int quoi, const char *s)
{
    int sur = armee(a, quoi);
    at_bouton(cg_toile(), &cg_p12, x, y, l, 21, sur ? "Confirmer" : s, sur ? AT_DESTRUCTIF : AT_NORMAL);
    zone(x - 4, y - 5, l + 8, 30, -1, i, quoi);
}

static void nom_court(int x, int y, const char *s, int xmax) { at_ecrit_court(cg_toile(), &cg_p14, x, y, s, AT_ENCRE, 1, xmax); }

/* Les titres restent en place : sans eux, un interrupteur ne dit pas ce qu'il
 * permet. */
static void dessine_titres(int W)
{
    int x = 16, col = (W - 32 - G) / N_COL;
    cg_boite(0, 88, W, ENTETE - 88, AT_CONTENU);
    for (int p = 0; p < N_COL; p++) {
        int cx = x + G + col * p + col / 2, l = atelier_largeur(&cg_p12, titres[p]);
        cg_texte(&cg_p12, cx - l / 2, 96, titres[p], AT_DOUCE, 1, W);
    }
}

static int dessine_applis(int y, int W)
{
    const struct at_toile *t = cg_toile();
    int x = 16, L = W - 32, col = (L - G) / N_COL;
    if (!n_applis) {
        cg_texte(&cg_p14, x, y + 8, lu ? "Aucune application téléchargée." : "Le relevé du système est illisible.", AT_ENCRE, 1, W);
        cg_texte(&cg_p13, x, y + 34, "Installez un programme Linux ou Windows depuis Logiciels : il apparaîtra ici, sans aucun droit.", AT_DOUCE, 0, W - 16);
        return y + 70;
    }
    y += 24; /* la place de `dessine_titres` */
    for (int i = 0; i < n_applis; i++, y += 62) {
        const struct appli *a = &applis[i];
        char s[120];
        int permises = 0;
        at_carte(t, x, y, L, 54);
        /* D'où elle vient : sa clé abrégée distingue deux éditeurs. */
        const char *e0 = a->editeur;
        char de[40] = "";
        if (!strcmp(e0, "systeme")) snprintf(de, sizeof de, "du système");
        else if (!strncmp(e0, "cle:", 4)) snprintf(de, sizeof de, "signée %.4s", e0 + 4);
        else if (!strncmp(e0, "empreinte:", 10)) snprintf(de, sizeof de, "non signée");
        int ld = de[0] ? atelier_largeur(&cg_p12, de) : 0;
        nom_court(x + 14, y + 9, a->nom, x + G - 14 - ld);
        if (ld) cg_texte(&cg_p12, x + G - 6 - ld, y + 10, de, AT_DOUCE, 0, x + G);
        for (int p = 0; p < N_PERM; p++) permises += a->etat[p] == PERMISE;
        if (!a->installee) snprintf(s, sizeof s, "Désinstallée");
        else if (!permises) snprintf(s, sizeof s, "Aucun accès");
        else snprintf(s, sizeof s, "%d accès permis", permises);
        if (a->octets) {
            size_t k = strlen(s);
            memcpy(s + k, " · ", 5);
            taille(s + k + 4, sizeof s - k - 4, a->octets);
            bouton_sur(x + (a->installee == 2 ? 176 : 276), y + 27, 78, a, i, SES_DONNEES, "Effacer");
        }
        if (a->installee == 2) bouton_sur(x + 262, y + 27, 92, a, i, ELLE_MEME, "Désinstaller");
        cg_texte(&cg_p12, x + 14, y + 30, s, permises ? AT_ENCRE : AT_DOUCE, 0, x + 174);
        for (int p = 0; p < N_PERM; p++) {
            if (p == VOISINAGE && !a->native) continue;
            int cx = x + G + col * p + col / 2;
            interrupteur(cx, y + 9, a->etat[p]);
            const char *e = a->etat[p] == PERMISE ? (a->fois[p] ? "utilisé" : "permis") : a->etat[p] == REFUSEE ? "refusé" : "demandera";
            int l = atelier_largeur(&cg_p12, e);
            cg_texte(&cg_p12, cx - l / 2, y + 34, e, a->etat[p] == REFUSEE ? AT_DANGER : AT_DOUCE, 0, W);
            zone(cx - col / 2, y, col, 54, -1, i, p);
        }
        /* Les autres programmes n'ont pas d'avis : rien a regler. */
        if (a->native) {
            int cx = x + G + col * SES_AVIS + col / 2;
            const char *e = a->muette ? "coupés" : "montrés";
            interrupteur(cx, y + 9, a->muette ? DEMANDER : PERMISE);
            cg_texte(&cg_p12, cx - atelier_largeur(&cg_p12, e) / 2, y + 34, e, AT_DOUCE, 0, W);
            zone(cx - col / 2, y, col, 54, -1, i, SES_AVIS);
        }
    }
    return y;
}

static void il_y_a(char *s, size_t n, unsigned long long a)
{
    if (a < 5) snprintf(s, n, "à l'instant");
    else if (a < 60) snprintf(s, n, "il y a %llu s", a);
    else if (a < 3600) snprintf(s, n, "il y a %llu min", a / 60);
    else snprintf(s, n, "il y a %llu h", a / 3600);
}

static int dessine_journal(int y, int W, int H)
{
    static const char *const objets[N_PERM] = { "à Internet", "à vos fichiers", "à vos clés USB", "à la carte graphique", "à votre réseau local" };
    const struct at_toile *t = cg_toile();
    int x = 16;
    if (!n_lignes) { cg_texte(&cg_p14, x, y + 8, "Rien à signaler depuis le démarrage.", AT_ENCRE, 1, W); return y + 40; }
    for (int i = 0; i < n_lignes; i++, y += 46) {
        const struct ligne *j = &lignes[i];
        if (y > H || y < 30) continue;
        char s[360], q[40];
        uint32_t c = AT_DOUCE;
        const char *o = objets[j->perm];
        if (!strcmp(j->quoi, "autorise")) { snprintf(s, sizeof s, "Vous avez permis l'accès %s", o); c = AT_SUCCES; }
        else if (!strcmp(j->quoi, "refuse")) { snprintf(s, sizeof s, "Vous avez refusé l'accès %s", o); c = AT_DANGER; }
        else if (!strcmp(j->quoi, "retire")) { snprintf(s, sizeof s, "Vous avez retiré l'accès %s", o); c = AT_DANGER; }
        else if (!strcmp(j->quoi, "sans-reponse")) { snprintf(s, sizeof s, "Question restée sans réponse, donc refusé : accès %s", o); c = AT_ALERTE; }
        else if (!strcmp(j->quoi, "bloque")) { snprintf(s, sizeof s, "Accès %s bloqué", o); c = AT_DANGER; }
        else if (!strcmp(j->quoi, "choisi")) { snprintf(s, sizeof s, "Vous lui avez choisi ce fichier, et lui seul"); c = AT_SUCCES; }
        else { snprintf(s, sizeof s, "A utilisé son accès %s", o); c = AT_ACCENT; }
        at_pave(t, x, y + 6, 8, 8, 4, c, 255);
        at_ecrit_court(t, &cg_p13, x + 20, y, j->nom, AT_ENCRE, 1, x + 200);
        at_ecrit_court(t, &cg_p13, x + 210, y, s, AT_ENCRE, 0, W - 130);
        at_ecrit_court(t, &cg_p12, x + 210, y + 19, j->objet, AT_DOUCE, 0, W - 130);
        il_y_a(q, sizeof q, j->age);
        cg_texte_droite(&cg_p12, W - 16, y + 1, q, AT_DOUCE, 0);
        if (j->fois > 1) { snprintf(q, sizeof q, "%u fois", j->fois); cg_texte_droite(&cg_p12, W - 16, y + 19, q, AT_DOUCE, 0); }
    }
    return y;
}

static void dessine(uint32_t l, uint32_t h)
{
    static const char *const onglets[2] = { "Applications", "Journal" };
    int W = (int)l, H = (int)h;
    releve();
    n_zones = 0;
    cg_boite(0, 0, W, H, AT_CONTENU);
    int fin = page ? dessine_journal(98 - defile, W, H) : dessine_applis(98 - defile, W);
    /* L'en-tete passe devant la liste qui defile. */
    cg_boite(0, 0, W, 88, AT_CONTENU);
    if (!page && n_applis) dessine_titres(W);
    cg_texte(&cg_p16, 16, 14, "Ce que vos applications ont le droit de faire", AT_ENCRE, 1, W - 230);
    cg_texte(&cg_p12, 16, 38, "Aucun accès sans votre accord. Un accès retiré est coupé tout de suite.", AT_DOUCE, 0, W - 230);
    at_segments(cg_toile(), &cg_p13, W - 226, 16, 210, 30, onglets, 2, page);
    zone(W - 226, 16, 105, 30, 0, -1, -1);
    zone(W - 121, 16, 105, 30, 1, -1, -1);
    at_pave(cg_toile(), 16, 72, W - 32, 1, 0, AT_VOILE, 30);
    int trop = fin + defile + 16 - H;
    if (defile > (trop > 0 ? trop : 0)) defile = trop > 0 ? trop : 0;

    static char vu[4096];
    char tout[4096]; size_t k = 0;
    tout[0] = 0;
    for (int i = 0; i < n_zones && k < sizeof tout - 160; i++) if (zones[i].appli >= 0) {
        const struct appli *a = &applis[zones[i].appli];
        if (zones[i].perm == ELLE_MEME) {
            k += (size_t)snprintf(tout + k, sizeof tout - k, "PERMISSIONS_RETRAIT application=%u sure=%d x=%d y=%d nom=%s\n",
                                  a->numero, armee(a, ELLE_MEME), zones[i].x + zones[i].l / 2, zones[i].y + zones[i].h / 2, a->nom);
            continue;
        }
        if (zones[i].perm == SES_AVIS) {
            k += (size_t)snprintf(tout + k, sizeof tout - k, "PERMISSIONS_AVIS application=%u montres=%d x=%d y=%d nom=%s\n",
                                  a->numero, !a->muette, zones[i].x + zones[i].l / 2, zones[i].y + zones[i].h / 2, a->nom);
            continue;
        }
        if (zones[i].perm == SES_DONNEES) {
            k += (size_t)snprintf(tout + k, sizeof tout - k, "PERMISSIONS_DONNEES application=%u octets=%llu sure=%d x=%d y=%d nom=%s\n",
                                  a->numero, a->octets, armee(a, SES_DONNEES), zones[i].x + zones[i].l / 2, zones[i].y + zones[i].h / 2, a->nom);
            continue;
        }
        k += (size_t)snprintf(tout + k, sizeof tout - k, "PERMISSIONS_BOUTON application=%u permission=%s etat=%d x=%d y=%d nom=%s\n",
                              a->numero, cles[zones[i].perm], a->etat[zones[i].perm],
                              zones[i].x + zones[i].l / 2, zones[i].y + zones[i].h / 2, a->nom);
    }
    if (strcmp(vu, tout)) { memcpy(vu, tout, sizeof vu); fputs(tout, stderr); }
}

/* --- entrees ------------------------------------------------------------------- */

static void clic(int x, int y)
{
    for (int i = n_zones - 1; i >= 0; i--) {
        const struct zone *z = &zones[i];
        if (x < z->x || x >= z->x + z->l || y < z->y || y >= z->y + z->h) continue;
        if (z->page >= 0) { page = z->page; defile = 0; }
        else if (y < (page ? 88 : ENTETE)) return;
        else if (z->perm == SES_AVIS) regle_avis(&applis[z->appli]);
        else if (z->perm >= N_PERM) supprime(&applis[z->appli], z->perm);
        else demande(&applis[z->appli], z->perm, applis[z->appli].etat[z->perm] != PERMISE);
        return;
    }
}

static void touche(uint32_t code, uint32_t unicode, uint32_t mods)
{
    (void)unicode; (void)mods;
    if (code == CG_T_TAB) { page = !page; defile = 0; }
    if (code == CG_T_BAS) defile += 46;
    if (code == CG_T_HAUT) defile = defile > 46 ? defile - 46 : 0;
}

static void molette(int delta, int x, int y)
{
    (void)x; (void)y;
    defile -= delta * 40;
    if (defile < 0) defile = 0;
}

int main(void)
{
    struct cg_app app = {
        .titre = "Permissions", .largeur = 860, .hauteur = 600, .periode_ms = 1000,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
