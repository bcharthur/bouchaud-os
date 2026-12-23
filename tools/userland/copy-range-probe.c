/* BOUCHAUD_COPY_FILE_RANGE_V1 : memes attentes que Linux, qui sert de temoin.
 * Seul ecart permis : EOPNOTSUPP pour une position explicite en destination. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

#define TAILLE ((20u << 20) + 77)
static uint8_t t[1 << 16], u[1 << 16];
static int faux;
#define VERIFIE(nom, c) do { int ok = (c); printf("%s %s\n", ok ? "ok   " : "ECHEC", nom); faux += !ok; } while (0)
static long cfr(int a, off_t *pa, int b, off_t *pb, size_t n, unsigned o) { return syscall(326, a, pa, b, pb, n, o); }
static void motif(uint8_t *p, size_t de, size_t n) { for (size_t i = 0; i < n; i++) p[i] = (uint8_t)((de + i) * 2654435761u >> 19); }

int main(void)
{
    int a = open("/tmp/cfr-a", O_CREAT | O_TRUNC | O_RDWR, 0600), b = open("/tmp/cfr-b", O_CREAT | O_TRUNC | O_RDWR, 0600);
    for (size_t o = 0; o < TAILLE;) { size_t n = TAILLE - o < sizeof t ? TAILLE - o : sizeof t; motif(t, o, n); if (write(a, t, n) != (ssize_t)n) return 1; o += n; }
    lseek(a, 0, SEEK_SET);
    size_t total = 0;
    long r;
    while ((r = cfr(a, 0, b, 0, TAILLE * 2, 0)) > 0) total += (size_t)r;
    struct stat s; fstat(b, &s);
    int pareil = r == 0 && total == TAILLE && s.st_size == TAILLE;
    for (size_t o = 0; pareil && o < TAILLE;) { ssize_t n = pread(b, u, sizeof u, (off_t)o); if (n <= 0) { pareil = 0; break; } motif(t, o, (size_t)n); pareil = !memcmp(t, u, (size_t)n); o += (size_t)n; }
    VERIFIE("copie entiere, exacte, puis zero en fin", pareil);
    VERIFIE("les deux positions avancent", lseek(a, 0, SEEK_CUR) == TAILLE && lseek(b, 0, SEEK_CUR) == TAILLE);
    off_t p = 1000;
    lseek(a, 5, SEEK_SET); ftruncate(b, 0); lseek(b, 0, SEEK_SET);
    r = cfr(a, &p, b, 0, 300, 0);
    motif(t, 1000, 300);
    VERIFIE("position explicite en source", r == 300 && p == 1300 && lseek(a, 0, SEEK_CUR) == 5 && pread(b, u, 300, 0) == 300 && !memcmp(t, u, 300));
    off_t q = 10;
    errno = 0; r = cfr(a, 0, b, &q, 50, 0);
    VERIFIE("position explicite en destination : copiee ou EOPNOTSUPP", (r == 50 && q == 60) || (r == -1 && errno == EOPNOTSUPP && q == 10));
    errno = 0; VERIFIE("options refusees", cfr(a, 0, b, 0, 5, 1) == -1 && errno == EINVAL);
    int l = open("/tmp/cfr-b", O_RDONLY), e = open("/tmp/cfr-a", O_WRONLY), f = open("/tmp/cfr-b", O_WRONLY | O_APPEND);
    lseek(a, 0, SEEK_SET);
    errno = 0; VERIFIE("destination en lecture seule", cfr(a, 0, l, 0, 5, 0) == -1 && errno == EBADF);
    errno = 0; VERIFIE("source en ecriture seule", cfr(e, 0, b, 0, 5, 0) == -1 && errno == EBADF);
    errno = 0; VERIFIE("destination en ajout", cfr(a, 0, f, 0, 5, 0) == -1 && errno == EBADF);
    int g = open("/tmp/cfr-a", O_RDWR);
    lseek(g, 10, SEEK_SET);
    errno = 0; VERIFIE("recouvrement refuse", cfr(a, 0, g, 0, 100, 0) == -1 && errno == EINVAL);
    int c[2]; pipe(c);
    errno = 0; VERIFIE("un tube n'est pas un fichier", cfr(a, 0, c[1], 0, 5, 0) == -1 && errno == EINVAL);
    int d = open("/tmp", O_RDONLY | O_DIRECTORY);
    errno = 0; VERIFIE("un dossier non plus", cfr(d, 0, b, 0, 5, 0) == -1 && errno == EISDIR);
    errno = 0; VERIFIE("descripteur ferme", cfr(99, 0, b, 0, 5, 0) == -1 && errno == EBADF);
    unlink("/tmp/cfr-a"); unlink("/tmp/cfr-b");
    puts(faux ? "COPY_RANGE_PROBE_ECHEC" : "COPY_RANGE_PROBE_OK");
    return faux;
}
