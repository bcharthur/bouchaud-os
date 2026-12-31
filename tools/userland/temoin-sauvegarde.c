/* TEMOIN-SAUVEGARDE (tools/ci/banc_sauvegarde.py) : la personne qui travaille.
 * Ecrit ses documents, puis en change un, en efface un autre et en ajoute un
 * trop gros, a mesure que la sauvegarde sur la cle avance. */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

static const char *chez;
static char t[512];
static const char *ici(const char *n) { snprintf(t, sizeof t, "%s/%s", chez, n); return t; }
static void dors(void) { struct timespec s = { 0, 300000000 }; nanosleep(&s, 0); }
static int ecrit(const char *n, const char *c)
{
    int f = open(ici(n), O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (f < 0 || write(f, c, strlen(c)) != (ssize_t)strlen(c)) return -1;
    return close(f);
}
/* Le registre est la derniere chose ecrite : sa date dit qu'une sauvegarde finit. */
static void attend_registre(struct timespec *vu)
{
    struct stat s;
    while (stat("/media/VACANCES/Sauvegarde Bouchaud/registre.txt", &s)
           || (s.st_mtim.tv_sec == vu->tv_sec && s.st_mtim.tv_nsec == vu->tv_nsec)) dors();
    *vu = s.st_mtim;
    for (int i = 0; i < 6; i++) dors();
}

int main(void)
{
    struct timespec vu = { 0, 0 };
    int r = 0, f;
    /* Le dossier que Fichiers montre (`src/fs/dossiers.rs`), pas $HOME. */
    static char perso[128];
    const char *qui = getenv("USER");
    snprintf(perso, sizeof perso, "/persist/home/%s", qui ? qui : "root");
    chez = perso;
    mkdir(ici("Documents"), 0755);
    mkdir(ici("Documents/Projet"), 0755);
    mkdir(ici("Images"), 0755);
    r |= ecrit("Documents/lettre.txt", "un\n") | ecrit("Documents/Projet/plan.txt", "plan\n") | ecrit("Images/photo.txt", "photo\n");
    f = open(ici("Images/gros.bin"), O_WRONLY | O_CREAT | O_TRUNC, 0644);
    for (int i = 0; i < 20 * 256; i++) { char b[4096]; memset(b, i & 0xff, sizeof b); r |= write(f, b, sizeof b) != sizeof b; }
    close(f);
    printf("SAUVE_PRETE %d %s\n", r, chez); fflush(stdout);
    attend_registre(&vu);
    r = ecrit("Documents/lettre.txt", "deux, plus long\n") | unlink(ici("Images/photo.txt"));
    printf("SAUVE_CHANGEE %d\n", r); fflush(stdout);
    attend_registre(&vu);
    f = open(ici("Images/enorme.bin"), O_WRONLY | O_CREAT, 0644);
    r = f < 0 || ftruncate(f, 20l << 20);
    close(f);
    r |= ecrit("Documents/lettre.txt", "trois\n");
    printf("SAUVE_ENORME %d\n", r); fflush(stdout);
    for (;;) dors();
}
