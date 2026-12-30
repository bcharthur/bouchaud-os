/*
 * client_gui.h -- le strict necessaire d'un client du protocole GUI (BOGU) pour
 * une application d'Atelier en ring 3 : surface partagee, trame, evenements
 * clavier / souris / molette, police d'Atelier.
 *
 * Meme protocole que `notes-gui.c` et `journal-gui.c`. L'application fournit
 * ses fonctions de dessin et d'entree ; `cg_lance` possede la boucle.
 *
 * Construire avec `-I userland/libs/police -I userland/libs/mesures`.
 */
#ifndef BOUCHAUD_CLIENT_GUI_H
#define BOUCHAUD_CLIENT_GUI_H

#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#include "composants.h"

#define CG_MAGIC 0x55474F42u
#define CG_HELLO 1u
#define CG_TITLE 3u
#define CG_FRAME 6u
#define CG_COPIE 7u
#define CG_CONFIGURE 0x101u
#define CG_KEY 0x103u
#define CG_POINTER 0x104u
#define CG_WHEEL 0x105u
#define CG_CLOSE 0x106u
#define CG_COLLE 0x107u
#define CG_CHARGE_MAX 4096u

/* Codes logiques de touche (window_manager::touche). */
enum { CG_T_CAR = 0, CG_T_ENTREE, CG_T_RETOUR, CG_T_TAB, CG_T_HAUT, CG_T_BAS, CG_T_GAUCHE,
       CG_T_DROITE, CG_T_ECHAP, CG_T_DEBUT, CG_T_FIN, CG_T_PAGE_HAUT, CG_T_PAGE_BAS,
       CG_T_SUPPR, CG_T_INSERER, CG_T_FONCTION };

struct cg_app {
    const char *titre;
    uint32_t largeur, hauteur; /* taille demandee ; bornee par la surface */
    int periode_ms;            /* redessin periodique, -1 : seulement sur evenement */
    void (*dessine)(uint32_t l, uint32_t h);
    void (*clic)(int x, int y);
    void (*touche)(uint32_t code, uint32_t unicode, uint32_t modificateurs);
    void (*molette)(int delta, int x, int y); /* positif : vers le haut */
    /* Facultatif : un second descripteur a surveiller (-1 : aucun), et quoi
     * faire quand il a quelque chose a lire. */
    int (*autre_fd)(void);
    void (*autre_lit)(void);
    /* Facultatif : le presse-papiers du bureau vient de changer. */
    void (*presse_papiers)(const char *s, size_t n);
    /* Facultatif : un message du bureau que cette boucle ne traite pas. */
    void (*message)(uint16_t genre, const uint8_t *c, uint32_t n);
    /* Facultatif : le pointeur bouge bouton enfonce, puis le bouton remonte
     * (`appuye` nul). */
    void (*glisse)(int x, int y, int appuye);
};

static int cg_fd = -1;
static uint32_t cg_seq = 1;
static uint32_t *cg_surf;
static uint32_t cg_aw, cg_ah, cg_pas, cg_l, cg_h;
static struct atelier_police cg_p12, cg_p13, cg_p14, cg_p16;

static inline void cg__p16(uint8_t *p, uint16_t n) { p[0] = (uint8_t)n; p[1] = (uint8_t)(n >> 8); }
static inline void cg__p32(uint8_t *p, uint32_t n)
{ p[0] = (uint8_t)n; p[1] = (uint8_t)(n >> 8); p[2] = (uint8_t)(n >> 16); p[3] = (uint8_t)(n >> 24); }
static inline uint32_t cg__g32(const uint8_t *p)
{ return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24); }
static inline uint32_t cg__env(const char *s) { const char *v = getenv(s); return v ? (uint32_t)strtoul(v, 0, 10) : 0; }

static inline void cg__envoie(uint16_t genre, const void *charge, uint32_t n)
{
    static uint8_t d[16 + CG_CHARGE_MAX];
    if (n > CG_CHARGE_MAX) n = CG_CHARGE_MAX;
    cg__p32(d, CG_MAGIC); cg__p16(d + 4, 1); cg__p16(d + 6, genre);
    cg__p32(d + 8, n); cg__p32(d + 12, cg_seq++);
    memcpy(d + 16, charge, n);
    for (size_t o = 0; o < 16 + n;) {
        ssize_t r = write(cg_fd, d + o, 16 + n - o);
        if (r > 0) { o += (size_t)r; continue; }
        if (r < 0 && errno != EINTR && errno != EAGAIN) return;
        struct pollfd f = { cg_fd, POLLOUT, 0 };
        if (errno == EAGAIN && poll(&f, 1, 1000) <= 0) return;
    }
}

/* --- dessin ---------------------------------------------------------------- */

static inline void cg_boite(int x, int y, int l, int h, uint32_t c)
{
    if (x < 0) { l += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    for (int j = y; j < y + h && j < (int)cg_h; j++) {
        uint32_t *ligne = (uint32_t *)((uint8_t *)cg_surf + (size_t)j * cg_pas);
        for (int i = x; i < x + l && i < (int)cg_l; i++) ligne[i] = c;
    }
}

/* Cadre de 1 px. */
static inline void cg_cadre(int x, int y, int l, int h, uint32_t c)
{
    cg_boite(x, y, l, 1, c); cg_boite(x, y + h - 1, l, 1, c);
    cg_boite(x, y, 1, h, c); cg_boite(x + l - 1, y, 1, h, c);
}

/* Texte borne a `x_max` (exclu). Rend l'abscisse apres le texte. */
static inline int cg_texte(const struct atelier_police *p, int x, int y, const char *s,
                           uint32_t c, int gras, int x_max)
{
    return atelier_texte_n(p, cg_surf, cg_pas, cg_l, cg_h, x, y, s, strlen(s), c, gras, x_max);
}

/* Texte aligne a droite sur `x_droit`. */
static inline void cg_texte_droite(const struct atelier_police *p, int x_droit, int y, const char *s,
                                   uint32_t c, int gras)
{
    cg_texte(p, x_droit - atelier_largeur(p, s) - (gras ? 1 : 0), y, s, c, gras, x_droit);
}

/* La surface, pour les composants d'Atelier (`at_*`). */
static inline const struct at_toile *cg_toile(void)
{
    static struct at_toile t;
    t = (struct at_toile){ cg_surf, cg_pas, (int)cg_l, (int)cg_h };
    return &t;
}

/* --- boucle ------------------------------------------------------------------ */

static inline void cg__present(const struct cg_app *a)
{
    if (cg_l < 40 || cg_h < 60) return;
    at_debut();
    a->dessine(cg_l, cg_h);
    uint8_t t[24];
    cg__p32(t, 1); cg__p32(t + 4, 0); cg__p32(t + 8, 0); cg__p32(t + 12, 0);
    cg__p32(t + 16, cg_l); cg__p32(t + 20, cg_h);
    cg__envoie(CG_FRAME, t, 24);
}

/* Traite les evenements recus ; vrai s'il faut redessiner. */
static inline int cg__pompe(const struct cg_app *a)
{
    static uint8_t rx[8192];
    static size_t plein;
    static uint32_t boutons_prec;
    int redessine = 0;
    ssize_t lu = read(cg_fd, rx + plein, sizeof rx - plein);
    if (lu <= 0) _exit(0);
    plein += (size_t)lu;
    size_t o = 0;
    while (o + 16 <= plein) {
        uint32_t len = cg__g32(rx + o + 8);
        uint16_t genre = (uint16_t)(rx[o + 6] | (rx[o + 7] << 8));
        const uint8_t *c = rx + o + 16;
        if (len > sizeof rx - 16) { plein = 0; return redessine; }
        if (o + 16 + len > plein) break;
        if (genre == CG_CLOSE) _exit(0);
        if (genre == CG_KEY && len >= 20 && cg__g32(c + 16)) {
            if (a->touche) a->touche(cg__g32(c + 4), cg__g32(c + 12), cg__g32(c + 8));
            redessine = 1;
        }
        if (genre == CG_POINTER && len >= 16) {
            int32_t x = (int32_t)cg__g32(c + 4), y = (int32_t)cg__g32(c + 8);
            uint32_t b = cg__g32(c + 12);
            if ((b & 1) && !(boutons_prec & 1) && x >= 0 && y >= 0 && a->clic) a->clic(x, y);
            else if (a->glisse && (boutons_prec & 1)) { a->glisse(x, y, (int)(b & 1)); redessine = 1; }
            if (at_survol(x, y) || ((b & 1) && !(boutons_prec & 1))) redessine = 1;
            boutons_prec = b;
        }
        if (genre == CG_WHEEL && len >= 16) {
            if (a->molette) a->molette((int32_t)cg__g32(c + 4), (int32_t)cg__g32(c + 8), (int32_t)cg__g32(c + 12));
            redessine = 1;
        }
        if (genre == CG_COLLE && a->presse_papiers) a->presse_papiers((const char *)c, len);
        if (a->message && genre >= 0x109) { a->message(genre, c, len); redessine = 1; }
        if (genre == CG_CONFIGURE && len >= 16) {
            uint32_t w = cg__g32(c + 4), h = cg__g32(c + 8);
            if (w && h && w <= cg_aw && h <= cg_ah && (w != cg_l || h != cg_h)) { cg_l = w; cg_h = h; redessine = 1; }
        }
        o += 16 + len;
    }
    memmove(rx, rx + o, plein - o);
    plein -= o;
    return redessine;
}

/* Ne rend jamais : l'application se termine a la fermeture de la fenetre. */
static inline int cg_lance(const struct cg_app *a)
{
    cg_fd = (int)cg__env("BO_GUI_FD");
    int sfd = (int)cg__env("BO_SURFACE_FD");
    cg_aw = cg__env("BO_SURFACE_WIDTH"); cg_ah = cg__env("BO_SURFACE_HEIGHT"); cg_pas = cg__env("BO_SURFACE_STRIDE");
    if (!cg_fd || !cg_aw || !cg_ah || cg_pas < cg_aw * 4) {
        fprintf(stderr, "%s : environnement GUI absent\n", a->titre);
        return 1;
    }
    cg_surf = (uint32_t *)mmap(0, (size_t)cg_pas * cg_ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (cg_surf == MAP_FAILED) { perror("mmap"); return 1; }
    int police = atelier_police_charge(&cg_p12, 12) == 0 && atelier_police_charge(&cg_p13, 13) == 0
              && atelier_police_charge(&cg_p14, 14) == 0 && atelier_police_charge(&cg_p16, 16) == 0;
    cg_l = a->largeur < cg_aw ? a->largeur : cg_aw;
    cg_h = a->hauteur < cg_ah ? a->hauteur : cg_ah;
    uint8_t hello[8]; cg__p32(hello, 1); cg__p32(hello + 4, (uint32_t)getpid());
    cg__envoie(CG_HELLO, hello, 8);
    cg__envoie(CG_TITLE, a->titre, (uint32_t)strlen(a->titre));
    struct pollfd f = { cg_fd, POLLIN, 0 };
    if (poll(&f, 1, 200) > 0) cg__pompe(a);
    cg__present(a);
    fprintf(stderr, "APP_GUI_PRETE titre=%s pid=%d police=%d\n", a->titre, (int)getpid(), police);
    for (;;) {
        struct pollfd g = { a->autre_fd ? a->autre_fd() : -1, POLLIN, 0 };
        struct pollfd deux[2] = { { cg_fd, POLLIN, 0 }, g };
        int r = poll(deux, 2, a->periode_ms);
        f = deux[0];
        if (r < 0) { if (errno == EINTR) continue; return 1; }
        int redessine = r == 0; /* tic periodique */
        if (deux[1].revents && a->autre_lit) { a->autre_lit(); redessine = 1; }
        if (f.revents && cg__pompe(a)) redessine = 1;
        if (redessine) cg__present(a);
    }
}

#endif
