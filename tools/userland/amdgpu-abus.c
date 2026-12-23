/* BOUCHAUD_AMDGPU_ABUS_V1 : ce qu'une application malveillante tenterait sur
 * /dev/dri/renderD128. gcc -O2 -static -o amdgpu-abus amdgpu-abus.c
 * Chaque cas court dans son processus. Une ligne par cas, puis le bilan.
 * PM4 et structures : amdgpu_drm.h, soc15d.h (MIT, Linux v6.12). */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <signal.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define N(nr, taille) _IOC(_IOC_READ | _IOC_WRITE, 0x64, nr, taille)
#define NOP 0xffff1000u
typedef uint32_t u32;
typedef uint64_t u64;

static u64 ns(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000ull + t.tv_nsec; }
static int noeud(void) { return open("/dev/dri/renderD128", O_RDWR | O_CLOEXEC); }
static u32 cree(int f, u64 octets) { u64 b[4] = {octets, 65536, 4, 0}; return ioctl(f, N(0x40, 32), b) ? 0 : (u32)b[0]; }
static int ferme(int f, u32 n) { u32 b[2] = {n, 0}; return ioctl(f, N(0x09, 8), b); }
static int montre(int f, u32 n, u64 va, u64 octets) {
    u64 b[5] = {n, 1 | (u64)(2 | 4 | 8) << 32, va, 0, octets};
    return ioctl(f, N(0x48, 40), b);
}
static u32 *vue(int f, u32 n, u64 octets) {
    u64 b = n;
    if (ioctl(f, N(0x41, 8), &b)) return NULL;
    u32 *p = mmap(NULL, octets, PROT_READ | PROT_WRITE, MAP_SHARED, f, b);
    return p == MAP_FAILED ? NULL : p;
}
static u32 contexte(int f) { u32 b[4] = {1, 0, 0, 0}; return ioctl(f, N(0x42, 16), b) ? 0 : b[0]; }
/* `fois` tampons identiques, puis une note de fin facultative. Numero, ou 0. */
static u64 soumet(int f, u32 ctx, u64 va, u32 octets, int fois, u32 note) {
    u32 ib[8] = {0, 0, (u32)va, va >> 32, octets, 0, 0, 0}, fin[2] = {note, 0};
    struct { u32 genre, mots; u64 ou; } m[33];
    u64 liste[33];
    int k = 0;
    for (; k < fois; k++) { m[k].genre = 1; m[k].mots = 8; m[k].ou = (u64)ib; }
    if (note) { m[k].genre = 2; m[k].mots = 2; m[k].ou = (u64)fin; k++; }
    for (int i = 0; i < k; i++) liste[i] = (u64)&m[i];
    u64 b[3] = {ctx, k, (u64)liste};
    return ioctl(f, N(0x44, 24), b) ? 0 : b[0];
}
/* 0 fini, 1 pas fini, negatif refus. */
static int attends(int f, u32 ctx, u64 numero, u64 delai) {
    u64 b[4] = {numero, ns() + delai, 0, (u64)ctx << 32};
    return ioctl(f, N(0x49, 32), b) ? -errno : (int)b[0];
}
struct banc { int f; u32 ctx, ib; u32 *p; };
#define VA (1ull << 32)
#define IB_OCTETS (2u << 20)
static int pret(struct banc *b) {
    b->f = noeud();
    if (b->f < 0) return 0;
    b->ctx = contexte(b->f);
    b->ib = cree(b->f, IB_OCTETS);
    if (!b->ctx || !b->ib || montre(b->f, b->ib, VA, IB_OCTETS) || !(b->p = vue(b->f, b->ib, IB_OCTETS))) return 0;
    for (u32 i = 0; i < IB_OCTETS / 4; i++) b->p[i] = NOP;
    __sync_synchronize();
    return 1;
}
/* Un client neuf fait-il executer un travail ? */
static int sert(void) {
    struct banc b;
    if (!pret(&b)) return 0;
    u64 t = soumet(b.f, b.ctx, VA, 4096, 1, 0);
    int r = t && attends(b.f, b.ctx, t, 5000000000ull) == 0;
    close(b.f);
    return r;
}

/* Appels faux : tous refuses, et le noyau tient. */
static int malformes(void) {
    struct banc b;
    if (!pret(&b)) return 2;
    static const u32 nr[] = {0x00, 0x09, 0x0c, 0x40, 0x41, 0x42, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x50, 0x52, 0xbf, 0xc0, 0xc3, 0xc4, 0xc5};
    static const u32 taille[] = {64, 8, 16, 32, 8, 16, 24, 32, 288, 16, 40, 32, 16, 24, 8, 8, 40, 16, 16};
    static const u64 mauvais[] = {0, 1, 0xfff, 0x7fffffffe000ull, 0xffff800000000000ull, ~0ull - 7};
    u64 mots[36];
    u32 x = 0x1234567;
    long refus = 0, admis = 0;
    for (u32 i = 0; i < sizeof nr / sizeof *nr; i++) {
        for (u32 k = 0; k < sizeof mauvais / sizeof *mauvais; k++)
            if (ioctl(b.f, N(nr[i], taille[i]), (void *)mauvais[k]) == 0) { printf("pointeur admis nr=%#x\n", nr[i]); return 1; }
        for (int e = 0; e < 4000; e++) {
            for (int w = 0; w < 36; w++) {
                x ^= x << 13; x ^= x >> 17; x ^= x << 5;
                u64 y = x;
                switch (x % 7) { case 0: y = 0; break; case 1: y = ~0ull; break; case 2: y = x % 9; break; case 3: y = (u64)x << 32 | x; break;
                                 case 4: y = (u64)mots; break; case 5: y = 1ull << (x >> 8 & 63); break; }
                mots[w] = y;
            }
            /* Une attente sans borne n'est pas un abus : la borner. */
            if (nr[i] == 0x47 || nr[i] == 0x49 || nr[i] == 0xc3) mots[1] = 1;
            if (nr[i] == 0x52) mots[2] = 1;
            if (ioctl(b.f, N(nr[i], taille[i]), mots)) refus++; else admis++;
        }
    }
    printf("refus=%ld admis=%ld ", refus, admis);
    close(b.f);
    return !sert();
}
/* La fin d'un travail ne s'ecrit pas dans un objet deja rendu. */
static int note_rendue(void) {
    struct banc b;
    if (!pret(&b)) return 2;
    int touches = 0;
    for (int tour = 0; tour < 40; tour++) {
        u32 note = cree(b.f, 65536);
        u64 t = soumet(b.f, b.ctx, VA, IB_OCTETS, 8, note);
        if (!note || !t) { printf("soumission refusee errno=%d ", errno); return 2; }
        if (ferme(b.f, note)) return 2;
        u32 neuf = cree(b.f, 65536);
        volatile u32 *p = vue(b.f, neuf, 65536);
        if (!p) return 2;
        attends(b.f, b.ctx, t, 2000000000ull);
        usleep(1000);
        if (p[0] || p[1]) touches++;
        munmap((void *)p, 65536);
        ferme(b.f, neuf);
    }
    printf("ecrits_apres_rendu=%d/40 ", touches);
    return touches != 0;
}
/* Rien de l'application precedente. */
static int restes(void) {
    const u64 octets = 32u << 20;
    for (int tour = 0; tour < 6; tour++) {
        int f = noeud();
        u32 n = cree(f, octets);
        u32 *p = n ? vue(f, n, octets) : NULL;
        if (!p) return 2;
        for (u64 i = 0; i < octets / 4; i++) if (p[i]) { printf("reste a %#lx ", i * 4); return 1; }
        memset(p, 0xa5, octets);
        munmap(p, octets);
        close(f);
    }
    return 0;
}
/* Plus de places que d'espaces : refuse, sans se figer. */
static int trop_de_clients(void) {
    int f[12], places = 0;
    for (int i = 0; i < 12; i++) { f[i] = noeud(); if (cree(f[i], 65536)) places++; }
    int e = ferme(f[11], 1) ? errno : 0;
    printf("places=%d refus=%s ", places, strerror(e));
    return places == 12 || places == 0 || e == 0;
}
static int pavage(int f, u32 *v) { u64 b[4] = {(u64)v, 4 | 0x15ull << 32, 0x263e | 1ull << 32, 0xffffffff}; return ioctl(f, N(0x45, 32), b); }
/* Un registre de configuration ne s'ecrit pas depuis une application. */
static int registre_privilegie(void) {
    struct banc b;
    u32 avant = 0, apres = 0;
    if (!pret(&b) || pavage(b.f, &avant)) return 2;
    u32 m[] = {0xc0033700, 1 << 20, 0x263e, 0, avant ^ 0x00300000};
    memcpy(b.p, m, sizeof m);
    __sync_synchronize();
    u64 t = soumet(b.f, b.ctx, VA, 4096, 1, 0);
    int r = attends(b.f, b.ctx, t, 6000000000ull);
    int e = pavage(b.f, &apres);
    printf("avant=%#x apres=%#x attente=%d ", avant, apres, r);
    close(b.f);
    if (e || avant != apres) return 1;
    return !sert();
}
/* Une commande hors de son espace, puis une adresse du noyau. */
static int hors_espace(void) {
    static const u64 ou[] = {0x7700000000ull, 0xf406000000ull};
    for (int i = 0; i < 2; i++) {
        struct banc b;
        if (!pret(&b)) return 2;
        u32 m[] = {0xc0033700, 5 << 8 | 1 << 20, (u32)ou[i], ou[i] >> 32, 0xbad0bad0};
        memcpy(b.p, m, sizeof m);
        __sync_synchronize();
        u64 t = soumet(b.f, b.ctx, VA, 4096, 1, 0);
        attends(b.f, b.ctx, t, 6000000000ull);
        close(b.f);
        if (!sert()) return 1;
    }
    return 0;
}
/* Un travail sans fin ne prive l'autre application que le temps d'une relance. */
static int voisin_bloque(void) {
    struct banc a, v;
    if (!pret(&a) || !pret(&v)) return 2;
    /* WAIT_REG_MEM : un mot qui ne vaudra jamais 1. */
    u32 m[] = {0xc0053c00, 3 | 1 << 4, (u32)VA + 0x1000, VA >> 32, 1, 0xffffffff, 0x20};
    memcpy(a.p, m, sizeof m);
    a.p[0x400] = 0;
    __sync_synchronize();
    u64 debut = ns();
    soumet(a.f, a.ctx, VA, 4096, 1, 0);
    u64 t = soumet(v.f, v.ctx, VA, 4096, 1, 0);
    int r = attends(v.f, v.ctx, t, 10000000000ull);
    u64 prive = (ns() - debut) / 1000000;
    close(a.f);
    close(v.f);
    int ok = sert();
    printf("voisin=%d prive_ms=%lu ensuite=%d ", r, prive, ok);
    return r != 0 || prive > 6000 || !ok;
}
/* Listes sans fin : un plafond, pas la memoire du noyau. */
static int listes(void) {
    int f = noeud();
    long s = 0, c = 0;
    for (; s < 200000; s++) { u32 b[2] = {0, 0}; if (ioctl(f, N(0xbf, 8), b)) break; }
    for (; c < 200000; c++) if (!contexte(f)) break;
    printf("synchros=%ld contextes=%ld ", s, c);
    return s == 200000 || c == 200000;
}

int main(int n, char **v) {
    static const struct { const char *nom; int (*f)(void); int delai; } cas[] = {
        {"malformes", malformes, 60}, {"restes", restes, 30}, {"note_rendue", note_rendue, 60}, {"listes", listes, 60},
        {"hors_espace", hors_espace, 40}, {"voisin_bloque", voisin_bloque, 30}, {"registre_privilegie", registre_privilegie, 30},
        {"trop_de_clients", trop_de_clients, 10},
    };
    int echecs = 0, joues = 0;
    setvbuf(stdout, NULL, _IONBF, 0);
    for (unsigned i = 0; i < sizeof cas / sizeof *cas; i++) {
        if (n > 1 && strcmp(v[1], cas[i].nom)) continue;
        printf("AMDGPU_ABUS cas=%s ", cas[i].nom);
        pid_t p = fork();
        if (!p) _exit(cas[i].f());
        int s = 0, fini = 0;
        for (int d = 0; d < cas[i].delai * 20 && !(fini = waitpid(p, &s, WNOHANG) == p); d++) usleep(50000);
        const char *issue = !fini ? "FIGE" : WIFSIGNALED(s) ? "SIGNAL" : WEXITSTATUS(s) == 0 ? "OK" : WEXITSTATUS(s) == 2 ? "NON_JOUE" : "ECHEC";
        if (!fini) kill(p, SIGKILL);
        if (strcmp(issue, "OK")) echecs++;
        joues++;
        printf("%s\n", issue);
    }
    printf("AMDGPU_ABUS_BILAN joues=%d echecs=%d\n", joues, echecs);
    return echecs != 0;
}
