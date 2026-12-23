/* Connexions TCP : `connect` non bloquant, et lectures qui attendent vraiment.
 * Meme resultat attendu sous Linux (argument : 127.0.0.1) et sous Bouchaud OS
 * (l'hote QEMU, 10.0.2.2). Serveur : tools/net/verifie-connexion.sh. */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#define PORT 18458 /* repond « n » secondes apres avoir recu le chiffre n */
#define FERME 18459 /* personne */

static int fautes;
#define VERIFIE(c, nom) do { int ok_ = !!(c); printf("  %s %s\n", ok_ ? "ok" : "ECHEC", nom); fflush(stdout); fautes += !ok_; } while (0)

static const char *hote = "10.0.2.2";
static long ms(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000 + t.tv_nsec / 1000000; }
static int prise(int drapeaux) { return socket(AF_INET, SOCK_STREAM | drapeaux, 0); }
static int relie(int s, const char *h, int port)
{
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(port) };
    inet_pton(AF_INET, h, &a.sin_addr);
    return connect(s, (void *)&a, sizeof a) ? -errno : 0;
}
static int erreur(int s) { int e = -1; socklen_t l = sizeof e; getsockopt(s, SOL_SOCKET, SO_ERROR, &e, &l); return e; }
static void rien(int s) { (void)s; }

int main(int c, char **v)
{
    if (c > 1) hote = v[1];
    char o;
    int s = prise(SOCK_NONBLOCK);
    long t = ms();
    int r = relie(s, hote, PORT);
    VERIFIE(r == -EINPROGRESS && ms() - t < 100, "rend-la-main");
    struct pollfd p = { s, POLLOUT, 0 };
    VERIFIE(poll(&p, 1, 5000) == 1 && p.revents == POLLOUT && erreur(s) == 0, "poll-ouverte");
    r = relie(s, hote, PORT); /* Linux rend 0 une fois, puis EISCONN. */
    VERIFIE((r == 0 || r == -EISCONN) && relie(s, hote, PORT) == -EISCONN, "deja-reliee");
    VERIFIE(recv(s, &o, 1, 0) == -1 && errno == EAGAIN, "rien-a-lire");
    VERIFIE(write(s, "0", 1) == 1 && (p.events = POLLIN, poll(&p, 1, 5000)) == 1 && read(s, &o, 1) == 1 && o == '0', "dialogue");

    /* MSG_PEEK regarde sans retirer : TCP, paire locale, puis UDP dans l'ordre. */
    char b[8] = "";
    int vus = write(s, "0", 1) == 1 && poll(&p, 1, 5000) == 1;
    for (int i = 0; i < 3; i++) vus = vus && recv(s, &o, 1, MSG_PEEK) == 1 && o == '0';
    VERIFIE(vus && read(s, &o, 1) == 1 && o == '0' && recv(s, &o, 1, MSG_PEEK) == -1 && errno == EAGAIN, "apercu-tcp");
    close(s);
    int d2[2]; socketpair(AF_UNIX, SOCK_STREAM, 0, d2);
    VERIFIE(write(d2[0], "SSH", 3) == 3 && recv(d2[1], b, 1, MSG_PEEK) == 1 && recv(d2[1], b, 8, MSG_PEEK) == 3
            && read(d2[1], b, 8) == 3 && !memcmp(b, "SSH", 3), "apercu-paire");
    VERIFIE(recv(d2[1], b, 1, MSG_PEEK | MSG_DONTWAIT) == -1 && errno == EAGAIN, "apercu-vide");
    close(d2[0]); VERIFIE(recv(d2[1], b, 1, MSG_PEEK) == 0, "apercu-fin"); close(d2[1]);
    int u = socket(AF_INET, SOCK_DGRAM, 0), ordre = relie(u, hote, PORT) == 0;
    for (char k = '1'; k < '5'; k++) ordre = ordre && write(u, &k, 1) == 1;
    usleep(500000);
    ordre = ordre && recv(u, &o, 1, MSG_PEEK) == 1 && o == '1';
    for (char k = '1'; k < '5'; k++) ordre = ordre && recv(u, &o, 1, 0) == 1 && o == k;
    VERIFIE(ordre, "datagrammes-dans-l-ordre"); close(u);

    s = prise(SOCK_NONBLOCK); relie(s, hote, FERME);
    p = (struct pollfd){ s, POLLOUT, 0 };
    VERIFIE(poll(&p, 1, 5000) == 1 && (p.revents & POLLERR) && erreur(s) == ECONNREFUSED && erreur(s) == 0, "refusee");
    close(s);
    s = prise(0); VERIFIE(relie(s, hote, FERME) == -ECONNREFUSED, "refusee-bloquante"); close(s);

    /* 192.0.2.1 : adresse de documentation, personne ne repond. */
    s = prise(SOCK_NONBLOCK); t = ms(); r = relie(s, "192.0.2.1", 80);
    p = (struct pollfd){ s, POLLOUT | POLLIN, 0 };
    VERIFIE(r == -EINPROGRESS && poll(&p, 1, 600) == 0 && ms() - t < 1500, "muette-ne-bloque-pas");
    VERIFIE(relie(s, "192.0.2.1", 80) == -EALREADY, "deja-en-cours");
    VERIFIE(write(s, "x", 1) == -1 && errno == EAGAIN, "ecriture-trop-tot");
    close(s);

    /* Six connexions ouvertes ensemble vers le meme serveur, une seule epoll. */
    int e = epoll_create1(0), n = 0, lues = 0, f[6];
    for (int i = 0; i < 6; i++) {
        f[i] = prise(SOCK_NONBLOCK); relie(f[i], hote, PORT);
        struct epoll_event ev = { EPOLLOUT | EPOLLIN | EPOLLET, { .u32 = i } };
        epoll_ctl(e, EPOLL_CTL_ADD, f[i], &ev);
    }
    int ecrit[6] = { 0 };
    for (t = ms(); lues < 6 && ms() - t < 8000;) {
        struct epoll_event ev[6];
        for (int k = 0, q = epoll_wait(e, ev, 6, 500); k < q; k++) {
            int i = ev[k].data.u32;
            if ((ev[k].events & EPOLLOUT) && !ecrit[i] && write(f[i], "1", 1) == 1) { ecrit[i] = 1; n++; }
            if ((ev[k].events & EPOLLIN) && read(f[i], &o, 1) == 1) lues += o == '1';
        }
    }
    VERIFIE(n == 6 && lues == 6 && ms() - t < 4000, "six-ensemble");
    for (int i = 0; i < 6; i++) close(f[i]);

    /* Le serveur se tait cinq secondes : attendre, pas inventer une fin. */
    s = prise(0); VERIFIE(relie(s, hote, PORT) == 0, "bloquante"); t = ms();
    VERIFIE(write(s, "5", 1) == 1 && read(s, &o, 1) == 1 && o == '5' && ms() - t > 4000, "silence-de-5-s");
    struct timeval d = { 0, 700000 }; setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &d, sizeof d); t = ms();
    VERIFIE(read(s, &o, 1) == -1 && errno == EAGAIN && ms() - t >= 650 && ms() - t < 2000, "delai-demande");
    d.tv_usec = 0; setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &d, sizeof d);
    struct sigaction a = { .sa_handler = rien }; sigaction(SIGALRM, &a, 0);
    struct itimerval m = { .it_value = { 0, 500000 } }; setitimer(ITIMER_REAL, &m, 0);
    VERIFIE(read(s, &o, 1) == -1 && errno == EINTR, "signal");
    VERIFIE(write(s, "f", 1) == 1 && read(s, &o, 1) == 0, "fermee-par-le-serveur");
    close(s);
    printf(fautes ? "CONNEXION_PROBE_ECHEC fautes=%d\n" : "CONNEXION_PROBE_OK\n", fautes);
    return fautes != 0;
}
