/*
 * mesures.h -- lecture et calcul des releves du noyau, pour les applications
 * ring 3 (Moniteur systeme, Gestionnaire de taches).
 *
 * Aucune E/S ici : uniquement du texte en entree et des nombres en sortie, pour
 * que le meme code soit exerce par les tests hote (`tools/userland/test_mesures.cpp`)
 * et par les applications. Les sources sont celles du noyau, sans nouveau canal :
 *
 *   /proc/stat                     cpu, cpuN  (ticks de 10 ms)
 *   /proc/<pid>/stat               pid, comm, etat, ppid, utime, stime, fils, vsize, rss
 *   /proc/bouchaud/metrics         SYSTEM_METRICS, DISK_METRICS, GPU_METRICS, NET_METRICS
 *   /proc/bouchaud/fenetres        FENETRE id= pid= etat= titre=
 *
 * Regle : une valeur absente reste ABSENTE (`ok == 0`, ou -1). Rien n'est
 * remplace par zero pour avoir l'air complet.
 */
#ifndef BOUCHAUD_MESURES_H
#define BOUCHAUD_MESURES_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MES_TICK_NS 10000000ull /* USER_HZ = 100 */
#define MES_MAX_COEURS 64
#define MES_HISTO 120

/* --- cumuls CPU ------------------------------------------------------------ */

struct mes_cpu {
    uint64_t user, system, idle; /* ticks */
    int present;
};

/* Lit « cpu[N] user nice system idle ... » ; rend l'indice du coeur, -1 pour la
 * ligne globale, -2 si la ligne n'est pas une ligne cpu. */
static inline int mes_ligne_cpu(const char *ligne, struct mes_cpu *c)
{
    if (strncmp(ligne, "cpu", 3) != 0)
        return -2;
    const char *p = ligne + 3;
    int indice = -1;
    if (*p >= '0' && *p <= '9') {
        indice = 0;
        while (*p >= '0' && *p <= '9')
            indice = indice * 10 + (*p++ - '0');
    }
    if (*p != ' ')
        return -2;
    unsigned long long u, n, s, i;
    if (sscanf(p, " %llu %llu %llu %llu", &u, &n, &s, &i) != 4)
        return -2;
    c->user = u + n;
    c->system = s;
    c->idle = i;
    c->present = 1;
    return indice;
}

/* Tout /proc/stat. `global` recoit la ligne « cpu », `coeurs[N]` les lignes cpuN.
 * Rend le nombre de coeurs (plus grand indice + 1). */
static inline size_t mes_parse_stat(const char *texte, struct mes_cpu *global,
                                    struct mes_cpu *coeurs, size_t max)
{
    size_t n = 0;
    memset(global, 0, sizeof *global);
    for (size_t i = 0; i < max; i++)
        coeurs[i].present = 0;
    char ligne[160];
    while (*texte) {
        size_t l = strcspn(texte, "\n");
        size_t k = l < sizeof ligne - 1 ? l : sizeof ligne - 1;
        memcpy(ligne, texte, k);
        ligne[k] = 0;
        struct mes_cpu c;
        int idx = mes_ligne_cpu(ligne, &c);
        if (idx == -1)
            *global = c;
        else if (idx >= 0 && (size_t)idx < max) {
            coeurs[idx] = c;
            if ((size_t)idx + 1 > n)
                n = (size_t)idx + 1;
        }
        texte += l + (texte[l] == '\n');
    }
    return n;
}

/* Charge en pour mille (0..1000) entre deux releves, ou -1 si aucun intervalle
 * exploitable (pas de temps ecoule, compteur qui recule, coeur absent). */
static inline int mes_charge_pm(const struct mes_cpu *avant, const struct mes_cpu *apres)
{
    if (!avant->present || !apres->present)
        return -1;
    if (apres->user < avant->user || apres->system < avant->system || apres->idle < avant->idle)
        return -1;
    uint64_t occupe = (apres->user - avant->user) + (apres->system - avant->system);
    uint64_t total = occupe + (apres->idle - avant->idle);
    if (!total)
        return -1;
    return (int)(occupe * 1000 / total);
}

/* --- processus -------------------------------------------------------------- */

struct mes_proc {
    int pid, ppid, fils;
    char nom[32];
    char etat; /* R S Z ... */
    uint64_t user, system; /* ticks cumules */
    uint64_t vsize;        /* octets */
    uint64_t rss_pages;
    int present;
};

/* « pid (comm) etat ppid ... » au format de /proc/<pid>/stat. Le nom est entre
 * parentheses et peut en contenir : on cherche la DERNIERE. */
static inline int mes_parse_pid_stat(const char *texte, struct mes_proc *p)
{
    memset(p, 0, sizeof *p);
    const char *ouvrante = strchr(texte, '(');
    const char *fermante = strrchr(texte, ')');
    if (!ouvrante || !fermante || fermante < ouvrante)
        return -1;
    p->pid = atoi(texte);
    size_t l = (size_t)(fermante - ouvrante - 1);
    if (l >= sizeof p->nom)
        l = sizeof p->nom - 1;
    memcpy(p->nom, ouvrante + 1, l);
    p->nom[l] = 0;
    /* Champs 3.. apres la parenthese ; le champ N est le jeton N-3. */
    unsigned long long champ[25] = {0};
    char etat = 0;
    const char *s = fermante + 1;
    for (int n = 3; n <= 24; n++) {
        while (*s == ' ')
            s++;
        if (!*s || *s == '\n')
            return -1;
        if (n == 3) {
            etat = *s;
            while (*s && *s != ' ')
                s++;
            continue;
        }
        char *fin;
        champ[n] = strtoull(s, &fin, 10);
        if (fin == s)
            return -1;
        s = fin;
    }
    p->etat = etat;
    p->ppid = (int)champ[4];
    p->user = champ[14];
    p->system = champ[15];
    p->fils = (int)champ[20];
    p->vsize = champ[23];
    p->rss_pages = champ[24];
    p->present = 1;
    return 0;
}

/* Part de la machine entiere, en pour mille, consommee par un processus entre
 * deux releves espaces de `dt_ns` ; -1 si l'intervalle est inexploitable. */
static inline int mes_proc_pm(const struct mes_proc *avant, const struct mes_proc *apres,
                              uint64_t dt_ns, unsigned coeurs)
{
    if (!avant->present || !apres->present || !dt_ns || !coeurs)
        return -1;
    uint64_t a = avant->user + avant->system, b = apres->user + apres->system;
    if (b < a)
        return -1;
    uint64_t ns = (b - a) * MES_TICK_NS;
    uint64_t pm = ns * 1000 / (dt_ns * coeurs);
    return (int)(pm > 1000 ? 1000 : pm);
}

/* --- fenetres --------------------------------------------------------------- */

struct mes_fenetre {
    uint64_t id;
    int pid; /* 0 : fenetre integree au bureau, sans processus propre */
    int reduite;
    char titre[96];
};

/* « FENETRE id=3 pid=12 etat=ouverte titre=Notes » */
static inline int mes_parse_fenetre(const char *ligne, struct mes_fenetre *f)
{
    if (strncmp(ligne, "FENETRE id=", 11) != 0)
        return -1;
    memset(f, 0, sizeof *f);
    char *fin;
    f->id = strtoull(ligne + 11, &fin, 10);
    if (strncmp(fin, " pid=", 5) != 0)
        return -1;
    const char *p = fin + 5;
    if (*p == '-') {
        f->pid = 0;
        p++;
    } else {
        f->pid = (int)strtol(p, &fin, 10);
        if (fin == p)
            return -1;
        p = fin;
    }
    if (strncmp(p, " etat=", 6) != 0)
        return -1;
    p += 6;
    f->reduite = strncmp(p, "reduite", 7) == 0;
    const char *t = strstr(p, " titre=");
    if (!t)
        return -1;
    t += 7;
    size_t l = strcspn(t, "\n");
    if (l >= sizeof f->titre)
        l = sizeof f->titre - 1;
    memcpy(f->titre, t, l);
    f->titre[l] = 0;
    return 0;
}

/* --- /proc/bouchaud/metrics -------------------------------------------------- */

/* Valeur « cle=123 » de la ligne `ligne`. ok=0 si la cle manque ou vaut N/A. */
static inline uint64_t mes_valeur(const char *ligne, const char *cle, int *ok)
{
    char motif[64];
    snprintf(motif, sizeof motif, " %s=", cle);
    const char *v = strstr(ligne, motif);
    *ok = 0;
    if (!v)
        return 0;
    v += strlen(motif);
    if (*v < '0' || *v > '9')
        return 0;
    *ok = 1;
    return strtoull(v, NULL, 10);
}

/* La ligne du fichier commencant par `prefixe`, copiee dans `sortie`. */
static inline int mes_ligne(const char *texte, const char *prefixe, char *sortie, size_t taille)
{
    size_t lp = strlen(prefixe);
    while (*texte) {
        size_t l = strcspn(texte, "\n");
        if (strncmp(texte, prefixe, lp) == 0) {
            size_t k = l < taille - 1 ? l : taille - 1;
            memcpy(sortie, texte, k);
            sortie[k] = 0;
            return 0;
        }
        texte += l + (texte[l] == '\n');
    }
    return -1;
}

/* --- historique ------------------------------------------------------------- */

struct mes_histo {
    int16_t v[MES_HISTO]; /* -1 : pas de mesure a cet instant */
    unsigned n;           /* nombre de points, au plus MES_HISTO */
    unsigned tete;        /* prochaine ecriture */
};

static inline void mes_histo_pousse(struct mes_histo *h, int valeur)
{
    h->v[h->tete] = (int16_t)valeur;
    h->tete = (h->tete + 1) % MES_HISTO;
    if (h->n < MES_HISTO)
        h->n++;
}

/* Le point `i` en partant du plus ancien (0) au plus recent (n-1). */
static inline int mes_histo_point(const struct mes_histo *h, unsigned i)
{
    if (i >= h->n)
        return -1;
    unsigned depart = (h->tete + MES_HISTO - h->n) % MES_HISTO;
    return h->v[(depart + i) % MES_HISTO];
}

/* --- affichage -------------------------------------------------------------- */

/* 1536 -> « 1,5 Kio ». Une decimale, unites binaires. */
static inline void mes_octets(char *sortie, size_t taille, uint64_t o)
{
    static const char *const unite[] = {"o", "Kio", "Mio", "Gio", "Tio"};
    unsigned u = 0;
    uint64_t dixiemes = o * 10;
    while (dixiemes >= 10240 && u < 4) {
        dixiemes /= 1024;
        u++;
    }
    if (u == 0)
        snprintf(sortie, taille, "%llu o", (unsigned long long)o);
    else
        snprintf(sortie, taille, "%llu,%llu %s", (unsigned long long)(dixiemes / 10),
                 (unsigned long long)(dixiemes % 10), unite[u]);
}

/* 253 -> « 25,3 % » ; -1 -> « N/A ». */
static inline void mes_pm(char *sortie, size_t taille, int pm)
{
    if (pm < 0)
        snprintf(sortie, taille, "N/A");
    else
        snprintf(sortie, taille, "%d,%d %%", pm / 10, pm % 10);
}

#endif
