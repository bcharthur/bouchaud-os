/* Verrous robustes et verrous PI, entre fils et entre processus. Meme sonde
 * sous Linux : tout est ok.
 *   gcc -O2 -static-pie -fPIE -pthread verrous-robustes-probe.c
 */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static int echecs;
static void juge(int bon, const char *nom, long a, long b)
{
    printf("  %s %s (%ld/%ld)\n", bon ? "ok   " : "ECHEC", nom, a, b);
    fflush(stdout);
    echecs += !bon;
}
static void neuf(pthread_mutex_t *m, int robuste, int pi, int partage)
{
    pthread_mutexattr_t a;
    pthread_mutexattr_init(&a);
    if (robuste) pthread_mutexattr_setrobust(&a, PTHREAD_MUTEX_ROBUST);
    if (pi && pthread_mutexattr_setprotocol(&a, PTHREAD_PRIO_INHERIT)) juge(0, "protocole PI refuse", pi, 0);
    if (partage) pthread_mutexattr_setpshared(&a, PTHREAD_PROCESS_SHARED);
    pthread_mutex_init(m, &a);
}
static struct timespec dans(long ns)
{
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    t.tv_nsec += ns;
    t.tv_sec += t.tv_nsec / 1000000000;
    t.tv_nsec %= 1000000000;
    return t;
}

/* Huit fils, un compteur ; la moitie n'attend qu'un instant, et renonce : un
 * delai ecoule ne doit pas avaler le reveil d'un autre. */
#define TOURS 20000
static pthread_mutex_t verrou;
static long compte, attendu[8];
static void *joueur(void *x)
{
    long moi = (long)x;
    for (int i = 0; i < TOURS; i++) {
        if (moi & 1) {
            struct timespec t = dans(50000);
            if (pthread_mutex_timedlock(&verrou, &t)) continue;
        } else {
            pthread_mutex_lock(&verrou);
        }
        compte++;
        attendu[moi]++;
        if (i % 500 == 0) usleep(100);
        pthread_mutex_unlock(&verrou);
    }
    return NULL;
}
static void contention(int robuste, const char *nom)
{
    pthread_t f[8];
    long total = 0;
    neuf(&verrou, robuste, 1, 0);
    compte = 0;
    for (long i = 0; i < 8; i++) { attendu[i] = 0; pthread_create(&f[i], NULL, joueur, (void *)i); }
    for (int i = 0; i < 8; i++) { pthread_join(f[i], NULL); total += attendu[i]; }
    juge(compte == total && total >= 4 * TOURS, nom, compte, total);
}

static void *attend(void *m)
{
    struct timespec t = dans(3000000000L);
    return (void *)(long)pthread_mutex_timedlock(m, &t);
}
/* Un processus meurt en tenant un verrou partage : qui dort dessus se reveille
 * et l'apprend, puis le repare. */
static void mort(int pi, const char *nom)
{
    pthread_mutex_t *m = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0);
    neuf(m, 1, pi, 1);
    int pret[2];
    char c;
    if (pipe(pret)) return;
    pid_t fils = fork();
    if (!fils) {
        pthread_mutex_lock(m);
        if (write(pret[1], "x", 1) != 1) _exit(1);
        usleep(100000);
        _exit(0);
    }
    if (read(pret[0], &c, 1) != 1) c = 0;
    pthread_t f;
    void *r;
    pthread_create(&f, NULL, attend, m);
    pthread_join(f, &r);
    waitpid(fils, NULL, 0);
    /* Le fil qui l'a pris est mort lui aussi, sans le reparer. */
    int encore = pthread_mutex_trylock(m);
    int repare = pthread_mutex_consistent(m), rendu = pthread_mutex_unlock(m), sain = pthread_mutex_lock(m);
    juge((long)r == EOWNERDEAD && encore == EOWNERDEAD && !repare && !rendu && !sain, nom, (long)r, encore);
}

int main(void)
{
    contention(0, "verrou PI dispute");
    contention(1, "verrou PI robuste dispute");
    mort(0, "processus mort en tenant un verrou robuste");
    mort(1, "processus mort en tenant un verrou robuste PI");
    printf("VERROUS_ROBUSTES_PROBE_%s echecs=%d\n", echecs ? "FAIL" : "OK", echecs);
    fflush(stdout);
    return echecs != 0;
}
