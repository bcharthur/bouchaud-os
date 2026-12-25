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

/* Minuscules, sans accents ni apostrophe courbe : beaucoup de gens tapent
 * « harcelement ». Le resultat n'est jamais plus long que l'entree. */
static inline size_t dg_plat(const char *q, char *m, size_t max)
{
    static const char base[] = "aaaaaa\0ceeeeiiii\0nooooo\0ouuuuy\0y"; /* U+00E0 a U+00FF */
    size_t n = 0;
    while (*q && n + 3 < max) {
        unsigned char c = (unsigned char)*q, d = (unsigned char)q[1];
        if (c == 0xc3 && d >= 0x80 && d <= 0xbf && base[(d | 0x20) - 0xa0]) { m[n++] = base[(d | 0x20) - 0xa0]; q += 2; continue; }
        if (c == 0xcc && d >= 0x80) { q += 2; continue; } /* accent ecrit a part */
        if (c == 0xe2 && d == 0x80 && (unsigned char)q[2] == 0x99) { m[n++] = '\''; q += 3; continue; }
        m[n++] = (char)(c >= 'A' && c <= 'Z' ? c | 32 : c);
        q++;
    }
    m[n] = 0;
    return n;
}

/* La question, a plat, entre deux espaces et sans ponctuation. */
static inline void dg_minuscules(const char *q, char *m, size_t max)
{
    m[0] = ' ';
    size_t n = 1 + dg_plat(q, m + 1, max - 2);
    for (size_t i = 1; i < n; i++) if (strchr("\n?!,.", m[i])) m[i] = ' ';
    m[n++] = ' '; m[n] = 0;
}

/* `m` vient de `dg_minuscules` ; `mot` s'ecrit normalement, avec ses accents. */
static inline int dg_dit(const char *m, const char *mot)
{
    char plat[72];
    return dg_plat(mot, plat, sizeof plat) && strstr(m, plat);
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
    for (size_t i = 0; i < sizeof mots / sizeof *mots; i++) if (dg_dit(m, mots[i])) return 1;
    return 0;
}

/* Un texte a ecrire, traduire ou corriger : le sujet est dans la demande, et
 * ce qui a ete montre avant n'a rien a y faire. */
static inline int dg_tache(const char *q)
{
    static const char *const redige[] = { " écri", " rédige", " tradui", " résume", " corrige", " reformule", " imagine" };
    char m[600];
    dg_minuscules(q, m, sizeof m);
    for (size_t i = 0; i < sizeof redige / sizeof *redige; i++) if (dg_dit(m, redige[i])) return 1;
    return 0;
}

/* Ajoute a `x` les deux premieres fiches dont un mot-cle figure dans la
 * question. `*seule` : l'une d'elles interdit de passer la main au modele.
 * Les signes de tete sont decrits dans `fiches.txt`. */
static inline int dg_fiches(const char *fiches, const char *q, struct texte *x, int *seule)
{
    char m[600], mot[64];
    int n = 0, tache = dg_tache(q);
    *seule = 0;
    dg_minuscules(q, m, sizeof m);
    while (*fiches && n < 2) {
        const char *fin = strchr(fiches, '\n'), *barre = strchr(fiches, '|');
        if (!fin) fin = fiches + strlen(fiches);
        if (*fiches != '#' && barre && barre < fin) {
            int sensible = *fiches == '!' || *fiches == '=';
            for (const char *p = fiches + sensible; p < barre && (sensible || !tache);) {
                size_t l = 0;
                while (p + l < barre && p[l] != ',') l++;
                if (l && l < sizeof mot) {
                    memcpy(mot, p, l); mot[l] = 0;
                    if (dg_dit(m, mot)) { tx_ajoute(x, barre + 1, (size_t)(fin - barre - 1)); tx_mot(x, "\n"); if (*fiches == '=') *seule = 1; n++; break; }
                }
                p += l + 1;
            }
        }
        fiches = *fin ? fin + 1 : fin;
    }
    return n;
}

/* « Mon ordinateur est lent », « le PC chauffe » : les mesures repondent. */
static inline int dg_effort(const char *q)
{
    static const char *const surs[] = { " rame ", " rament ", "processeur", "mémoire vive" };
    static const char *const signes[] = { "chauff", " chaud", " lent ", " lente ", " bruit", "ventil", "température" };
    static const char *const machine[] = { "ordi", " pc ", "machine", "système", "bouchaud" };
    char m[600];
    dg_minuscules(q, m, sizeof m);
    for (size_t i = 0; i < sizeof surs / sizeof *surs; i++) if (dg_dit(m, surs[i])) return 1;
    for (size_t i = 0; i < sizeof signes / sizeof *signes; i++)
        for (size_t j = 0; j < sizeof machine / sizeof *machine; j++)
            if (dg_dit(m, signes[i]) && dg_dit(m, machine[j])) return 1;
    return 0;
}

/* Le releve de `/proc/bouchaud/diagnostic` en phrases : sans la date, et ses
 * marques de gravite dites en mots. */
static inline void dg_releve(const char *s, struct texte *x)
{
    static const char *const marques[][2] = { { "  ok ", "- " }, { "  !! ", "- Urgent : " }, { "  !  ", "- Attention : " },
        { "     -> ", "  Conseil : " }, { "  --  ", "- " } };
    s = strchr(s, '\n');
    while (s && *++s) {
        for (size_t i = 0; i < sizeof marques / sizeof *marques; i++)
            if (!strncmp(s, marques[i][0], strlen(marques[i][0]))) { tx_mot(x, marques[i][1]); s += strlen(marques[i][0]); break; }
        const char *fin = strchr(s, '\n');
        tx_ajoute(x, s, fin ? (size_t)(fin - s) : strlen(s));
        if (fin) tx_mot(x, "\n");
        s = fin;
    }
}

/* Les applications que l'Assistant sait proposer, par leur nom dans le lanceur. */
static const char *const dg_apps[] = { "Permissions", "Moniteur", "Tâches", "Réglages", "Fichiers", "Logiciels",
    "Périphériques USB", "Fonds d'écran", "Nautile" };
#define DG_APPS ((int)(sizeof dg_apps / sizeof *dg_apps))

static inline int dg_lettre(unsigned char c) { c |= 32; return c >= 0x80 || (c >= 'a' && c <= 'z'); }

/* Celles que la reponse nomme (mot entier, majuscule comprise), trois au plus ;
 * une machine lente ou chaude se regarde toujours dans Moniteur. */
static inline int dg_propose(const char *question, const char *reponse, int choix[3])
{
    int n = 0;
    if (dg_effort(question)) choix[n++] = 1;
    for (int a = 0; a < DG_APPS && n < 3; a++) {
        if (n && choix[0] == a) continue;
        for (const char *p = reponse; (p = strstr(p, dg_apps[a])); p++) {
            unsigned char avant = p == reponse ? ' ' : (unsigned char)p[-1], apres = (unsigned char)p[strlen(dg_apps[a])];
            if (dg_lettre(avant) || dg_lettre(apres)) continue;
            choix[n++] = a;
            break;
        }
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
