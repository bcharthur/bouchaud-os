/*
 * EPOLL-PROBE -- le contrat d'epoll dont dependent Bun (Claude Code) et Node
 * (BOUCHAUD_EPOLL_FRONT_V1). Meme resultat attendu sous Linux.
 *
 *   front      un eventfd en EPOLLET, jamais relu, rendu UNE fois par ecriture
 *   repos      boucle d'evenements au repos : moins de 100 ms de CPU par seconde
 *   une fois   EPOLLONESHOT : plus rien, HUP compris, jusqu'a EPOLL_CTL_MOD
 *   flux       EPOLLRDHUP quand le pair TCP local a ferme
 *   reemploi   numero de descripteur ferme puis reutilise : pas l'ancienne donnee
 *   tokio      TCP local inscrit AVANT connect ; ecriture jusqu'a EAGAIN, puis
 *              la place rendue est un front (Codex, Cargo)
 *   erreurs    EEXIST, ENOENT, EPERM (fichier), EBADF
 *
 *     EPOLL_PROBE_OK        EPOLL_PROBE_ECHEC n=...
 */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
#include <sys/timerfd.h>
#include <time.h>
#include <unistd.h>

static int echecs, ep;
#define VERIFIE(cond, nom) do { if (cond) printf("  ok    %s\n", nom); \
    else { printf("  ECHEC %s (errno=%d)\n", nom, errno); echecs++; } } while (0)

static int ctl(int op, int fd, uint32_t ev, uint64_t d)
{
    struct epoll_event e = { .events = ev, .data.u64 = d };
    return epoll_ctl(ep, op, fd, &e);
}

static struct epoll_event vu;
static int attend(int ms)
{
    memset(&vu, 0, sizeof vu);
    return epoll_wait(ep, &vu, 1, ms);
}

static void signale(int fd) { uint64_t un = 1; if (write(fd, &un, 8) != 8) echecs++; }

static double cpu(void)
{
    struct timespec t;
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static void *ecrivain(void *p) { usleep(100000); signale(*(int *)p); return NULL; }

int main(void)
{
    ep = epoll_create1(EPOLL_CLOEXEC);
    VERIFIE(ep >= 0 && fcntl(ep, F_GETFD) == FD_CLOEXEC, "epoll_create1 CLOEXEC");

    int ev = eventfd(0, EFD_NONBLOCK);
    ctl(EPOLL_CTL_ADD, ev, EPOLLIN, 1);
    VERIFIE(ctl(EPOLL_CTL_MOD, ev, EPOLLIN | EPOLLET, 42) == 0 && attend(0) == 0, "front : rien avant l'ecriture");
    signale(ev);
    VERIFIE(attend(0) == 1 && vu.events == EPOLLIN && vu.data.u64 == 42, "front : une ecriture, un evenement");
    VERIFIE(attend(0) == 0, "front : pas de second evenement sans ecriture");
    signale(ev);
    VERIFIE(attend(0) == 1 && attend(0) == 0, "front : nouvelle ecriture, compteur jamais relu");
    pthread_t fil;
    pthread_create(&fil, NULL, ecrivain, &ev);
    VERIFIE(attend(5000) == 1, "front : reveil d'une attente par un autre fil");
    pthread_join(fil, NULL);

    double avant = cpu();
    int tours = 0, rendus = 0;
    for (; tours < 10; tours++) rendus += attend(100);
    double use = cpu() - avant;
    printf("  EPOLL_REPOS rendus=%d cpu_ms=%.1f\n", rendus, use * 1000);
    VERIFIE(rendus == 0 && use < 0.1, "repos : la boucle dort");

    int tfd = timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK);
    struct itimerspec it = { .it_interval.tv_nsec = 50000000, .it_value.tv_nsec = 50000000 };
    timerfd_settime(tfd, 0, &it, NULL);
    ctl(EPOLL_CTL_ADD, tfd, EPOLLIN | EPOLLET, 3);
    VERIFIE(attend(1000) == 1 && vu.data.u64 == 3 && attend(150) == 0, "front : timerfd non relu, un seul");
    uint64_t n;
    VERIFIE(read(tfd, &n, 8) == 8 && attend(1000) == 1, "front : timerfd relu, un front de plus");
    if (read(tfd, &n, 8) != 8) echecs++;
    usleep(120000);
    VERIFIE(attend(0) == 1, "front : timerfd relu puis echu hors attente");
    ctl(EPOLL_CTL_DEL, tfd, 0, 0);

    int t[2];
    if (pipe2(t, O_NONBLOCK)) return 1;
    ctl(EPOLL_CTL_ADD, t[0], EPOLLIN | EPOLLONESHOT, 5);
    if (write(t[1], "a", 1) != 1) echecs++;
    VERIFIE(attend(0) == 1 && vu.data.u64 == 5 && attend(0) == 0, "une fois : livree puis desarmee");
    close(t[1]);
    VERIFIE(attend(50) == 0, "une fois : HUP tu tant que desarmee");
    VERIFIE(ctl(EPOLL_CTL_MOD, t[0], EPOLLIN | EPOLLONESHOT, 6) == 0 && attend(0) == 1
            && vu.events == (EPOLLIN | EPOLLHUP) && vu.data.u64 == 6, "une fois : rearmee par MOD");

    int ancien = t[0];
    close(t[0]);
    int neuf = eventfd(1, EFD_NONBLOCK);
    if (neuf != ancien) { dup2(neuf, ancien); close(neuf); }
    VERIFIE(attend(0) == 0, "reemploi : l'ancienne inscription a disparu");
    VERIFIE(ctl(EPOLL_CTL_MOD, ancien, EPOLLIN, 7) == -1 && errno == ENOENT, "reemploi : MOD ENOENT");
    VERIFIE(ctl(EPOLL_CTL_ADD, ancien, EPOLLIN, 8) == 0 && attend(0) == 1 && vu.data.u64 == 8, "reemploi : ADD neuf");
    VERIFIE(ctl(EPOLL_CTL_ADD, ancien, EPOLLIN, 9) == -1 && errno == EEXIST, "erreur EEXIST");
    VERIFIE(attend(0) == 1 && attend(0) == 1, "niveau : rendu tant que pret");
    VERIFIE(ctl(EPOLL_CTL_DEL, ancien, 0, 0) == 0 && attend(0) == 0, "DEL");
    VERIFIE(ctl(EPOLL_CTL_DEL, ancien, 0, 0) == -1 && errno == ENOENT, "erreur DEL ENOENT");
    close(ancien);
    VERIFIE(ctl(EPOLL_CTL_ADD, ancien, EPOLLIN, 0) == -1 && errno == EBADF, "erreur EBADF");
    int f = open("/tmp/epoll-probe", O_CREAT | O_RDWR, 0600);
    VERIFIE(f >= 0 && ctl(EPOLL_CTL_ADD, f, EPOLLIN, 0) == -1 && errno == EPERM, "erreur EPERM sur un fichier");

    int s[2];
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0, s)) return 1;
    ctl(EPOLL_CTL_ADD, s[0], EPOLLIN | EPOLLRDHUP | EPOLLET, 10);
    if (write(s[1], "ab", 2) != 2) echecs++;
    VERIFIE(attend(0) == 1 && vu.events == EPOLLIN && attend(0) == 0, "flux : donnees, un front");
    if (write(s[1], "c", 1) != 1) echecs++;
    VERIFIE(attend(0) == 1 && attend(0) == 0, "flux : donnees de plus, un front de plus");
    close(s[1]);
    VERIFIE(attend(1000) == 1 && (vu.events & (EPOLLRDHUP | EPOLLHUP)) == (EPOLLRDHUP | EPOLLHUP), "flux : RDHUP et HUP");

    ctl(EPOLL_CTL_DEL, s[0], 0, 0);
    int ecoute = socket(AF_INET, SOCK_STREAM, 0), c = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(18447), .sin_addr.s_addr = htonl(INADDR_LOOPBACK) };
    VERIFIE(bind(ecoute, (void *)&a, sizeof a) == 0 && listen(ecoute, 4) == 0, "tokio : ecoute");
    ctl(EPOLL_CTL_ADD, c, EPOLLIN | EPOLLOUT | EPOLLRDHUP | EPOLLET, 11);
    while (attend(0) == 1) ;
    int lien = connect(c, (void *)&a, sizeof a);
    VERIFIE(lien == 0 || errno == EINPROGRESS, "tokio : connect");
    VERIFIE(attend(2000) == 1 && vu.data.u64 == 11 && (vu.events & EPOLLOUT), "tokio : inscrit avant connect");
    int srv = accept(ecoute, NULL, NULL);
    static char bloc[65536];
    ssize_t total = 0, n2;
    while ((n2 = write(c, bloc, sizeof bloc)) > 0) total += n2;
    VERIFIE(total > 0 && errno == EAGAIN, "tokio : ecriture jusqu'a EAGAIN");
    while (total > 0 && (n2 = read(srv, bloc, sizeof bloc)) > 0) total -= n2;
    VERIFIE(attend(2000) == 1 && (vu.events & EPOLLOUT), "tokio : place rendue, un front");
    while (attend(50) == 1) ;
    if (write(srv, "x", 1) != 1) echecs++;
    VERIFIE(attend(2000) == 1 && (vu.events & EPOLLIN), "tokio : reponse du pair");

    if (echecs) { printf("EPOLL_PROBE_ECHEC n=%d\n", echecs); return 1; }
    puts("EPOLL_PROBE_OK");
    return 0;
}
