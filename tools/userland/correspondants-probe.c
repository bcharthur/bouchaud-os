/* correspondants-probe -- parle a un serveur connu, pour le banc de gestion.
 * PORT (compilation) : serveur TCP de l'hote (10.0.2.2) ; envoie 1000 octets,
 * en recoit 5000, garde la voie ouverte. Demande aussi le nom example.com au
 * resolveur de QEMU (10.0.2.3), et joint sa premiere adresse. */
#include <arpa/inet.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int joint(unsigned ip, int port)
{
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = ip };
    int s = socket(AF_INET, SOCK_STREAM, 0);
    return connect(s, (struct sockaddr *)&a, sizeof a) ? -1 : s;
}

int main(void)
{
    char t[5000];
    memset(t, 'x', sizeof t);
    int s = -1;
    for (int i = 0; i < 30 && s < 0; i++) if ((s = joint(inet_addr("10.0.2.2"), PORT)) < 0) sleep(1);
    long emis = s < 0 ? -1 : write(s, t, 1000), recus = 0, n;
    while (s >= 0 && recus < 5000 && (n = read(s, t, sizeof t)) > 0) recus += n;
    fprintf(stderr, "CORRESPONDANTS serveur=%d emis=%ld recus=%ld\n", s >= 0, emis, recus);

    static const unsigned char question[] = "\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07" "example\x03" "com\x00\x00\x01\x00\x01";
    struct sockaddr_in r = { .sin_family = AF_INET, .sin_port = htons(53), .sin_addr.s_addr = inet_addr("10.0.2.3") };
    int u = socket(AF_INET, SOCK_DGRAM, 0);
    sendto(u, question, sizeof question - 1, 0, (struct sockaddr *)&r, sizeof r);
    n = recv(u, t, sizeof t, 0);
    int web = -1;
    for (long i = sizeof question - 1; i + 14 < n; i++)
        if (!memcmp(t + i, "\x00\x01\x00\x01", 4) && t[i + 8] == 0 && t[i + 9] == 4) {
            unsigned ip;
            memcpy(&ip, t + i + 10, 4);
            web = joint(ip, 80);
            break;
        }
    fprintf(stderr, "CORRESPONDANTS nom octets=%ld web=%d\n", n, web >= 0);
    /* Le releve du noyau, pour ce seul serveur. */
    FILE *f = fopen("/proc/bouchaud/connexions", "r");
    char ligne[600];
    while (f && fgets(ligne, sizeof ligne, f))
        if (strstr(ligne, "\t10.0.2.2\t")) fprintf(stderr, "CORRESPONDANTS releve %s", ligne);
    for (;;) pause();
}
