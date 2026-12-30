/*
 * CLE-USB-PROBE -- ce qu'une application ordinaire fait d'une cle USB
 * (tools/ci/banc_usb_bureau.py). Aucun appel propre a l'USB : des fichiers.
 *
 * Lance par le bureau (BO_AUTOSTART_APP), sans fenetre utile : attend
 * /media/BANC, y ecrit, renomme et supprime ; puis, a chaque nouveau montage,
 * relit et compare.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define GROS (12 * 1024 * 1024 + 345)
static const char base[] = "/media/BANC";

static const char *ch(const char *nom)
{
    static char t[4][256]; static int k;
    k = (k + 1) & 3;
    snprintf(t[k], sizeof t[k], "%s/%s", base, nom);
    return t[k];
}
static void dors(int ms) { struct timespec t = { ms / 1000, (ms % 1000) * 1000000l }; nanosleep(&t, 0); }
static int la(void) { struct stat s; return stat(base, &s) == 0; }
static uint8_t motif(size_t i) { return (uint8_t)(i * 31 + (i >> 9) + (i >> 17)); }

static int ecrit(const char *chemin, size_t n)
{
    static uint8_t b[65536];
    int f = open(chemin, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (f < 0) return -errno;
    for (size_t i = 0; i < n;) {
        size_t k = n - i < sizeof b ? n - i : sizeof b;
        for (size_t j = 0; j < k; j++) b[j] = motif(i + j);
        ssize_t w = write(f, b, k);
        if (w <= 0) { close(f); return -errno; }
        i += (size_t)w;
    }
    close(f);
    return 0;
}

static int verifie(const char *chemin, size_t n)
{
    static uint8_t b[65536];
    int f = open(chemin, O_RDONLY);
    if (f < 0) return -errno;
    size_t i = 0;
    ssize_t l;
    while ((l = read(f, b, sizeof b)) > 0) {
        for (ssize_t j = 0; j < l; j++) if (b[j] != motif(i + (size_t)j)) { close(f); return -1000; }
        i += (size_t)l;
    }
    close(f);
    return i == n ? 0 : -1001;
}

int main(void)
{
    while (!la()) dors(100);
    dors(300);
    /* Durable : sur la cle au retour de fsync, le fichier encore ouvert. */
    int d = open(ch("a-supprimer.txt"), O_WRONLY | O_CREAT, 0644);
    int r0 = d < 0 || write(d, "durable\n", 8) != 8 || fsync(d) ? -errno : 0;
    fprintf(stderr, "SONDE_CLE_DURABLE %d\n", r0);
    dors(3000);
    close(d);
    int r1 = ecrit(ch("gros.bin"), GROS);
    int r2 = ecrit(ch("petit.txt"), 100);
    int r3 = mkdir(ch("Dossier accentué"), 0755) ? -errno : 0;
    int r4 = ecrit(ch("Dossier accentué/note été.txt"), 5000);
    int r5 = ecrit(ch("a-renommer.txt"), 700);
    int r6 = ecrit(ch("a-supprimer.txt"), 700);
    fprintf(stderr, "SONDE_CLE_ECRITE %d %d %d %d %d %d\n", r1, r2, r3, r4, r5, r6);
    dors(4000); /* une premiere ecriture part vers la cle */
    r1 = rename(ch("a-renommer.txt"), ch("Dossier accentué/renommé.txt")) ? -errno : 0;
    r2 = unlink(ch("a-supprimer.txt")) ? -errno : 0;
    r3 = ecrit(ch("petit.txt"), 2000); /* remplacement */
    fprintf(stderr, "SONDE_CLE_CHANGEE %d %d %d\n", r1, r2, r3);
    for (int tour = 1;; tour++) {
        while (la()) dors(100);
        fprintf(stderr, "SONDE_CLE_PARTIE tour=%d\n", tour);
        while (!la()) dors(100);
        dors(500);
        fprintf(stderr, "SONDE_CLE_RELUE tour=%d %d %d %d %d absent=%d\n", tour, verifie(ch("gros.bin"), GROS),
                verifie(ch("petit.txt"), 2000), verifie(ch("Dossier accentué/note été.txt"), 5000),
                verifie(ch("Dossier accentué/renommé.txt"), 700), access(ch("a-supprimer.txt"), F_OK) != 0);
        /* Laisse au banc le temps d'arracher la cle avant la fin de l'ecriture. */
        if (tour == 1) fprintf(stderr, "SONDE_CLE_TARD %d\n", ecrit(ch("tard.bin"), 3 * GROS));
    }
}
