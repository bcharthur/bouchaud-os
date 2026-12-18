// COW-PERIMEE-PROBE (BOUCHAUD_COW_SANS_DOUBLE_VUE_V1) : pendant qu'un fil
// casse une copie-a-l'ecriture, aucun autre fil du MEME processus ne doit lire
// l'ancienne frame apres avoir vu une ecriture posterieure.
//
//   cow-perimee-probe [PASSES] [LECTEURS]
//
// Par page : les lecteurs chargent la traduction (lecture seule) ; A ecrit un
// autre mot de la page (il casse la COW) ; C, un peu plus tard, ecrit la
// donnee puis leve un drapeau dans une page MAP_SHARED (jamais COW). x86
// garantit que qui voit le drapeau voit la donnee. Un lecteur qui la voit
// ancienne lit l'ancienne frame par un TLB perime : c'est la memoire que voit
// un allocateur protege par un verrou (cargo en parallele, mallocng).
//
// Deux sources : `fork` (frame partagee avec un fils) et `zero` (page zero).
#define _GNU_SOURCE
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#define PAGES 512
#define LECTEURS_MAX 12

struct controle {
    _Alignas(64) atomic_long tour;
    _Alignas(64) atomic_long prets;
    _Alignas(64) atomic_long depart;
    _Alignas(64) atomic_long drapeau;
    _Alignas(64) atomic_long finis;
    _Alignas(64) atomic_long perimees;
    _Alignas(64) atomic_int fils_fini;
};
static struct controle *c;
static volatile long *zone;
static int lecteurs = 6;
static long tours_total;
static volatile int arret;

static volatile long *mot(long t, int i) { return zone + (t % PAGES) * 512 + i; }
static void attend(atomic_long *v, long cible) {
    unsigned n = 0;
    while (atomic_load_explicit(v, memory_order_acquire) < cible)
        if (++n > 20000) { n = 0; usleep(0); } else __builtin_ia32_pause();
}

// role 0 : A, casse la COW ; role 1 : C, ecrit puis signale ; sinon lecteur.
static void *fil(void *arg) {
    long role = (long)arg;
    for (long t = 1;; t++) {
        attend(&c->tour, t);
        if (arret) return 0;
        long avant = 0;
        if (role != 0) avant = *mot(t - 1, 0);  // traduction en lecture seule
        atomic_fetch_add(&c->prets, 1);
        if (role == 0) {
            attend(&c->depart, t);
            *mot(t - 1, 8) = t;
        } else if (role == 1) {
            attend(&c->depart, t);
            for (int i = 0; i < (t * 7) % 160; i++) __builtin_ia32_pause();
            *mot(t - 1, 0) = t;
            atomic_store_explicit(&c->drapeau, t, memory_order_release);
        } else {
            while (atomic_load_explicit(&c->drapeau, memory_order_acquire) < t) ;
            if (*mot(t - 1, 0) != t) atomic_fetch_add(&c->perimees, 1);
        }
        (void)avant;
        atomic_fetch_add(&c->finis, 1);
    }
}

static long serie(const char *nom, int passes, int avec_fork) {
    long avant = atomic_load(&c->perimees), tours = 0;
    for (int p = 0; p < passes; p++) {
        if (madvise((void *)zone, PAGES * 4096, MADV_DONTNEED)) { perror("madvise"); exit(2); }
        pid_t pid = 0;
        if (avec_fork) {
            for (int i = 0; i < PAGES; i++) zone[i * 512 + 1] = 1;
            atomic_store(&c->fils_fini, 0);
            pid = fork();
            if (pid < 0) { perror("fork"); exit(2); }
            if (!pid) { while (!atomic_load(&c->fils_fini)) usleep(500); _exit(0); }
        }
        for (int i = 0; i < PAGES; i++, tours++) {
            long t = ++tours_total;
            atomic_store(&c->prets, 0);
            atomic_store(&c->finis, 0);
            atomic_store(&c->tour, t);
            attend(&c->prets, lecteurs + 2);
            atomic_store(&c->depart, t);
            attend(&c->finis, lecteurs + 2);
        }
        if (avec_fork) { atomic_store(&c->fils_fini, 1); waitpid(pid, 0, 0); }
    }
    long n = atomic_load(&c->perimees) - avant;
    printf("COW_PERIMEE source=%s tours=%ld lectures_perimees=%ld\n", nom, tours, n);
    fflush(stdout);
    return n;
}

int main(int argc, char **argv) {
    int passes = argc > 1 ? atoi(argv[1]) : 20;
    if (argc > 2) lecteurs = atoi(argv[2]);
    if (passes < 1 || lecteurs < 1 || lecteurs > LECTEURS_MAX) return 2;
    c = mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    zone = mmap(0, PAGES * 4096, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (c == MAP_FAILED || zone == MAP_FAILED) { perror("mmap"); return 2; }
    pthread_t f[LECTEURS_MAX + 2];
    for (long i = 0; i < lecteurs + 2; i++)
        if (pthread_create(&f[i], 0, fil, (void *)i)) { perror("pthread_create"); return 2; }
    long n = serie("fork", passes, 1) + serie("zero", passes, 0);
    arret = 1;
    atomic_store(&c->tour, tours_total + 1);
    for (int i = 0; i < lecteurs + 2; i++) pthread_join(f[i], 0);
    printf("COW_PERIMEE_VERDICT %s\n", n ? "FAIL" : "PASS");
    return n ? 1 : 0;
}
