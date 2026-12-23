/* Resolutions DNS pendant que d'autres processus sondent leur propre prise UDP.
 * Qui vide l'anneau de la carte en sort aussi les datagrammes des autres : ils
 * doivent leur parvenir. Argument : le resolveur (10.0.2.3 sous QEMU). */
#include <arpa/inet.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define VOISINS 3
#define RESOLUTIONS 200

static long ms(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000 + t.tv_nsec / 1000000; }

static int prise(void)
{
    int s = socket(AF_INET, SOCK_DGRAM | SOCK_NONBLOCK, 0);
    struct sockaddr_in a = { .sin_family = AF_INET };
    bind(s, (void *)&a, sizeof a);
    return s;
}

static int question(unsigned char *b, int id, int type)
{
    static const unsigned char nom[] = "\7example\3com";
    memset(b, 0, 12);
    b[0] = id >> 8; b[1] = id; b[2] = 1; b[5] = 1;
    memcpy(b + 12, nom, sizeof nom);
    int k = 12 + sizeof nom;
    b[k++] = 0; b[k++] = type; b[k++] = 0; b[k++] = 1;
    return k;
}

int main(int c, char **v)
{
    pid_t voisin[VOISINS];
    for (int i = 0; i < VOISINS; i++)
        if (!(voisin[i] = fork())) {
            struct pollfd p = { prise(), POLLIN, 0 };
            for (;;) poll(&p, 1, 0);
        }
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(53) };
    inet_pton(AF_INET, c > 1 ? v[1] : "10.0.2.3", &a.sin_addr);
    int perdues = 0;
    for (int i = 0; i < RESOLUTIONS && perdues < 20; i++) {
        /* A et AAAA ensemble, comme le font les bibliotheques C. */
        unsigned char b[600];
        int s = prise(), vues = 0;
        for (int k = 0; k < 2; k++) sendto(s, b, question(b, i * 2 + k, k ? 28 : 1), 0, (void *)&a, sizeof a);
        for (long t = ms(); vues != 3 && ms() - t < 1000;) {
            struct pollfd p = { s, POLLIN, 0 };
            if (poll(&p, 1, 1000) <= 0) break;
            while (recv(s, b, sizeof b, 0) >= 12)
                if ((b[0] << 8 | b[1]) >> 1 == i) vues |= 1 << (b[1] & 1);
        }
        perdues += vues != 3;
        close(s);
    }
    for (int i = 0; i < VOISINS; i++) { kill(voisin[i], SIGKILL); waitpid(voisin[i], 0, 0); }
    printf("resolutions perdues : %d\n%s\n", perdues, perdues ? "VOISINS_UDP_PROBE_ECHEC" : "VOISINS_UDP_PROBE_OK");
    return perdues != 0;
}
