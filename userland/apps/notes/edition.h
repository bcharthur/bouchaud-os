/*
 * EDITION.H -- l'edition de texte de Notes, sans ecran ni fichier.
 *
 * Un `ed_texte` porte un texte UTF-8, un curseur et une ancre (la selection est
 * entre les deux). Le document s'en sert, et aussi les champs d'une ligne :
 * rechercher, remplacer, nom de fichier. Une seule table de touches.
 *
 * Positions en octets, toujours sur un debut de caractere. L'historique est
 * facultatif (`ed_historique`). `tools/userland/test_notes_edition.cpp`
 * l'exerce sur l'hote.
 */
#ifndef BOUCHAUD_NOTES_EDITION_H
#define BOUCHAUD_NOTES_EDITION_H

#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

/* Codes de touche et modificateurs du protocole (window_manager::touche). */
enum { T_CAR = 0, T_ENTREE, T_RETOUR, T_TAB, T_HAUT, T_BAS, T_GAUCHE, T_DROITE,
       T_ECHAP, T_DEBUT, T_FIN, T_PAGE_HAUT, T_PAGE_BAS, T_SUPPR, T_INSERER, T_FONCTION, T_MENU };
enum { M_MAJ = 1, M_CTRL = 2, M_ALT = 4, M_ALTGR = 8 };

struct ed_pas { size_t ou, nr, ni; char *retire, *insere; size_t avant; int groupe; };
struct ed_historique { struct ed_pas *pas; size_t n, place, courant; int ferme; };

struct ed_texte {
    char *t;
    size_t n, max;              /* `t` a max + 1 octets ; t[n] == 0 */
    size_t c, a;                /* curseur, ancre */
    struct ed_historique *h;
    unsigned long version;      /* change a chaque modification */
};

static inline int ed_suite(const struct ed_texte *e, size_t i) { return ((unsigned char)e->t[i] & 0xc0) == 0x80; }
static inline size_t ed_prec(const struct ed_texte *e, size_t i)
{ if (!i) return 0; i--; while (i && ed_suite(e, i)) i--; return i; }
static inline size_t ed_suiv(const struct ed_texte *e, size_t i)
{ if (i >= e->n) return e->n; i++; while (i < e->n && ed_suite(e, i)) i++; return i; }
static inline size_t ed_debut(const struct ed_texte *e) { return e->c < e->a ? e->c : e->a; }
static inline size_t ed_fin(const struct ed_texte *e) { return e->c > e->a ? e->c : e->a; }
static inline int ed_choisi(const struct ed_texte *e) { return e->c != e->a; }
static inline void ed_va(struct ed_texte *e, size_t i, int etend)
{ e->c = i > e->n ? e->n : i; if (!etend) e->a = e->c; }
static inline size_t ed_debut_ligne(const struct ed_texte *e, size_t i) { while (i && e->t[i - 1] != '\n') i--; return i; }
static inline size_t ed_fin_ligne(const struct ed_texte *e, size_t i) { while (i < e->n && e->t[i] != '\n') i++; return i; }

static inline int ed_mot(const struct ed_texte *e, size_t i)
{
    unsigned char c = (unsigned char)e->t[i];
    return c >= 0x80 || c == '_' || (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
}
static inline int ed_blanc(const struct ed_texte *e, size_t i) { return e->t[i] == ' ' || e->t[i] == '\t'; }

/* Ctrl+fleches : debut du mot precedent, debut du mot suivant (Bloc-notes). */
static inline size_t ed_mot_prec(const struct ed_texte *e, size_t i)
{
    while (i && ed_blanc(e, ed_prec(e, i))) i = ed_prec(e, i);
    if (!i) return 0;
    if (e->t[i - 1] == '\n') return i - 1;
    int m = ed_mot(e, ed_prec(e, i));
    while (i && e->t[i - 1] != '\n' && !ed_blanc(e, ed_prec(e, i)) && ed_mot(e, ed_prec(e, i)) == m) i = ed_prec(e, i);
    return i;
}
static inline size_t ed_mot_suiv(const struct ed_texte *e, size_t i)
{
    if (i >= e->n) return e->n;
    if (e->t[i] == '\n') return i + 1;
    int m = ed_mot(e, i);
    if (!ed_blanc(e, i)) while (i < e->n && e->t[i] != '\n' && !ed_blanc(e, i) && ed_mot(e, i) == m) i = ed_suiv(e, i);
    while (i < e->n && ed_blanc(e, i)) i = ed_suiv(e, i);
    return i;
}
/* Double clic : le mot sous `i`. */
static inline void ed_choisit_mot(struct ed_texte *e, size_t i)
{
    if (i && (i >= e->n || !ed_mot(e, i)) && ed_mot(e, ed_prec(e, i))) i = ed_prec(e, i);
    e->a = e->c = i;
    if (i >= e->n || e->t[i] == '\n') return;
    if (!ed_mot(e, i)) { e->c = ed_suiv(e, i); return; }
    while (e->a && ed_mot(e, ed_prec(e, e->a))) e->a = ed_prec(e, e->a);
    while (e->c < e->n && ed_mot(e, e->c)) e->c = ed_suiv(e, e->c);
}

/* --- historique ------------------------------------------------------------- */

static inline void ed_oublie_depuis(struct ed_historique *h, size_t i)
{
    for (size_t k = i; k < h->n; k++) { free(h->pas[k].retire); free(h->pas[k].insere); }
    h->n = i;
    if (h->courant > i) h->courant = i;
}

static inline char *ed_copie(const char *s, size_t n)
{
    char *r = (char *)malloc(n + 1);
    if (r) { if (n) memcpy(r, s, n); r[n] = 0; }
    return r;
}

static inline void ed_note(struct ed_texte *e, size_t de, size_t a, const char *s, size_t n)
{
    struct ed_historique *h = e->h;
    ed_oublie_depuis(h, h->courant);
    /* Des lettres tapees a la suite s'annulent d'un coup, mot par mot. */
    if (h->n && !h->ferme && de == a && n && s[0] != '\n') {
        struct ed_pas *p = &h->pas[h->n - 1];
        int coupe = p->ni && (p->insere[p->ni - 1] == ' ' || p->insere[p->ni - 1] == '\n') && s[0] != ' ';
        if (!p->groupe && !p->nr && p->ni && p->ou + p->ni == de && !coupe) {
            char *r = (char *)realloc(p->insere, p->ni + n + 1);
            if (r) { memcpy(r + p->ni, s, n); p->insere = r; p->ni += n; r[p->ni] = 0; return; }
        }
    }
    h->ferme = 0;
    if (h->n == h->place) {
        size_t place = h->place ? h->place * 2 : 64;
        struct ed_pas *r = (struct ed_pas *)realloc(h->pas, place * sizeof *r);
        if (!r) { ed_oublie_depuis(h, 0); return; }
        h->pas = r; h->place = place;
    }
    struct ed_pas p;
    p.ou = de; p.nr = a - de; p.ni = n; p.avant = e->c; p.groupe = 0;
    p.retire = ed_copie(e->t + de, a - de); p.insere = ed_copie(s, n);
    if (!p.retire || !p.insere) { free(p.retire); free(p.insere); ed_oublie_depuis(h, 0); return; }
    h->pas[h->n++] = p;
    h->courant = h->n;
}

/* Remplace [de, a) par `s`. Rend 0 si le texte deborderait. */
static inline int ed_pose(struct ed_texte *e, size_t de, size_t a, const char *s, size_t n, int note)
{
    if (e->n - (a - de) + n > e->max) return 0;
    if (de == a && !n) return 1;
    if (note && e->h) ed_note(e, de, a, s, n);
    memmove(e->t + de + n, e->t + a, e->n - a + 1);
    if (n) memcpy(e->t + de, s, n);
    e->n = e->n - (a - de) + n;
    e->c = e->a = de + n;
    e->version++;
    return 1;
}
static inline int ed_insere(struct ed_texte *e, const char *s, size_t n)
{ return ed_pose(e, ed_debut(e), ed_fin(e), s, n, 1); }

/* Fin d'un geste : la prochaine lettre commence un nouveau pas. */
static inline void ed_ferme(struct ed_texte *e) { if (e->h) e->h->ferme = 1; }

/* Les pas marques `groupe` (remplacer tout) s'annulent avec le precedent. */
static inline int ed_annule(struct ed_texte *e)
{
    struct ed_historique *h = e->h;
    if (!h || !h->courant) return 0;
    for (;;) {
        struct ed_pas *p = &h->pas[--h->courant];
        ed_pose(e, p->ou, p->ou + p->ni, p->retire, p->nr, 0);
        if (p->groupe && h->courant) continue;
        ed_va(e, p->avant, 0);
        break;
    }
    h->ferme = 1;
    return 1;
}
static inline int ed_retablit(struct ed_texte *e)
{
    struct ed_historique *h = e->h;
    if (!h || h->courant >= h->n) return 0;
    do {
        struct ed_pas *p = &h->pas[h->courant++];
        ed_pose(e, p->ou, p->ou + p->nr, p->insere, p->ni, 0);
    } while (h->courant < h->n && h->pas[h->courant].groupe);
    h->ferme = 1;
    return 1;
}

/* --- recherche --------------------------------------------------------------- */

/* Majuscule et minuscule se valent, accents latins compris (0xC3 0x80-0x9E). */
static inline unsigned char ed_plie(const char *t, size_t i)
{
    unsigned char c = (unsigned char)t[i];
    if (c >= 'A' && c <= 'Z') return (unsigned char)(c + 32);
    if (i && (unsigned char)t[i - 1] == 0xc3 && c >= 0x80 && c <= 0x9e && c != 0x97) return (unsigned char)(c + 32);
    return c;
}
static inline int ed_egal(const struct ed_texte *e, size_t i, const struct ed_texte *q)
{
    if (!q->n || i + q->n > e->n) return 0;
    for (size_t k = 0; k < q->n; k++) if (ed_plie(e->t, i + k) != ed_plie(q->t, k)) return 0;
    return 1;
}
/* Prochaine occurrence depuis `de`, en reprenant au debut. -1 : aucune. */
static inline long ed_cherche(const struct ed_texte *e, const struct ed_texte *q, size_t de, int arriere)
{
    if (!q->n || q->n > e->n) return -1;
    size_t total = e->n - q->n + 1;
    if (de >= total) de = arriere ? total - 1 : 0;
    for (size_t k = 0; k < total; k++) {
        size_t i = arriere ? (de + total - k) % total : (de + k) % total;
        if (ed_egal(e, i, q)) return (long)i;
    }
    return -1;
}
static inline size_t ed_compte(const struct ed_texte *e, const struct ed_texte *q, size_t *rang)
{
    size_t n = 0, d = ed_debut(e);
    *rang = 0;
    for (size_t i = 0; q->n && i + q->n <= e->n;) {
        if (!ed_egal(e, i, q)) { i++; continue; }
        n++;
        if (i == d && ed_fin(e) - d == q->n) *rang = n;
        i += q->n;
    }
    return n;
}
static inline size_t ed_remplace_tout(struct ed_texte *e, const struct ed_texte *q, const struct ed_texte *r)
{
    size_t faits = 0;
    ed_ferme(e);
    for (size_t i = 0; q->n && i + q->n <= e->n;) {
        if (!ed_egal(e, i, q)) { i++; continue; }
        size_t avant = e->h ? e->h->n : 0;
        if (!ed_pose(e, i, i + q->n, r->t, r->n, 1)) break;
        if (faits && e->h && e->h->n > avant) e->h->pas[e->h->n - 1].groupe = 1;
        ed_ferme(e);
        faits++;
        i += r->n;
    }
    return faits;
}

/* --- clavier ------------------------------------------------------------------ */

static inline size_t ed_utf8(uint32_t c, char *b)
{
    if (c < 0x80) { b[0] = (char)c; return 1; }
    if (c < 0x800) { b[0] = (char)(0xc0 | (c >> 6)); b[1] = (char)(0x80 | (c & 63)); return 2; }
    if (c < 0x10000) { b[0] = (char)(0xe0 | (c >> 12)); b[1] = (char)(0x80 | ((c >> 6) & 63)); b[2] = (char)(0x80 | (c & 63)); return 3; }
    b[0] = (char)(0xf0 | (c >> 18)); b[1] = (char)(0x80 | ((c >> 12) & 63));
    b[2] = (char)(0x80 | ((c >> 6) & 63)); b[3] = (char)(0x80 | (c & 63));
    return 4;
}

/* Les touches communes au document et aux champs. Rend 1 si la touche est
 * prise, -1 si le texte est plein. Haut, Bas, Entree et les pages dependent de
 * la mise en page : elles restent a l'appelant. */
static inline int ed_touche(struct ed_texte *e, uint32_t code, uint32_t u, uint32_t mods)
{
    int maj = mods & M_MAJ, ctrl = mods & M_CTRL;
    char b[4];
    switch (code) {
    case T_CAR:
        if (((mods & (M_CTRL | M_ALT)) && !(mods & M_ALTGR)) || u < 32 || (u >= 0x7f && u < 0xa0) || u > 0x10ffff) return 0;
        return ed_insere(e, b, ed_utf8(u, b)) ? 1 : -1;
    case T_RETOUR:
        if (!ed_choisi(e)) e->a = ctrl ? ed_mot_prec(e, e->c) : ed_prec(e, e->c);
        ed_insere(e, "", 0); return 1;
    case T_SUPPR:
        if (!ed_choisi(e)) e->a = ctrl ? ed_mot_suiv(e, e->c) : ed_suiv(e, e->c);
        ed_insere(e, "", 0); return 1;
    case T_GAUCHE:
        ed_ferme(e);
        if (!maj && !ctrl && ed_choisi(e)) ed_va(e, ed_debut(e), 0);
        else ed_va(e, ctrl ? ed_mot_prec(e, e->c) : ed_prec(e, e->c), maj);
        return 1;
    case T_DROITE:
        ed_ferme(e);
        if (!maj && !ctrl && ed_choisi(e)) ed_va(e, ed_fin(e), 0);
        else ed_va(e, ctrl ? ed_mot_suiv(e, e->c) : ed_suiv(e, e->c), maj);
        return 1;
    case T_DEBUT: ed_ferme(e); ed_va(e, ctrl ? 0 : ed_debut_ligne(e, e->c), maj); return 1;
    case T_FIN: ed_ferme(e); ed_va(e, ctrl ? e->n : ed_fin_ligne(e, e->c), maj); return 1;
    }
    return 0;
}

#endif
