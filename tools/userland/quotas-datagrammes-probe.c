/* Quotas de descripteurs, datagrammes vers soi-meme, dates d'un fichier sans
 * nom. Meme sonde sous Linux : tout est ok.
 *   gcc -O2 -static-pie -fPIE quotas-datagrammes-probe.c
 */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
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
static long ms(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000 + t.tv_nsec / 1000000;
}
static int prise(int type, struct sockaddr_in *ou)
{
    int s = socket(AF_INET, type, 0);
    memset(ou, 0, sizeof *ou);
    ou->sin_family = AF_INET;
    ou->sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(s, (void *)ou, sizeof *ou)) return -1;
    getsockname(s, (void *)ou, &(socklen_t){sizeof *ou});
    return s;
}
static void rien(int s) { (void)s; }

static void quotas(void)
{
    struct rlimit r, petit = {32, 32};
    getrlimit(RLIMIT_NOFILE, &r);
    juge(r.rlim_cur >= 1024 && r.rlim_max >= r.rlim_cur, "quota de depart", r.rlim_cur, r.rlim_max);
    juge(dup2(1, 0x7ffffff0) == -1 && errno == EBADF, "dup2 tres loin", errno, EBADF);
    juge(!setrlimit(RLIMIT_NOFILE, &petit) && !getrlimit(RLIMIT_NOFILE, &r) && r.rlim_cur == 32, "quota abaisse", r.rlim_cur, 32);
    int fd, haut = 0;
    while ((fd = dup(1)) >= 0) haut = fd;
    juge(errno == EMFILE && haut == 31, "dup jusqu'au quota", haut, errno);
    juge(open("/", O_RDONLY) == -1 && errno == EMFILE, "open refuse", errno, EMFILE);
    juge(socket(AF_INET, SOCK_DGRAM, 0) == -1 && errno == EMFILE, "socket refusee", errno, EMFILE);
    juge(fcntl(1, F_DUPFD, 32) == -1 && errno == EINVAL, "F_DUPFD hors quota", errno, EINVAL);
    juge(dup2(1, 32) == -1 && errno == EBADF, "dup2 hors quota", errno, EBADF);
    int p[2] = {-1, -1};
    close(31);
    juge(pipe(p) == -1 && errno == EMFILE && dup(1) == 31, "pipe : les deux ou aucun", errno, EMFILE);
    for (fd = 3; fd < 32; fd++) close(fd);
}

static void datagrammes(void)
{
    struct sockaddr_in a, b, de;
    char t[64];
    int s = prise(SOCK_DGRAM, &a), c = prise(SOCK_DGRAM, &b);
    long n = sendto(c, "bonjour", 7, 0, (void *)&a, sizeof a);
    n = recvfrom(s, t, sizeof t, 0, (void *)&de, &(socklen_t){sizeof de});
    juge(n == 7 && !memcmp(t, "bonjour", 7), "datagramme vers 127.0.0.1", n, 7);
    juge(de.sin_port == b.sin_port && de.sin_addr.s_addr == b.sin_addr.s_addr, "son expediteur", ntohs(de.sin_port), ntohs(b.sin_port));
    n = sendto(s, "ok", 2, 0, (void *)&de, sizeof de);
    n = recv(c, t, sizeof t, 0);
    juge(n == 2, "la reponse revient", n, 2);

    setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &(struct timeval){.tv_usec = 200000}, sizeof(struct timeval));
    long d = ms();
    n = recv(s, t, sizeof t, 0);
    d = ms() - d;
    juge(n == -1 && errno == EAGAIN && d >= 190 && d < 1000, "SO_RCVTIMEO", errno, d);

    setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &(struct timeval){0}, sizeof(struct timeval));
    sigaction(SIGALRM, &(struct sigaction){.sa_handler = rien}, NULL);
    alarm(1);
    n = recv(s, t, sizeof t, 0);
    juge(n == -1 && errno == EINTR, "un signal interrompt l'attente", n, errno);

    pid_t f = fork();
    if (!f) { sleep(6); sendto(c, "tard", 4, 0, (void *)&a, sizeof a); _exit(0); }
    n = recv(s, t, sizeof t, 0);
    juge(n == 4, "un datagramme attendu six secondes", n, errno);
    waitpid(f, NULL, 0);
}

static void dates(void)
{
    char nom[] = "/tmp/sans-nom-XXXXXX";
    int f = mkstemp(nom);
    struct stat st;
    unlink(nom);
    juge(!futimens(f, (struct timespec[2]){{0}}) && !fstat(f, &st) && !st.st_mtime && !st.st_atime, "futimens sans nom", errno, st.st_mtime);
}

int main(void)
{
    datagrammes();
    dates();
    quotas();
    printf("QUOTAS_DATAGRAMMES_PROBE_%s echecs=%d\n", echecs ? "FAIL" : "OK", echecs);
    fflush(stdout);
    return echecs != 0;
}
