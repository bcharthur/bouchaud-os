/* BOUCHAUD_FALLOCATE_V1 : memes attentes que Linux, qui sert de temoin.
 * Seul ecart permis : EOPNOTSUPP la ou la place ne peut pas etre reservee. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

static int faux;
#define VERIFIE(nom, c) do { int ok = (c); printf("%s %s\n", ok ? "ok   " : "ECHEC", nom); faux += !ok; } while (0)
static long fa(int f, int m, long d, long n) { errno = 0; return syscall(285, f, m, d, n); }
static long taille(int f) { struct stat s; return fstat(f, &s) ? -1 : (long)s.st_size; }

int main(void)
{
    char b[8] = {0};
    int f = open("/tmp/fa", O_CREAT | O_TRUNC | O_RDWR, 0600);
    write(f, "abcd", 4);
    VERIFIE("agrandit", fa(f, 0, 100, 50000) == 0 && taille(f) == 50100);
    VERIFIE("contenu garde, suite a zero", pread(f, b, 8, 0) == 8 && !memcmp(b, "abcd\0\0\0\0", 8));
    VERIFIE("ne raccourcit jamais", fa(f, 0, 0, 10) == 0 && taille(f) == 50100);
    VERIFIE("position inchangee", lseek(f, 0, SEEK_CUR) == 4);
    VERIFIE("longueur nulle ou negative", fa(f, 0, 0, 0) == -1 && errno == EINVAL && fa(f, 0, -1, 5) == -1 && errno == EINVAL);
    long r = fa(f, 1, 60000, 100);
    VERIFIE("KEEP_SIZE ne change pas la taille", (r == 0 || errno == EOPNOTSUPP) && taille(f) == 50100);
    r = fa(f, 0, 0, 20 << 20);
    VERIFIE("20 Mio : fait, ou refuse sans effet", r == 0 ? taille(f) == 20 << 20 : errno == EOPNOTSUPP && taille(f) == 50100);
    int l = open("/tmp/fa", O_RDONLY), t[2];
    VERIFIE("lecture seule", fa(l, 0, 0, 10) == -1 && errno == EBADF);
    pipe(t);
    VERIFIE("tube", fa(t[1], 0, 0, 10) == -1 && errno == ESPIPE);
    VERIFIE("descripteur ferme", fa(99, 0, 0, 10) == -1 && errno == EBADF);
    unlink("/tmp/fa");
    puts(faux ? "FALLOCATE_PROBE_ECHEC" : "FALLOCATE_PROBE_OK");
    return faux;
}
