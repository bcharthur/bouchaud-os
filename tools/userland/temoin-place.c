/* BOUCHAUD_DEMENAGEMENT_V1, cote personne : des dossiers remplis dans `/persist`, relus
 * sans arret par leur chemin de toujours, ou qu'ils soient passes.
 *   TEMOIN_TIENT=1   garde un document ouvert
 *   TEMOIN_ECRIT=1   enregistre un document toutes les trois secondes
 * Lu par tools/ci/banc_demenagement.py. */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define CHEZ "/persist/home/root/"
#define PETITS 1200
#define GROS (18u << 20)

static char bloc[1 << 16];

static int ecris(const char *chemin, const void *quoi, size_t n) {
    int f = open(chemin, O_CREAT | O_TRUNC | O_WRONLY, 0640);
    if (f < 0) return 0;
    int bon = write(f, quoi, n) == (ssize_t)n;
    return close(f) == 0 && bon;
}

static int contient(const char *chemin, const char *quoi) {
    char lu[128] = {0};
    int f = open(chemin, O_RDONLY);
    if (f < 0) return 0;
    ssize_t n = read(f, lu, sizeof lu - 1);
    close(f);
    return n == (ssize_t)strlen(quoi) && !strcmp(lu, quoi);
}

static void motif(unsigned bloc_no) {
    for (unsigned i = 0; i < sizeof bloc; i++) bloc[i] = (char)(i * 31 + bloc_no * 7 + (i >> 8));
}

static void nom_petit(int i, char *chemin, char *texte) {
    sprintf(chemin, CHEZ "Documents/lettres/%d/lettre %d.txt", i % 20, i);
    sprintf(texte, "DOCUMENT-DE-LA-PERSONNE numero %d", i);
}

static int remplit(void) {
    char c[200], t[80];
    struct stat s;
    mkdir("/persist/home", 0755); mkdir("/persist/home/root", 0700);
    static const char *const noms[] = {"Documents", "Images", "Téléchargements"};
    for (int i = 0; i < 3; i++) {
        sprintf(c, CHEZ "%s", noms[i]);
        if (lstat(c, &s) == 0 && S_ISLNK(s.st_mode)) unlink(c);
        mkdir(c, 0750);
    }
    mkdir(CHEZ "Documents/lettres", 0750);
    mkdir(CHEZ "Documents/vide", 0700);
    for (int i = 0; i < 20; i++) { sprintf(c, CHEZ "Documents/lettres/%d", i); mkdir(c, 0750); }
    int bon = 1;
    for (int i = 0; i < PETITS; i++) { nom_petit(i, c, t); bon &= ecris(c, t, strlen(t)); }
    int f = open(CHEZ "Images/photo", O_CREAT | O_TRUNC | O_WRONLY, 0600);
    for (unsigned b = 0; b < GROS / sizeof bloc; b++) { motif(b); bon &= write(f, bloc, sizeof bloc) == sizeof bloc; }
    close(f);
    /* Le meme nom existe deja dans le grand volume, avec autre chose dedans. */
    mkdir("/home/atelier/Downloads", 0750);
    bon &= ecris("/home/atelier/Downloads/note.txt", "deja la", 7);
    bon &= ecris(CHEZ "Téléchargements/note.txt", "la mienne", 9);
    bon &= symlink("lettres/1/lettre 1.txt", CHEZ "Documents/raccourci") == 0;
    bon &= ecris(CHEZ "Documents/ouvert.txt", "je travaille", 12) && ecris(CHEZ "Documents/suivi.txt", "0", 1);
    sync();
    return bon;
}

static int relus(void) {
    char c[200], t[80];
    struct stat s;
    int n = 0;
    for (int i = 0; i < PETITS; i++) { nom_petit(i, c, t); n += contient(c, t) && stat(c, &s) == 0 && (s.st_mode & 0777) == 0640; }
    int f = open(CHEZ "Images/photo", O_RDONLY), bon = f >= 0;
    static char lu[sizeof bloc];
    for (unsigned b = 0; bon && b < GROS / sizeof bloc; b++) { motif(b); bon = read(f, lu, sizeof lu) == sizeof lu && !memcmp(lu, bloc, sizeof lu); }
    if (f >= 0) close(f);
    n += bon && stat(CHEZ "Images/photo", &s) == 0 && (s.st_mode & 0777) == 0600;
    n += contient(CHEZ "Documents/raccourci", "DOCUMENT-DE-LA-PERSONNE numero 1");
    n += contient(CHEZ "Documents/ouvert.txt", "je travaille");
    n += stat(CHEZ "Documents/vide", &s) == 0 && S_ISDIR(s.st_mode) && (s.st_mode & 0777) == 0700;
    n += contient("/home/atelier/Downloads/note.txt", "deja la");
    n += contient(CHEZ "Téléchargements/note.txt", "la mienne") || contient(CHEZ "Téléchargements/note (2).txt", "la mienne");
    return n;
}

static int lien(const char *chemin) { struct stat s; return lstat(chemin, &s) == 0 && S_ISLNK(s.st_mode); }

int main(void) {
    setvbuf(stderr, 0, _IOLBF, 0);
    for (int i = 0; i < 120 && access("/home/atelier", F_OK) != 0; i++) usleep(500000);
    sleep(1);
    if (access(CHEZ ".temoin", F_OK) != 0) {
        int bon = remplit() && ecris(CHEZ ".temoin", "1", 1);
        sync();
        fprintf(stderr, "TEMOIN_PLACE_ECRIT %d\n", bon);
    }
    int tient = getenv("TEMOIN_TIENT") ? open(CHEZ "Documents/ouvert.txt", O_RDWR) : -1;
    int ecrit = getenv("TEMOIN_ECRIT") != 0;
    char t[32] = "0";
    int f = open(CHEZ "Documents/suivi.txt", O_RDONLY);
    if (f >= 0) { ssize_t n = read(f, t, sizeof t - 1); t[n > 0 ? n : 0] = 0; close(f); }
    int suivi = atoi(t);
    fprintf(stderr, "TEMOIN_PLACE_SUIVI %d\n", suivi);
    for (unsigned tour = 1;; tour++) {
        if (ecrit && tour % 3 == 0) {
            sprintf(t, "%d", ++suivi);
            if (!ecris(CHEZ "Documents/suivi.txt", t, strlen(t))) fprintf(stderr, "TEMOIN_PLACE_REFUS\n");
            if (!contient(CHEZ "Documents/suivi.txt", t)) fprintf(stderr, "TEMOIN_PLACE_PERDU\n");
        }
        fprintf(stderr, "TEMOIN_PLACE relus=%d/%d liens=%d tient=%d suivi=%d\n", relus(), PETITS + 6,
                lien(CHEZ "Documents") + lien(CHEZ "Images") + lien(CHEZ "Téléchargements"), tient >= 0, suivi);
        sleep(1);
    }
}
