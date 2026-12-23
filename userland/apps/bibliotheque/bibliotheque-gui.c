/*
 * BIBLIOTHEQUE-GUI -- la bibliotheque d'applications (BOUCHAUD_PAQUETS_V1),
 * application ring 3, client du protocole GUI (BOGU) comme la Calculatrice.
 *
 *   musl-gcc -O2 -static-pie -fPIE -I userland/libs/police \
 *       -o bibliotheque-gui userland/apps/bibliotheque/bibliotheque-gui.c
 *
 * Elle ne decide RIEN : tout passe par /bin/bo-pkg (verification des
 * signatures, installation transactionnelle, quota). Elle montre ce que
 * bo-pkg rapporte -- catalogue, fiche, progression, espace -- et lui
 * transmet les clics (Installer, Mettre a jour, Desinstaller). Le lancement
 * est une DEMANDE au bureau (message 8) : il ne lance que ce que l'etat
 * persistant de bo-pkg declare installe.
 *
 * Entrees : clic ; clavier = recherche (lettres, Retour arriere, Echap efface).
 *
 * Journal (sortie d'erreur, lu par les bancs) :
 *   BIBLIO_GUI_PRETE pid= l= h=
 *   BIBLIO_GUI_CATALOGUE n=
 *   BIBLIO_GUI_ACTION action= id=
 *   BIBLIO_GUI_FIN action= id= code=
 */
#define _GNU_SOURCE
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#include "composants.h"

#define BO_MAGIC 0x55474F42u
#define BO_VERSION 1u
#define BO_GUI_HELLO 1u
#define BO_GUI_TITLE 3u
#define BO_GUI_FRAME 6u
#define BO_GUI_LANCE 8u
#define BO_GUI_CONFIGURE 0x101u
#define BO_GUI_KEY 0x103u
#define BO_GUI_POINTER 0x104u
#define BO_GUI_CLOSE 0x106u

static int gui_fd = -1;
static uint32_t seq = 1;
static uint32_t *surf;
static uint32_t aw, ah, stride, vw, vh;

static void put16(uint8_t *p, uint16_t n) { p[0] = n; p[1] = n >> 8; }
static void put32(uint8_t *p, uint32_t n) { p[0] = n; p[1] = n >> 8; p[2] = n >> 16; p[3] = n >> 24; }
static uint32_t get32(const uint8_t *p) { return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24); }
static uint32_t env(const char *s) { const char *v = getenv(s); return v ? (uint32_t)strtoul(v, 0, 10) : 0; }

static void envoie(uint16_t genre, const void *charge, uint32_t n)
{
    uint8_t d[16 + 128];
    if (n > 128) n = 128;
    put32(d, BO_MAGIC); put16(d + 4, BO_VERSION); put16(d + 6, genre);
    put32(d + 8, n); put32(d + 12, seq++);
    memcpy(d + 16, charge, n);
    (void)write(gui_fd, d, 16 + n);
}

/* --- bo-pkg ---------------------------------------------------------------- */

#define PKG "/bin/bo-pkg"
#define MAXE 48

struct entree { char id[49], nom[65], version[24], statut[16], resume[121]; unsigned long taille; };
static struct entree liste[MAXE];
static int n_liste, choix = -1;
static char requete[33];
static char message[160];

/* La fiche de l'entree choisie. */
static struct { unsigned long taille, octets, requis; char installee[24]; int place; } fiche;
static unsigned long esp_quota, esp_utilise;

/* Action en cours : un enfant bo-pkg dont on lit la sortie (progression reelle). */
static pid_t enfant;
static int tube = -1;
static char action[16], action_id[49];
static char phase[16];
static unsigned pct;
static char tampon[512];
static size_t tampon_n;

static pid_t lance(char *const argv[], int *lecture)
{
    int p[2];
    if (pipe(p) != 0) return -1;
    pid_t pid = fork();
    if (pid < 0) { close(p[0]); close(p[1]); return -1; }
    if (pid == 0) {
        dup2(p[1], 1); dup2(p[1], 2);
        close(p[0]); close(p[1]);
        execv(PKG, argv);
        _exit(127);
    }
    close(p[1]);
    *lecture = p[0];
    return pid;
}

/* Execute bo-pkg et rend sa sortie (bornee), ou -1. */
static int execute(char *const argv[], char *sortie, size_t max)
{
    int fd;
    pid_t pid = lance(argv, &fd);
    size_t n = 0;
    if (pid < 0) return -1;
    for (;;) {
        ssize_t r = read(fd, sortie + n, max - 1 - n);
        if (r <= 0) break;
        n += (size_t)r;
        if (n >= max - 1) break;
    }
    sortie[n] = 0;
    close(fd);
    int st = 0;
    waitpid(pid, &st, 0);
    return WIFEXITED(st) ? WEXITSTATUS(st) : -1;
}

static const char *champ(const char *ligne, const char *cle, char *dst, size_t max)
{
    size_t k = strlen(cle);
    const char *p = strstr(ligne, cle);
    if (!p || (p != ligne && p[-1] != ' ') || p[k] != '=') return NULL;
    p += k + 1;
    size_t i = 0;
    while (p[i] && p[i] != ' ' && p[i] != '\n' && i + 1 < max) { dst[i] = p[i] == '_' ? ' ' : p[i]; i++; }
    dst[i] = 0;
    return dst;
}

static void lit_fiche(void)
{
    static char sortie[2048];
    memset(&fiche, 0, sizeof fiche);
    if (choix < 0 || choix >= n_liste) return;
    char *argv[] = { PKG, "fiche", liste[choix].id, NULL };
    if (execute(argv, sortie, sizeof sortie) != 0) return;
    char v[32];
    if (champ(sortie, "taille", v, sizeof v)) fiche.taille = strtoul(v, 0, 10);
    if (champ(sortie, "octets", v, sizeof v)) fiche.octets = strtoul(v, 0, 10);
    if (champ(sortie, "espace_requis", v, sizeof v)) fiche.requis = strtoul(v, 0, 10);
    if (champ(sortie, "assez_de_place", v, sizeof v)) fiche.place = v[0] == '1';
    champ(sortie, "installee", fiche.installee, sizeof fiche.installee);
}

static void lit_espace(void)
{
    static char sortie[256];
    char v[32];
    char *argv[] = { PKG, "espace", NULL };
    if (execute(argv, sortie, sizeof sortie) == 0) {
        if (champ(sortie, "quota", v, sizeof v)) esp_quota = strtoul(v, 0, 10);
        if (champ(sortie, "utilise", v, sizeof v)) esp_utilise = strtoul(v, 0, 10);
    }
}

static void lit_catalogue(void)
{
    static char sortie[16384];
    char precedent[49];
    strcpy(precedent, choix >= 0 && choix < n_liste ? liste[choix].id : "");
    n_liste = 0; choix = -1;
    char *argv_tout[] = { PKG, "catalogue", NULL };
    char *argv_q[] = { PKG, "catalogue", requete, NULL };
    int code = execute(requete[0] ? argv_q : argv_tout, sortie, sizeof sortie);
    if (code != 0) {
        snprintf(message, sizeof message, "Aucun catalogue. Utilisez Actualiser.");
        return;
    }
    for (char *l = strtok(sortie, "\n"); l && n_liste < MAXE; l = strtok(NULL, "\n")) {
        if (!strncmp(l, "BOUCHAUD_PKG_", 13)) continue;
        struct entree *e = &liste[n_liste];
        char *f[6];
        int k = 0;
        for (char *s = l; k < 6; ) {
            f[k++] = s;
            char *b = k < 6 ? strchr(s, '|') : NULL;
            if (!b) break;
            *b = 0; s = b + 1;
        }
        if (k < 6) continue;
        snprintf(e->id, sizeof e->id, "%s", f[0]);
        snprintf(e->nom, sizeof e->nom, "%s", f[1]);
        snprintf(e->version, sizeof e->version, "%s", f[2]);
        e->taille = strtoul(f[3], 0, 10);
        snprintf(e->statut, sizeof e->statut, "%s", f[4]);
        snprintf(e->resume, sizeof e->resume, "%s", f[5]);
        if (!strcmp(e->id, precedent)) choix = n_liste;
        n_liste++;
    }
    if (choix < 0 && n_liste) choix = 0;
    fprintf(stderr, "BIBLIO_GUI_CATALOGUE n=%d\n", n_liste);
    lit_fiche();
}

static void demarre(const char *act, const char *id)
{
    if (enfant) return;
    char *argv_i[] = { PKG, "installe-id", (char *)id, NULL };
    char *argv_r[] = { PKG, "retire", (char *)id, NULL };
    char *argv_a[] = { PKG, "actualise", (char *)id, NULL };
    char *const *argv = !strcmp(act, "retire") ? argv_r : !strcmp(act, "actualise") ? argv_a : argv_i;
    enfant = lance((char *const *)argv, &tube);
    if (enfant < 0) { enfant = 0; snprintf(message, sizeof message, "Lancement de bo-pkg impossible"); return; }
    snprintf(action, sizeof action, "%s", act);
    snprintf(action_id, sizeof action_id, "%s", id);
    phase[0] = 0; pct = 0; tampon_n = 0; message[0] = 0;
    fprintf(stderr, "BIBLIO_GUI_ACTION action=%s id=%s\n", act, id);
}

static void analyse_ligne(const char *l)
{
    char v[32];
    if (!strncmp(l, "BOUCHAUD_PKG_PROGRES", 20)) {
        if (champ(l, "phase", phase, sizeof phase) && champ(l, "pct", v, sizeof v)) pct = (unsigned)strtoul(v, 0, 10);
    } else if (!strncmp(l, "BOUCHAUD_PKG_REFUS", 18)) {
        const char *r = strstr(l, "raison=");
        snprintf(message, sizeof message, "Refusé : %s", r ? r + 7 : "?");
    }
}

static void fin_action(int st)
{
    int code = WIFEXITED(st) ? WEXITSTATUS(st) : -1;
    close(tube); tube = -1; enfant = 0;
    fprintf(stderr, "BIBLIO_GUI_FIN action=%s id=%s code=%d\n", action, action_id, code);
    if (code == 0) snprintf(message, sizeof message, "%s : terminé", !strcmp(action, "retire") ? "Désinstallation" : !strcmp(action, "actualise") ? "Catalogue" : "Installation");
    else if (!message[0]) snprintf(message, sizeof message, "Échec (code %d)", code);
    phase[0] = 0;
    lit_catalogue();
    lit_espace();
}

/* Lit la sortie de l'enfant ; rend 1 s'il faut redessiner. */
static int pompe_enfant(void)
{
    char b[256];
    ssize_t r = read(tube, b, sizeof b);
    if (r > 0) {
        for (ssize_t i = 0; i < r; i++) {
            if (b[i] == '\n' || tampon_n + 1 >= sizeof tampon) { tampon[tampon_n] = 0; analyse_ligne(tampon); tampon_n = 0; }
            else tampon[tampon_n++] = b[i];
        }
        return 1;
    }
    int st = 0;
    if (waitpid(enfant, &st, 0) > 0) fin_action(st);
    return 1;
}

/* --- dessin ---------------------------------------------------------------- */

static void boite(uint32_t x, uint32_t y, uint32_t l, uint32_t h, uint32_t c)
{
    for (uint32_t j = y; j < y + h && j < vh; j++) {
        uint32_t *ligne = (uint32_t *)((uint8_t *)surf + (size_t)j * stride);
        for (uint32_t i = x; i < x + l && i < vw; i++) ligne[i] = c;
    }
}

static struct atelier_police p12, p13, p16;
static struct at_toile toile(void) { return (struct at_toile){ surf, stride, (int)vw, (int)vh }; }

static void trame(void)
{
    uint8_t p[24];
    put32(p, 1); put32(p + 4, 0); put32(p + 8, 0); put32(p + 12, 0);
    put32(p + 16, vw); put32(p + 20, vh);
    envoie(BO_GUI_FRAME, p, 24);
}

#define PAD 8u
#define BARRE_H 44u
#define LIGNE_H 44u
#define LISTE_L(vw) ((vw) * 2 / 5)

static void rect_bouton(int i, uint32_t *x, uint32_t *y, uint32_t *l, uint32_t *h)
{
    uint32_t gx = LISTE_L(vw) + 2 * PAD;
    *l = vw > gx + PAD ? (vw - gx - PAD) / 3 : 1;
    *x = gx + (uint32_t)i * (*l + 4);
    *y = vh - 70; *h = 30;
    if (i == 2) { *l = *l > 4 ? *l - 4 : 1; }
}

static const char *etiquette(int i)
{
    const char *s = choix >= 0 && choix < n_liste ? liste[choix].statut : "";
    if (i == 0) return !strcmp(s, "mise-a-jour") ? "Mettre à jour" : !strcmp(s, "installe") ? "Ouvrir" : "Installer";
    if (i == 1) return !strcmp(s, "mise-a-jour") ? "Ouvrir" : "";
    return !strcmp(s, "non-installe") || !s[0] ? "" : "Désinstaller";
}

static void rect_actualiser(uint32_t *x, uint32_t *y, uint32_t *l, uint32_t *h)
{
    *l = 120; *x = vw > *l + PAD ? vw - *l - PAD : 0; *y = PAD; *h = 28;
}

static void mo(char *dst, size_t n, unsigned long o)
{
    if (o >= 1024 * 1024) snprintf(dst, n, "%lu,%lu Mo", o / 1048576, (o % 1048576) * 10 / 1048576);
    else snprintf(dst, n, "%lu Ko", (o + 1023) / 1024);
}

static void dessine(void)
{
    char s[200], a[24], b[24];
    const struct at_toile t = toile();
    int L = (int)vw, H = (int)vh, ll = (int)LISTE_L(vw);
    uint32_t bx, by, bl, bh;
    at_debut();
    boite(0, 0, vw, vh, AT_CONTENU);
    at_barre(&t, 0, BARRE_H, 0);
    rect_actualiser(&bx, &by, &bl, &bh);
    at_champ(&t, PAD, PAD, (int)bx - 2 * (int)PAD, 28, requete[0] != 0);
    at_ecrit_court(&t, &p13, PAD + 10, PAD + 6, requete[0] ? requete : "Rechercher une application",
                   requete[0] ? AT_ENCRE : AT_TENUE, 0, (int)bx - 2 * (int)PAD);
    at_bouton(&t, &p13, (int)bx, (int)by, (int)bl, (int)bh, "Actualiser", enfant ? AT_INACTIF : AT_NORMAL);
    /* Liste. */
    for (int i = 0; i < n_liste; i++) {
        int y = (int)(BARRE_H + PAD) + i * (int)LIGNE_H;
        if (y + (int)LIGNE_H > H - 30) break;
        if (i == choix) at_choisie(&t, PAD, y, ll, LIGNE_H - 2);
        else if (at_zone(PAD, y, ll, LIGNE_H - 2)) at_pave(&t, PAD, y, ll, LIGNE_H - 2, 6, AT_VOILE, 14);
        const char *etat = liste[i].statut;
        int maj = !strcmp(etat, "mise-a-jour"), la = !strcmp(etat, "installe");
        at_ecrit_court(&t, &p13, PAD + 10, y + 5, liste[i].nom, AT_ENCRE, 1, ll - 84);
        at_ecrit_court(&t, &p12, PAD + 10, y + 22, liste[i].version, i == choix ? AT_ENCRE : AT_DOUCE, 0, ll - 84);
        const char *mot = la ? "Installée" : maj ? "Mise à jour" : "";
        at_ecrit(&t, &p12, (int)PAD + ll - 10 - atelier_largeur(&p12, mot), y + 13, mot,
                 i == choix ? AT_ENCRE : la ? AT_SUCCES : AT_ALERTE, 0, (int)PAD + ll);
    }
    if (!n_liste) at_ecrit(&t, &p13, PAD + 10, BARRE_H + 18, message[0] ? message : "Aucune application", AT_DOUCE, 0, L);
    /* Fiche. */
    int gx = ll + 2 * (int)PAD + 8;
    at_pave(&t, ll + (int)PAD + 6, BARRE_H, 1, H - (int)BARRE_H - 30, 0, AT_VOILE, 22);
    if (choix >= 0 && choix < n_liste) {
        struct entree *e = &liste[choix];
        int y = BARRE_H + 14;
        at_ecrit_court(&t, &p16, gx, y, e->nom, AT_ENCRE, 1, L - 10);
        if (fiche.installee[0]) snprintf(s, sizeof s, "Version %s, installée : %s", e->version, fiche.installee);
        else snprintf(s, sizeof s, "Version %s", e->version);
        at_ecrit_court(&t, &p12, gx, y + 26, s, AT_DOUCE, 0, L - 10);
        at_ecrit_court(&t, &p13, gx, y + 52, e->resume, AT_ENCRE, 0, L - 10);
        mo(a, sizeof a, fiche.taille); mo(b, sizeof b, fiche.octets);
        snprintf(s, sizeof s, "%s sur le disque, %s à télécharger", a, b);
        at_ecrit_court(&t, &p12, gx, y + 78, s, AT_DOUCE, 0, L - 10);
        if (!fiche.place && strcmp(e->statut, "installe"))
            at_ecrit(&t, &p12, gx, y + 100, "Pas assez de place", AT_DANGER, 0, L - 10);
        for (int i = 0; i < 3; i++) {
            const char *lab = etiquette(i);
            if (!lab[0]) continue;
            rect_bouton(i, &bx, &by, &bl, &bh);
            at_bouton(&t, &p13, (int)bx, (int)by, (int)bl, (int)bh, lab,
                      enfant ? AT_INACTIF : i == 2 ? AT_DESTRUCTIF : i == 0 ? AT_PRINCIPAL : AT_NORMAL);
        }
    }
    /* Progression reelle (phases rapportees par bo-pkg). */
    if (enfant) {
        int charge = !strcmp(phase, "telechargement"), verifie = !strcmp(phase, "verification");
        int base = charge ? 0 : verifie ? 60 : 70, part = charge ? 60 : verifie ? 10 : 30;
        at_ecrit(&t, &p12, gx, H - 122, charge ? "Téléchargement" : verifie ? "Vérification" : phase[0] ? "Installation" : "Préparation", AT_ENCRE, 0, L);
        at_jauge(&t, gx, H - 98, L - gx - (int)PAD, 6, phase[0] ? (base + part * (int)pct / 100) * 10 : 0, AT_ACCENT);
    }
    /* Pied : message et espace disque. */
    at_barre(&t, H - 28, 28, 1);
    mo(a, sizeof a, esp_utilise); mo(b, sizeof b, esp_quota);
    snprintf(s, sizeof s, "%s utilisés sur %s", a, b);
    int xe = L - 12 - atelier_largeur(&p12, s);
    at_ecrit(&t, &p12, xe, H - 22, s, AT_DOUCE, 0, L);
    if (message[0] && n_liste) at_ecrit_court(&t, &p12, 12, H - 22, message, AT_DOUCE, 0, xe - 10);
    trame();
}

/* --- entrees --------------------------------------------------------------- */

static void clic_bouton(int i)
{
    if (choix < 0 || choix >= n_liste || !etiquette(i)[0]) return;
    struct entree *e = &liste[choix];
    const char *lab = etiquette(i);
    if (!strcmp(lab, "Ouvrir")) {
        envoie(BO_GUI_LANCE, e->id, (uint32_t)strlen(e->id));
        snprintf(message, sizeof message, "Lancement de %s", e->nom);
    } else if (!strcmp(lab, "Désinstaller")) {
        demarre("retire", e->id);
    } else {
        demarre("installe", e->id);
    }
}

static int pompe(void)
{
    static uint8_t rx[8192];
    static size_t plein;
    static uint32_t boutons_prec;
    int redessine = 0;
    ssize_t lu = read(gui_fd, rx + plein, sizeof rx - plein);
    if (lu <= 0) _exit(0);
    plein += (size_t)lu;
    size_t o = 0;
    for (; o + 16 <= plein;) {
        uint32_t len = get32(rx + o + 8);
        uint16_t genre = rx[o + 6] | (rx[o + 7] << 8);
        const uint8_t *c = rx + o + 16;
        if (len > sizeof rx - 16) { plein = 0; return redessine; }
        if (o + 16 + len > plein) break;
        if (genre == BO_GUI_CLOSE) _exit(0);
        if (genre == BO_GUI_KEY && len >= 20 && get32(c + 16)) {
            uint32_t code = get32(c + 4), u = get32(c + 12);
            size_t n = strlen(requete);
            if (code == 8) { requete[0] = 0; lit_catalogue(); redessine = 1; }
            else if (code == 2 && n) { requete[n - 1] = 0; lit_catalogue(); redessine = 1; }
            else if (code == 0 && u >= 0x20 && u < 0x7f && n + 1 < sizeof requete) {
                requete[n] = (char)u; requete[n + 1] = 0; lit_catalogue(); redessine = 1;
            }
        }
        if (genre == BO_GUI_POINTER && len >= 16) {
            int32_t x = (int32_t)get32(c + 4), y = (int32_t)get32(c + 8);
            uint32_t b = get32(c + 12);
            if ((b & 1) && !(boutons_prec & 1) && x >= 0 && y >= 0) {
                uint32_t ux = (uint32_t)x, uy = (uint32_t)y, bx, by, bl, bh;
                rect_actualiser(&bx, &by, &bl, &bh);
                if (ux >= bx && ux < bx + bl && uy >= by && uy < by + bh) {
                    FILE *f = fopen("/etc/bouchaud/depots", "r");
                    char src[256] = "";
                    if (f) { if (fgets(src, sizeof src, f)) src[strcspn(src, "\r\n")] = 0; fclose(f); }
                    if (src[0]) demarre("actualise", src);
                    else snprintf(message, sizeof message, "Aucun dépôt (/etc/bouchaud/depots)");
                    redessine = 1;
                }
                for (int i = 0; i < n_liste; i++) {
                    uint32_t ly = BARRE_H + PAD + (uint32_t)i * LIGNE_H;
                    if (ux >= PAD && ux < PAD + LISTE_L(vw) && uy >= ly && uy < ly + LIGNE_H - 2 && i != choix) {
                        choix = i; lit_fiche(); redessine = 1;
                    }
                }
                for (int i = 0; i < 3; i++) {
                    rect_bouton(i, &bx, &by, &bl, &bh);
                    if (ux >= bx && ux < bx + bl && uy >= by && uy < by + bh) { clic_bouton(i); redessine = 1; }
                }
            }
            if (at_survol(x, y)) redessine = 1;
            boutons_prec = b;
        }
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

int main(void)
{
    gui_fd = (int)env("BO_GUI_FD");
    int sfd = (int)env("BO_SURFACE_FD");
    aw = env("BO_SURFACE_WIDTH"); ah = env("BO_SURFACE_HEIGHT"); stride = env("BO_SURFACE_STRIDE");
    if (!gui_fd || !aw || !ah || stride < aw * 4) { fprintf(stderr, "BIBLIO_GUI environnement absent\n"); return 1; }
    surf = mmap(0, (size_t)stride * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (surf == MAP_FAILED) { perror("BIBLIO_GUI mmap"); return 1; }
    (void)atelier_police_charge(&p12, 12); (void)atelier_police_charge(&p13, 13); (void)atelier_police_charge(&p16, 16);
    vw = aw < 700 ? aw : 700; vh = ah < 480 ? ah : 480;
    signal(SIGPIPE, SIG_IGN);
    uint8_t hello[8]; put32(hello, BO_VERSION); put32(hello + 4, (uint32_t)getpid());
    envoie(BO_GUI_HELLO, hello, 8);
    envoie(BO_GUI_TITLE, "Bibliothèque", sizeof "Bibliothèque" - 1);
    struct pollfd f[2] = { { gui_fd, POLLIN, 0 }, { -1, POLLIN, 0 } };
    if (poll(f, 1, 200) > 0) pompe();
    lit_catalogue();
    lit_espace();
    dessine();
    fprintf(stderr, "BIBLIO_GUI_PRETE pid=%d l=%u h=%u\n", (int)getpid(), vw, vh);
    for (;;) {
        f[0].revents = f[1].revents = 0;
        f[1].fd = enfant ? tube : -1;
        if (poll(f, 2, -1) <= 0) continue;
        int r = 0;
        if (f[1].revents) r |= pompe_enfant();
        if (f[0].revents) r |= pompe();
        if (r) dessine();
    }
}
