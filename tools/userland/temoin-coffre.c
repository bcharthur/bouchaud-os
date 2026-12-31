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

/* La cle du Wi-Fi et celle d'une enceinte, telles que le systeme les garde. */
static const char *RADIOS[] = { "wifi", "bluetooth" };
static const char CLE[] = "CLE-DE-LA-RADIO-0123456789abcdef";

static int radio(const char *dossier, const char *nom, int ecrit)
{
    char chemin[96], lu[64] = "";
    snprintf(chemin, sizeof chemin, "%s/%s", dossier, nom);
    int d = open(chemin, ecrit ? O_WRONLY | O_CREAT | O_TRUNC : O_RDONLY, 0600);
    if (d < 0) return 0;
    int n = sizeof CLE - 1, ok = ecrit ? write(d, CLE, n) == n && fsync(d) == 0 : read(d, lu, sizeof lu) == n && !memcmp(lu, CLE, n);
    close(d);
    return ok;
}

static int radios(const char *dossier, int ecrit)
{
    int n = 0;
    for (int i = 0; i < 2; i++) n += radio(dossier, RADIOS[i], ecrit);
    return n;
}

/* Le profil du navigateur : un petit fichier, un gros, un second dossier. */
static const char *PROFIL[] = { "/persist/ladybird/data/cookies", "/persist/ladybird/data/base", "/persist/ladybird-chrome/historique" };
static const char COOKIE[] = "COOKIE-DU-NAVIGATEUR-0123456789\n";

static int profil(int ecrit)
{
    static char voulu[200000], lu[sizeof voulu + 1];
    int n = 0, l = sizeof COOKIE - 1;
    if (ecrit) { mkdir("/persist/ladybird", 0700); mkdir("/persist/ladybird/data", 0700); mkdir("/persist/ladybird-chrome", 0700); }
    for (size_t i = 0; i < sizeof voulu; i++) voulu[i] = COOKIE[i % l];
    for (int i = 0; i < 3; i++) {
        ssize_t taille = i == 1 ? sizeof voulu : l;
        int d = open(PROFIL[i], ecrit ? O_WRONLY | O_CREAT | O_TRUNC : O_RDONLY, 0600);
        if (d < 0) continue;
        n += ecrit ? write(d, voulu, taille) == taille && fsync(d) == 0 : read(d, lu, sizeof lu) == taille && !memcmp(lu, voulu, taille);
        close(d);
    }
    return n;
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
        /* Deux ecritures : les deux etats de /persist les portent. */
        for (int i = 0; i < 2; i++) { ok &= radios("/persist/.bouchaud", 1) == 2 && profil(1) == 3; sync(); dors(300); }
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
        int relus = profil(0);
        /* Le navigateur continue d'ecrire, avant, pendant et apres. */
        fprintf(stderr, "TEMOIN_PROFIL relu=%d ecrit=%d\n", relus, relus == 3 ? profil(1) : 0);
        fprintf(stderr, "TEMOIN_RADIOS chiffrees=%d claires=%d\n", radios("/home/atelier/.secrets", 0), radios("/persist/.bouchaud", 0));
        fprintf(stderr, "TEMOIN_COFFRE_RELU %d/%d tour=%ld passage=%d\n", bons, FICHIERS, tour, n);
        dors(300);
    }
}
