/*
 * SELECT-PROBE -- select, pselect6 et /proc/<pid>/stat, tels que Cargo et
 * busybox les lisent. Meme resultat attendu sous Linux. Appels systeme bruts :
 * la libc traduit souvent `select` en `pselect6`.
 *
 *     SELECT_PROBE_OK        SELECT_PROBE_ECHEC n=...
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

static int echecs;
#define VERIFIE(cond, nom) do { if (cond) printf("  ok    %s\n", nom); \
    else { printf("  ECHEC %s (errno=%d)\n", nom, errno); echecs++; } } while (0)

static long ms(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

/* delai_ms < 0 : sans echeance. */
static long attend(int appel, int n, fd_set *l, fd_set *e, fd_set *x, long delai_ms)
{
    long unite = appel == SYS_pselect6 ? 1000000 : 1000;
    long d[2] = { delai_ms / 1000, (delai_ms % 1000) * unite };
    return syscall(appel, n, l, e, x, delai_ms < 0 ? NULL : d, NULL);
}

static void *vide(void *arg)
{
    char tampon[4096];
    usleep(100000);
    for (int i = 0; i < 16; i++)
        if (read(*(int *)arg, tampon, sizeof tampon) <= 0) break;
    return NULL;
}

static void joue(int appel, const char *nom)
{
    int sp[2], tube[2];
    fd_set l, e, x;
    char tampon[4096] = { 0 };
    printf("%s\n", nom);
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, sp) || pipe2(tube, O_NONBLOCK)) { echecs++; return; }
    int n = (tube[1] > sp[1] ? tube[1] : sp[1]) + 1;

    FD_ZERO(&l); FD_ZERO(&e); FD_ZERO(&x);
    FD_SET(sp[0], &l); FD_SET(sp[0], &e); FD_SET(sp[0], &x);
    long t = ms(), r = attend(appel, n, &l, &e, &x, 2000);
    VERIFIE(r == 1 && FD_ISSET(sp[0], &e) && !FD_ISSET(sp[0], &l) && !FD_ISSET(sp[0], &x), "ecriture prete, seule");
    VERIFIE(ms() - t < 1000, "sans attendre l'echeance");

    if (write(sp[1], "a", 1) != 1) echecs++;
    FD_SET(sp[0], &l); FD_SET(sp[0], &e);
    r = attend(appel, n, &l, &e, NULL, 2000);
    VERIFIE(r == 2 && FD_ISSET(sp[0], &e) && FD_ISSET(sp[0], &l), "lecture et ecriture comptent pour deux");

    while (write(tube[1], tampon, sizeof tampon) > 0) { }
    FD_ZERO(&e); FD_SET(tube[1], &e);
    t = ms(); r = attend(appel, n, NULL, &e, NULL, 100); t = ms() - t;
    VERIFIE(r == 0 && !FD_ISSET(tube[1], &e), "tube plein : rien de pret, ensemble vide");
    VERIFIE(t >= 90 && t < 2000, "echeance de 100 ms respectee");

    pthread_t fil;
    pthread_create(&fil, NULL, vide, &tube[0]);
    FD_SET(tube[1], &e);
    t = ms(); r = attend(appel, n, NULL, &e, NULL, 5000); t = ms() - t;
    pthread_join(fil, NULL);
    VERIFIE(r == 1 && FD_ISSET(tube[1], &e) && t < 3000, "reveille par la place rendue");

    close(sp[1]);
    if (read(sp[0], tampon, 1) != 1) echecs++;
    FD_ZERO(&l); FD_SET(sp[0], &l);
    r = attend(appel, n, &l, NULL, NULL, 2000);
    VERIFIE(r == 1 && FD_ISSET(sp[0], &l), "pair ferme : lisible");

    int ferme = sp[0];
    close(sp[0]);
    FD_ZERO(&e); FD_SET(ferme, &e);
    errno = 0; r = attend(appel, n, NULL, &e, NULL, 200);
    VERIFIE(r == -1 && errno == EBADF, "descripteur ferme : EBADF");
    errno = 0; r = attend(appel, -1, NULL, NULL, NULL, 0);
    VERIFIE(r == -1 && errno == EINVAL, "nfds negatif : EINVAL");
    close(tube[0]); close(tube[1]);
}

static const struct sockaddr_un NOM = { AF_UNIX, "\0sonde-attente" };

static void *appelle(void *rien)
{
    usleep(100000);
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    connect(fd, (const struct sockaddr *)&NOM, sizeof NOM);
    return rien;
}

/* Une prise creee sans attente, puis remise en mode ordinaire : connect_timeout de Rust. */
static void mode_attente(void)
{
    int non = 0, fd = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0);
    pthread_t fil;
    VERIFIE(fcntl(fd, F_GETFL) & O_NONBLOCK, "SOCK_NONBLOCK se lit par F_GETFL");
    if (bind(fd, (const struct sockaddr *)&NOM, sizeof NOM) || listen(fd, 4)) echecs++;
    errno = 0;
    VERIFIE(accept(fd, NULL, NULL) == -1 && errno == EAGAIN, "sans attente : EAGAIN");
    if (ioctl(fd, FIONBIO, &non)) echecs++;
    pthread_create(&fil, NULL, appelle, NULL);
    long t = ms();
    VERIFIE(accept(fd, NULL, NULL) >= 0 && ms() - t >= 50, "FIONBIO 0 : accept attend");
    pthread_join(fil, NULL);
    close(fd);
}

static int champs(const char *chemin)
{
    char ligne[1024];
    int fd = open(chemin, O_RDONLY);
    ssize_t n = fd < 0 ? -1 : read(fd, ligne, sizeof ligne - 1);
    if (fd >= 0) close(fd);
    if (n <= 0) return -1;
    ligne[n] = 0;
    char *suite = strrchr(ligne, ')');
    int total = 2;
    if (!suite) return -1;
    for (char *c = strtok(suite + 1, " \n"); c; c = strtok(NULL, " \n")) total++;
    return total;
}

int main(void)
{
    setvbuf(stdout, NULL, _IOLBF, 0);
    joue(SYS_select, "select");
    joue(SYS_pselect6, "pselect6");
    mode_attente();

    char chemin[64];
    pid_t enfant = fork();
    if (enfant == 0) { pause(); _exit(0); }
    snprintf(chemin, sizeof chemin, "/proc/%d/stat", enfant);
    VERIFIE(champs("/proc/self/stat") == 52, "/proc/self/stat : 52 champs");
    VERIFIE(champs(chemin) == 52, "/proc/<pid>/stat : 52 champs");
    kill(enfant, 9);
    waitpid(enfant, NULL, 0);

    if (echecs) printf("SELECT_PROBE_ECHEC n=%d\n", echecs);
    else printf("SELECT_PROBE_OK\n");
    return echecs != 0;
}
