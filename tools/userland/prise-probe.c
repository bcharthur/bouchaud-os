/* Sockets locales nommees : `bind` cree un fichier, `connect` le retrouve par
 * n'importe quel chemin. C'est ainsi que Wine joint son serveur.
 * Meme verdict attendu sous Linux. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static int fautes;
#define VERIFIE(c, quoi) do { if (!(c)) { printf("PRISE_PROBE_FAUX %s errno=%d\n", quoi, errno); fautes++; } } while (0)

static int joint(const char *chemin, int serveur) {
    struct sockaddr_un a = { .sun_family = AF_UNIX };
    strncpy(a.sun_path, chemin, sizeof a.sun_path - 1);
    int s = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    int r = serveur ? bind(s, (void *)&a, sizeof a) : connect(s, (void *)&a, sizeof a);
    if (!r && serveur) r = listen(s, 5);
    if (r) { int e = errno; close(s); errno = e; return -1; }
    return s;
}
/* Le client `c` parle-t-il bien a l'ecouteur `s` ? */
static int relie(int s, int c) {
    char o = 0;
    int a = accept(s, 0, 0);
    int ok = a >= 0 && write(a, "x", 1) == 1 && read(c, &o, 1) == 1 && o == 'x';
    if (a >= 0) close(a);
    close(c);
    return ok;
}

int main(void) {
    struct stat st;
    mkdir("/tmp/prise", 0700);
    unlink("/tmp/prise/socket"); unlink("/tmp/prise/autre"); unlink("/tmp/prise-lien");
    if (chdir("/tmp/prise")) return 1;
    int s = joint("socket", 1), c;
    VERIFIE(s >= 0, "bind-relatif");
    VERIFIE(!lstat("socket", &st) && S_ISSOCK(st.st_mode), "fichier-socket");
    VERIFIE(!chmod("socket", 0600) && !stat("/tmp/prise/socket", &st) && S_ISSOCK(st.st_mode) && (st.st_mode & 0777) == 0600, "droits");
    VERIFIE(open("socket", O_RDONLY) < 0 && errno == ENXIO, "ouverture-refusee");
    c = joint("socket", 0); VERIFIE(c >= 0 && relie(s, c), "relatif");
    fflush(stdout);
    if (!fork()) { /* un autre processus, un autre dossier */
        if (chdir("/")) _exit(1);
        int d = joint("/tmp/prise/socket", 0); char o;
        _exit(d < 0 || read(d, &o, 1) != 1 || o != 'y');
    }
    int a = accept(s, 0, 0), e = 1;
    VERIFIE(a >= 0 && write(a, "y", 1) == 1 && wait(&e) > 0 && !e, "autre-processus");
    close(a);
    VERIFIE(!symlink("/tmp/prise/socket", "/tmp/prise-lien"), "lien");
    c = joint("/tmp/prise-lien", 0); VERIFIE(c >= 0 && relie(s, c), "par-un-lien");
    VERIFIE(joint("socket", 1) < 0 && errno == EADDRINUSE, "deja-prise");
    VERIFIE(!rename("socket", "autre"), "renommage");
    c = joint("autre", 0); VERIFIE(c >= 0 && relie(s, c), "apres-renommage");
    VERIFIE(joint("socket", 0) < 0 && errno == ENOENT, "ancien-nom");
    VERIFIE(!unlink("autre") && joint("autre", 0) < 0 && errno == ENOENT, "supprimee");
    int n = joint("autre", 1); /* le premier ecoute encore, sans nom */
    c = joint("autre", 0); VERIFIE(n >= 0 && c >= 0 && relie(n, c), "nouvelle-au-meme-nom");
    close(n);
    VERIFIE(joint("autre", 0) < 0 && errno == ECONNREFUSED, "plus-personne");
    VERIFIE(joint("/tmp/absent/socket", 1) < 0 && errno == ENOENT, "dossier-absent");
    unlink("autre"); close(s);
    /* Les noms abstraits n'ont pas de fichier. */
    struct sockaddr_un x = { .sun_family = AF_UNIX }; memcpy(x.sun_path, "\0prise", 6);
    socklen_t lx = offsetof(struct sockaddr_un, sun_path) + 6;
    s = socket(AF_UNIX, SOCK_STREAM, 0); c = socket(AF_UNIX, SOCK_STREAM, 0);
    VERIFIE(!bind(s, (void *)&x, lx) && !listen(s, 1) && !connect(c, (void *)&x, lx) && relie(s, c), "abstrait");
    unlink("/tmp/prise-lien");
    printf(fautes ? "PRISE_PROBE_ECHEC fautes=%d\n" : "PRISE_PROBE_OK\n", fautes);
    return fautes != 0;
}
