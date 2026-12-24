/*
 * USB-GUI -- Peripheriques USB de Bouchaud OS (ring 3).
 *
 * Les ports de la machine, ce qui est branche sur chacun, et les cles USB : les
 * ouvrir, les ejecter, les formater. La liste suit les branchements toute seule.
 *
 * Source : /proc/bouchaud/usb (src/drivers/usb/inventaire.rs, src/fs/cle_usb.rs) :
 *   port=controleur numero 2|3 occupe
 *   appareil=controleur port profondeur vid:pid genre debit support octets amovible nom
 *   cle=support etat total libres progres nom message
 *
 * Actions : message ActionUsb (12) au bureau, qui n'obeit qu'a ce programme et
 * seulement s'il a le foyer. Charge : operation, numero du support, nom.
 *
 * Clavier : fleches pour choisir une cle, Entree l'ouvre, Echap annule.
 *
 * Journal (lu par les bancs) :
 *   USB_RELEVE ports= appareils= cles=
 *   USB_BOUTON nom= x= y=          centre des boutons, a chaque changement
 *   USB_DEMANDE operation= cle= nom=
 */
#include "client_gui.h"
#include "mesures.h"

#define ACTION_USB 12u
enum { OP_FORMATE = 1, OP_EJECTE, OP_RELIT, OP_OUVRE };

struct port { int ctl, num, usb3, occupe; };
struct appareil {
    int ctl, port, profondeur, amovible;
    unsigned support;
    uint64_t octets;
    char id[12], genre[20], debit[32], nom[64];
};
struct cle { unsigned numero; char etat[20]; uint64_t total, libres; int progres; char nom[80], message[160]; };

static struct port ports[96];
static struct appareil appareils[64];
static struct cle cles[8];
static int n_ports, n_app, n_cles, choix, defile;

static int dialogue;          /* formatage : confirmation ouverte */
static struct cle cible;      /* la cle montree par le dialogue */
static char nom_neuf[12];

/* Ce qu'un clic atteint, releve pendant le dessin. */
struct zone { int x, y, l, h, action; unsigned cle; };
enum { Z_OUVRIR = 1, Z_EJECTER, Z_FORMATER, Z_RELIRE, Z_CHOIX, Z_CONFIRMER, Z_ANNULER };
static struct zone zones[64];
static int n_zones;

static void zone(int x, int y, int l, int h, int action, unsigned c)
{ if (n_zones < 64) zones[n_zones++] = (struct zone){ x, y, l, h, action, c }; }

static void bouton(int x, int y, int l, const char *texte, enum at_style style, int action, unsigned c)
{
    at_bouton(cg_toile(), &cg_p13, x, y, l, 30, texte, style);
    if (style != AT_INACTIF) zone(x, y, l, 30, action, c);
}

/* Le champ suivant d'une ligne a tabulations. */
static char *champ(char **s)
{
    char *d = *s, *t = strchr(d, '\t');
    if (t) { *t = 0; *s = t + 1; } else *s = d + strlen(d);
    return d;
}
#define COPIE(dest, s) snprintf(dest, sizeof dest, "%s", s)

static void releve(void)
{
    static char t[32768];
    FILE *f = fopen("/proc/bouchaud/usb", "r");
    if (!f) return;
    size_t n = fread(t, 1, sizeof t - 1, f);
    fclose(f);
    t[n] = 0;
    n_ports = n_app = n_cles = 0;
    for (char *s = t; *s;) {
        char *fin = strchr(s, '\n'), *l = s;
        if (fin) { *fin = 0; s = fin + 1; } else s += strlen(s);
        if (!strncmp(l, "port=", 5) && n_ports < 96) {
            struct port *p = &ports[n_ports++]; l += 5;
            p->ctl = atoi(champ(&l)); p->num = atoi(champ(&l)); p->usb3 = atoi(champ(&l)) == 3; p->occupe = atoi(champ(&l));
        } else if (!strncmp(l, "appareil=", 9) && n_app < 64) {
            struct appareil *a = &appareils[n_app++]; l += 9;
            a->ctl = atoi(champ(&l)); a->port = atoi(champ(&l)); a->profondeur = atoi(champ(&l));
            COPIE(a->id, champ(&l)); COPIE(a->genre, champ(&l)); COPIE(a->debit, champ(&l));
            a->support = (unsigned)strtoul(champ(&l), 0, 10); a->octets = strtoull(champ(&l), 0, 10);
            a->amovible = atoi(champ(&l)); COPIE(a->nom, champ(&l));
        } else if (!strncmp(l, "cle=", 4) && n_cles < 8) {
            struct cle *c = &cles[n_cles++]; l += 4;
            c->numero = (unsigned)strtoul(champ(&l), 0, 10); COPIE(c->etat, champ(&l));
            c->total = strtoull(champ(&l), 0, 10); c->libres = strtoull(champ(&l), 0, 10);
            c->progres = atoi(champ(&l)); COPIE(c->nom, champ(&l)); COPIE(c->message, champ(&l));
        }
    }
    if (choix >= n_cles) choix = n_cles ? n_cles - 1 : 0;
    if (dialogue) {
        int la = 0;
        for (int i = 0; i < n_cles; i++) la |= cles[i].numero == cible.numero;
        if (!la) dialogue = 0; /* retiree : il n'y a plus rien a formater */
    }
    static int vu_p = -1, vu_a = -1, vu_c = -1;
    if (vu_p != n_ports || vu_a != n_app || vu_c != n_cles) {
        fprintf(stderr, "USB_RELEVE ports=%d appareils=%d cles=%d\n", n_ports, n_app, n_cles);
        vu_p = n_ports; vu_a = n_app; vu_c = n_cles;
    }
}

static void demande(int op, unsigned numero, const char *nom)
{
    uint8_t c[5 + 12];
    size_t n = strlen(nom);
    if (n > 12) n = 12;
    c[0] = (uint8_t)op;
    cg__p32(c + 1, numero);
    memcpy(c + 5, nom, n);
    cg__envoie(ACTION_USB, c, (uint32_t)(5 + n));
    fprintf(stderr, "USB_DEMANDE operation=%d cle=%u nom=%s\n", op, numero, nom);
}

/* --- dessin ----------------------------------------------------------------- */

static const struct appareil *appareil_de(unsigned support)
{
    for (int i = 0; i < n_app; i++) if (appareils[i].support == support && support) return &appareils[i];
    return 0;
}

/* Taille en puissances de dix, comme sur l'emballage de la cle. */
static void taille(char *s, size_t n, uint64_t o)
{
    if (o >= 1000000000ull) snprintf(s, n, "%llu,%llu Go", (unsigned long long)(o / 1000000000ull), (unsigned long long)(o / 100000000ull % 10));
    else snprintf(s, n, "%llu Mo", (unsigned long long)(o / 1000000ull));
}

static const char *libelle(const char *genre)
{
    static const char *const noms[][2] = {
        { "clavier", "Clavier" }, { "souris", "Souris" }, { "clavier-souris", "Clavier et souris" },
        { "stockage", "Clé ou disque" }, { "concentrateur", "Concentrateur" }, { "audio", "Audio" },
        { "camera", "Caméra" }, { "imprimante", "Imprimante" }, { "radio", "Bluetooth" },
        { "reseau", "Réseau" }, { "entree", "Manette ou saisie" },
    };
    for (size_t i = 0; i < sizeof noms / sizeof *noms; i++) if (!strcmp(noms[i][0], genre)) return noms[i][1];
    return "Autre";
}

static void picto(int x, int y, const char *genre)
{
    const struct at_toile *t = cg_toile();
    uint32_t b = 0xffffff, f = AT_ACCENT;
    if (!strcmp(genre, "concentrateur")) f = AT_TENUE;
    at_pave(t, x, y, 32, 32, 9, f, 255);
    if (!strcmp(genre, "clavier") || !strcmp(genre, "clavier-souris")) {
        at_pave(t, x + 6, y + 10, 20, 12, 3, b, 255);
        for (int i = 0; i < 4; i++) at_pave(t, x + 9 + i * 4, y + 13, 2, 2, 0, f, 255);
        at_pave(t, x + 11, y + 18, 10, 2, 0, f, 255);
    } else if (!strcmp(genre, "souris")) {
        at_pave(t, x + 10, y + 6, 12, 20, 6, b, 255);
        at_pave(t, x + 15, y + 9, 2, 5, 1, f, 255);
    } else if (!strcmp(genre, "stockage")) {
        at_pave(t, x + 12, y + 6, 8, 7, 1, b, 170);
        at_pave(t, x + 10, y + 12, 12, 14, 3, b, 255);
    } else {
        at_pave(t, x + 10, y + 7, 12, 10, 2, b, 255);
        at_pave(t, x + 14, y + 17, 4, 8, 1, b, 255);
    }
}

static void carte_cle(int x, int y, int l, const struct cle *c, int choisie)
{
    const struct at_toile *t = cg_toile();
    const struct appareil *a = appareil_de(c->numero);
    char s[240], u[32], v[32];
    at_carte(t, x, y, l, 104);
    if (choisie && n_cles > 1) at_contour(t, x, y, l, 104, AT_RAYON_CARTE, AT_ACCENT, 200);
    zone(x, y, l, 50, Z_CHOIX, c->numero);
    picto(x + 14, y + 14, "stockage");
    cg_texte(&cg_p14, x + 58, y + 12, c->nom[0] ? c->nom : "Clé USB", AT_ENCRE, 1, x + l - 14);

    int prete = !strcmp(c->etat, "prete"), lecture = !strcmp(c->etat, "lecture-seule");
    int occupee = !strcmp(c->etat, "occupee"), erreur = !strcmp(c->etat, "erreur");
    taille(u, sizeof u, c->libres); taille(v, sizeof v, c->total);
    uint32_t teinte = AT_DOUCE;
    if (occupee) {
        if (c->progres > 0) snprintf(s, sizeof s, "%s · %d %%. Ne la retirez pas.", c->message, c->progres);
        else snprintf(s, sizeof s, "%s… Ne la retirez pas.", c->message[0] ? c->message : "Lecture");
        teinte = AT_ALERTE;
    } else if (erreur) { snprintf(s, sizeof s, "%s", c->message); teinte = AT_DANGER; }
    else if (!strcmp(c->etat, "ejectee")) { snprintf(s, sizeof s, "Éjectée : vous pouvez la retirer."); teinte = AT_SUCCES; }
    else if (!strcmp(c->etat, "a-formater")) snprintf(s, sizeof s, "%s · à formater : %s", v, c->message);
    else if (!strcmp(c->etat, "systeme")) snprintf(s, sizeof s, "%s · porte Bouchaud OS, protégée", v);
    else if (!strcmp(c->etat, "autre-systeme")) snprintf(s, sizeof s, "%s · clé démarrable : elle porte un autre Bouchaud OS", v);
    else if (lecture) snprintf(s, sizeof s, "%s libres sur %s · %s", u, v, c->message);
    else snprintf(s, sizeof s, "%s libres sur %s · FAT32", u, v);
    at_ecrit_court(t, &cg_p12, x + 58, y + 32, s, teinte, 0, x + l - 14);

    if (occupee) { at_jauge(t, x + 14, y + 74, l - 28, 8, c->progres * 10, AT_ACCENT); return; }
    int bx = x + 14, by = y + 62;
    if (prete || lecture) {
        bouton(bx, by, 100, "Ouvrir", AT_PRINCIPAL, Z_OUVRIR, c->numero);
        bouton(bx + 110, by, 100, "Éjecter", AT_NORMAL, Z_EJECTER, c->numero);
        bx += 220;
    } else if (erreur || !strcmp(c->etat, "ejectee")) {
        bouton(bx, by, 120, erreur ? "Réessayer" : "Remonter", AT_NORMAL, Z_RELIRE, c->numero);
        bx += 130;
    }
    if (strcmp(c->etat, "systeme") && a && a->amovible)
        bouton(bx, by, 120, "Formater…", AT_NORMAL, Z_FORMATER, c->numero);
}

static void dessine_dialogue(int W, int H)
{
    const struct at_toile *t = cg_toile();
    const struct appareil *a = appareil_de(cible.numero);
    int l = W < 500 ? W - 20 : 480, x = (W - l) / 2, y = (H - 226) / 2;
    char s[240], v[32];
    n_zones = 0; /* rien d'autre n'est cliquable */
    at_debut();
    at_pave(t, 0, 0, W, H, 0, 0x000000, 120);
    at_carte(t, x, y, l, 226);
    at_pave(t, x + 1, y + 1, l - 2, 224, AT_RAYON_CARTE, AT_CONTENU, 255);
    cg_texte(&cg_p16, x + 20, y + 18, "Formater cette clé ?", AT_ENCRE, 1, x + l - 20);
    taille(v, sizeof v, cible.total);
    snprintf(s, sizeof s, "%s · %s", a ? a->nom : cible.nom, v);
    at_ecrit_court(t, &cg_p13, x + 20, y + 48, s, AT_ENCRE, 0, x + l - 20);
    cg_texte(&cg_p13, x + 20, y + 70, strcmp(cible.etat, "autre-systeme") ? "Tout ce qu'elle contient sera effacé." :
             "Elle ne pourra plus démarrer Bouchaud OS. Tout sera effacé.", AT_DANGER, 1, x + l - 20);
    cg_texte(&cg_p12, x + 20, y + 104, "Nom de la clé (11 caractères au plus)", AT_DOUCE, 0, x + l - 20);
    at_champ(t, x + 20, y + 124, l - 40, 32, 1);
    snprintf(s, sizeof s, "%s|", nom_neuf);
    cg_texte(&cg_p14, x + 32, y + 131, s, AT_ENCRE, 0, x + l - 30);
    bouton(x + l - 150, y + 178, 130, "Tout effacer", AT_DESTRUCTIF, Z_CONFIRMER, cible.numero);
    bouton(x + l - 270, y + 178, 110, "Annuler", AT_NORMAL, Z_ANNULER, cible.numero);
}

/* Chaque controleur numerote ses ports a partir de 1 : une lettre les distingue
 * des que la machine en a plusieurs. */
static const char *nom_port(int ctl, int num)
{
    static char s[16];
    if (n_ports && ports[n_ports - 1].ctl > 0) snprintf(s, sizeof s, "%c%d", 'A' + ctl % 26, num);
    else snprintf(s, sizeof s, "%d", num);
    return s;
}

static int ligne_appareil(int x, int y, int l, const struct appareil *a)
{
    const struct at_toile *t = cg_toile();
    int retrait = a->profondeur * 24;
    char s[160], v[32];
    picto(x + retrait, y + 5, a->genre);
    at_ecrit_court(t, &cg_p13, x + retrait + 44, y + 5, a->nom, AT_ENCRE, 1, x + l - 190);
    if (a->octets) { taille(v, sizeof v, a->octets); snprintf(s, sizeof s, "%s · %s", libelle(a->genre), v); }
    else snprintf(s, sizeof s, "%s · %s", libelle(a->genre), a->id);
    at_ecrit_court(t, &cg_p12, x + retrait + 44, y + 23, s, AT_DOUCE, 0, x + l - 190);
    if (a->profondeur) snprintf(s, sizeof s, "via le port %s", nom_port(a->ctl, a->port));
    else snprintf(s, sizeof s, "Port %s", nom_port(a->ctl, a->port));
    cg_texte_droite(&cg_p13, x + l, y + 5, s, AT_ENCRE, 0);
    cg_texte_droite(&cg_p12, x + l, y + 23, a->debit, AT_DOUCE, 0);
    return 44;
}

static void dessine(uint32_t l, uint32_t h)
{
    int W = (int)l, H = (int)h, x = 16, L = W - 32, trois = 0, occupes = 0;
    char s[160];
    releve();
    n_zones = 0;
    for (int i = 0; i < n_ports; i++) { trois += ports[i].usb3; occupes += ports[i].occupe; }
    cg_boite(0, 0, W, H, AT_CONTENU);

    int y = 14 - defile;
    if (n_cles) {
        cg_texte(&cg_p14, x, y, "Clés et disques", AT_ENCRE, 1, W); y += 26;
        for (int i = 0; i < n_cles; i++) { carte_cle(x, y, L, &cles[i], i == choix); y += 114; }
        y += 4;
    }
    cg_texte(&cg_p14, x, y, "Branchés", AT_ENCRE, 1, W);
    y += 24;
    if (!n_app) { cg_texte(&cg_p13, x, y + 4, "Rien n'est branché. Un appareil apparaît ici dès son branchement.", AT_DOUCE, 0, W); y += 30; }
    for (int i = 0; i < n_app; i++) {
        if (i) at_pave(cg_toile(), x, y - 1, L, 1, 0, AT_VOILE, 22);
        y += ligne_appareil(x, y, L, &appareils[i]);
    }
    y += 12;
    snprintf(s, sizeof s, "Ports libres (%d sur %d)", n_ports - occupes, n_ports);
    cg_texte(&cg_p14, x, y, s, AT_ENCRE, 1, W);
    snprintf(s, sizeof s, "%d en USB 3, %d en USB 2 : une prise USB 3 compte dans les deux", trois, n_ports - trois);
    cg_texte_droite(&cg_p12, x + L, y + 2, s, AT_DOUCE, 0);
    y += 26;
    int px = x;
    for (int i = 0; i < n_ports; i++) {
        if (ports[i].occupe) continue;
        if (px + 108 > x + L) { px = x; y += 34; }
        at_pave(cg_toile(), px, y, 108, 28, 8, AT_VOILE, 18);
        snprintf(s, sizeof s, "Port %s · USB %d", nom_port(ports[i].ctl, ports[i].num), ports[i].usb3 ? 3 : 2);
        cg_texte(&cg_p12, px + 10, y + 7, s, AT_DOUCE, 0, px + 104);
        px += 116;
    }
    y += 44;
    int trop = y + defile - H;
    if (defile > (trop > 0 ? trop : 0)) defile = trop > 0 ? trop : 0;
    if (dialogue) dessine_dialogue(W, H);

    /* Les bancs cliquent ou ces lignes le disent. */
    static char vu[1024];
    char tout[1024]; size_t k = 0;
    static const char *const noms[] = { "", "ouvrir", "ejecter", "formater", "relire", "", "confirmer", "annuler" };
    tout[0] = 0;
    for (int i = 0; i < n_zones && k < sizeof tout - 64; i++) if (noms[zones[i].action][0])
        k += (size_t)snprintf(tout + k, sizeof tout - k, "USB_BOUTON nom=%s x=%d y=%d\n", noms[zones[i].action],
                              zones[i].x + zones[i].l / 2, zones[i].y + zones[i].h / 2);
    if (strcmp(vu, tout)) { memcpy(vu, tout, sizeof vu); fputs(tout, stderr); }
}

/* --- entrees ------------------------------------------------------------------ */

static void agis(int action, unsigned numero)
{
    for (int i = 0; i < n_cles; i++) if (cles[i].numero == numero) { choix = i; if (action == Z_FORMATER) cible = cles[i]; }
    switch (action) {
    case Z_OUVRIR: demande(OP_OUVRE, numero, ""); break;
    case Z_EJECTER: demande(OP_EJECTE, numero, ""); break;
    case Z_RELIRE: demande(OP_RELIT, numero, ""); break;
    case Z_FORMATER: dialogue = 1; COPIE(nom_neuf, "CLE USB"); break;
    case Z_ANNULER: dialogue = 0; break;
    case Z_CONFIRMER: dialogue = 0; demande(OP_FORMATE, numero, nom_neuf); break;
    default: break;
    }
}

static void clic(int x, int y)
{
    /* Le bouton passe avant la carte qui le porte. */
    for (int i = n_zones - 1; i >= 0; i--)
        if (x >= zones[i].x && x < zones[i].x + zones[i].l && y >= zones[i].y && y < zones[i].y + zones[i].h) {
            agis(zones[i].action, zones[i].cle);
            return;
        }
}

static void touche(uint32_t code, uint32_t unicode, uint32_t mods)
{
    (void)mods;
    size_t n = strlen(nom_neuf);
    if (dialogue) {
        /* Entree n'efface pas : il faut le bouton, qu'on ne presse pas par habitude. */
        if (code == CG_T_ECHAP) dialogue = 0;
        else if (code == CG_T_RETOUR && n) nom_neuf[n - 1] = 0;
        else if (code == CG_T_CAR && unicode < 128 && n < 11
                 && (unicode == ' ' || unicode == '-' || unicode == '_' || (unicode >= '0' && unicode <= '9')
                     || ((unicode | 32) >= 'a' && (unicode | 32) <= 'z'))) {
            nom_neuf[n] = (char)(unicode >= 'a' && unicode <= 'z' ? unicode - 32 : unicode);
            nom_neuf[n + 1] = 0;
        }
        return;
    }
    if (code == CG_T_HAUT && choix > 0) choix--;
    if (code == CG_T_BAS && choix + 1 < n_cles) choix++;
    if (code == CG_T_ENTREE && choix < n_cles
        && (!strcmp(cles[choix].etat, "prete") || !strcmp(cles[choix].etat, "lecture-seule")))
        demande(OP_OUVRE, cles[choix].numero, "");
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
        .titre = "Périphériques USB", .largeur = 820, .hauteur = 560, .periode_ms = 500,
        .dessine = dessine, .clic = clic, .touche = touche, .molette = molette,
    };
    return cg_lance(&app);
}
