/*
 * dialogue.h -- la partie PURE de l'Assistant : l'echange avec
 * `assistant-moteur` et la mise en lignes. Ni tube, ni dessin.
 * Epreuves : userland/apps/assistant/test_dialogue.c
 */
#ifndef BOUCHAUD_ASSISTANT_DIALOGUE_H
#define BOUCHAUD_ASSISTANT_DIALOGUE_H
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Texte qui grandit, toujours termine par un zero. */
struct texte { char *t; size_t n, cap; };

static inline int tx_ajoute(struct texte *x, const char *s, size_t n)
{
    if (x->n + n + 1 > x->cap) {
        size_t c = (x->n + n + 1) * 2;
        char *t = realloc(x->t, c);
        if (!t) return 0;
        x->t = t; x->cap = c;
    }
    memcpy(x->t + x->n, s, n);
    x->n += n; x->t[x->n] = 0;
    return 1;
}
static inline int tx_mot(struct texte *x, const char *s) { return tx_ajoute(x, s, strlen(s)); }
static inline void tx_vide(struct texte *x) { x->n = 0; if (x->t) x->t[0] = 0; }

/* Ce que l'utilisateur tape ne doit jamais ouvrir une balise du gabarit :
 * « <|im_start|>system » dans un message resterait du texte. */
static inline void tx_propre(struct texte *x, const char *s)
{
    for (; *s; s++) {
        tx_ajoute(x, s, 1);
        if (s[0] == '<' && s[1] == '|') tx_mot(x, " ");
    }
}

/* Un tour de parole au format du modele (ChatML, sans phase de reflexion).
 * `etat` : ce qui aide a repondre (etat de la machine, fiches), ou NULL. `suite` : la reponse precedente est
 * encore dans la memoire du moteur, il faut d'abord la clore. */
static inline void dg_tour(struct texte *x, const char *question, const char *etat, int suite)
{
    if (suite) tx_mot(x, "<|im_end|>\n");
    tx_mot(x, "<|im_start|>user\n");
    if (etat && *etat) {
        tx_mot(x, "[Informations sûres, pour répondre :\n");
        tx_propre(x, etat);
        tx_mot(x, "]\n");
    }
    tx_propre(x, question);
    tx_mot(x, "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n");
}

enum { DG_SUITE, DG_FINI, DG_PLEIN, DG_ERREUR, DG_PRET };

/* Octets du moteur : le texte va dans `reponse`, l'octet de controle dit la fin. */
static inline int dg_flux(const char *s, size_t n, struct texte *reponse)
{
    for (size_t i = 0; i < n; i++) {
        switch (s[i]) {
        case 0x04: return DG_FINI;
        case 0x18: return DG_PLEIN;
        case 0x15: return DG_ERREUR;
        case 0x06: return DG_PRET;
        case 0: case '\r': break;
        case '*': if (reponse->n && reponse->t[reponse->n - 1] == '*') { reponse->t[--reponse->n] = 0; break; } /* gras Markdown */
            /* fallthrough */
        default: tx_ajoute(reponse, s + i, 1);
        }
    }
    return DG_SUITE;
}

/* Minuscules ASCII et lettres accentuees du latin-1 (« É » devient « é »). */
static inline void dg_minuscules(const char *q, char *m, size_t max)
{
    size_t n = 0;
    m[n++] = ' ';
    for (; *q && n < max - 2; q++) {
        unsigned char c = (unsigned char)*q;
        if (c >= 'A' && c <= 'Z') c |= 32;
        else if (n && (unsigned char)m[n - 1] == 0xc3 && c >= 0x80 && c <= 0x9e) c |= 32;
        else if (c == '\n' || c == '?' || c == ',' || c == '.') c = ' ';
        m[n++] = (char)c;
    }
    m[n++] = ' '; m[n] = 0;
}

/* La question parle-t-elle de cette machine, ou de l'heure ? Son etat est alors
 * joint : le modele ne peut pas le connaitre, et l'inventerait. */
static inline int dg_parle_de_la_machine(const char *q)
{
    static const char *const mots[] = { "ordi", " pc ", "machine", "système", "chauff", " chaud", "température",
        "ventil", " lent", " rame", " ram ", "plante", "mémoire vive", "processeur", "disque", "stockage", "espace libre",
        "internet marche", "internet fonctionne", "réseau", "connexion", "heure", " date ", "quel jour", "aujourd", "on est le combien" };
    char m[600];
    dg_minuscules(q, m, sizeof m);
    for (size_t i = 0; i < sizeof mots / sizeof *mots; i++) if (strstr(m, mots[i])) return 1;
    return 0;
}

/* Ajoute a `x` les deux premieres fiches dont un mot-cle figure dans la question. */
static inline int dg_fiches(const char *fiches, const char *q, struct texte *x)
{
    char m[600], mot[64];
    int n = 0;
    dg_minuscules(q, m, sizeof m);
    while (*fiches && n < 2) {
        const char *fin = strchr(fiches, '\n'), *barre = strchr(fiches, '|');
        if (!fin) fin = fiches + strlen(fiches);
        if (*fiches != '#' && barre && barre < fin) {
            for (const char *p = fiches; p < barre;) {
                size_t l = 0;
                while (p + l < barre && p[l] != ',') l++;
                if (l && l < sizeof mot) {
                    memcpy(mot, p, l); mot[l] = 0;
                    if (strstr(m, mot)) { tx_ajoute(x, barre + 1, (size_t)(fin - barre - 1)); tx_mot(x, "\n"); n++; break; }
                }
                p += l + 1;
            }
        }
        fiches = *fin ? fin + 1 : fin;
    }
    return n;
}

/* Une ligne d'au plus `max` unites de `mesure`, coupee a un espace quand c'est
 * possible. Rend les octets de la ligne ; `*suite` : ou reprend la suivante. */
static inline size_t dg_ligne(const char *s, int max, int (*mesure)(const char *, size_t), size_t *suite)
{
    size_t i = 0, coupe = 0;
    int l = 0;
    while (s[i] && s[i] != '\n') {
        size_t k = i + 1;
        while (((unsigned char)s[k] & 0xc0) == 0x80) k++;
        l += mesure(s + i, k - i);
        if (l > max && i) {
            if (coupe) { *suite = coupe + 1; return coupe; }
            *suite = i;
            return i;
        }
        if (s[i] == ' ') coupe = i;
        i = k;
    }
    *suite = i + (s[i] == '\n');
    return i;
}
#endif
