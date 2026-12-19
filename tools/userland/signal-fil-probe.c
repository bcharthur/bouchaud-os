/* Signaux adresses a UN FIL (tkill, tgkill, pthread_kill) et attentes futex.
 *
 * JavaScriptCore (Claude Code) suspend un fil par un signal cible : le
 * gestionnaire doit s'executer sur CE fil, meme endormi sans delai dans un
 * futex, puis le futex doit reprendre. Meme sonde sous Linux : tout est ok.
 *   gcc -O2 -static-pie -fPIE -pthread signal-fil-probe.c
 */
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <semaphore.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static int echecs;
static void juge(int bon, const char *nom, long a, long b)
{
    printf("  %s %s (%ld/%ld)\n", bon ? "ok   " : "ECHEC", nom, a, b);
    fflush(stdout);
    echecs += !bon;
}
static double maintenant(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}
static pid_t tid(void) { return syscall(SYS_gettid); }
static int attends(atomic_int *v, int voulu, double delai)
{
    double fin = maintenant() + delai;
    while (atomic_load(v) < voulu) {
        if (maintenant() > fin)
            return 0;
        usleep(200);
    }
    return 1;
}
static int sem_borne(sem_t *s, double delai)
{
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    t.tv_sec += (time_t)delai;
    int r;
    while ((r = sem_timedwait(s, &t)) && errno == EINTR);
    return r == 0;
}

static atomic_int cible, recus, egares, fini;
static void note(int s) { (void)s; atomic_fetch_add(tid() == cible ? &recus : &egares, 1); }

/* Des voisins toujours en appel systeme : les premiers a voler un signal. */
static void *voisin(void *x) { while (!fini) syscall(SYS_getppid); return x; }

static atomic_int mot, endormi, revenu;
static void *dormeur_futex(void *x)
{
    cible = tid();
    endormi = 1;
    while (!mot)
        syscall(SYS_futex, &mot, 128, 0, NULL, NULL, 0);
    revenu = 1;
    return x;
}
static void *dormeur_bref(void *x)
{
    cible = tid();
    endormi = 1;
    while (!mot)
        usleep(100);
    return x;
}

/* La suspension de WTF::Thread : signal, sem_post, sigsuspend, signal. */
static sem_t accuse;
static atomic_int suspendu;
static void suspend_ou_reprend(int s)
{
    if (tid() != cible) { atomic_fetch_add(&egares, 1); return; }
    if (suspendu) return; /* signal de reprise : sort de sigsuspend */
    suspendu = 1;
    sem_post(&accuse);
    sigset_t m;
    sigfillset(&m);
    sigdelset(&m, s);
    sigsuspend(&m);
    suspendu = 0;
    sem_post(&accuse);
}

/* Aller-retour par variables de condition, sous une pluie de signaux. */
static pthread_mutex_t verrou = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond_a = PTHREAD_COND_INITIALIZER, cond_b = PTHREAD_COND_INITIALIZER;
static int tour;
static atomic_int echanges, tid_b;
#define ECHANGES 20000
static void *joueur(void *x)
{
    int moi = x != NULL;
    if (moi) tid_b = tid(); else cible = tid();
    for (int i = 0; i < ECHANGES; i++) {
        pthread_mutex_lock(&verrou);
        while (tour != moi)
            pthread_cond_wait(moi ? &cond_b : &cond_a, &verrou);
        tour = !moi;
        pthread_cond_signal(moi ? &cond_a : &cond_b);
        pthread_mutex_unlock(&verrou);
        atomic_fetch_add(&echanges, 1);
    }
    return x;
}
static void rien(int s) { (void)s; }

static void pose(int s, void (*f)(int), int drapeaux)
{
    struct sigaction a = { .sa_handler = f, .sa_flags = drapeaux };
    sigemptyset(&a.sa_mask);
    sigaction(s, &a, NULL);
}

int main(void)
{
    pthread_t v[3], d;
    pid_t pid = getpid();
    pose(SIGUSR1, note, SA_RESTART);
    for (int i = 0; i < 3; i++)
        pthread_create(&v[i], NULL, voisin, NULL);

    for (int genre = 0; genre < 2; genre++) {
        mot = endormi = recus = egares = 0;
        pthread_create(&d, NULL, dormeur_bref, NULL);
        attends(&endormi, 1, 5);
        int n = 0;
        for (; n < 200; n++) {
            int avant = recus + egares;
            genre ? syscall(SYS_tkill, cible, SIGUSR1) : syscall(SYS_tgkill, pid, cible, SIGUSR1);
            double fin = maintenant() + 2;
            while (recus + egares == avant && maintenant() < fin) usleep(50);
            if (recus + egares == avant) break;
        }
        juge(recus == 200 && !egares, genre ? "tkill : le fil vise" : "tgkill : le fil vise", recus, egares);
        mot = 1;
        pthread_join(d, NULL);
    }

    mot = endormi = recus = egares = revenu = 0;
    pthread_create(&d, NULL, dormeur_futex, NULL);
    attends(&endormi, 1, 5);
    usleep(50000);
    syscall(SYS_tgkill, pid, cible, SIGUSR1);
    juge(attends(&recus, 1, 2) && !egares, "fil endormi dans un futex", recus, egares);
    mot = 1;
    syscall(SYS_futex, &mot, 129, 1, NULL, NULL, 0);
    juge(attends(&revenu, 1, 2), "le futex reprend apres le signal", revenu, 1);

    pose(SIGUSR2, suspend_ou_reprend, SA_RESTART);
    sem_init(&accuse, 0, 0);
    mot = endormi = egares = revenu = 0;
    pthread_create(&d, NULL, dormeur_futex, NULL);
    attends(&endormi, 1, 5);
    int tours = 0;
    for (; tours < 500; tours++) {
        syscall(SYS_tgkill, pid, cible, SIGUSR2);
        if (!sem_borne(&accuse, 3)) break;
        syscall(SYS_tgkill, pid, cible, SIGUSR2);
        if (!sem_borne(&accuse, 3)) break;
    }
    juge(tours == 500 && !egares, "suspension et reprise (JavaScriptCore)", tours, egares);
    mot = 1;
    syscall(SYS_futex, &mot, 129, 1, NULL, NULL, 0);
    attends(&revenu, 1, 2);
    fini = 1;

    pthread_t a, b;
    pose(SIGUSR1, rien, SA_RESTART);
    cible = 0;
    pthread_create(&a, NULL, joueur, NULL);
    pthread_create(&b, NULL, joueur, (void *)1);
    while (!cible || !tid_b) usleep(100);
    int vu = -1;
    double depuis = maintenant();
    while (echanges < 2 * ECHANGES && maintenant() - depuis < 8) {
        if (echanges != vu) { vu = echanges; depuis = maintenant(); }
        syscall(SYS_tgkill, pid, cible, SIGUSR1);
        syscall(SYS_tgkill, pid, tid_b, SIGUSR1);
        usleep(100);
    }
    juge(echanges == 2 * ECHANGES, "variables de condition sous signaux", echanges, 2 * ECHANGES);
    printf("SIGNAL_FIL_PROBE_%s echecs=%d\n", echecs ? "FAIL" : "OK", echecs);
    fflush(stdout);
    _exit(echecs != 0);
}
