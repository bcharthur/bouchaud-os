/*
 * TEMOIN-DONNEES -- laisse sur le disque ce qu'une personne y laisserait
 * (tools/ci/banc_effacement.py) : un document recrit plusieurs fois, un fichier
 * de l'atelier, un fichier supprime.
 */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

static void dors(int ms) { struct timespec t = { ms / 1000, (ms % 1000) * 1000000l }; nanosleep(&t, 0); }

static int ecrit(const char *chemin, int tour)
{
    char ligne[64];
    int n = snprintf(ligne, sizeof ligne, "SECRET-%s-%d\n", "DE-LA-PERSONNE", tour);
    int f = open(chemin, O_WRONLY | O_CREAT | O_TRUNC, 0600), ok = f >= 0;
    for (int i = 0; ok && i < 4000; i++) ok = write(f, ligne, n) == n;
    ok = ok && fsync(f) == 0;
    if (f >= 0) close(f);
    return ok;
}

int main(void)
{
    struct stat s;
    int reste = 0;
    while (stat("/persist/.bouchaud/demarrages", &s)) dors(200);
    for (int i = 0; i < 100 && stat("/home/atelier", &s); i++) dors(200);
    dors(2000);
    reste = !stat("/persist/secret.txt", &s) + !stat("/home/atelier/secret.txt", &s);
    fprintf(stderr, "TEMOIN_RESTE %d\n", reste);
    if (reste) return 0;
    int ok = 1;
    for (int t = 0; t < 4; t++) ok &= ecrit("/persist/secret.txt", t) & ecrit("/home/atelier/secret.txt", t);
    ok &= ecrit("/persist/jete.txt", 9);
    unlink("/persist/jete.txt");
    sync();
    fprintf(stderr, "TEMOIN_ECRIT %d\n", ok);
    return 0;
}
