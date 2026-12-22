// BOUCHAUD_GROS_FICHIERS_V1 -- un fichier nomme de plus de 8 Mio vit en pages.
// Memes attentes que Linux, qui sert de temoin. Argument : dossier de travail.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#define MIO (1u << 20)
static char a[256], b[256];
static int faux;
#define VERIFIE(c) do { if (!(c)) { printf("  ECHEC ligne=%d %s errno=%d\n", __LINE__, #c, errno); faux++; } } while (0)

static uint8_t motif(size_t i) { return (uint8_t)((i * 2654435761u >> 13) ^ (i >> 20)); }
static void remplit(uint8_t *p, size_t debut, size_t n) { for (size_t i = 0; i < n; i++) p[i] = motif(debut + i); }
static int conforme(int fd, size_t debut, size_t n) {
    static uint8_t t[MIO];
    for (size_t o = 0; o < n;) {
        size_t k = n - o < sizeof t ? n - o : sizeof t;
        ssize_t r = pread(fd, t, k, (off_t)(debut + o));
        if (r <= 0) return 0;
        for (ssize_t i = 0; i < r; i++) if (t[i] != motif(debut + o + i)) return 0;
        o += (size_t)r;
    }
    return 1;
}
static off_t taille(const char *c) { struct stat s; return stat(c, &s) ? -1 : s.st_size; }

static void *ajoute(void *x) {
    int fd = open(a, O_WRONLY | O_APPEND);
    uint8_t bloc[4096]; memset(bloc, (int)(intptr_t)x, sizeof bloc);
    for (int i = 0; i < 2048; i++) if (write(fd, bloc, sizeof bloc) != sizeof bloc) { faux++; break; }
    close(fd); return 0;
}

int main(int argc, char **argv) {
    const char *d = argc > 1 ? argv[1] : "/tmp";
    snprintf(a, sizeof a, "%s/gros-a", d); snprintf(b, sizeof b, "%s/gros-b", d);
    // 1. Un seul write, plus grand que l'ancienne limite.
    size_t n = 100u * MIO + 12345;
    uint8_t *p = malloc(n); VERIFIE(p != 0); if (!p) return 1;
    remplit(p, 0, n);
    int fd = open(a, O_RDWR | O_CREAT | O_TRUNC, 0644); VERIFIE(fd >= 0);
    size_t o = 0; while (o < n) { ssize_t w = write(fd, p + o, n - o); if (w <= 0) break; o += (size_t)w; }
    VERIFIE(o == n); VERIFIE(taille(a) == (off_t)n); VERIFIE(conforme(fd, 0, n));
    free(p);
    // 2. Ferme puis rouvert : le contenu reste.
    close(fd); fd = open(a, O_RDWR); VERIFIE(conforme(fd, 0, n));
    // 3. Projections privee et partagee.
    uint8_t *m = mmap(0, n, PROT_READ, MAP_PRIVATE, fd, 0); VERIFIE(m != MAP_FAILED);
    if (m != MAP_FAILED) { VERIFIE(m[70 * MIO + 3] == motif(70 * MIO + 3)); munmap(m, n); }
    m = mmap(0, n, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0); VERIFIE(m != MAP_FAILED);
    if (m != MAP_FAILED) {
        uint8_t c; m[5] ^= 0xff; VERIFIE(pread(fd, &c, 1, 5) == 1 && c == (uint8_t)~motif(5));
        c = motif(5); VERIFIE(pwrite(fd, &c, 1, 5) == 1 && m[5] == c); munmap(m, n);
    }
    close(fd); fd = open(a, O_RDWR); VERIFIE(conforme(fd, 0, n));
    // 4. Reduction puis agrandissement : la suite se relit a zero.
    VERIFIE(!ftruncate(fd, 9 * MIO + 7)); VERIFIE(!ftruncate(fd, 20 * MIO));
    uint8_t z[64]; VERIFIE(pread(fd, z, 64, 9 * MIO) == 64);
    for (int i = 0; i < 64; i++) VERIFIE(z[i] == (i < 7 ? motif(9 * MIO + i) : 0));
    VERIFIE(conforme(fd, 0, 9 * MIO)); VERIFIE(!truncate(a, 3)); VERIFIE(taille(a) == 3 && conforme(fd, 0, 3));
    // 5. Vide a la reouverture, puis petit, puis gros de nouveau, loin.
    int f2 = open(a, O_RDWR | O_TRUNC); VERIFIE(f2 >= 0 && taille(a) == 0);
    remplit(z, 0, 64); VERIFIE(write(f2, z, 64) == 64 && conforme(fd, 0, 64));
    remplit(z, 200u * MIO, 64); VERIFIE(pwrite(f2, z, 64, 200u * MIO) == 64);
    VERIFIE(conforme(fd, 0, 64) && conforme(fd, 200u * MIO, 64)); VERIFIE(pread(fd, z, 8, 100u * MIO) == 8 && !z[0]);
    close(f2);
    // 6. Deux ajouts concurrents franchissent le seuil : aucun bloc perdu.
    close(fd); fd = open(a, O_RDWR | O_TRUNC);
    pthread_t t[2]; for (intptr_t i = 0; i < 2; i++) pthread_create(&t[i], 0, ajoute, (void *)(i + 1));
    for (int i = 0; i < 2; i++) pthread_join(t[i], 0);
    VERIFIE(taille(a) == 16 * MIO);
    int vus[3] = {0}, melange = 0; uint8_t bloc[4096];
    for (int i = 0; i < 4096; i++) {
        if (pread(fd, bloc, 4096, (off_t)i * 4096) != 4096 || bloc[0] > 2) { melange++; continue; }
        vus[bloc[0]]++; for (int k = 1; k < 4096; k++) if (bloc[k] != bloc[0]) { melange++; break; }
    }
    VERIFIE(vus[1] == 2048 && vus[2] == 2048 && !melange);
    // 7. Supprime mais ouvert, puis remplace par rename.
    VERIFIE(!unlink(a)); VERIFIE(pread(fd, bloc, 4096, 15 * MIO) == 4096 && bloc[0]); close(fd);
    for (int i = 0; i < 40; i++) {
        fd = open(b, O_RDWR | O_CREAT | O_TRUNC, 0644); remplit(z, 0, 64);
        VERIFIE(!ftruncate(fd, 100 * MIO)); VERIFIE(write(fd, z, 64) == 64);
        uint8_t *q = mmap(0, 100 * MIO, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        if (q != MAP_FAILED) { for (size_t k = 4096; k < 100 * MIO; k += 4096) q[k] = 1; munmap(q, 100 * MIO); }
        else VERIFIE(!"mmap");
        close(fd); VERIFIE(!rename(b, a));
    }
    VERIFIE(taille(a) == 100 * MIO && !unlink(a));
    // 8. La limite reste une erreur nette.
    fd = open(a, O_RDWR | O_CREAT, 0644);
    if (argc > 2) { errno = 0; VERIFIE(ftruncate(fd, 3ll << 30) == -1 && errno == EFBIG); }
    close(fd); unlink(a);
    printf(faux ? "GROS_PROBE_FAIL n=%d\n" : "GROS_PROBE_OK\n", faux); return !!faux;
}
