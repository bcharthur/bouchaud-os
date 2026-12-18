/*
 * FORK-CONCURRENT : sonde d'integrite memoire d'un pere multi-fils qui forke
 * en parallele (BOUCHAUD_FORK_CONCURRENT_V1).
 *
 *   fork-concurrent-probe [SECONDES] [ECRIVAINS] [LANCEURS] [MODE]
 *   fork-concurrent-probe enfant [MODE]
 *
 * Motif de `cargo` (defaut physique : cargo ou rustc meurent par abort() quand
 * plusieurs rustc sont lances en meme temps) : un processus a plusieurs fils,
 *   - des ECRIVAINS qui ecrivent en continu dans leur memoire (pages d'une
 *     region privee + tas malloc) et VERIFIENT a chaque tour que ce qu'ils ont
 *     ecrit au tour precedent est intact : une ecriture perdue, une frame
 *     partagee a tort ou rendue trop tot, un tas corrompu sont des erreurs ;
 *   - des LECTEURS d'un tube qui recoivent dans leur tampon par `read` (le
 *     noyau ecrit alors lui-meme dans des pages que fork vient de passer en
 *     COW) et verifient le contenu ;
 *   - des LANCEURS qui font fork (+ ecritures de l'enfant avant exec) + execve
 *     + waitpid en boucle, tous en meme temps.
 *
 * MODE de l'enfant :
 *   vide    execve puis sortie immediate
 *   touche  ecrit dans toutes les pages heritees (casse la COW cote enfant) puis
 *           execve
 *   fork    ecrit puis _exit, sans execve
 *
 * Sortie : FORK_CONC_CORRUPTION ... (une ligne par anomalie, 20 au plus), puis
 * `FORK_CONC_FIN cycles=<n> corruptions=<n> echecs_fork=<n> echecs_enfant=<n>`.
 * Code de sortie 0 si et seulement si aucune anomalie.
 */
#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define CHEMIN "/bin/fork-concurrent-probe"
#define PAGE 4096
#define PAGES_REGION 48
#define MAX_ECRIVAINS 8
#define MAX_LANCEURS 16
#define FENTES 48

static atomic_long cycles, corruptions, echecs_fork, echecs_enfant, tours_ecrivains, lectures;
static atomic_int fin;
/* Diagnostic d'arret : ce que chaque lanceur attend (pid) et quels fils ont fini.
 * Un lanceur bloque dans waitpid est un enfant jamais termine OU un reveil perdu. */
static atomic_long lanc_pid[64];
static atomic_int lanc_etat[64]; /* 0 hors cycle, 1 fork, 2 waitpid, 3 termine */
static atomic_int fil_fini[64];
static atomic_int etape_main; /* 1 usleep, 2 printf, 3 attente lanceurs, 4 join */
static atomic_int battement_actif;

/* Fil de battement : ecrit avec write(2) (aucun verrou stdio) apres l'arret, pour
 * dire si la console vit et OU est le fil principal. */
static void *battement(void *arg) {
    (void)arg;
    for (int i = 0; i < 40 && !atomic_load(&fil_fini[63]); i++) {
        usleep(500000);
        if (!atomic_load(&battement_actif)) continue;
        char tampon[160];
        int restants = 0;
        for (int k = 0; k < 64; k++) if (atomic_load(&lanc_etat[k]) == 1 || atomic_load(&lanc_etat[k]) == 2) restants++;
        int n = snprintf(tampon, sizeof tampon, "FORK_CONC_HB etape_main=%d lanceurs_actifs=%d\n", atomic_load(&etape_main), restants);
        if (n > 0) (void)!write(1, tampon, (size_t)n);
    }
    return NULL;
}
static const char *mode_enfant = "touche";
static int tube[2];
static char *regions[MAX_ECRIVAINS];
static char *ballast;
static long pages_ballast;
static int nb_ecrivains_global;

/* Registre partage : deux copies (A, B) de 64 compteurs, sur des pages
 * DIFFERENTES, modifiees sous un verrou tournant. Invariant hors verrou :
 * A[k] == B[k]. Un fil dont la vue memoire diverge de celle d'un autre (TLB
 * perime apres un fork, frame partagee a tort) le voit rompu : c'est ce que
 * l'allocateur de la libc suppose entre fils (metadonnees partagees sous
 * verrou). */
#define REG_SLOTS 64
struct registre_page { _Alignas(PAGE) uint64_t v[PAGE / 8]; };
static struct registre_page *reg_a, *reg_b;
static atomic_flag reg_verrou = ATOMIC_FLAG_INIT;
static atomic_long reg_ops;

static double maintenant(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec / 1e9;
}

static void anomalie(const char *quoi, int fil, long page, long tour, uint64_t lu, uint64_t attendu) {
    long n = atomic_fetch_add(&corruptions, 1);
    if (n < 20) {
        printf("FORK_CONC_CORRUPTION quoi=%s fil=%d page=%ld tour=%ld lu=%llx attendu=%llx\n", quoi, fil, page,
               tour, (unsigned long long)lu, (unsigned long long)attendu);
        fflush(stdout);
    }
}

static uint64_t marque(int fil, long page, long tour) {
    uint64_t x = ((uint64_t)(fil + 1) << 56) ^ ((uint64_t)page << 40) ^ ((uint64_t)tour * 0x9E3779B97F4A7C15ull);
    return x | 1;
}

/* ---- enfant ------------------------------------------------------------- */

static int enfant(const char *mode) {
    if (strcmp(mode, "vide") == 0) return 0;
    return 0;
}

/* Le fils ecrit dans toutes les pages que le pere lui a laissees en COW. */
static void enfant_touche(void) {
    for (long p = 0; p < pages_ballast; p += 3) ((volatile char *)ballast)[p * PAGE + 4000] ^= 0x33;
    for (int i = 0; i < MAX_ECRIVAINS; i++) {
        if (!regions[i]) continue;
        for (int p = 0; p < PAGES_REGION; p += 2) {
            ((volatile char *)regions[i])[p * PAGE + 4000] ^= 0x5a;
        }
    }
}

/* ---- ecrivains ---------------------------------------------------------- */

static void *ecrivain(void *arg) {
    int fil = (int)(intptr_t)arg;
    char *reg = regions[fil];
    void *fentes[FENTES] = {0};
    size_t tailles[FENTES] = {0};
    unsigned char motif[FENTES] = {0};
    unsigned graine = 12345u + fil;
    for (long tour = 1; !atomic_load(&fin); tour++) {
        /* 1. pages : verifier le tour precedent, ecrire le tour courant */
        for (long p = 0; p < PAGES_REGION; p++) {
            volatile uint64_t *mots = (volatile uint64_t *)(reg + p * PAGE);
            if (tour > 1) {
                uint64_t attendu = marque(fil, p, tour - 1);
                if (mots[0] != attendu) anomalie("page_debut", fil, p, tour, mots[0], attendu);
                if (mots[255] != attendu) anomalie("page_milieu", fil, p, tour, mots[255], attendu);
                if (mots[511] != attendu) anomalie("page_fin", fil, p, tour, mots[511], attendu);
            }
            uint64_t v = marque(fil, p, tour);
            mots[0] = v;
            mots[255] = v;
            mots[511] = v;
        }
        /* 1b. ballast : une tranche de la grande memoire partagee entre les fils */
        for (long p = fil; p < pages_ballast; p += nb_ecrivains_global) {
            volatile uint64_t *mots = (volatile uint64_t *)(ballast + p * PAGE);
            if (tour > 1) {
                uint64_t attendu = marque(fil, p, tour - 1);
                if (mots[7] != attendu) anomalie("ballast", fil, p, tour, mots[7], attendu);
                if (mots[300] != attendu) anomalie("ballast2", fil, p, tour, mots[300], attendu);
            }
            uint64_t v = marque(fil, p, tour);
            mots[7] = v;
            mots[300] = v;
        }
        /* 1c. registre partage sous verrou, verifie entre fils */
        for (int r = 0; r < 24; r++) {
            graine = graine * 1103515245u + 12345u;
            int k = (graine >> 9) % REG_SLOTS;
            while (atomic_flag_test_and_set_explicit(&reg_verrou, memory_order_acquire)) { }
            uint64_t a = ((volatile uint64_t *)reg_a->v)[k * 8];
            uint64_t b = ((volatile uint64_t *)reg_b->v)[k * 8];
            if (a != b) anomalie("registre", fil, k, tour, a, b);
            ((volatile uint64_t *)reg_a->v)[k * 8] = a + 1;
            ((volatile uint64_t *)reg_b->v)[k * 8] = a + 1;
            atomic_flag_clear_explicit(&reg_verrou, memory_order_release);
            atomic_fetch_add(&reg_ops, 1);
        }
        /* 2. tas : remplir/verifier des blocs de tailles variees */
        for (int k = 0; k < 6; k++) {
            graine = graine * 1103515245u + 12345u;
            int f = (graine >> 8) % FENTES;
            if (fentes[f]) {
                unsigned char *b = fentes[f];
                for (size_t i = 0; i < tailles[f]; i++) {
                    if (b[i] != (unsigned char)(motif[f] + i)) {
                        anomalie("tas", fil, f, tour, b[i], (unsigned char)(motif[f] + i));
                        break;
                    }
                }
                free(b);
            }
            size_t t = 16 + ((graine >> 12) % 6000);
            unsigned char *b = malloc(t);
            if (!b) { fentes[f] = NULL; continue; }
            motif[f] = (unsigned char)(graine >> 4);
            for (size_t i = 0; i < t; i++) b[i] = (unsigned char)(motif[f] + i);
            fentes[f] = b;
            tailles[f] = t;
        }
        atomic_fetch_add(&tours_ecrivains, 1);
    }
    return NULL;
}

/* ---- lecteur de tube : le noyau ecrit dans notre tampon ------------------ */

static void *lecteur(void *arg) {
    int fil = (int)(intptr_t)arg;
    char *tampon = mmap(NULL, 8 * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (tampon == MAP_FAILED) return NULL;
    memset(tampon, 0, 8 * PAGE);
    long tour = 0;
    while (!atomic_load(&fin)) {
        struct pollfd pfd = {.fd = tube[0], .events = POLLIN};
        if (poll(&pfd, 1, 100) <= 0) continue;
        char *zone = tampon + (tour % 8) * PAGE;
        ssize_t n = read(tube[0], zone, 1024);
        if (n < 0) { if (errno == EINTR || errno == EAGAIN) continue; break; }
        /* Lectures partielles et deux lecteurs : le flux n'a pas de cadrage ;
         * le bloc est donc uniforme et chaque octet doit valoir 'Q'. */
        for (ssize_t i = 0; i < n; i++) {
            if (zone[i] != 'Q') {
                anomalie("lecture_tube", 100 + fil, tour, i, (unsigned char)zone[i], 'Q');
                break;
            }
        }
        atomic_fetch_add(&lectures, 1);
        tour++;
    }
    return NULL;
}

static void *emetteur(void *arg) {
    (void)arg;
    char bloc[1024];
    memset(bloc, 'Q', sizeof bloc);
    while (!atomic_load(&fin)) {
        if (write(tube[1], bloc, sizeof bloc) < 0 && errno != EINTR) break;
        usleep(1000);
    }
    return NULL;
}


/* ---- agitation de memoire (alloc/free de gros blocs, mremap, fils courts) -- */

static atomic_long churn_tours;

static void *churn_gros(void *arg) {
    int fil = (int)(intptr_t)arg;
    unsigned graine = 777u + fil;
    while (!atomic_load(&fin)) {
        graine = graine * 1103515245u + 12345u;
        size_t t = 20000 + (graine >> 8) % 1500000;   /* 20 Kio .. 1,5 Mio : groupes, madvise, mmap */
        unsigned char m = (unsigned char)(graine >> 3);
        unsigned char *b = malloc(t);
        if (!b) continue;
        for (size_t i = 0; i < t; i += 997) b[i] = (unsigned char)(m + i);
        size_t t2 = t + 50000 + (graine >> 5) % 400000;
        unsigned char *c = realloc(b, t2);                /* mremap pour les gros blocs */
        if (!c) { free(b); continue; }
        for (size_t i = 0; i < t; i += 997) {
            if (c[i] != (unsigned char)(m + i)) { anomalie("churn_realloc", 200 + fil, (long)i, 0, c[i], (unsigned char)(m + i)); break; }
        }
        free(c);
        atomic_fetch_add(&churn_tours, 1);
    }
    return NULL;
}

static void *fil_court(void *arg) {
    volatile char pile[32 * 1024];
    for (int i = 0; i < (int)sizeof pile; i += 1024) pile[i] = (char)i;
    (void)arg;
    return NULL;
}

static void *churn_fils(void *arg) {
    (void)arg;
    while (!atomic_load(&fin)) {
        pthread_t t;
        if (pthread_create(&t, NULL, fil_court, NULL) == 0) pthread_join(t, NULL);
        atomic_fetch_add(&churn_tours, 1);
    }
    return NULL;
}

/* ---- lanceurs ----------------------------------------------------------- */

static void *lanceur(void *arg) {
    int idx = (int)(intptr_t)arg;
    while (!atomic_load(&fin)) {
        atomic_store(&lanc_etat[idx], 1);
        pid_t p = fork();
        if (p == 0) {
            if (strcmp(mode_enfant, "touche") == 0 || strcmp(mode_enfant, "fork") == 0) enfant_touche();
            if (strcmp(mode_enfant, "fork") == 0) _exit(0);
            char *const argv[] = {CHEMIN, "enfant", "vide", NULL};
            char *const envp[] = {NULL};
            execve(CHEMIN, argv, envp);
            _exit(127);
        }
        if (p < 0) {
            atomic_fetch_add(&echecs_fork, 1);
            usleep(1000);
            continue;
        }
        int statut = 0;
        atomic_store(&lanc_pid[idx], p);
        atomic_store(&lanc_etat[idx], 2);
        if (waitpid(p, &statut, 0) != p || !WIFEXITED(statut) || WEXITSTATUS(statut) != 0) {
            atomic_fetch_add(&echecs_enfant, 1);
        }
        atomic_store(&lanc_etat[idx], 0);
        atomic_fetch_add(&cycles, 1);
    }
    atomic_store(&lanc_etat[idx], 3);
    return NULL;
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "enfant") == 0) return enfant(argc > 2 ? argv[2] : "vide");
    int secondes = argc > 1 ? atoi(argv[1]) : 30;
    int nb_ecrivains = argc > 2 ? atoi(argv[2]) : 3;
    int nb_lanceurs = argc > 3 ? atoi(argv[3]) : 3;
    if (argc > 4) mode_enfant = argv[4];
    int mib_ballast = argc > 5 ? atoi(argv[5]) : 0;
    int nb_churn = argc > 6 ? atoi(argv[6]) : 0;
    if (nb_churn > 4) nb_churn = 4;
    if (secondes <= 0) secondes = 30;
    if (nb_ecrivains < 1 || nb_ecrivains > MAX_ECRIVAINS) nb_ecrivains = 3;
    if (nb_lanceurs < 1 || nb_lanceurs > MAX_LANCEURS) nb_lanceurs = 3;
    if (pipe(tube) != 0) { printf("FORK_CONC_ECHEC pipe\n"); return 1; }
    for (int i = 0; i < nb_ecrivains; i++) {
        regions[i] = mmap(NULL, PAGES_REGION * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (regions[i] == MAP_FAILED) { printf("FORK_CONC_ECHEC mmap\n"); return 1; }
        for (int p = 0; p < PAGES_REGION; p++) {
            uint64_t *m = (uint64_t *)(regions[i] + p * PAGE);
            m[0] = m[255] = m[511] = marque(i, p, 0);
        }
    }
    nb_ecrivains_global = nb_ecrivains;
    {
        char *zone = mmap(NULL, 4 * PAGE + 2 * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (zone == MAP_FAILED) { printf("FORK_CONC_ECHEC registre\n"); return 1; }
        reg_a = (struct registre_page *)(((uintptr_t)zone + PAGE - 1) & ~(uintptr_t)(PAGE - 1));
        reg_b = (struct registre_page *)((char *)reg_a + 3 * PAGE);
        memset(reg_a, 0, PAGE);
        memset(reg_b, 0, PAGE);
    }
    if (mib_ballast > 0) {
        pages_ballast = (long)mib_ballast * 256;
        ballast = mmap(NULL, pages_ballast * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (ballast == MAP_FAILED) { printf("FORK_CONC_ECHEC ballast\n"); return 1; }
        for (long p = 0; p < pages_ballast; p++) {
            uint64_t *m = (uint64_t *)(ballast + p * PAGE);
            m[7] = m[300] = marque((int)(p % nb_ecrivains), p, 0);
        }
    }
    /* Le tour 1 verifie le tour 0 : on y ecrit marque(.., 0) dans la boucle. */
    printf("FORK_CONC_DEBUT secondes=%d ecrivains=%d lanceurs=%d mode=%s\n", secondes, nb_ecrivains, nb_lanceurs,
           mode_enfant);
    fflush(stdout);
    pthread_t e[MAX_ECRIVAINS], l[MAX_LANCEURS], r1, r2, w;
    pthread_create(&r1, NULL, lecteur, (void *)0);
    pthread_create(&r2, NULL, lecteur, (void *)1);
    pthread_create(&w, NULL, emetteur, NULL);
    for (int i = 0; i < nb_ecrivains; i++) pthread_create(&e[i], NULL, ecrivain, (void *)(intptr_t)i);
    for (int i = 0; i < nb_lanceurs; i++) pthread_create(&l[i], NULL, lanceur, (void *)(intptr_t)i);
    pthread_t ch[4];
    for (int i = 0; i < nb_churn; i++) pthread_create(&ch[i], NULL, i % 2 == 0 ? churn_gros : churn_fils, (void *)(intptr_t)i);
    pthread_t hb;
    pthread_create(&hb, NULL, battement, NULL);
    double debut = maintenant(), prochain = debut + 5;
    while (maintenant() - debut < secondes) {
        atomic_store(&etape_main, 1);
        usleep(200000);
        atomic_store(&etape_main, 2);
        if (maintenant() >= prochain) {
            printf("FORK_CONC t=%d cycles=%ld tours=%ld lectures=%ld churn=%ld reg=%ld corruptions=%ld\n", (int)(maintenant() - debut),
                   atomic_load(&cycles), atomic_load(&tours_ecrivains), atomic_load(&lectures), atomic_load(&churn_tours), atomic_load(&reg_ops),
                   atomic_load(&corruptions));
            fflush(stdout);
            prochain += 5;
        }
    }
    atomic_store(&fin, 1);
    atomic_store(&battement_actif, 1);
    atomic_store(&etape_main, 3);
    {
        /* Les lanceurs finissent en une fraction de seconde si le noyau
         * reveille waitpid. Au-dela de 20 s : on dit qui attend quoi. */
        double limite = maintenant() + 20;
        for (;;) {
            int restants = 0;
            for (int i = 0; i < nb_lanceurs; i++) if (atomic_load(&lanc_etat[i]) != 3) restants++;
            if (!restants) break;
            if (maintenant() > limite) {
                for (int i = 0; i < nb_lanceurs; i++)
                    if (atomic_load(&lanc_etat[i]) != 3)
                        printf("FORK_CONC_BLOQUE lanceur=%d etat=%d pid=%ld\n", i, atomic_load(&lanc_etat[i]), atomic_load(&lanc_pid[i]));
                fflush(stdout);
                break;
            }
            usleep(100000);
        }
    }
    atomic_store(&etape_main, 4);
    for (int i = 0; i < nb_lanceurs; i++) pthread_join(l[i], NULL);
    for (int i = 0; i < nb_ecrivains; i++) pthread_join(e[i], NULL);
    for (int i = 0; i < nb_churn; i++) pthread_join(ch[i], NULL);
    pthread_join(w, NULL);
    pthread_join(r1, NULL);
    pthread_join(r2, NULL);
    atomic_store(&fil_fini[63], 1);
    printf("FORK_CONC_FIN mode=%s cycles=%ld corruptions=%ld echecs_fork=%ld echecs_enfant=%ld\n", mode_enfant,
           atomic_load(&cycles), atomic_load(&corruptions), atomic_load(&echecs_fork), atomic_load(&echecs_enfant));
    return atomic_load(&corruptions) == 0 && atomic_load(&echecs_enfant) == 0 ? 0 : 1;
}
