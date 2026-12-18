// Sonde ring 3 : `exit` du fil principal alors que d'autres fils dorment dans
// des attentes de nature differente (futex, nanosleep, poll, read de tube, wait
// sur condition). C'est la sortie d'une JVM : le lanceur rend la main apres
// `java -version`, tous les fils de HotSpot dorment encore.
//
// Le processus parent attend la sortie du fils : si un fil condamne reste
// bloque, `waitpid` ne rend jamais et le script d'amorcage s'arrete la.
#define _GNU_SOURCE
#include <pthread.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>
#include <sys/wait.h>

static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t c = PTHREAD_COND_INITIALIZER;
static int tube[2];

static void *attend_condition(void *x) { (void)x; pthread_mutex_lock(&m); for (;;) pthread_cond_wait(&c, &m); return 0; }
static void *dort(void *x) { (void)x; for (;;) { struct timespec t = {3600, 0}; nanosleep(&t, 0); } return 0; }
static void *sonde_poll(void *x) { (void)x; struct pollfd p = {tube[0], POLLIN, 0}; for (;;) poll(&p, 1, -1); return 0; }
static void *lit_tube(void *x) { (void)x; char b; for (;;) read(tube[0], &b, 1); return 0; }
static void *joint(void *x) { pthread_join(*(pthread_t *)x, 0); return 0; }

int main(int argc, char **argv) {
    (void)argv;
    if (argc > 1) {
        pipe(tube);
        pthread_t t[12];
        int n = 0;
        for (int i = 0; i < 3; i++) pthread_create(&t[n++], 0, attend_condition, 0);
        for (int i = 0; i < 3; i++) pthread_create(&t[n++], 0, dort, 0);
        for (int i = 0; i < 3; i++) pthread_create(&t[n++], 0, sonde_poll, 0);
        for (int i = 0; i < 2; i++) pthread_create(&t[n++], 0, lit_tube, 0);
        pthread_create(&t[n++], 0, joint, &t[0]);
        struct timespec p = {0, 200 * 1000 * 1000};
        nanosleep(&p, 0);
        printf("SORTIE_GROUPE fils=%d sortie\n", n);
        fflush(stdout);
        exit(0);
    }
    pid_t f = fork();
    if (f == 0) { execl("/proc/self/exe", "sortie", "fils", (char *)0); _exit(127); }
    int st = 0;
    waitpid(f, &st, 0);
    printf("SORTIE_GROUPE_FIN status=%d\n", st);
    return 0;
}
