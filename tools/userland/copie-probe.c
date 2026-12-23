/* Copie d'un gros fichier par le systeme, en deux passages :
 *   copie-probe ; cp /tmp/a /tmp/b ; copie-probe suite
 * La copie est exacte, et independante de l'original. */
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define TAILLE ((40u << 20) + 1234)
static uint32_t t[1 << 18];
static uint32_t motif(uint32_t i) { return i * 2654435761u ^ i >> 7; }

int main(int c, char **v)
{
    (void)v;
    if (c == 1) {
        int f = open("/tmp/a", O_CREAT | O_TRUNC | O_WRONLY, 0640);
        for (uint32_t o = 0; o < TAILLE;) {
            for (uint32_t i = 0; i < 1 << 18; i++) t[i] = motif(o / 4 + i);
            uint32_t n = TAILLE - o < sizeof t ? TAILLE - o : sizeof t;
            if (write(f, t, n) != (ssize_t)n) { puts("ecriture incomplete"); return 1; }
            o += n;
        }
        close(f);
        return 0;
    }
    /* Changer l'original ne doit pas toucher la copie. */
    int a = open("/tmp/a", O_WRONLY), b = open("/tmp/b", O_RDONLY);
    memset(t, 0xee, sizeof t);
    if (pwrite(a, t, sizeof t, 0) != sizeof t) puts("original non modifiable");
    struct stat s = { 0 };
    fstat(b, &s);
    int faux = s.st_size != TAILLE || (s.st_mode & 0777) != 0640;
    for (uint32_t o = 0; !faux && o < TAILLE;) {
        ssize_t n = pread(b, t, sizeof t, o);
        if (n <= 0) { faux = 1; break; }
        for (ssize_t i = 0; i < n / 4; i++) faux |= t[i] != motif(o / 4 + i);
        o += n;
    }
    printf("copie octets=%ld mode=%o\n%s\n", (long)s.st_size, s.st_mode & 0777, faux ? "COPIE_PROBE_ECHEC" : "COPIE_PROBE_OK");
    return faux;
}
