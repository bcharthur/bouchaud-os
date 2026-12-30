/*
 * LOGICIELS-GUI -- telecharger, installer, ouvrir et desinstaller des logiciels
 * non natifs (paquets .apk), en application ring 3.
 *
 * Les telechargements vivent dans /Downloads. Une ligne = un paquet .apk ou un
 * programme Linux ou Windows, reconnu a son contenu et confie a /bin/prog.
 *   Telecharger : tape le nom d'un paquet puis Entree (`bopkg get`).
 *   Installer / Ouvrir / Desinstaller : boutons ou I / O / U sur la ligne choisie.
 * Les logiciels exterieurs livres avec le systeme (RustRover, DOOM) ont leur
 * carte en tete, avec le logo de leur editeur.
 * Ouvrir demande au bureau de lancer le logiciel dans une fenetre X11
 * (/bin/xbridge) : la demande passe par le titre « x11:COMMANDE ».
 *
 * Journal (sortie d'erreur) :
 *   LOGICIELS_PRET / LOGICIELS_TELECHARGE nom= rc= / LOGICIELS_INSTALLE nom= rc=
 *   LOGICIELS_OUVRE nom= commande= / LOGICIELS_DESINSTALLE nom= rc=
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "composants.h"
#include "../executables/format.h"

#define BO_MAGIC 0x55474F42u
#define BO_VERSION 1u
#define BO_GUI_HELLO 1u
#define BO_GUI_TITLE 3u
#define BO_GUI_FRAME 6u
#define BO_GUI_CONFIGURE 0x101u
#define BO_GUI_KEY 0x103u
#define BO_GUI_POINTER 0x104u
#define BO_GUI_WHEEL 0x105u
#define BO_GUI_CLOSE 0x106u
#define BO_GUI_ETAT_RR 0x109u
enum { T_CAR = 0, T_ENTREE, T_RETOUR, T_TAB, T_HAUT, T_BAS };

#define DOSSIER (access("/persist", W_OK) == 0 ? "/persist/Downloads" : "/Downloads")
#define ETAT "/var/lib/bopkg"
#define MAXF 64

static int gui_fd = -1;
static uint32_t seq = 1, *surf, aw, ah, stride, vw, vh;
static struct atelier_police p12, p14;

struct ent { char fichier[200], nom[100]; const char *dossier; int installe, programme; };
static struct ent liste[MAXF];
static int n, choix;
static char saisie[96], statut[300] = "Tape un nom de paquet (ex. xcalc) puis Entrée pour le télécharger.";

static void put16(uint8_t *p, uint16_t v) { p[0] = v; p[1] = v >> 8; }
static void put32(uint8_t *p, uint32_t v) { p[0] = v; p[1] = v >> 8; p[2] = v >> 16; p[3] = v >> 24; }
static uint32_t get32(const uint8_t *p) { return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24); }
static uint32_t env(const char *s) { const char *v = getenv(s); return v ? (uint32_t)strtoul(v, 0, 10) : 0; }

static void envoie(uint16_t genre, const void *charge, uint32_t len)
{
    uint8_t d[16 + 400];
    if (len > 400) len = 400;
    put32(d, BO_MAGIC); put16(d + 4, BO_VERSION); put16(d + 6, genre);
    put32(d + 8, len); put32(d + 12, seq++);
    memcpy(d + 16, charge, len);
    (void)write(gui_fd, d, 16 + len);
}

static void boite(uint32_t x, uint32_t y, uint32_t l, uint32_t h, uint32_t c)
{
    for (uint32_t j = y; j < y + h && j < vh; j++)
        for (uint32_t i = x; i < x + l && i < vw; i++)
            surf[(size_t)j * (stride / 4) + i] = 0xFF000000u | c;
}
static void ecrit(const struct atelier_police *p, int x, int y, const char *s, uint32_t c, int xmax)
{
    atelier_texte_n(p, surf, stride, vw, vh, x, y, s, strlen(s), c, 0, xmax);
}

/* « xcalc-1.1.2-r0.apk » -> « xcalc » : on retire les deux derniers segments. */
static void nom_depuis_fichier(const char *f, char *nom, size_t cap)
{
    snprintf(nom, cap, "%s", f);
    char *p = strstr(nom, ".apk"); if (p) *p = 0;
    for (int k = 0; k < 2; k++) { char *t = strrchr(nom, '-'); if (t) *t = 0; }
}

static int est_installe(const char *nom)
{
    char c[300]; snprintf(c, sizeof c, ETAT "/%s.files", nom);
    return access(c, F_OK) == 0;
}

static enum fmt_genre genre(const char *c)
{
    static uint8_t t[1 << 16];
    struct stat s;
    int fd = open(c, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return FMT_INCONNU;
    ssize_t n = fstat(fd, &s) || !S_ISREG(s.st_mode) ? -1 : read(fd, t, sizeof t);
    close(fd);
    return n <= 0 ? FMT_INCONNU : fmt_reconnait(t, (size_t)n, (uint64_t)s.st_size).genre;
}
/* Un programme a installer : executable de cette machine, ou presque (wine). */
static int est_programme(const char *dossier, const char *f)
{
    char c[400]; snprintf(c, sizeof c, "%s/%s", dossier, f);
    enum fmt_genre g = genre(c);
    return g >= FMT_LINUX && g <= FMT_WINDOWS_32;
}
static const char *installees(void) { return access("/home/atelier", W_OK) == 0 ? "/home/atelier/Applications" : "/Applications"; }
static const char *installe_dans(const char *nom)
{
    static char c[400];
    snprintf(c, sizeof c, "%s/%s/programme", installees(), nom);
    return c;
}
static int programme_installe(const char *nom) { return access(installe_dans(nom), F_OK) == 0; }

static int cmp(const void *a, const void *b) { return strcmp(((const struct ent *)a)->fichier, ((const struct ent *)b)->fichier); }
/* Ladybird enregistre sur le grand volume, ou dans /tmp quand le disque manque. */
static const char *dossier(int i) { return i == 0 ? DOSSIER : i == 1 ? "/home/atelier/Downloads" : i == 2 ? "/tmp" : 0; }

static void ajoute(const char *ou, const char *f)
{
    struct ent *e = &liste[n];
    size_t l = strlen(f);
    memset(e, 0, sizeof *e);
    e->dossier = ou;
    if (l >= sizeof e->fichier) return;
    /* Ladybird ecrit ici tant que le transfert dure. */
    if (l >= 9 && !strcmp(f + l - 9, ".download")) return;
    snprintf(e->fichier, sizeof e->fichier, "%s", f);
    if (l >= 5 && !strcmp(f + l - 4, ".apk")) {
        nom_depuis_fichier(f, e->nom, sizeof e->nom);
        e->installe = est_installe(e->nom);
    } else {
        if (!fmt_nom(f, e->nom, 80) || !est_programme(ou, f)) return;
        e->programme = 1;
        e->installe = programme_installe(e->nom);
    }
    n++;
}

/* Les applications installees restent sur le disque quand leur telechargement
 * a disparu (/tmp est vide au demarrage). */
static void ajoute_installee(const char *nom)
{
    char sur[80];
    if (!fmt_nom(nom, sur, sizeof sur) || strcmp(sur, nom) || !programme_installe(nom)) return;
    for (int i = 0; i < n; i++) if (liste[i].programme && !strcmp(liste[i].nom, nom)) return;
    struct ent *e = &liste[n++];
    memset(e, 0, sizeof *e);
    snprintf(e->fichier, sizeof e->fichier, "%s", nom);
    snprintf(e->nom, sizeof e->nom, "%s", nom);
    e->programme = e->installe = 1;
}

static void choisit(const char *nom)
{
    for (int i = 0; i < n; i++) if (!strcmp(liste[i].nom, nom)) { choix = i; return; }
}

static void scanne(void)
{
    char garde[sizeof liste[0].nom] = "";
    if (choix < n) memcpy(garde, liste[choix].nom, sizeof garde);
    n = 0;
    for (int i = 0; dossier(i); i++) {
        DIR *d = opendir(dossier(i));
        if (!d) continue;
        for (struct dirent *e; n < MAXF && (e = readdir(d));) ajoute(dossier(i), e->d_name);
        closedir(d);
    }
    DIR *d = opendir(installees());
    for (struct dirent *e; d && n < MAXF && (e = readdir(d));) ajoute_installee(e->d_name);
    if (d) closedir(d);
    qsort(liste, n, sizeof liste[0], cmp);
    if (choix >= n) choix = n ? n - 1 : 0;
    /* La selection suit le programme, pas son rang : la liste vient de bouger,
     * et « Desinstaller » en viserait un autre. */
    choisit(garde);
}

/* BOUCHAUD_LOGICIELS_VIVANT_V1 : pendant une installation (jusqu'a une minute),
 * la fenetre reste vivante : barre en mouvement, taille suivie, clics refuses. */
static int affaire, fermer;
/* Ce qu'un message demande de long. Fait APRES la lecture des messages : une
 * installation les relit elle-meme pour garder la fenetre vivante. */
static enum { RIEN, CLIC, ENTREE } demandee;
static int clic_x, clic_y;
static void anime(void);
static int pompe(int lit);
static void dessine(void);

/* Attend `p` ; ce qu'il ecrit dans `fd` (ou -1) va dans `s`. Rend son code. */
static int attend(pid_t p, int fd, char *s, size_t cap)
{
    int st = 0, fini = 0;
    size_t k = 0;
    if (p < 0) return -1;
    affaire = 1; dessine();
    while (!fini || fd >= 0) {
        struct pollfd f[2] = { { gui_fd, POLLIN, 0 }, { fd, POLLIN, 0 } };
        poll(f, 2, 33);
        if (f[0].revents && pompe(1)) dessine();
        if (fd >= 0 && f[1].revents) {
            ssize_t lu = k + 1 < cap ? read(fd, s + k, cap - 1 - k) : 0;
            if (lu > 0) k += (size_t)lu; else { close(fd); fd = -1; }
        }
        if (!fini) { pid_t q = waitpid(p, &st, WNOHANG); if (q == p) fini = 1; else if (q < 0 && errno != EINTR) { fini = 1; st = 0xFF00; } }
        anime();
    }
    if (cap) s[k] = 0;
    affaire = 0;
    if (fermer) _exit(0);
    return st >> 8 & 0xFF;
}

static int lance(char *const argv[])
{
    pid_t p = fork();
    if (p == 0) { execv(argv[0], argv); _exit(127); }
    return attend(p, -1, 0, 0);
}

/* Lance /bin/prog ; sa phrase devient la ligne d'etat. */
static int prog(const char *ordre, const char *quoi)
{
    int t[2];
    if (pipe2(t, O_CLOEXEC)) return -1;
    pid_t p = fork();
    if (p == 0) { dup2(t[1], 1); execl("/bin/prog", "prog", ordre, quoi, (char *)0); _exit(127); }
    close(t[1]);
    if (p < 0) { close(t[0]); return -1; }
    char s[sizeof statut];
    int rc = attend(p, t[0], s, sizeof s);
    s[strcspn(s, "\n")] = 0;
    if (s[0]) snprintf(statut, sizeof statut, "%s", s);
    fprintf(stderr, "LOGICIELS_PROG ordre=%s rc=%d %s\n", ordre, rc, s);
    return rc;
}

/* ---- dessin ---- */
static struct { uint32_t x, w; const char *t; } bt[4] = { {10, 110, "Installer"}, {130, 110, "Ouvrir"}, {250, 130, "Désinstaller"}, {390, 120, "Actualiser"} };
#define BY (vh > 78 ? vh - 78 : 0)
enum { ABSENT, DISPONIBLE, CHARGEMENT, MONTE, FENETRE, REFUS, INTERROMPU };
static uint32_t rr, blocs, total;
static int premier, vu = -1; /* la premiere ligne montree, le choix deja amene a la vue */

/* Logiciels exterieurs fournis avec le systeme : une entree = une carte avec
 * le logo OFFICIEL de l'editeur (build.sh). `demande` part au bureau, qui
 * seul lance. Pour en ajouter un : son PNG dans build.sh, et une ligne ici. */
enum { CARTE_H = 52, CARTE_PAS = 58, CARTE_Y = 32, LOGO = 40 };
static int rr_present(void) { return rr != ABSENT; }
static int doom_present(void) { return access("/doom", X_OK) == 0; }
static const struct externe {
    const char *nom, *detail, *demande;
    const unsigned int *logo;
    int (*present)(void);
} externes[] = {
#ifdef BO_RR_LOGO
    { "RustRover", "Environnement de développement Rust", "x11:rustrover", logo_rustrover, rr_present },
#else
    { "RustRover", "Environnement de développement Rust", "x11:rustrover", 0, rr_present },
#endif
    { "DOOM", "Jeu de tir, avec les niveaux libres Freedoom", "x11:doom", logo_doom, doom_present },
};
#define NB_EXTERNES ((int)(sizeof externes / sizeof *externes))

/* L'entree montree par la carte `k`, ou rien : seules celles qui tiennent. */
static const struct externe *carte(int k)
{
    if (k < 0 || vw < 300 || (int)vh < 240 + k * CARTE_PAS) return 0;
    for (int i = 0; i < NB_EXTERNES; i++)
        if (externes[i].present() && k-- == 0) return &externes[i];
    return 0;
}
static int debut(void) { int k = 0; while (carte(k)) k++; return k ? 58 + k * CARTE_PAS : 56; }
static int lignes(void) { return (int)BY > debut() ? ((int)BY - debut()) / 24 : 0; }

static struct at_toile toile(void) { return (struct at_toile){ surf, stride, (int)vw, (int)vh }; }

static void dessine_carte(const struct externe *e, uint32_t y)
{
    char detail[100];
    snprintf(detail, sizeof detail, "%s", e->detail);
    const char *action = "Ouvrir";
    int inactif = 0, charge = 0;
    if (e->present == rr_present) {
        inactif = rr == REFUS || rr == CHARGEMENT;
        charge = rr == CHARGEMENT && total;
        if (rr == CHARGEMENT) {
            snprintf(detail, sizeof detail, "Chargement  %u / %u blocs vérifiés", blocs, total);
            action = "En cours";
        } else if (rr == INTERROMPU) {
            snprintf(detail, sizeof detail, "Transfert interrompu après %u blocs", blocs);
            action = "Reprendre";
        } else if (rr == REFUS) {
            snprintf(detail, sizeof detail, "Accès refusé ou volume invalide");
            action = "Indisponible";
        } else if (rr == FENETRE) action = "Afficher";
        else if (rr == MONTE) snprintf(detail, sizeof detail, "Environnement chargé en mémoire");
    }
    const struct at_toile t = toile();
    at_carte(&t, 10, (int)y, (int)vw - 20, CARTE_H);
    if (e->logo)
        for (unsigned j = 0; j < LOGO; ++j)
            memcpy(surf + (y + 6 + j) * (stride / 4) + 18, e->logo + j * LOGO, LOGO * 4);
    ecrit(&p14, 70, (int)y + 7, e->nom, AT_ENCRE, (int)vw - 150);
    ecrit(&p12, 70, (int)y + 29, detail, AT_DOUCE, (int)vw - 150);
    at_bouton(&t, &p12, (int)vw - 138, (int)y + 12, 116, 28, action, inactif ? AT_INACTIF : AT_PRINCIPAL);
    if (charge) at_jauge(&t, 70, (int)y + 46, (int)vw - 224, 3, (int)((uint64_t)blocs * 1000 / total), AT_ACCENT);
}

static void dessine(void)
{
    const struct at_toile t = toile();
    at_debut();
    boite(0, 0, vw, vh, AT_CONTENU);
    ecrit(&p14, 12, 9, "Logiciels extérieurs", AT_ENCRE, (int)vw - 12);
    for (int k = 0; carte(k); k++) dessine_carte(carte(k), CARTE_Y + (uint32_t)k * CARTE_PAS);
    ecrit(&p12, 12, debut() - 24, "Programmes et téléchargements", AT_DOUCE, (int)vw - 12);
    int visibles = lignes();
    /* Un nouveau choix vient a la vue ; la molette, elle, peut s'en eloigner. */
    if (choix != vu && visibles) {
        if (choix < premier) premier = choix;
        if (choix >= premier + visibles) premier = choix - visibles + 1;
        vu = choix;
    }
    if (premier > n - visibles) premier = n - visibles;
    if (premier < 0) premier = 0;
    for (int i = premier; i < n && i < premier + visibles; i++) {
        uint32_t y = debut() + (uint32_t)(i - premier) * 24;
        if (i == choix) at_choisie(&t, 8, (int)y - 2, (int)vw - 16, 22);
        char l[320]; snprintf(l, sizeof l, "%.300s", liste[i].fichier);
        ecrit(&p14, 16, (int)y, l, AT_ENCRE, (int)vw - 150);
        ecrit(&p12, (int)vw - 130, (int)y + 2, liste[i].installe ? "installé" : "téléchargé",
              i == choix ? AT_ENCRE : liste[i].installe ? AT_SUCCES : AT_DOUCE, (int)vw - 8);
    }
    if (visibles && n > visibles) {
        int h = visibles * 24, l = h * visibles / n;
        at_pave(&t, (int)vw - 6, debut() + (h - l) * premier / (n - visibles), 3, l, 1, AT_TENUE, 255);
    }
    if (!n && visibles) ecrit(&p12, 16, debut() + 4, "Rien à installer : téléchargez un programme dans Nautile.", AT_TENUE, (int)vw - 20);
    for (int i = 0; i < 4; i++) {
        int permis = !affaire && (i == 3 || (n && (i == 0 ? !liste[choix].installe : liste[choix].installe || i == 1)));
        at_bouton(&t, &p12, (int)bt[i].x, (int)BY, (int)bt[i].w, 26, bt[i].t,
                  !permis ? AT_INACTIF : i == 2 ? AT_DESTRUCTIF : i == (liste[choix].installe ? 1 : 0) ? AT_PRINCIPAL : AT_NORMAL);
    }
    at_champ(&t, 10, (int)vh - 45, (int)vw - 20, 23, saisie[0] != 0);
    char s[140]; snprintf(s, sizeof s, "%s", saisie[0] ? saisie : "Nom d'un paquet à télécharger");
    ecrit(&p12, 16, (int)vh - 41, s, saisie[0] ? AT_ENCRE : AT_TENUE, (int)vw - 24);
    ecrit(&p12, 12, (int)vh - 18, statut, AT_DOUCE, (int)vw - (affaire ? 150 : 16));
    uint8_t f[24];
    put32(f, 1); put32(f + 4, 0); put32(f + 8, 0); put32(f + 12, 0); put32(f + 16, vw); put32(f + 20, vh);
    envoie(BO_GUI_FRAME, f, 24);
}

/* Une barre qui va et vient, ralentie aux deux bouts : la duree n'est pas connue. */
static void anime(void)
{
    struct timespec d;
    clock_gettime(CLOCK_MONOTONIC, &d);
    if (vw < 300 || vh < 40) return;
    const int l = 120, h = 4, x = (int)vw - l - 12, y = (int)vh - 13;
    const struct at_toile t = toile();
    double p = (double)((d.tv_sec * 1000 + d.tv_nsec / 1000000) % 2400) / 1200.0;
    if (p > 1) p = 2 - p;
    p = p * p * (3 - 2 * p);
    boite((uint32_t)x, (uint32_t)y, l, h, AT_CONTENU);
    at_jauge(&t, x, y, l, h, 0, AT_ACCENT);
    at_pave(&t, x + (int)((l - 40) * p), y, 40, h, h / 2, AT_ACCENT, 255);
    uint8_t f[24];
    put32(f, 1); put32(f + 4, 0); put32(f + 8, (uint32_t)x); put32(f + 12, (uint32_t)y); put32(f + 16, l); put32(f + 20, h);
    envoie(BO_GUI_FRAME, f, 24);
}

/* ---- actions ---- */
static void occupe(const char *m) { snprintf(statut, sizeof statut, "%s", m); dessine(); }

static void telecharge(const char *nom)
{
    if (!nom[0]) return;
    mkdir(DOSSIER, 0755);
    occupe("Téléchargement en cours...");
    if (access(ETAT "/APKINDEX.0", F_OK)) { char *u[] = { "/bin/bopkg", "update", NULL }; lance(u); }
    char *g[] = { "/bin/bopkg", "get", (char *)nom, NULL };
    int rc = lance(g);
    fprintf(stderr, "LOGICIELS_TELECHARGE nom=%s rc=%d\n", nom, rc);
    snprintf(statut, sizeof statut, rc ? "Échec du téléchargement de %s" : "%s téléchargé", nom);
    scanne();
    if (!rc) choisit(nom);
}

/* Paquets d'appui, installes en memoire une fois par demarrage si `temoin`
 * manque. Leurs fichiers verifies restent sur le volume durable : /persist
 * (64 Mio) ne contiendrait pas Wine. */
static void appui(const char *temoin, const char *const *paquets)
{
    if (!access(temoin, F_OK)) return;
    if (access(ETAT "/APKINDEX.0", F_OK)) { char *u[] = { "/bin/bopkg", "update", NULL }; lance(u); }
    if (!access("/home/atelier", W_OK)) setenv("BOPKG_TELECHARGEMENTS", "/home/atelier/.paquets", 1);
    for (; *paquets; paquets++) { char *b[] = { "/bin/bopkg", "install", (char *)*paquets, NULL }; lance(b); }
    unsetenv("BOPKG_TELECHARGEMENTS");
}

/* Le serveur d'affichage des logiciels exterieurs. */
static void prepare_affichage(void)
{
    static const char *const base[] = { "busybox-binsh", "xvfb", "xkbcomp", "xkeyboard-config", "font-misc-misc", "font-cursor-misc", 0 };
    appui("/usr/bin/Xvfb", base);
}

/* OpenGL calcule par le processeur : le pilote d'Alpine pour le serveur
 * d'affichage, Mesa de Debian pour les programmes glibc. Un echec n'empeche
 * pas d'ouvrir un programme qui s'en passe. */
static void prepare_opengl(void)
{
    static const char *const serveur[] = { "mesa-dri-gallium", 0 }, *const outils[] = { "dpkg", 0 };
    static const char *const liste = "/usr/share/bouchaud/opengl.liste", *const garde = "/home/atelier/.opengl";
    static int fait;
    if (fait || access(liste, F_OK) || access("/home/atelier", W_OK)) return;
    occupe("Préparation de l'affichage 3D (125 Mo la première fois)...");
    appui("/usr/lib/dri/swrast_dri.so", serveur);
    char *f[] = { "/bin/bopkg", "fige", (char *)liste, (char *)garde, NULL };
    int rc = lance(f);
    /* `dpkg-deb` ne sert qu'au premier depliage. */
    if (rc) { appui("/usr/bin/dpkg-deb", outils); rc = lance(f); }
    fprintf(stderr, "LOGICIELS_OPENGL rc=%d\n", rc);
    fait = !rc;
}

/* Ce que demande en plus le programme choisi, d'apres son contenu. */
static void prepare_programme(const char *fichier)
{
    static const char *const windows[] = { "gnutls", "wine", 0 };
    enum fmt_genre g = genre(fichier);
    prepare_affichage();
    if (g == FMT_LINUX || g == FMT_APPIMAGE) prepare_opengl();
    if (g != FMT_WINDOWS && g != FMT_WINDOWS_32) return;
    occupe("Installation de Wine (130 Mo la première fois)...");
    appui("/usr/bin/wine", windows);
}

static void installe(void)
{
    if (!n) return;
    const char *nom = liste[choix].nom;
    occupe("Installation en cours...");
    if (!liste[choix].dossier) { snprintf(statut, sizeof statut, "%s est déjà installé.", nom); return; }
    if (liste[choix].programme) {
        char c[400]; snprintf(c, sizeof c, "%s/%s", liste[choix].dossier, liste[choix].fichier);
        prepare_programme(c);
        prog("installe", c); scanne();
        return;
    }
    prepare_affichage();
    char *g[] = { "/bin/bopkg", "install", (char *)nom, NULL };
    int rc = lance(g);
    fprintf(stderr, "LOGICIELS_INSTALLE nom=%s rc=%d\n", nom, rc);
    snprintf(statut, sizeof statut, rc ? "Échec de l'installation de %s" : "%s installé", nom);
    scanne();
}

static void desinstalle(void)
{
    if (!n) return;
    const char *nom = liste[choix].nom;
    if (liste[choix].programme) { prog("retire", nom); scanne(); return; }
    char *g[] = { "/bin/bopkg", "remove", (char *)nom, NULL };
    int rc = lance(g);
    fprintf(stderr, "LOGICIELS_DESINSTALLE nom=%s rc=%d\n", nom, rc);
    snprintf(statut, sizeof statut, rc ? "%s n'est pas installé" : "%s désinstallé", nom);
    scanne();
}

/* Vrai : le bureau a recu la demande. */
static int ouvre(void)
{
    if (!n) return 0;
    const char *nom = liste[choix].nom;
    char man[300], l[300], cmd[320] = "";
    if (liste[choix].programme) {
        occupe("Ouverture...");
        prepare_programme(installe_dans(nom));
        if (prog("pret", nom)) return 0;
        snprintf(cmd, sizeof cmd, "/usr/bin/app-%s", nom);
    }
    snprintf(man, sizeof man, ETAT "/%s.files", nom);
    FILE *f = fopen(man, "r");
    if (f) {
        while (!cmd[0] && fgets(l, sizeof l, f))
            if (!strncmp(l, "usr/bin/", 8)) { l[strcspn(l, "\n")] = 0; snprintf(cmd, sizeof cmd, "/%s", l); break; }
        fclose(f);
    }
    if (!cmd[0]) { snprintf(statut, sizeof statut, "%s n'est pas installé", nom); return 0; }
    char t[400]; int k = snprintf(t, sizeof t, "x11:%s", cmd);
    fprintf(stderr, "LOGICIELS_OUVRE nom=%s commande=%s\n", nom, cmd);
    envoie(BO_GUI_TITLE, t, (uint32_t)k);
    /* C'est le bureau qui lance : ici, rien ne dit encore que la fenetre viendra. */
    snprintf(statut, sizeof statut, "%s : ouverture demandée, sa fenêtre va apparaître", nom);
    return 1;
}

static void clic(int x, int y)
{
    for (int k = 0; carte(k); k++) {
        const struct externe *e = carte(k);
        int cy = CARTE_Y + k * CARTE_PAS;
        if (x < 10 || x >= (int)vw - 10 || y < cy || y >= cy + CARTE_H) continue;
        if (e->present != rr_present || (rr != REFUS && rr != CHARGEMENT)) {
            envoie(BO_GUI_TITLE, e->demande, (uint32_t)strlen(e->demande));
            fprintf(stderr, "LOGICIELS_OUVRE nom=%s\n", e->nom);
        }
        return;
    }
    if (y >= debut() && y < debut() + lignes() * 24) {
        int i = premier + (y - debut()) / 24;
        if (i < n) choix = i;
        return;
    }
    if (y >= (int)BY && y < (int)BY + 26) {
        for (int i = 0; i < 4; i++)
            if (x >= (int)bt[i].x && x < (int)(bt[i].x + bt[i].w)) {
                if (i == 0) installe(); else if (i == 1) ouvre(); else if (i == 2) desinstalle(); else scanne();
            }
    }
}

/* Traite les messages recus, jusqu'au premier qui demande une action. */
static int pompe(int lit)
{
    static uint8_t rx[8192];
    static size_t plein;
    static uint32_t prec;
    int redessine = 0;
    if (lit) {
        ssize_t lu = read(gui_fd, rx + plein, sizeof rx - plein);
        if (lu <= 0) _exit(0);
        plein += (size_t)lu;
    }
    size_t o = 0;
    for (; !demandee && o + 16 <= plein;) {
        uint32_t len = get32(rx + o + 8);
        uint16_t genre = rx[o + 6] | (rx[o + 7] << 8);
        const uint8_t *c = rx + o + 16;
        if (len > sizeof rx - 16) { plein = 0; return redessine; }
        if (o + 16 + len > plein) break;
        if (genre == BO_GUI_ETAT_RR && len == 12 && get32(c) <= INTERROMPU) {
            rr = get32(c); blocs = get32(c + 4); total = get32(c + 8);
            redessine = 1;
        }
        if (genre == BO_GUI_CLOSE) { if (!affaire) _exit(0); fermer = 1; }
        if (genre == BO_GUI_KEY && !affaire && len >= 20 && get32(c + 16)) {
            uint32_t code = get32(c + 4), u = get32(c + 12);
            size_t sl = strlen(saisie);
            if (code == T_HAUT && choix > 0) choix--;
            else if (code == T_BAS && choix + 1 < n) choix++;
            else if (code == T_RETOUR && sl) saisie[sl - 1] = 0;
            else if (code == T_ENTREE) demandee = ENTREE;
            else if (code == T_CAR && u >= 32 && u < 127 && sl + 1 < sizeof saisie) { saisie[sl] = (char)u; saisie[sl + 1] = 0; }
            redessine = 1;
        }
        if (genre == BO_GUI_POINTER && len >= 16) {
            int32_t x = (int32_t)get32(c + 4), y = (int32_t)get32(c + 8);
            uint32_t b = get32(c + 12);
            if ((b & 1) && !(prec & 1) && x >= 0 && y >= 0 && !affaire) { demandee = CLIC; clic_x = x; clic_y = y; redessine = 1; }
            if (at_survol(x, y)) redessine = 1;
            prec = b;
        }
        if (genre == BO_GUI_WHEEL && len >= 16) { premier -= (int32_t)get32(c + 4); redessine = 1; }
        if (genre == BO_GUI_CONFIGURE && len >= 16) {
            uint32_t w = get32(c + 4), h = get32(c + 8);
            if (w && h && w <= aw && h <= ah && (w != vw || h != vh)) { vw = w; vh = h; redessine = 1; }
        }
        o += 16 + len;
    }
    memmove(rx, rx + o, plein - o);
    plein -= o;
    return redessine;
}

/* Attend un message, puis fait ce qu'il demande. */
static void tour(void)
{
    for (int lit = 1;; lit = 0) {
        int redessine = pompe(lit), quoi = demandee;
        demandee = RIEN;
        if (quoi == CLIC) clic(clic_x, clic_y);
        if (quoi == ENTREE) { if (saisie[0]) { telecharge(saisie); saisie[0] = 0; } else installe(); }
        if (redessine || quoi) dessine();
        if (!quoi) return;
    }
}

int main(void)
{
    gui_fd = (int)env("BO_GUI_FD");
    int sfd = (int)env("BO_SURFACE_FD");
    aw = env("BO_SURFACE_WIDTH"); ah = env("BO_SURFACE_HEIGHT"); stride = env("BO_SURFACE_STRIDE");
    if (!gui_fd || !aw || !ah || stride < aw * 4) { fprintf(stderr, "LOGICIELS environnement absent\n"); return 1; }
    surf = mmap(0, (size_t)stride * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (surf == MAP_FAILED) return 1;
    (void)atelier_police_charge(&p12, 12); (void)atelier_police_charge(&p14, 14);
    vw = aw < 640 ? aw : 640; vh = ah < 440 ? ah : 440;
    uint8_t hello[8]; put32(hello, BO_VERSION); put32(hello + 4, (uint32_t)getpid());
    envoie(BO_GUI_HELLO, hello, 8);
    envoie(BO_GUI_TITLE, "Logiciels", 9);
    scanne();
    struct pollfd f = { gui_fd, POLLIN, 0 };
    if (poll(&f, 1, 200) > 0) tour();
    dessine();
    fprintf(stderr, "LOGICIELS_PRET fichiers=%d\n", n);
    /* BOUCHAUD_LANCEUR_PROGRAMMES_V1 : ouvert par le lanceur pour CE programme.
     * Reussi, cette fenetre n'a plus rien a dire ; sinon elle dit ce qui manque. */
    const char *voulu = getenv("BO_LOGICIELS_OUVRE");
    if (voulu) {
        choisit(voulu);
        if (n && !strcmp(liste[choix].nom, voulu)) {
            unsetenv("BO_LOGICIELS_OUVRE");
            if (ouvre()) { dessine(); sleep(1); return 0; }
        } else snprintf(statut, sizeof statut, "Ce programme n'est plus installé.");
        dessine();
    }
    for (;;) {
        f.revents = 0;
        /* Un telechargement qui se termine apparait seul dans la liste. */
        static struct timespec vus[3];
        struct stat s;
        int bouge = 0;
        int p = poll(&f, 1, 2000);
        for (int i = 0; dossier(i); i++)
            if (!stat(dossier(i), &s) && memcmp(&s.st_mtim, &vus[i], sizeof vus[i])) { vus[i] = s.st_mtim; bouge = 1; }
        if (bouge) scanne();
        if (bouge) dessine();
        if (p > 0) tour();
    }
}
