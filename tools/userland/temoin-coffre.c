/*
 * TEMOIN-COFFRE -- des documents que l'on relit et que l'on ecrit pendant que le
 * volume se chiffre (tools/ci/banc_chiffrement.py).
 */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

enum { FICHIERS = 56, BLOCS = 4096, BLOC = 4096 };
static void dors(int ms) { struct timespec t = { ms / 1000, (ms % 1000) * 1000000l }; nanosleep(&t, 0); }

static void bloc(char *b, int f, int i)
{
    memset(b, 'a' + (f + i) % 26, BLOC);
    int n = snprintf(b, BLOC, "SECRET-DE-LA-PERSONNE %d %d\n", f, i);
    b[n] = ' ';
}

static int gros(int f, int ecrit)
{
    static char b[BLOC], lu[BLOC];
    char nom[64];
    snprintf(nom, sizeof nom, "/home/atelier/gros-%d", f);
    int d = ecrit ? open(nom, O_WRONLY | O_CREAT | O_TRUNC, 0600) : open(nom, O_RDONLY), ok = d >= 0;
    for (int i = 0; ok && i < BLOCS; i++) {
        bloc(b, f, i);
        ok = ecrit ? write(d, b, BLOC) == BLOC : read(d, lu, BLOC) == BLOC && !memcmp(b, lu, BLOC);
    }
    if (ecrit) ok = ok && fsync(d) == 0;
    if (d >= 0) close(d);
    if (!ok) fprintf(stderr, "TEMOIN_ABIME gros-%d\n", f);
    return ok;
}

int main(void)
{
    struct stat s;
    while (stat("/persist/.bouchaud/demarrages", &s)) dors(200);
    for (int i = 0; i < 100 && stat("/home/atelier", &s); i++) dors(200);
    dors(2000);
    long tour = 0;
    FILE *f = fopen("/home/atelier/tour", "r");
    if (f) { if (fscanf(f, "%ld SECRET-DE-LA-PERSONNE", &tour) != 1) tour = -1; fclose(f); }
    if (!f) {
        int ok = 1;
        for (int i = 0; i < FICHIERS; i++) { ok &= gros(i, 1); dors(1100); }
        ok &= gros(99, 1);
        unlink("/home/atelier/gros-99");
        sync();
        fprintf(stderr, "TEMOIN_COFFRE_ECRIT %d\n", ok);
    } else fprintf(stderr, "TEMOIN_COFFRE_TOUR %ld\n", tour);
    for (int n = 0;; n++) {
        int bons = 0;
        for (int i = 0; i < FICHIERS; i++) {
            bons += gros(i, 0);
            int d = open("/home/atelier/tour.neuf", O_WRONLY | O_CREAT | O_TRUNC, 0600);
            char l[64];
            int k = snprintf(l, sizeof l, "%ld SECRET-DE-LA-PERSONNE\n", ++tour);
            if (d < 0 || write(d, l, k) != k || fsync(d) || close(d) || rename("/home/atelier/tour.neuf", "/home/atelier/tour")) fprintf(stderr, "TEMOIN_ECRITURE_REFUSEE\n");
        }
        fprintf(stderr, "TEMOIN_COFFRE_RELU %d/%d tour=%ld passage=%d\n", bons, FICHIERS, tour, n);
        dors(300);
    }
}
