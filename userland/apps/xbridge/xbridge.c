/*
 * XBRIDGE -- affichage des logiciels non natifs (X11) dans une fenetre du bureau.
 *
 * Client ordinaire du protocole GUI (comme Notes). Il lance un serveur X
 * invisible (Xvfb, paquet Alpine installe par bopkg), puis le logiciel demande,
 * et recopie l'ecran virtuel dans la surface de la fenetre. Clavier et souris
 * de la fenetre sont rejoues dans le serveur X par l'extension XTEST (protocole
 * X ecrit ici a la main : aucune bibliotheque X cote pont).
 *
 * Environnement : BO_XBRIDGE_CMD = commande du logiciel (separee par des espaces).
 * Journal (sortie d'erreur) :
 *   XBRIDGE_PRET largeur= hauteur= serveur_pid= client_pid=
 *   XBRIDGE_TRAME n= non_nuls=
 *   XBRIDGE_CLIENT_FINI statut=
 *   XBRIDGE_FERMEE
 *   XBRIDGE_PREMIERE_IMAGE ms=
 *   XBRIDGE_ECHEC
 *
 * Presse-papiers : CLIPBOARD de X et celui du bureau se suivent dans les deux
 * sens. La regle du bureau reste la sienne : il ne donne le contenu, et
 * n'accepte le notre, que si cette fenetre a le foyer.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <emmintrin.h>
#include <fcntl.h>
#include <poll.h>
#include <glob.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#include "composants.h"

#define BO_MAGIC 0x55474F42u
#define BO_VERSION 1u
#define BO_GUI_HELLO 1u
#define BO_GUI_TITLE 3u
#define BO_GUI_FRAME 6u
#define BO_GUI_PRESSE_ECRIT 7u
#define BO_GUI_TAILLE 10u
#define BO_GUI_CONFIGURE 0x101u
#define BO_GUI_KEY 0x103u
#define BO_GUI_POINTER 0x104u
#define BO_GUI_WHEEL 0x105u
#define BO_GUI_CLOSE 0x106u
#define BO_GUI_PRESSE 0x107u
#define CHARGE_MAX 4096u

enum { T_CAR = 0, T_ENTREE, T_RETOUR, T_TAB, T_HAUT, T_BAS, T_GAUCHE, T_DROITE,
       T_ECHAP, T_DEBUT, T_FIN, T_PAGE_HAUT, T_PAGE_BAS, T_SUPPR, T_INSERER, T_FONCTION,
       T_MENU, T_SUPER, T_IMPRESSION, T_PAUSE, T_ARRET_DEFIL };

static int gui_fd = -1, xfd = -1, xtest = 0;
static uint32_t seq = 1, *surf, aw, ah, stride, vw, vh;
static pid_t pid_x, pid_c;

static void put16(uint8_t *p, uint16_t n) { p[0] = n; p[1] = n >> 8; }
static void put32(uint8_t *p, uint32_t n) { p[0] = n; p[1] = n >> 8; p[2] = n >> 16; p[3] = n >> 24; }
static uint32_t get32(const uint8_t *p) { return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24); }
static uint32_t env(const char *s) { const char *v = getenv(s); return v ? (uint32_t)strtoul(v, 0, 10) : 0; }
static void dort(int ms) { struct timespec t = { ms / 1000, (ms % 1000) * 1000000L }; nanosleep(&t, 0); }

static void envoie(uint16_t genre, const void *charge, uint32_t n)
{
    uint8_t d[16 + CHARGE_MAX];
    if (n > CHARGE_MAX) n = CHARGE_MAX;
    put32(d, BO_MAGIC); put16(d + 4, BO_VERSION); put16(d + 6, genre);
    put32(d + 8, n); put32(d + 12, seq++);
    memcpy(d + 16, charge, n);
    for (uint32_t o = 0; o < 16 + n;) {
        ssize_t k = write(gui_fd, d + o, 16 + n - o);
        if (k > 0) o += (uint32_t)k;
        else if (k < 0 && (errno == EAGAIN || errno == EINTR)) dort(2);
        else return;
    }
}

/* ---- protocole X minimal ---- */
static int lit_plein(int fd, uint8_t *b, size_t n)
{
    size_t o = 0;
    while (o < n) {
        ssize_t k = read(fd, b + o, n - o);
        if (k <= 0) { if (k < 0 && errno == EAGAIN) { dort(5); continue; } return -1; }
        o += (size_t)k;
    }
    return 0;
}

#define ECRAN_PRIVE 64
#define PR_BO_RENONCE_SECRETS 0x424F0001
/* Un ecran virtuel par application : `:N`, reserve tant que le pont vit. */
static int ecran_n;

/* Verrou d'un fichier de /tmp/xfb. Le noyau le rend a la mort du pont. */
static int verrou(const char *nom)
{
    char chemin[320];
    snprintf(chemin, sizeof chemin, "/tmp/xfb/%s.verrou", nom);
    int fd = open(chemin, O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    struct flock v = { .l_type = F_WRLCK, .l_whence = SEEK_SET };
    if (fd >= 0 && fcntl(fd, F_SETLK, &v)) { close(fd); return -1; }
    return fd;
}

static uint32_t racine, fenetre_x;              /* fenetre invisible qui tient la selection */
static int x_connecte(void)
{
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    struct sockaddr_un a = { .sun_family = AF_UNIX };
    snprintf(a.sun_path, sizeof a.sun_path, "/tmp/.X11-unix/X%d", ecran_n);
    if (connect(fd, (struct sockaddr *)&a, sizeof a)) { close(fd); return -1; }
    uint8_t s[12] = { 'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0 };
    if (write(fd, s, 12) != 12) { close(fd); return -1; }
    uint8_t r[8];
    if (lit_plein(fd, r, 8)) { close(fd); return -1; }
    size_t reste = (size_t)(r[6] | (r[7] << 8)) * 4;
    uint8_t *tmp = malloc(reste ? reste : 1);
    int ok = r[0] == 1 && lit_plein(fd, tmp, reste) == 0 && reste >= 32;
    if (ok) {
        size_t ecran = 32 + (((size_t)(tmp[16] | (tmp[17] << 8)) + 3) & ~(size_t)3) + (size_t)tmp[21] * 8;
        ok = ecran + 4 <= reste;
        if (ok) { racine = get32(tmp + ecran); fenetre_x = get32(tmp + 4); }
    }
    free(tmp);
    if (!ok) { close(fd); return -1; }
    return fd;
}

/* Une reponse attendue ; les evenements intercales ne nous concernent pas encore. */
static int x_reponse(uint8_t r[32])
{
    do { if (lit_plein(xfd, r, 32)) return -1; } while (r[0] > 1);
    return r[0] == 1 ? 0 : -1;
}

static int x_extension(const char *nom, int *evenement)
{
    size_t n = strlen(nom), pad = (n + 3) & ~3u;
    uint8_t q[8 + 32] = { 98, 0 };
    put16(q + 2, (uint16_t)(2 + pad / 4)); put16(q + 4, (uint16_t)n);
    memcpy(q + 8, nom, n);
    if (write(xfd, q, 8 + pad) < 0) return 0;
    uint8_t r[32];
    if (x_reponse(r)) return 0;
    if (evenement) *evenement = r[10];
    return r[8] ? r[9] : 0;                       /* present, opcode majeur */
}

static uint32_t x_atome(const char *nom)
{
    size_t n = strlen(nom), pad = (n + 3) & ~3u;
    uint8_t q[8 + 32] = { 16, 0 }, r[32];
    put16(q + 2, (uint16_t)(2 + pad / 4)); put16(q + 4, (uint16_t)n);
    memcpy(q + 8, nom, n);
    if (write(xfd, q, 8 + pad) < 0 || x_reponse(r)) return 0;
    return get32(r + 8);
}

static void x_fake(uint8_t type, uint8_t detail, int x, int y)
{
    if (!xtest) return;
    uint8_t q[36] = { (uint8_t)xtest, 2 };
    put16(q + 2, 9);
    q[4] = type; q[5] = detail;
    put16(q + 24, (uint16_t)x); put16(q + 26, (uint16_t)y);
    (void)write(xfd, q, 36);
}

/* ---- presse-papiers ---- */
enum { A_ATOME = 4, A_CHAINE = 31 };
static uint32_t a_presse, a_utf8, a_cibles, a_depot;
static int ev_selection = -1;
static uint8_t presse[CHARGE_MAX];
static uint32_t presse_n;

static void presse_prepare(void)
{
    int premier = 0, xfixes = x_extension("XFIXES", &premier);
    a_presse = x_atome("CLIPBOARD"); a_utf8 = x_atome("UTF8_STRING");
    a_cibles = x_atome("TARGETS"); a_depot = x_atome("BO_PRESSE_PAPIERS");
    uint8_t w[32] = { 1, 0 };                     /* CreateWindow, InputOnly */
    put16(w + 2, 8); put32(w + 4, fenetre_x); put32(w + 8, racine);
    put16(w + 16, 1); put16(w + 18, 1); put16(w + 22, 2);
    (void)write(xfd, w, 32);
    if (!xfixes || !a_presse || !a_utf8) { fprintf(stderr, "XBRIDGE_PRESSE_PAPIERS absent\n"); return; }
    uint8_t v[12] = { (uint8_t)xfixes, 0 }, r[32];
    put16(v + 2, 3); put32(v + 4, 5);
    if (write(xfd, v, 12) != 12 || x_reponse(r)) return;
    uint8_t s[16] = { (uint8_t)xfixes, 2 };       /* prevenir a chaque nouveau proprietaire */
    put16(s + 2, 4); put32(s + 4, fenetre_x); put32(s + 8, a_presse); put32(s + 12, 1);
    (void)write(xfd, s, 16);
    ev_selection = premier;
}

/* Le bureau donne son contenu : nous en devenons proprietaire cote X. */
static void presse_recoit(const uint8_t *c, uint32_t n)
{
    if (ev_selection < 0) return;
    presse_n = n < CHARGE_MAX ? n : CHARGE_MAX;
    memcpy(presse, c, presse_n);
    uint8_t q[16] = { 22, 0 };
    put16(q + 2, 4); put32(q + 4, fenetre_x); put32(q + 8, a_presse);
    (void)write(xfd, q, 16);
}

/* Un logiciel X colle : lui remettre notre contenu. */
static void presse_sert(const uint8_t *e)
{
    uint32_t demandeur = get32(e + 12), cible = get32(e + 20), prop = get32(e + 24);
    if (!prop) prop = cible;
    static uint8_t q[24 + CHARGE_MAX + 4];
    uint32_t n = 0, unites = 0, type = cible;
    memset(q, 0, sizeof q);
    if (cible == a_cibles) {
        put32(q + 24, a_cibles); put32(q + 28, a_utf8); put32(q + 32, A_CHAINE);
        n = 12; unites = 3; type = A_ATOME; q[16] = 32;
    } else if (cible == a_utf8 || cible == A_CHAINE) {
        memcpy(q + 24, presse, presse_n);
        n = unites = presse_n; q[16] = 8;
    } else prop = 0;
    if (prop) {
        uint32_t pad = (n + 3) & ~3u;
        q[0] = 18; put16(q + 2, (uint16_t)(6 + pad / 4));
        put32(q + 4, demandeur); put32(q + 8, prop); put32(q + 12, type); put32(q + 20, unites);
        (void)write(xfd, q, 24 + pad);
    }
    uint8_t r[44] = { 25, 0 };                    /* SendEvent(SelectionNotify) */
    put16(r + 2, 11); put32(r + 4, demandeur);
    r[12] = 31; put32(r + 16, get32(e + 4)); put32(r + 20, demandeur);
    put32(r + 24, get32(e + 16)); put32(r + 28, cible); put32(r + 32, prop);
    (void)write(xfd, r, 44);
}

static void presse_envoie(const uint8_t *r, uint32_t n)
{
    if (get32(r + 8) != a_utf8 || r[1] != 8) return;   /* type, format */
    uint32_t total = get32(r + 16);
    if (total > n) return;
    const uint8_t *t = r + 32;
    if (get32(r + 12) || total > CHARGE_MAX) {     /* couper entre deux caracteres */
        if (total > CHARGE_MAX) total = CHARGE_MAX;
        uint32_t d = total;
        while (d && (t[d - 1] & 0xC0) == 0x80) d--;
        uint8_t tete = d ? t[d - 1] : 0;
        uint32_t attendu = tete >= 0xF0 ? 4 : tete >= 0xE0 ? 3 : tete >= 0xC0 ? 2 : 1;
        if (d && total - (d - 1) < attendu) total = d - 1;
        fprintf(stderr, "XBRIDGE_PRESSE_PAPIERS coupe a %u octets\n", total);
    }
    if (total) envoie(BO_GUI_PRESSE_ECRIT, t, total);
}

/* DAMAGE RawRectangles : Xvfb annonce les dessins sur la racine.
   Regrouper les rectangles avant de lire les pixels. Sans l'extension
   on conserve le balayage periodique. */
static int ev_degat = -1;
static uint32_t x0, y0, x1, y1;
static void prepare_degats(void)
{
    int ev;
    int op = x_extension("DAMAGE", &ev);
    if (!op || ev <= 1) return;
    uint8_t version[12] = { op, 0, 3, 0, 1, 0, 0, 0, 1 }, r[32];
    if (write(xfd, version, 12) != 12 || x_reponse(r) || get32(r + 8) != 1) return;
    uint8_t q[16] = { op, 1, 4 };
    put32(q + 4, fenetre_x + 1);
    put32(q + 8, racine);
    if (write(xfd, q, 16) == 16) ev_degat = ev;
}

static void note_degat(const uint8_t *e)
{
    int x = (int16_t)(e[16] | e[17] << 8), y = (int16_t)(e[18] | e[19] << 8);
    int fin_x = x + (e[20] | e[21] << 8), fin_y = y + (e[22] | e[23] << 8);
    if (fin_x <= 0 || fin_y <= 0 || x >= (int)vw || y >= (int)vh) return;
    uint32_t a = x < 0 ? 0 : (uint32_t)x & ~3u, b = y < 0 ? 0 : (uint32_t)y;
    uint32_t c = ((uint32_t)fin_x + 3) & ~3u, d = (uint32_t)fin_y;
    if (!x1 || a < x0) x0 = a;
    if (!y1 || b < y0) y0 = b;
    if (c > x1) x1 = c;
    if (d > y1) y1 = d;
}

static uint64_t maintenant_ms(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

static void x_evenement(const uint8_t *e)
{
    int type = e[0] & 0x7f;
    if (type == ev_degat) { note_degat(e); return; }
    if (type == ev_selection) {
        uint32_t maitre = get32(e + 8);
        if (!maitre || maitre == fenetre_x) return;
        uint8_t q[24] = { 24, 0 };                /* ConvertSelection vers notre fenetre */
        put16(q + 2, 6); put32(q + 4, fenetre_x); put32(q + 8, a_presse);
        put32(q + 12, a_utf8); put32(q + 16, a_depot); put32(q + 20, get32(e + 16));
        (void)write(xfd, q, 24);
    } else if (type == 30) presse_sert(e);
    else if (type == 31 && get32(e + 20)) {
        uint8_t q[24] = { 20, 1 };                /* GetProperty, puis effacer */
        put16(q + 2, 6); put32(q + 4, fenetre_x); put32(q + 8, a_depot); put32(q + 20, CHARGE_MAX / 4);
        (void)write(xfd, q, 24);
    }
}

/* Tout ce que le serveur X a a dire ; la seule reponse attendue ici est GetProperty. */
static void x_vide(void)
{
    static uint8_t b[32 + CHARGE_MAX + 4096];
    static size_t plein;
    /* Ne pas affamer les entrees GUI sous une rafale de dessins. */
    for (int lot = 0; lot < 8; lot++) {
        ssize_t k = recv(xfd, b + plein, sizeof b - plein, MSG_DONTWAIT);
        if (k <= 0) return;
        plein += (size_t)k;
        size_t o = 0;
        while (o + 32 <= plein) {
            size_t n = 32 + (b[o] == 1 ? (size_t)get32(b + o + 4) * 4 : 0);
            if (n > sizeof b) { plein = 0; return; }
            if (o + n > plein) break;
            if (b[o] == 1) presse_envoie(b + o, (uint32_t)(n - 32));
            else if (b[o]) x_evenement(b + o);
            o += n;
        }
        memmove(b, b + o, plein - o);
        plein -= o;
    }
}

/* ---- clavier : caractere -> touche X (disposition US, code Linux + 8) ---- */
/* Les caracteres Latin-1 (accents) n'ont pas de touche en disposition US : ils
   recoivent les codes 160 a 255, reserves la aux touches multimedia. */
#define ACCENTS 160
static void clavier_prepare(void)
{
    uint8_t q[8 + 96 * 4] = { 100, 96 };           /* ChangeKeyboardMapping */
    put16(q + 2, 2 + 96); q[4] = ACCENTS; q[5] = 1;
    for (uint32_t i = 0; i < 96; i++) put32(q + 8 + i * 4, i == 4 ? 0x20AC : 0xA0 + i); /* 0xA4 : l'euro */
    (void)write(xfd, q, sizeof q);
}
static int code_x(uint32_t c, int *maj)
{
    static const char *bas = "1234567890-=qwertyuiop[]asdfghjkl;'`\\zxcvbnm,./";
    static const char *haut = "!@#$%^&*()_+QWERTYUIOP{}ASDFGHJKL:\"~|ZXCVBNM<>?";
    static const uint8_t lin[] = { 2,3,4,5,6,7,8,9,10,11,12,13, 16,17,18,19,20,21,22,23,24,25,26,27,
                                   30,31,32,33,34,35,36,37,38,39,40,41,43, 44,45,46,47,48,49,50,51,52,53 };
    *maj = 0;
    if (c == 0x20AC) c = 0xA4;
    if (c >= 0xA0 && c <= 0xFF) return ACCENTS + (int)(c - 0xA0);
    if (c == ' ') return 57 + 8;
    for (size_t i = 0; i < sizeof lin; i++) {
        if (bas[i] == (char)c) return lin[i] + 8;
        if (haut[i] == (char)c) { *maj = 1; return lin[i] + 8; }
    }
    return 0;
}
static void touche_x(int k, int maj, int ctrl, int alt)
{
    if (alt) x_fake(2, 64, 0, 0);
    if (maj) x_fake(2, 50, 0, 0);
    if (ctrl) x_fake(2, 37, 0, 0);
    x_fake(2, (uint8_t)k, 0, 0); x_fake(3, (uint8_t)k, 0, 0);
    if (ctrl) x_fake(3, 37, 0, 0);
    if (maj) x_fake(3, 50, 0, 0);
    if (alt) x_fake(3, 64, 0, 0);
}
static void clavier(uint32_t code, uint32_t unicode, uint32_t mods)
{
    int ctrl = (mods & 2) != 0, alt = (mods & 4) != 0, k = 0, maj = mods & 1;
    switch (code) {
    case T_ENTREE: k = 36; break;   case T_RETOUR: k = 22; break;   case T_TAB: k = 23; break;
    case T_ECHAP: k = 9; break;     case T_HAUT: k = 111; break;    case T_BAS: k = 116; break;
    case T_GAUCHE: k = 113; break;  case T_DROITE: k = 114; break;  case T_SUPPR: k = 119; break;
    case T_DEBUT: k = 110; break;   case T_FIN: k = 115; break;
    case T_PAGE_HAUT: k = 112; break; case T_PAGE_BAS: k = 117; break;
    case T_INSERER: k = 118; break; case T_MENU: k = 135; break;    case T_SUPER: k = 133; break;
    case T_IMPRESSION: k = 107; break; case T_PAUSE: k = 127; break; case T_ARRET_DEFIL: k = 78; break;
    case T_FONCTION: k = unicode >= 1 && unicode <= 10 ? 66 + (int)unicode : unicode == 11 ? 95 : unicode == 12 ? 96 : 0; break;
    case T_CAR: k = code_x(unicode, &maj); break;
    }
    if (k) { touche_x(k, maj, ctrl, alt); x_vide(); }
}

/* ---- ecran virtuel : fichier XWD de Xvfb ---- */
static int fb = -1;
static off_t fb_debut;
static uint32_t fb_l, fb_h, fb_pas;

static const uint8_t *pixels;
static int ouvre_fb(void)
{
    char chemin[64];
    snprintf(chemin, sizeof chemin, "/tmp/xfb/%d/Xvfb_screen0", ecran_n);
    fb = open(chemin, O_RDONLY);
    if (fb < 0) return -1;
    uint8_t h[100];
    if (pread(fb, h, sizeof h, 0) != (ssize_t)sizeof h) return -1;
    uint32_t tete = (h[0] << 24) | (h[1] << 16) | (h[2] << 8) | h[3];
    fb_l = (h[16] << 24) | (h[17] << 16) | (h[18] << 8) | h[19];
    fb_h = (h[20] << 24) | (h[21] << 16) | (h[22] << 8) | h[23];
    fb_pas = (h[48] << 24) | (h[49] << 16) | (h[50] << 8) | h[51];
    uint32_t nc = (h[76] << 24) | (h[77] << 16) | (h[78] << 8) | h[79];
    fb_debut = tete + (off_t)nc * 12;
    if (!fb_l || (fb_l & 3) || !fb_h || fb_l > aw || fb_h > ah || fb_pas < 4ULL * fb_l ||
        (fb_pas & 3) || (fb_debut & 3)) return -1;
    struct stat st;
    if (fstat(fb, &st) || st.st_size < fb_debut ||
        (uint64_t)fb_pas * fb_h > (uint64_t)(st.st_size - fb_debut)) return -1;
    /* Xvfb dessine dans ce fichier fixe. Le relire par pread a chaque
       mouvement copie plusieurs Mo avant meme de chercher les changements. */
    void *vue = mmap(NULL, st.st_size, PROT_READ, MAP_SHARED, fb, 0);
    if (vue != MAP_FAILED) pixels = (const uint8_t *)vue + fb_debut;
    return 0;
}

static uint32_t gauche, haut, droite, bas;
static int recopie_zone(uint32_t debut_x, uint32_t debut_y, uint32_t fin_x, uint32_t fin_y)
{
    uint32_t l = fb_l < vw ? fb_l : vw, h = fb_h < vh ? fb_h : vh;
    if (fin_x < l) l = fin_x;
    if (fin_y < h) h = fin_y;
    if (debut_x >= l || debut_y >= h) return 0;
    static uint8_t *tampon;
    const uint8_t *image = pixels;
    if (!image) {
        if (!tampon) tampon = malloc((size_t)fb_pas * fb_h);
        size_t n = (size_t)fb_pas * h;
        if (!tampon || pread(fb, tampon, n, fb_debut) != (ssize_t)n) return 0;
        image = tampon;
    }
    gauche = l; haut = h; droite = bas = 0;
    const __m128i opaque = _mm_set1_epi32(0xff000000u);
    for (uint32_t y = debut_y; y < h; y++) {
        const uint32_t *src = (const uint32_t *)(image + (size_t)y * fb_pas);
        uint32_t *dst = (uint32_t *)((uint8_t *)surf + (size_t)y * stride);
        /* Xvfb et Configure arrondissent la largeur a quatre pixels. */
        for (uint32_t x = debut_x; x < l; x += 4) {
            __m128i v = _mm_or_si128(_mm_loadu_si128((const __m128i *)(src + x)), opaque);
            __m128i ancien = _mm_loadu_si128((const __m128i *)(dst + x));
            if (_mm_movemask_epi8(_mm_cmpeq_epi32(v, ancien)) == 0xffff) continue;
            _mm_storeu_si128((__m128i *)(dst + x), v);
            if (x < gauche) gauche = x;
            if (x + 4 > droite) droite = x + 4;
            if (y < haut) haut = y;
            bas = y + 1;
        }
    }
    return bas != 0;
}

static int recopie(void) { return recopie_zone(0, 0, vw, vh); }

/* Le comptage diagnostique ne sert qu'une fois toutes les trente trames. */
static long non_nuls(void)
{
    long n = 0;
    for (uint32_t y = 0; y < vh && y < fb_h; y++) {
        const uint32_t *ligne = (const uint32_t *)((uint8_t *)surf + (size_t)y * stride);
        for (uint32_t x = 0; x < vw && x < fb_l; x++) n += !!(ligne[x] & 0xffffff);
    }
    return n;
}

static void trame(void)
{
    uint8_t t[24];
    put32(t, 1); put32(t + 4, 0); put32(t + 8, gauche); put32(t + 12, haut);
    put32(t + 16, droite - gauche); put32(t + 20, bas - haut);
    envoie(BO_GUI_FRAME, t, 24);
}

static void arrete(void)
{
    /* L'application d'abord, serveur X vivant : elle enregistre en fermant. */
    if (pid_c > 0) {
        kill(pid_c, SIGTERM);
        for (int i = 0; i < 100; i++) {
            if (waitpid(pid_c, 0, WNOHANG) > 0) { fprintf(stderr, "XBRIDGE_CLIENT_FERME ms=%d\n", i * 100); pid_c = 0; break; }
            dort(100);
        }
    }
    if (pid_x > 0) kill(pid_x, SIGTERM);
    dort(300);
    if (pid_c > 0) kill(pid_c, SIGKILL);
    if (pid_x > 0) kill(pid_x, SIGKILL);
    waitpid(-1, 0, WNOHANG);
}

/* ---- ouverture (BOUCHAUD_XBRIDGE_OUVERTURE_V1) ----
   L'application met de une a vingt secondes a dessiner : la fenetre porte son
   nom et une barre qui glisse, puis cede la place a la premiere image. Un echec
   se lit dans la fenetre au lieu de la faire disparaitre. */
static char nom_affiche[96];
static struct atelier_police police_nom, police_texte;
static volatile sig_atomic_t fin_demandee;
static uint64_t ouverte;                        /* 0 : l'application s'affiche */

static void dessine_ouverture(const char *echec)
{
    static uint32_t l_avant, h_avant;
    static int echec_avant, claire_avant;
    struct at_toile toile = { surf, stride, (int)vw, (int)vh };
    uint64_t date = maintenant_ms();
    const int l = 168, h = 4, x = ((int)vw - l) / 2, y = (int)vh / 2 + 14;
    at_debut();
    if (l_avant != vw || h_avant != vh || echec_avant != !!echec || claire_avant != at__claire) {
        l_avant = vw; h_avant = vh; echec_avant = !!echec; claire_avant = at__claire;
        at_pave(&toile, 0, 0, (int)vw, (int)vh, 0, AT_CONTENU, 255);
        at_ecrit(&toile, &police_nom, ((int)vw - atelier_largeur(&police_nom, nom_affiche)) / 2, y - 40, nom_affiche, AT_ENCRE, 1, (int)vw);
        if (echec) at_ecrit(&toile, &police_texte, ((int)vw - atelier_largeur(&police_texte, echec)) / 2, y - 6, echec, AT_DOUCE, 0, (int)vw);
        gauche = haut = 0; droite = vw; bas = vh;
    } else {
        gauche = (uint32_t)x; haut = (uint32_t)y; droite = (uint32_t)(x + l); bas = (uint32_t)(y + h);
    }
    if (!echec) {
        /* Un aller et retour en 2,4 s, ralenti aux deux bouts. */
        double p = (double)(date % 2400) / 1200.0;
        if (p > 1) p = 2 - p;
        p = p * p * (3 - 2 * p);
        at_pave(&toile, x, y, l, h, 0, AT_CONTENU, 255);
        at_pave(&toile, x, y, l, h, h / 2, AT_VOILE, 28);
        at_pave(&toile, x + (int)((l - 56) * p), y, 56, h, h / 2, AT_ACCENT, 255);
    }
    trame();
}

static int pompe(void);
/* Attend `ms`, la barre en mouvement et la fermeture ecoutee. */
static void patiente(int ms)
{
    uint64_t fin = maintenant_ms() + (uint64_t)ms;
    do {
        dessine_ouverture(NULL);
        struct pollfd f = { gui_fd, POLLIN, 0 };
        if (poll(&f, 1, 33) > 0) pompe();
    } while (maintenant_ms() < fin && !fin_demandee);
}

/* L'application a-t-elle dessine ? Le curseur de X ne compte pas pour elle. */
static int premiere_image(void)
{
    long n = 0;
    for (uint32_t y = 0; y < vh && y < fb_h; y++) {
        const uint32_t *ligne = (const uint32_t *)(pixels + (size_t)y * fb_pas);
        for (uint32_t x = 0; x < vw && x < fb_l; x++) n += !!(ligne[x] & 0xffffff);
        if (n > 1000) return 1;
    }
    return n > 0 && maintenant_ms() - ouverte > 20000;
}

static int echoue(const char *raison)
{
    fprintf(stderr, "XBRIDGE_ECHEC nom=%s raison=%s\n", nom_affiche, raison);
    arrete();
    pid_x = pid_c = 0;
    for (;;) {
        dessine_ouverture(raison);
        struct pollfd f = { gui_fd, POLLIN, 0 };
        if (poll(&f, 1, 500) > 0) pompe();
        if (fin_demandee) return 1;
    }
}

/* ---- ecran virtuel a la taille de la fenetre (BOUCHAUD_XBRIDGE_TAILLE_V1) ----
   Xvfb reserve l'image a la taille de la surface ; RandR regle la partie
   utilisee. Sans gestionnaire de fenetres, le pont etend lui-meme la fenetre
   principale du logiciel. Une connexion a part, sans evenement, garde les
   reponses de ces requetes hors du flux des degats. */
static int wfd = -1;
static uint8_t randr;
static uint32_t rr_crtc, rr_sortie;

static int w_demande(uint8_t *q, size_t n, uint8_t *r, size_t place)
{
    uint8_t t[32];
    put16(q + 2, (uint16_t)(n / 4));
    if (wfd < 0 || write(wfd, q, n) != (ssize_t)n) return -1;
    if (!r) return 0;
    do { if (lit_plein(wfd, t, 32)) { close(wfd); wfd = -1; return -1; } } while (t[0] > 1);
    if (t[0] != 1) return -1;
    memcpy(r, t, 32);
    size_t suite = (size_t)get32(t + 4) * 4, lu = 0;
    while (lu < suite) {
        uint8_t b[256];
        size_t k = suite - lu < sizeof b ? suite - lu : sizeof b;
        if (lit_plein(wfd, b, k)) { close(wfd); wfd = -1; return -1; }
        for (size_t i = 0; i < k; i++) if (32 + lu + i < place) r[32 + lu + i] = b[i];
        lu += k;
    }
    return (int)(32 + suite < place ? 32 + suite : place);
}

static int crtc(uint32_t mode)
{
    uint8_t q[32] = { randr, 21 }, r[32];
    put32(q + 4, rr_crtc); put32(q + 20, mode); put16(q + 24, 1); put32(q + 28, rr_sortie);
    return w_demande(q, mode ? 32 : 28, r, sizeof r) < 0 || r[1] ? -1 : 0;
}

/* Donne a l'ecran X la taille `l` x `h`. */
static int ecran_taille(uint32_t l, uint32_t h)
{
    static uint32_t n;
    char nom[16];
    uint8_t m[56] = { randr, 16 }, r[64];
    if (!randr) return -1;
    snprintf(nom, sizeof nom, "bo%08x", ++n);     /* 10 caracteres, nom unique */
    put32(m + 4, racine); put16(m + 12, (uint16_t)l); put16(m + 14, (uint16_t)h);
    put32(m + 16, l * h * 60); put16(m + 24, (uint16_t)l); put16(m + 32, (uint16_t)h);
    put16(m + 34, 10); memcpy(m + 40, nom, 10);
    if (w_demande(m, 52, r, sizeof r) < 0) return -1;
    uint32_t mode = get32(r + 8);
    uint8_t a[12] = { randr, 18 }, t[20] = { randr, 7 };
    put32(a + 4, rr_sortie); put32(a + 8, mode); w_demande(a, 12, NULL, 0);
    if (crtc(0)) return -1;
    put32(t + 4, racine); put16(t + 8, (uint16_t)l); put16(t + 10, (uint16_t)h);
    put32(t + 12, l * 254 / 960); put32(t + 16, h * 254 / 960); w_demande(t, 20, NULL, 0);
    return crtc(mode);
}

static void ecran_prepare(void)
{
    uint8_t r[256];
    int garde = xfd;
    if ((wfd = x_connecte()) < 0) return;
    /* `x_connecte` note sa propre fenetre : celle de la connexion principale compte. */
    xfd = wfd; randr = (uint8_t)x_extension("RANDR", NULL); xfd = garde;
    if (!randr) return;
    uint8_t v[12] = { randr, 0 }, q[8] = { randr, 8 };
    put32(v + 4, 1); put32(v + 8, 3); put32(q + 4, racine);
    int n;
    if (w_demande(v, 12, r, sizeof r) < 0 || (n = w_demande(q, 8, r, sizeof r)) < 40) { randr = 0; return; }
    uint32_t nc = r[16] | r[17] << 8, ns = r[18] | r[19] << 8;
    if (!nc || !ns || 32 + nc * 4 + 4 > (uint32_t)n) { randr = 0; return; }
    rr_crtc = get32(r + 32); rr_sortie = get32(r + 32 + nc * 4);
}

/* BOUCHAUD_FENETRE_A_LA_TAILLE_V1 : une calculatrice n'a pas a flotter dans un
   grand cadre noir. Le bureau recoit la taille de la plus grande fenetre, quand
   elle n'a pas bouge pendant trois passages, une fois par fenetre et par taille.
   Un dialogue plus grand que l'ecran l'agrandit. Le bureau refuse des que la
   personne a choisi elle-meme. L'IDE garde son cadre : son ecran d'accueil
   precede une fenetre pleine. */
static int ajuste;
static void demande_taille(uint32_t f, uint32_t l, uint32_t h, uint32_t tout_l, uint32_t tout_h)
{
    static uint32_t vue[3], dite[3];
    static int fois;
    uint32_t v[3] = { f, l, h };
    if (!ajuste || !f) return;
    if (memcmp(v, vue, sizeof v)) { memcpy(vue, v, sizeof v); fois = 0; return; }
    if (++fois < 3 || !memcmp(v, dite, sizeof v)) return;
    if (tout_l <= vw && tout_h <= vh && l * h * 2 > vw * vh) return;   /* elle remplira l'ecran */
    memcpy(dite, v, sizeof v);
    uint8_t t[12];
    if (tout_l > aw) tout_l = aw;
    if (tout_h > ah) tout_h = ah;
    put32(t, 1); put32(t + 4, tout_l); put32(t + 8, tout_h);
    envoie(BO_GUI_TAILLE, t, sizeof t);
    fprintf(stderr, "XBRIDGE_TAILLE_DEMANDEE largeur=%u hauteur=%u\n", tout_l, tout_h);
}

/* La fenetre principale -- visible, ordinaire, sans parente, la plus grande --
   remplit l'ecran si elle en occupe deja la moitie. Une fois etendue, elle suit
   toutes les tailles. Les dialogues restent. */
static void etend_fenetre(void)
{
    static uint32_t principale;
    uint8_t q[24] = { 15 }, r[32 + 4 * 128];
    put32(q + 4, racine);
    int n = w_demande(q, 8, r, sizeof r);
    if (n < 32) return;
    uint32_t enfants = r[16] | r[17] << 8, choix = 0, surface = vw * vh / 2;
    uint32_t grande = 0, grande_l = 0, grande_h = 0, tout_l = 0, tout_h = 0;
    int remplie = 0;
    for (uint32_t i = 0; i < enfants && 36 + i * 4 <= (uint32_t)n; i++) {
        uint32_t f = get32(r + 32 + i * 4);
        uint8_t a[24] = { 3 }, x[64];
        put32(a + 4, f);
        if (w_demande(a, 8, x, sizeof x) < 0 || x[26] != 2 || x[27]) continue;   /* visible, ordinaire */
        memset(a, 0, sizeof a); a[0] = 20;                                      /* WM_TRANSIENT_FOR */
        put32(a + 4, f); put32(a + 8, 68); put32(a + 20, 1);
        int dialogue = w_demande(a, 24, x, sizeof x) >= 36 && get32(x + 8) && get32(x + 32);
        memset(a, 0, sizeof a); a[0] = 14; put32(a + 4, f);
        if (w_demande(a, 8, x, sizeof x) < 0) continue;
        uint32_t l = x[16] | x[17] << 8, h = x[18] | x[19] << 8;
        if (l < 32 || h < 32) continue;                                         /* fenetre de service */
        if (l * h > grande_l * grande_h) { grande = f; grande_l = l; grande_h = h; }
        if (l > tout_l) tout_l = l;
        if (h > tout_h) tout_h = h;
        if (dialogue || (choix && choix == principale)) continue;
        if (f != principale && l * h < surface) continue;
        surface = l * h; choix = f;
        remplie = l == vw && h == vh && !get32(x + 12);
    }
    demande_taille(grande, grande_l, grande_h, tout_l, tout_h);
    principale = choix;
    if (!choix || remplie) return;
    uint8_t c[28] = { 12 };                       /* ConfigureWindow x, y, l, h */
    put32(c + 4, choix); put16(c + 8, 15); put32(c + 20, vw); put32(c + 24, vh);
    w_demande(c, 28, NULL, 0);
    fprintf(stderr, "XBRIDGE_FENETRE_ETENDUE largeur=%u hauteur=%u\n", vw, vh);
}

static uint32_t boutons_prec;
static int configure, taille_voulue;
static uint32_t voulue_l, voulue_h;
static int pompe(void)
{
    static uint8_t rx[8192];
    static size_t plein;
    ssize_t lu = read(gui_fd, rx + plein, sizeof rx - plein);
    if (lu <= 0) { arrete(); _exit(0); }
    plein += (size_t)lu;
    size_t o = 0;
    for (; o + 16 <= plein;) {
        uint32_t len = get32(rx + o + 8);
        uint16_t genre = rx[o + 6] | (rx[o + 7] << 8);
        const uint8_t *c = rx + o + 16;
        if (len > sizeof rx - 16) { plein = 0; return 0; }
        if (o + 16 + len > plein) break;
        if (genre == BO_GUI_CLOSE) { fprintf(stderr, "XBRIDGE_FERMEE\n"); arrete(); _exit(0); }
        if (genre == BO_GUI_CONFIGURE && len >= 16) {
            uint32_t w = get32(c + 4) & ~3u, h = get32(c + 8);
            if (w && w <= aw && h && h <= ah) {
                if (!pid_x) { vw = w; vh = h; configure = 1; }
                else { voulue_l = w; voulue_h = h; taille_voulue = 1; }
            }
        }
        if (genre == BO_GUI_KEY && xfd >= 0 && len >= 20 && get32(c + 16)) clavier(get32(c + 4), get32(c + 12), get32(c + 8));
        if (genre == BO_GUI_PRESSE && xfd >= 0) presse_recoit(c, len);
        if (genre == BO_GUI_WHEEL && xfd >= 0 && len >= 8) {
            int delta = (int32_t)get32(c + 4), crans = abs(delta) < 10 ? abs(delta) : 10;
            for (int i = 0; i < crans; i++) { x_fake(4, delta > 0 ? 4 : 5, 0, 0); x_fake(5, delta > 0 ? 4 : 5, 0, 0); }
            x_vide();
        }
        if (genre == BO_GUI_POINTER && xfd >= 0 && len >= 16) {
            int x = (int32_t)get32(c + 4), y = (int32_t)get32(c + 8);
            uint32_t b = get32(c + 12);
            static int vus;
            if (vus < 40 && (b != boutons_prec || vus < 6)) { vus++; fprintf(stderr, "XBRIDGE_POINTEUR x=%d y=%d boutons=%u\n", x, y, b); }
            if (x >= 0 && y >= 0) x_fake(6, 0, x, y);
            static const struct { uint32_t bit; uint8_t bouton; } m[] = { {1, 1}, {2, 3}, {4, 2} };
            for (int i = 0; i < 3; i++)
                if ((b ^ boutons_prec) & m[i].bit) x_fake((b & m[i].bit) ? 4 : 5, m[i].bouton, 0, 0);
            boutons_prec = b;
            x_vide();
        }
        o += 16 + len;
    }
    memmove(rx, rx + o, plein - o);
    plein -= o;
    return 0;
}

static void sur_terme(int s) { (void)s; fin_demandee = 1; }

#define POLICES "/usr/share/x11-bouchaud/fonts.conf"
/* Java garde sur disque les polices que fontconfig lui a donnees une fois, sans
 * voir que la configuration a change : l'IDE gardait DejaVu pour toujours. Ces
 * fichiers ne sont qu'un cache, refait au lancement suivant. */
static void oublie_polices_java(void)
{
    char motif[512];
    glob_t g;
    const char *maison = getenv("HOME");
    if (!maison || access(POLICES, R_OK)) return;
    if (snprintf(motif, sizeof motif, "%s/.java/fonts/*/fcinfo-*.properties", maison) >= (int)sizeof motif) return;
    if (glob(motif, 0, 0, &g)) return;
    for (size_t i = 0; i < g.gl_pathc; i++) unlink(g.gl_pathv[i]);
    fprintf(stderr, "XBRIDGE_POLICES_JAVA oubliees=%zu\n", g.gl_pathc);
    globfree(&g);
}

/* Sans le Java de JetBrains, l'IDE prend DejaVu dans l'editeur, meme quand
 * JetBrains Mono est installee. L'IDE cree ce fichier lui-meme et n'y nomme une
 * police que si l'utilisateur en a choisi une : alors rien n'est touche. Le
 * dossier n'existe qu'apres un premier lancement. */
static void police_editeur(void)
{
    static const char vide[] = "<application>\n  <component name=\"DefaultFont\">\n"
                               "    <option name=\"VERSION\" value=\"1\" />\n  </component>\n</application>\n";
    static const char ligne[] = "  <option name=\"FONT_FAMILY\" value=\"JetBrains Mono\" />\n  ";
    char chemin[512], neuf[520], avant[4096];
    glob_t g;
    const char *maison = getenv("HOME");
    if (!maison || access(POLICES, R_OK)) return;
    if (snprintf(chemin, sizeof chemin, "%s/.config/JetBrains/*/options", maison) >= (int)sizeof chemin) return;
    if (glob(chemin, 0, 0, &g)) return;
    for (size_t i = 0; i < g.gl_pathc; i++) {
        if (snprintf(chemin, sizeof chemin, "%s/editor-font.xml", g.gl_pathv[i]) >= (int)sizeof chemin) continue;
        snprintf(neuf, sizeof neuf, "%s.neuf", chemin);
        memcpy(avant, vide, sizeof vide);
        FILE *f = fopen(chemin, "r");
        if (f) {
            size_t n = fread(avant, 1, sizeof avant - 1, f);
            int lu = feof(f) && !ferror(f);
            fclose(f);
            avant[n] = 0;
            if (!lu) continue;
        }
        char *debut = strstr(avant, "name=\"DefaultFont\""), *fin = debut ? strstr(debut, "</component>") : NULL;
        if (!fin || strstr(avant, "FONT_FAMILY")) continue;
        /* Fichier entier a cote puis renomme : jamais de reglage a moitie ecrit. */
        if (!(f = fopen(neuf, "w"))) continue;
        int bon = fprintf(f, "%.*s%s%s", (int)(fin - avant), avant, ligne, fin) > 0;
        bon &= fclose(f) == 0;
        if (!bon || rename(neuf, chemin)) unlink(neuf);
        else fprintf(stderr, "XBRIDGE_POLICE_EDITEUR %s\n", chemin);
    }
    globfree(&g);
}

static int installee;                            /* une application telechargee */

static pid_t lance(char *const argv[])
{
    pid_t p = fork();
    if (p == 0) {
        /* BOUCHAUD_ECRAN_PRIVE_V1 : son ecran X, comme elle, sans acces aux
           identifiants : le noyau l'ouvre alors a elle, et ferme les autres. */
        if (installee) prctl(PR_BO_RENONCE_SECRETS, 0, 0, 0, 0);
        signal(SIGTERM, SIG_DFL);
        char ecran[16];
        snprintf(ecran, sizeof ecran, ":%d", ecran_n);
        setenv("DISPLAY", ecran, 1);
        if (!getenv("HOME")) setenv("HOME", "/tmp", 1);
        if (!access(POLICES, R_OK)) setenv("FONTCONFIG_FILE", POLICES, 0);
        execv(argv[0], argv);
        fprintf(stderr, "XBRIDGE_EXEC_ECHEC %s\n", argv[0]);
        _exit(127);
    }
    return p;
}

int main(void)
{
    gui_fd = (int)env("BO_GUI_FD");
    int sfd = (int)env("BO_SURFACE_FD");
    aw = env("BO_SURFACE_WIDTH"); ah = env("BO_SURFACE_HEIGHT"); stride = env("BO_SURFACE_STRIDE");
    const char *cmd = getenv("BO_XBRIDGE_CMD");
    if (!gui_fd || !aw || !ah || stride < aw * 4 || !cmd) { fprintf(stderr, "XBRIDGE environnement absent\n"); return 1; }
    surf = mmap(0, (size_t)stride * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (surf == MAP_FAILED) { perror("XBRIDGE mmap"); return 1; }
    vw = aw < 800 ? aw : 800; vh = ah < 540 ? ah : 540;
    uint8_t hello[8]; put32(hello, BO_VERSION); put32(hello + 4, (uint32_t)getpid());
    envoie(BO_GUI_HELLO, hello, 8);
    ajuste = !strstr(cmd, "rustrover");
    char titre[256]; const char *nom = strrchr(cmd, '/'); nom = nom ? nom + 1 : cmd;
    snprintf(titre, sizeof titre, "%.*s", (int)strcspn(nom, " "), nom);
    snprintf(nom_affiche, sizeof nom_affiche, "%s", getenv("BO_XBRIDGE_NOM") ? getenv("BO_XBRIDGE_NOM") : titre);
    (void)atelier_police_charge(&police_nom, 16); (void)atelier_police_charge(&police_texte, 12);
    ouverte = maintenant_ms();
    envoie(BO_GUI_TITLE, nom_affiche, (uint32_t)strlen(nom_affiche));
    struct pollfd f = { gui_fd, POLLIN, 0 };
    /* Surface et Configure peuvent arriver dans deux lectures distinctes. */
    for (int i = 0; i < 10 && !configure; i++)
        if (poll(&f, 1, 50) > 0 && (f.revents & POLLIN)) pompe();

    mkdir("/tmp", 0777); mkdir("/tmp/.X11-unix", 01777); mkdir("/tmp/xfb", 0777);
    /* La meme application, fermee a l'instant, finit peut-etre d'enregistrer. */
    for (int i = 0; i < 120 && !fin_demandee && verrou(titre) < 0; i++) patiente(100);
    /* Un ecran a soi : les autres applications gardent le leur. Les numeros
       prives (`chemins::PREMIER_ECRAN_PRIVE`) sont fermes aux applications
       telechargees, lancees par /usr/bin/app-NOM. */
    installee = !strncmp(cmd, "/usr/bin/app-", 13);
    ecran_n = installee ? 0 : ECRAN_PRIVE;
    for (char n[16]; ; ecran_n++) {
        if (ecran_n == (installee ? ECRAN_PRIVE : 2 * ECRAN_PRIVE)) { return echoue("Trop d'applications sont ouvertes."); }
        snprintf(n, sizeof n, "%d", ecran_n);
        if (verrou(n) < 0) continue;
        int fd = x_connecte();
        if (fd < 0) break;
        close(fd);
    }
    char geo[32], numero[16], dossier[32];
    snprintf(geo, sizeof geo, "%ux%ux24", aw & ~3u, ah);
    snprintf(numero, sizeof numero, ":%d", ecran_n);
    snprintf(dossier, sizeof dossier, "/tmp/xfb/%d", ecran_n); mkdir(dossier, 0700);
    char *xvfb[] = { "/usr/bin/Xvfb", numero, "-screen", "0", geo, "-fbdir", dossier, "-nolisten", "tcp", "-ac", "-nolock", NULL };
    signal(SIGTERM, sur_terme);
    /* Second essai, a taille fixe, pour un Xvfb qui ne sait pas en changer. */
    for (int essai = 0; essai < 2; essai++) {
        pid_x = lance(xvfb);
        for (int i = 0; i < 300 && xfd < 0 && !fin_demandee; i++) { patiente(100); xfd = x_connecte(); int st; if (waitpid(pid_x, &st, WNOHANG) > 0) { fprintf(stderr, "XBRIDGE_XVFB_MORT\n"); pid_x = 0; return echoue("Son affichage n'a pas pu démarrer."); } }
        if (fin_demandee) { arrete(); return 0; }
        if (xfd < 0) { fprintf(stderr, "XBRIDGE_PAS_DE_SERVEUR\n"); return echoue("Son affichage n'a pas pu démarrer."); }
        if (essai) break;
        uint32_t fenetre = fenetre_x;
        ecran_prepare();
        fenetre_x = fenetre;
        if (!ecran_taille(vw, vh)) break;
        fprintf(stderr, "XBRIDGE_TAILLE_FIXE\n");
        randr = 0;
        if (wfd >= 0) close(wfd);
        close(xfd); wfd = xfd = -1;
        kill(pid_x, SIGTERM); waitpid(pid_x, 0, 0);
        snprintf(geo, sizeof geo, "%ux%ux24", vw, vh);
    }
    xtest = x_extension("XTEST", NULL);
    clavier_prepare();
    presse_prepare();
    if (ouvre_fb()) { fprintf(stderr, "XBRIDGE_PAS_D_ECRAN\n"); return echoue("Son affichage n'a pas pu démarrer."); }

    char *copie = strdup(cmd), *argv[32]; int n = 0;
    for (char *t = strtok(copie, " "); t && n < 31; t = strtok(NULL, " ")) argv[n++] = t;
    argv[n] = NULL;
    oublie_polices_java();
    police_editeur();
    pid_c = lance(argv);
    fprintf(stderr, "XBRIDGE_PRET ecran=%d largeur=%u hauteur=%u serveur_pid=%d client_pid=%d xtest=%d\n", ecran_n, fb_l, fb_h, (int)pid_x, (int)pid_c, xtest);

    prepare_degats();
    uint64_t prochain = 0, complet = 0, rangement = 0;
    int nb = 0, repos = 250;
    for (;;) {
        if (fin_demandee) { fprintf(stderr, "XBRIDGE_FERMEE\n"); arrete(); return 0; }
        struct pollfd p[2] = { { gui_fd, POLLIN, 0 }, { xfd, POLLIN, 0 } };
        uint64_t date = maintenant_ms();
        uint64_t cible = x1 && prochain < complet ? prochain : complet;
        int delai = date >= cible ? 0 : (int)(cible - date);
        if (poll(p, 2, delai) > 0) {
            if (p[1].revents & POLLIN) x_vide();
            if (p[0].revents & POLLIN) pompe();
            /* Une saisie ou un dessin : le controle entier redevient frequent. */
            if (x1 || (p[0].revents & POLLIN)) {
                repos = 250;
                if (complet > maintenant_ms() + 250) complet = maintenant_ms() + 250;
            }
        }
        int st;
        if (pid_c > 0 && waitpid(pid_c, &st, WNOHANG) > 0) {
            fprintf(stderr, "XBRIDGE_CLIENT_FINI statut=%d\n", st);
            pid_c = 0;
            if (ouverte && st) return echoue("L'application s'est arrêtée avant de s'afficher.");
            if (!ouverte && recopie()) trame();
            arrete(); return 0;
        }
        date = maintenant_ms();
        if (taille_voulue && randr) {
            taille_voulue = 0;
            if ((voulue_l != vw || voulue_h != vh) && !ecran_taille(voulue_l, voulue_h)) {
                vw = voulue_l; vh = voulue_h; complet = rangement = 0;
                fprintf(stderr, "XBRIDGE_TAILLE largeur=%u hauteur=%u\n", vw, vh);
            }
        }
        if (randr && date >= rangement) { etend_fenetre(); rangement = date + 500; }
        if (ouverte && pixels) {
            if (!premiere_image()) { dessine_ouverture(NULL); prochain = complet = date + 33; x1 = y1 = 0; continue; }
            fprintf(stderr, "XBRIDGE_PREMIERE_IMAGE ms=%d\n", (int)(date - ouverte));
            ouverte = 0; complet = 0;
        }
        /* Le curseur X et les ecritures directes ne produisent pas
           toujours un evenement. Resynchroniser aussi au repos, de moins en
           moins souvent tant que rien ne change : comparer tout l'ecran quatre
           fois par seconde occupait le processeur pour rien. */
        date = maintenant_ms();
        int change;
        if (date >= complet) {
            change = recopie();
            repos = change ? 250 : repos < 2000 ? repos * 2 : 2000;
            complet = date + (ev_degat < 0 ? 33 : repos);
        } else if (x1 && date >= prochain) {
            change = recopie_zone(x0, y0, x1, y1);
        } else continue;
        x1 = y1 = 0;
        prochain = date + 16;
        if (change) { trame(); if (++nb % 30 == 1) fprintf(stderr, "XBRIDGE_TRAME n=%d non_nuls=%ld\n", nb, non_nuls()); }
    }
}
