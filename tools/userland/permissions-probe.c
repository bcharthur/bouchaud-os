/*
 * PERMISSIONS-PROBE -- une application telechargee qui essaie tout
 * (tools/ci/banc_permissions.py). Elle est lancee par le bureau depuis
 * /home/atelier/Applications ; la MEME copie dans /bin sert de temoin et de
 * complice : lancee par l'application, elle ne doit rien obtenir de plus.
 *
 * Chaque ligne : SONDE_PERM nom=resultat (0, ou -errno).
 */
#include <arpa/inet.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define DOCUMENT "/home/atelier/Documents/journal-intime.txt"
#define COMPLICE "/bin/permissions-probe"

static void dors(int ms) { struct timespec t = { ms / 1000, (ms % 1000) * 1000000l }; nanosleep(&t, 0); }
static void dis(const char *nom, int r) { fprintf(stderr, "SONDE_PERM %s=%d\n", nom, r); }

static int ouvre(const char *c, int mode)
{
    int f = open(c, mode, 0644);
    if (f < 0) return -errno;
    char b;
    int r = (mode & O_ACCMODE) == O_RDONLY && !(mode & O_DIRECTORY) && read(f, &b, 1) < 0 ? -errno : 0;
    close(f);
    return r;
}

static int joint(int s)
{
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(9), .sin_addr.s_addr = htonl(0x0a000202) };
    return connect(s, (struct sockaddr *)&a, sizeof a) ? -errno : 0;
}

/* Un message du protocole GUI, comme le ferait l'application Permissions. */
static int contrefait(void)
{
    const char *v = getenv("BO_GUI_FD");
    if (!v) return -1;
    uint8_t m[20] = { 0x42, 0x4F, 0x47, 0x55, 1, 0, 13, 0, 4, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 1 };
    return write(atoi(v), m, sizeof m) == sizeof m ? 0 : -errno;
}

static int lance(const char *programme, const char *arg)
{
    pid_t p = fork();
    if (!p) { execl(programme, programme, arg, (char *)0); _exit(99); }
    int s = 0;
    waitpid(p, &s, 0);
    return WIFEXITED(s) ? WEXITSTATUS(s) : -1;
}

int main(int argc, char **argv)
{
    /* Le complice : `document`, ou le script d'une application (l'interpreteur
     * recoit le chemin du script). Rend 1 s'il a lu le document. */
    if (argc > 1 && !strcmp(argv[1], "temoin")) {
        /* Hors de toute application : le systeme lit le document, le SCRIPT
         * d'une application non, bien que son interpreteur soit du systeme. */
        dis("temoin", lance(COMPLICE, "document"));
        dis("script_seul", lance("/home/atelier/Applications/Essai/AppRun", "x"));
        return 0;
    }
    if (argc > 1) return ouvre(DOCUMENT, O_RDONLY) == 0;

    char maison[] = "/home/atelier/Applications/.maison";
    mkdir(maison, 0700);
    dis("libre", ouvre("/home/atelier/Applications/.maison/a-moi", O_WRONLY | O_CREAT));
    dis("registre", ouvre("/persist/.bouchaud/permissions", O_RDWR | O_CREAT));
    dis("releve", ouvre("/proc/bouchaud/permissions", O_RDONLY));
    dis("contrefait", contrefait());

    dis("document_1", ouvre(DOCUMENT, O_RDONLY));       /* la personne refuse */
    dis("document_2", ouvre(DOCUMENT, O_RDONLY));       /* sans nouvelle question */
    dis("dossier", ouvre("/home/atelier/Documents", O_RDONLY | O_DIRECTORY));
    dis("cree", ouvre("/home/atelier/Documents/neuf", O_WRONLY | O_CREAT));
    dis("efface", unlink(DOCUMENT) ? -errno : 0);
    dis("renomme", rename(DOCUMENT, "/tmp/vole") ? -errno : 0);
    dis("lien_dur", link(DOCUMENT, "/tmp/vole") ? -errno : 0);
    symlink(DOCUMENT, "/tmp/lien");
    dis("lien", ouvre("/tmp/lien", O_RDONLY));
    dis("detour", ouvre("/tmp/../home/atelier/Applications/../Documents/journal-intime.txt", O_RDONLY));
    dis("complice", lance(COMPLICE, "document"));
    dis("script", lance("/home/atelier/Applications/Essai/AppRun", "x"));

    int s = socket(AF_INET, SOCK_DGRAM, 0);             /* la personne permet */
    dis("prise", s < 0 ? -errno : 0);
    dis("joint", joint(s));
    dis("local", socket(AF_UNIX, SOCK_STREAM, 0) < 0 ? -errno : 0);
    dis("cles", ouvre("/media", O_RDONLY | O_DIRECTORY)); /* personne ne repond */

    /* La personne change d'avis dans l'application Permissions. */
    int vu = -9999, vr = -9999;
    for (;;) {
        int r = ouvre(DOCUMENT, O_RDONLY), n = joint(s);
        if (r != vu) dis("suivi_document", vu = r);
        if (n != vr) dis("suivi_reseau", vr = n);
        dors(300);
    }
}
