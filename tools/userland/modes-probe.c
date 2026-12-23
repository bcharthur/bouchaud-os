/* modes-probe : fchmodat, fchmodat2 et fchownat, dont `tar` se sert pour chaque
 * dossier deplie. MODES_PROBE_OK ; meme sonde sous Linux et sur le noyau. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

#define NOFOLLOW 0x100
#define VIDE 0x1000
static int rates;
static void juge(const char *nom, int ok)
{
    printf("  %s %s\n", ok ? "ok" : "ECHEC", nom);
    rates += !ok;
}
static long chmodat(int d, const char *n, int m) { return syscall(268, d, n, m); }
static long chmodat2(int d, const char *n, int m, int f) { return syscall(452, d, n, m, f); }
static long chownat(int d, const char *n, int u, int g, int f) { return syscall(260, d, n, u, g, f); }
static int mode(int d, const char *n)
{
    struct stat s;
    return fstatat(d, n, &s, 0) ? -1 : (int)(s.st_mode & 07777);
}

int main(void)
{
    setvbuf(stdout, 0, _IONBF, 0);
    char base[64];
    snprintf(base, sizeof base, "/tmp/modes-%d", getpid());
    if (mkdir(base, 0755)) { perror("mkdir"); return 1; }
    int d = open(base, O_RDONLY | O_DIRECTORY);
    mkdirat(d, "dossier", 0700);
    close(openat(d, "fichier", O_CREAT | O_WRONLY, 0600));
    symlinkat("fichier", d, "lien");

    juge("dossier-relatif", chmodat(d, "dossier", 0750) == 0 && mode(d, "dossier") == 0750);
    juge("fichier-relatif", chmodat(d, "fichier", 0640) == 0 && mode(d, "fichier") == 0640);
    juge("a-travers-le-lien", chmodat(d, "lien", 0644) == 0 && mode(d, "fichier") == 0644);
    char absolu[96];
    snprintf(absolu, sizeof absolu, "%s/fichier", base);
    juge("absolu", chmodat(-1, absolu, 0600) == 0 && mode(d, "fichier") == 0600);
    juge("absent", chmodat(d, "rien", 0600) == -1 && errno == ENOENT);
    juge("mauvais-descripteur", chmodat(987, "fichier", 0600) == -1 && errno == EBADF);

    juge("sans-suivre", chmodat2(d, "dossier", 0711, NOFOLLOW) == 0 && mode(d, "dossier") == 0711);
    juge("lien-sans-droits", chmodat2(d, "lien", 0600, NOFOLLOW) == -1 && errno == EOPNOTSUPP);
    int f = openat(d, "dossier", O_RDONLY | O_DIRECTORY);
    juge("descripteur-seul", chmodat2(f, "", 0755, VIDE) == 0 && mode(d, "dossier") == 0755);
    juge("fchmod-d-un-dossier", fchmod(f, 0700) == 0 && mode(d, "dossier") == 0700);
    juge("chemin-vide", chmodat2(d, "", 0755, 0) == -1 && errno == ENOENT);
    juge("drapeau-inconnu", chmodat2(d, "fichier", 0600, 4) == -1 && errno == EINVAL);

    int u = getuid(), g = getgid();
    juge("proprietaire-remis", chownat(d, "dossier", u, g, NOFOLLOW) == 0);
    juge("proprietaire-inchange", chownat(d, "fichier", -1, -1, 0) == 0);
    juge("lien-lui-meme", chownat(d, "lien", u, g, NOFOLLOW) == 0);
    juge("par-descripteur", chownat(f, "", u, g, VIDE) == 0);
    juge("proprietaire-absent", chownat(d, "rien", u, g, 0) == -1 && errno == ENOENT);
    juge("lchown", syscall(94, absolu, u, g) == 0);

    unlinkat(d, "lien", 0); unlinkat(d, "fichier", 0); unlinkat(d, "dossier", AT_REMOVEDIR);
    rmdir(base);
    puts(rates ? "MODES_PROBE_RATEE" : "MODES_PROBE_OK");
    return rates != 0;
}
