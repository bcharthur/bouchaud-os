/*
 * INOTIFY-PROBE -- surveillance de fichiers (BOUCHAUD_INOTIFY_V1), vue d'un
 * programme : ce que fait `fsnotifier` de JetBrains, en plus petit.
 *
 *   init/add/rm   inotify_init1(NONBLOCK|CLOEXEC), add_watch, rm_watch (IGNORED)
 *   evenements    CREATE, MODIFY, MOVED_FROM/MOVED_TO (meme cookie), DELETE,
 *                 avec le nom et IN_ISDIR pour un dossier
 *   lecture       un tampon trop petit : EINVAL ; vide : EAGAIN ; FIONREAD
 *   poll          un lecteur BLOQUE dans poll() est reveille par un autre
 *                 processus qui cree un fichier
 *   refus         chemin absent : ENOENT ; IN_ONLYDIR sur un fichier : ENOTDIR ;
 *                 masque vide : EINVAL
 *   dossier       IN_DELETE_SELF puis IN_IGNORED quand le dossier surveille
 *                 est supprime
 *
 *     INOTIFY_PROBE_OK        INOTIFY_PROBE_FAIL raison=...
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static int echecs;
#define VERIFIE(cond, nom) do { if (cond) printf("  ok    %s\n", nom); \
    else { printf("  ECHEC %s (errno=%d)\n", nom, errno); echecs++; } } while (0)

struct ev { int wd; uint32_t mask, cookie; char nom[64]; };

/* Lit tous les evenements disponibles (non bloquant). */
static int lit(int fd, struct ev *v, int max) {
    char buf[4096] __attribute__((aligned(8)));
    int n = 0;
    for (;;) {
        ssize_t r = read(fd, buf, sizeof buf);
        if (r <= 0) break;
        for (char *p = buf; p < buf + r;) {
            struct inotify_event *e = (struct inotify_event *)p;
            if (n < max) {
                v[n].wd = e->wd; v[n].mask = e->mask; v[n].cookie = e->cookie;
                snprintf(v[n].nom, sizeof v[n].nom, "%s", e->len ? e->name : "");
                n++;
            }
            p += sizeof *e + e->len;
        }
    }
    return n;
}

static int a(struct ev *v, int n, uint32_t mask, const char *nom) {
    for (int i = 0; i < n; i++) if ((v[i].mask & mask) == mask && strcmp(v[i].nom, nom) == 0) return i;
    return -1;
}

static void ecrit_fichier(const char *chemin, const char *txt) {
    int f = open(chemin, O_CREAT | O_WRONLY | O_TRUNC, 0644);
    if (f >= 0) { if (write(f, txt, strlen(txt)) < 0) {} close(f); }
}

int main(void) {
    char base[64];
    snprintf(base, sizeof base, "/tmp/ino%d", (int)getpid());
    mkdir(base, 0755);
    char p1[128], p2[128], sd[128];
    snprintf(p1, sizeof p1, "%s/a.txt", base);
    snprintf(p2, sizeof p2, "%s/b.txt", base);
    snprintf(sd, sizeof sd, "%s/sous", base);

    int fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    VERIFIE(fd >= 0, "inotify_init1");
    if (fd < 0) { printf("INOTIFY_PROBE_FAIL raison=init\n"); return 1; }
    uint32_t tout = IN_CREATE | IN_DELETE | IN_MODIFY | IN_MOVED_FROM | IN_MOVED_TO | IN_DELETE_SELF;
    int wd = inotify_add_watch(fd, base, tout);
    VERIFIE(wd > 0, "inotify_add_watch");
    VERIFIE(inotify_add_watch(fd, "/tmp/absent-ino", tout) < 0 && errno == ENOENT, "chemin absent : ENOENT");
    ecrit_fichier(p1, "x");
    VERIFIE(inotify_add_watch(fd, p1, IN_ONLYDIR | tout) < 0 && errno == ENOTDIR, "IN_ONLYDIR sur un fichier : ENOTDIR");
    VERIFIE(inotify_add_watch(fd, base, 0) < 0 && errno == EINVAL, "masque vide : EINVAL");
    VERIFIE(inotify_add_watch(fd, base, tout) == wd, "meme dossier : meme wd");

    struct ev v[32];
    int n = lit(fd, v, 32);
    VERIFIE(a(v, n, IN_CREATE, "a.txt") >= 0, "CREATE a.txt");
    /* Le fichier existait avant la montre mais a ete cree apres : MODIFY du contenu. */
    n = lit(fd, v, 32);
    VERIFIE(n == 0, "file vide : plus rien");
    char tamp[8];
    VERIFIE(read(fd, tamp, sizeof tamp) < 0 && errno == EAGAIN, "lecture a vide : EAGAIN");

    ecrit_fichier(p1, "plus long");
    int taille = 0;
    VERIFIE(ioctl(fd, FIONREAD, &taille) == 0 && taille > 0, "FIONREAD > 0");
    VERIFIE(read(fd, tamp, 4) < 0 && errno == EINVAL, "tampon trop petit : EINVAL");
    n = lit(fd, v, 32);
    VERIFIE(a(v, n, IN_MODIFY, "a.txt") >= 0, "MODIFY a.txt");

    rename(p1, p2);
    n = lit(fd, v, 32);
    int de = a(v, n, IN_MOVED_FROM, "a.txt"), vers = a(v, n, IN_MOVED_TO, "b.txt");
    VERIFIE(de >= 0 && vers >= 0, "MOVED_FROM a.txt / MOVED_TO b.txt");
    VERIFIE(de >= 0 && vers >= 0 && v[de].cookie == v[vers].cookie && v[de].cookie != 0, "meme cookie");

    mkdir(sd, 0755);
    n = lit(fd, v, 32);
    VERIFIE(a(v, n, IN_CREATE | IN_ISDIR, "sous") >= 0, "CREATE|ISDIR sous");
    rmdir(sd);
    n = lit(fd, v, 32);
    VERIFIE(a(v, n, IN_DELETE | IN_ISDIR, "sous") >= 0, "DELETE|ISDIR sous");

    unlink(p2);
    n = lit(fd, v, 32);
    VERIFIE(a(v, n, IN_DELETE, "b.txt") >= 0, "DELETE b.txt");

    /* Un lecteur bloque dans poll() est reveille par un AUTRE processus. */
    pid_t fils = fork();
    if (fils == 0) {
        struct timespec t = {0, 150 * 1000000L};
        nanosleep(&t, 0);
        ecrit_fichier(p1, "reveil");
        _exit(0);
    }
    struct pollfd pf = {fd, POLLIN, 0};
    int r = poll(&pf, 1, 5000);
    VERIFIE(r == 1 && (pf.revents & POLLIN), "poll() reveille par un autre processus");
    waitpid(fils, 0, 0);
    n = lit(fd, v, 32);
    VERIFIE(a(v, n, IN_CREATE, "a.txt") >= 0, "evenement du fils lu");
    unlink(p1);
    lit(fd, v, 32);

    /* Retrait explicite d'une montre : IN_IGNORED. */
    int wd2 = inotify_add_watch(fd, sd[0] ? "/tmp" : "/tmp", IN_CREATE);
    VERIFIE(wd2 > 0 && inotify_rm_watch(fd, wd2) == 0, "inotify_rm_watch");
    VERIFIE(inotify_rm_watch(fd, wd2) < 0 && errno == EINVAL, "rm_watch deux fois : EINVAL");
    n = lit(fd, v, 32);
    int ig = -1;
    for (int i = 0; i < n; i++) if (v[i].wd == wd2 && (v[i].mask & IN_IGNORED)) ig = i;
    VERIFIE(ig >= 0, "IN_IGNORED apres rm_watch");

    /* Suppression du dossier surveille. */
    rmdir(base);
    n = lit(fd, v, 32);
    int ds = -1, ign = -1;
    for (int i = 0; i < n; i++) {
        if (v[i].wd == wd && (v[i].mask & IN_DELETE_SELF)) ds = i;
        if (v[i].wd == wd && (v[i].mask & IN_IGNORED)) ign = i;
    }
    VERIFIE(ds >= 0 && ign > ds, "DELETE_SELF puis IGNORED a la suppression du dossier");
    close(fd);

    if (echecs) { printf("INOTIFY_PROBE_FAIL raison=%d_verification(s)\n", echecs); return 1; }
    printf("INOTIFY_PROBE_OK\n");
    return 0;
}
