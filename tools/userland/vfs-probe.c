/*
 * VFS-PROBE -- BOUCHAUD_VFS_MONTAGES_V1.
 *
 *   montages   /proc/mounts liste les montages /dev et /proc
 *   vivant     /proc/meminfo suit la memoire : MemFree baisse d'au moins
 *              24 Mio apres avoir touche 32 Mio (l'instantane de demarrage,
 *              lui, ne bougeait pas)
 *   uptime     /proc/uptime avance
 *   status     /proc/self/status porte le pid de l'appelant
 *   identite   /proc/<pid>/cmdline, exe et cwd nomment ce qu'il execute et ou
 *   devfs      /dev/null s'ouvre et avale, /dev/zero rend des zeros
 *   union      /proc/cpuinfo (instantane RAMFS) reste lisible sous le montage
 *   inconnu    /proc/nexiste-pas : ENOENT
 *
 * BOUCHAUD_VFS_DOSSIERS_MONTES_V1 (getdents sur les montages) :
 *   liste_proc  readdir(/proc) montre l'appelant, un fils vivant, `self`,
 *               et garde cpuinfo (union avec l'instantane RAMFS)
 *   dossier_pid /proc/<fils> est un repertoire (stat S_ISDIR, opendir) qui
 *               contient `status` ; apres wait(), il a DISPARU (ENOENT, et
 *               absent de readdir)
 *   liste_dev   readdir(/dev) contient null, readdir(/dev/input) event0
 *
 * BOUCHAUD_JOURNAL_RING3_V1 (la trace du noyau exige DEBUG) :
 *   trace_noyau root lit /proc/bouchaud/journal ; un fils devenu uid 1000
 *               (profil User, sans DEBUG) recoit EACCES, mais lit toujours
 *               /proc/bouchaud/memoire (le refus est cible)
 *
 * BOUCHAUD_DESCRIPTEUR_PAR_CHEMIN_V1, BOUCHAUD_STAT_DIRFD_V1 :
 *   descripteurs  /dev/fd/N d'un tube se lit et se `stat` en FIFO ; statx
 *                 d'un tube aussi ; /proc/<pid>/ (barre finale) existe ;
 *                 fstatat et faccessat suivent dirfd, pas le repertoire
 *                 courant ; listxattr rend ENOTSUP, pas ENOSYS
 *
 * Liens symboliques (`fs/liens.rs`) :
 *   liens  suivis a l'ouverture, au milieu d'un chemin, a l'execution ; vus par
 *          lstat, readlink et readdir ; `..` part de la cible ; boucle ELOOP ;
 *          O_NOFOLLOW, O_EXCL ; unlink et rename portent sur le lien ; un lien
 *          vers la trace du noyau ne contourne pas son refus
 *
 *     VFS_PROBE_OK              VFS_PROBE_FAIL raison=...
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <dirent.h>
#include <signal.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

static char tampon[16384];

static int echec(const char *r, long v) { printf("VFS_PROBE_FAIL raison=%s valeur=%ld\n", r, v); return 1; }

static long lit(const char *chemin)
{
    int fd = open(chemin, O_RDONLY);
    if (fd < 0) return -errno;
    long n = 0, r;
    while (n < (long)sizeof tampon - 1 && (r = read(fd, tampon + n, sizeof tampon - 1 - n)) > 0) n += r;
    close(fd);
    tampon[n] = 0;
    return n;
}

static long champ_kb(const char *nom)
{
    if (lit("/proc/meminfo") <= 0) return -1;
    char *p = strstr(tampon, nom);
    return p ? atol(p + strlen(nom)) : -1;
}

/* 1 si readdir(chemin) contient `nom`, 0 sinon, -errno si opendir echoue. */
static int contient(const char *chemin, const char *nom, int *entrees)
{
    DIR *d = opendir(chemin);
    if (!d) return -errno;
    int trouve = 0, n = 0;
    struct dirent *e;
    while ((e = readdir(d))) {
        n++;
        if (!strcmp(e->d_name, nom)) trouve++;
    }
    closedir(d);
    if (entrees) *entrees = n;
    return trouve;
}

static int dossiers_montes(void)
{
    char moi[16], chemin[64];
    snprintf(moi, sizeof moi, "%d", (int)getpid());
    int tube[2];
    if (pipe(tube) != 0) return echec("pipe", errno);
    pid_t fils = fork();
    if (fils < 0) return echec("fork", errno);
    if (fils == 0) { char c; close(tube[1]); if (read(tube[0], &c, 1) < 0) _exit(1); _exit(0); }
    close(tube[0]);
    char sien[16];
    snprintf(sien, sizeof sien, "%d", (int)fils);

    int n = 0;
    int a = contient("/proc", moi, &n), b = contient("/proc", sien, NULL);
    int c = contient("/proc", "self", NULL), d = contient("/proc", "cpuinfo", NULL);
    int m = contient("/proc", "meminfo", NULL);
    printf("VFS_PROBE_LISTE_PROC entrees=%d moi=%d fils=%d self=%d cpuinfo=%d meminfo=%d\n", n, a, b, c, d, m);
    if (a != 1 || b != 1 || c != 1 || d != 1 || m != 1) return echec("liste_proc", n);
    printf("VFS_PROBE_ETAPE liste_proc=ok\n");

    snprintf(chemin, sizeof chemin, "/proc/%d", (int)fils);
    struct stat st;
    if (stat(chemin, &st) != 0 || !S_ISDIR(st.st_mode)) return echec("pid_pas_dossier", errno);
    if (contient(chemin, "status", NULL) != 1) return echec("pid_sans_status", 0);
    snprintf(chemin, sizeof chemin, "/proc/%d/status", (int)fils);
    if (lit(chemin) <= 0) return echec("pid_status", 0);
    char attendu[32];
    snprintf(attendu, sizeof attendu, "Pid:\t%d\n", (int)fils);
    if (!strstr(tampon, attendu)) return echec("pid_status_pid", fils);

    if (write(tube[1], "x", 1) != 1) return echec("tube", errno);
    close(tube[1]);
    int etat;
    if (waitpid(fils, &etat, 0) != fils) return echec("waitpid", errno);
    snprintf(chemin, sizeof chemin, "/proc/%d", (int)fils);
    errno = 0;
    if (stat(chemin, &st) == 0 || errno != ENOENT) return echec("pid_survit", errno);
    if (contient("/proc", sien, NULL) != 0) return echec("pid_liste_apres_wait", 0);
    printf("VFS_PROBE_ETAPE dossier_pid=ok\n");

    if (contient("/dev", "null", &n) != 1) return echec("liste_dev", n);
    if (contient("/dev/input", "event0", NULL) != 1) return echec("liste_dev_input", 0);
    printf("VFS_PROBE_ETAPE liste_dev=ok\n");
    return 0;
}

/* BOUCHAUD_TRAVERSEE_V1 : un fichier lisible a tous, dans un dossier ferme.
 * Un bit par refus. */
static int refuse_dans_un_dossier_ferme(void)
{
    struct stat s;
    int refus = 0;
    refus |= (open("/tmp/ferme/dit", O_RDONLY) < 0 && errno == EACCES) << 0;
    refus |= (open("/tmp/ferme/dit", O_WRONLY) < 0 && errno == EACCES) << 1;
    refus |= (stat("/tmp/ferme/dit", &s) < 0 && errno == EACCES) << 2;
    refus |= (unlink("/tmp/ferme/ouvert/dit") < 0 && errno == EACCES) << 3;
    refus |= (rename("/tmp/ferme/ouvert/dit", "/tmp/pris") < 0 && errno == EACCES) << 4;
    refus |= (open("/tmp/lien-ferme", O_RDONLY) < 0 && errno == EACCES) << 5;
    refus |= (!opendir("/tmp/ferme")) << 6;
    return refus;
}

static int traversee(void)
{
    if (mkdir("/tmp/ferme", 0700) || mkdir("/tmp/ferme/ouvert", 0777) || chmod("/tmp/ferme/ouvert", 0777)) return echec("ferme", errno);
    for (int i = 0; i < 2; i++) {
        int fd = open(i ? "/tmp/ferme/ouvert/dit" : "/tmp/ferme/dit", O_CREAT | O_WRONLY, 0666);
        if (fd < 0 || write(fd, "prive\n", 6) != 6 || fchmod(fd, 0666)) return echec("ferme_fichier", errno);
        close(fd);
    }
    if (symlink("/tmp/ferme/dit", "/tmp/lien-ferme")) return echec("ferme_lien", errno);
    int etat = 0;
    pid_t fils = fork();
    if (!fils) _exit(setgid(1000) || setuid(1000) ? 100 : refuse_dans_un_dossier_ferme());
    if (waitpid(fils, &etat, 0) != fils || !WIFEXITED(etat) || WEXITSTATUS(etat) != 0x7f) return echec("traversee", WEXITSTATUS(etat));
    /* La commande `cat` du shell, lancee par ce compte. */
    fils = fork();
    if (!fils) {
        int nul = open("/dev/null", O_WRONLY);
        if (setgid(1000) || setuid(1000) || dup2(nul, 1) != 1) _exit(100);
        execl("/bin/outils", "outils", "cat", "/tmp/ferme/dit", (char *)0);
        _exit(101);
    }
    if (waitpid(fils, &etat, 0) != fils || !WIFEXITED(etat) || WEXITSTATUS(etat) != 1) return echec("traversee_outils", WEXITSTATUS(etat));
    /* Le compte du systeme passe, et un dossier ouvert aussi. */
    if (lit("/tmp/ferme/ouvert/dit") <= 0 || chmod("/tmp/ferme", 0711)) return echec("ferme_root", errno);
    fils = fork();
    if (!fils) _exit(setgid(1000) || setuid(1000) || open("/tmp/ferme/ouvert/dit", O_RDONLY) < 0);
    if (waitpid(fils, &etat, 0) != fils || etat) return echec("traversee_ouverte", etat);
    printf("VFS_PROBE_ETAPE traversee=ok\n");
    return 0;
}

static int trace_noyau(void)
{
    if (lit("/proc/bouchaud/journal") <= 0) return echec("trace_root", errno);
    pid_t fils = fork();
    if (fils < 0) return echec("fork_trace", errno);
    if (fils == 0) {
        if (setuid(1000) != 0) _exit(10);
        int fd = open("/proc/bouchaud/journal", O_RDONLY);
        if (fd >= 0) _exit(11);
        if (errno != EACCES) _exit(12);
        if (lit("/proc/bouchaud/memoire") <= 0) _exit(13);
        _exit(0);
    }
    int etat = 0;
    if (waitpid(fils, &etat, 0) != fils) return echec("waitpid_trace", errno);
    if (!WIFEXITED(etat) || WEXITSTATUS(etat) != 0)
        return echec("trace_utilisateur", WIFEXITED(etat) ? WEXITSTATUS(etat) : -1);
    printf("VFS_PROBE_ETAPE trace_noyau=ok\n");
    return 0;
}

/* Cargo retire les unités de compilation entre deux appels getdents64.
 * Un tampon court impose plusieurs appels même avec la glibc. */
static int nettoyage_cache(void)
{
    char nom[64];
    if (mkdir("/tmp/cache-rust", 0700)) return echec("cache_mkdir", errno);
    for (int i = 0; i < 128; i++) {
        snprintf(nom, sizeof nom, "/tmp/cache-rust/unite-%03d", i);
        int f = open(nom, O_CREAT | O_EXCL | O_WRONLY, 0600);
        if (f < 0 || close(f)) return echec("cache_creat", errno);
    }
    int fd = open("/tmp/cache-rust", O_RDONLY | O_DIRECTORY);
    if (fd < 0) return echec("cache_open", errno);
    struct entree64 {
        unsigned long ino, off;
        unsigned short longueur;
        unsigned char type;
        char nom[];
    };
    _Alignas(struct entree64) char bloc[128];
    int total = 0;
    for (;;) {
        long n = syscall(SYS_getdents64, fd, bloc, sizeof bloc);
        if (n < 0) return echec("cache_getdents", errno);
        if (!n) break;
        for (long pos = 0; pos < n;) {
            if (n - pos < 24) return echec("cache_entree", pos);
            struct entree64 *e = (struct entree64 *)(bloc + pos);
            if (e->longueur < 24 || e->longueur % 8 || pos + e->longueur > n ||
                !memchr(e->nom, 0, e->longueur - 19)) return echec("cache_entree", pos);
            if (e->nom[0] != '.') {
                if (unlinkat(fd, e->nom, 0)) return echec("cache_unlink", errno);
                total++;
            }
            pos += e->longueur;
        }
    }
    close(fd);
    if (total != 128 || unlinkat(AT_FDCWD, "/tmp/cache-rust", AT_REMOVEDIR)) return echec("cache_residus", total);
    printf("VFS_PROBE_ETAPE nettoyage_cache=%d\n", total);
    return 0;
}

static int descripteurs(void)
{
    int tube[2];
    char chemin[64], lu[4] = {0};
    struct stat s;
    if (pipe(tube) || write(tube[1], "abc", 3) != 3) return echec("tube", errno);
    snprintf(chemin, sizeof chemin, "/dev/fd/%d", tube[0]);
    if (stat(chemin, &s) || !S_ISFIFO(s.st_mode)) return echec("stat_dev_fd", errno);
    int fd = open(chemin, O_RDONLY);
    if (fd < 0 || read(fd, lu, 3) != 3 || strcmp(lu, "abc")) return echec("lit_dev_fd", errno);
    close(fd);
    unsigned char sx[256] = {0};
    if (syscall(SYS_statx, tube[0], "", 0x1000, 0x7ff, sx)) return echec("statx_tube", errno);
    if (!S_ISFIFO(sx[28] | sx[29] << 8)) return echec("statx_tube_mode", 0);
    if (syscall(SYS_statx, AT_FDCWD, "/proc/self/status", 0, 0x7ff, sx)) return echec("statx_proc", errno);
    if (!S_ISREG(sx[28] | sx[29] << 8)) return echec("statx_proc_mode", 0);
    if (syscall(SYS_statx, AT_FDCWD, "/proc/self/inexistant-bouchaud", 0, 0x7ff, sx) != -1 || errno != ENOENT)
        return echec("statx_absent", errno);
    snprintf(chemin, sizeof chemin, "/tmp/../dev//./fd/%d", tube[0]);
    if (stat(chemin, &s) || !S_ISFIFO(s.st_mode)) return echec("stat_fd_normalise", errno);
    if (faccessat(AT_FDCWD, chemin, F_OK, 0)) return echec("acces_fd_normalise", errno);
    snprintf(chemin, sizeof chemin, "/proc/self/fd/%d", tube[0]);
    if (stat(chemin, &s) || !S_ISFIFO(s.st_mode)) return echec("stat_proc_fd", errno);
    close(tube[0]);
    close(tube[1]);

    snprintf(chemin, sizeof chemin, "/proc/%d/", (int)getpid());
    if (stat(chemin, &s) || !S_ISDIR(s.st_mode)) return echec("barre_finale", errno);

    /* Meme nom sous dirfd et sous le repertoire courant : deux inodes. */
    const char *nom = "sonde-dirfd";
    struct stat ici, la;
    if (mkdir("/tmp/sonde-a", 0700) || mkdir("/tmp/sonde-b", 0700)) return echec("mkdir", errno);
    int a = open("/tmp/sonde-a", O_RDONLY | O_DIRECTORY);
    int b = open("/tmp/sonde-b", O_RDONLY | O_DIRECTORY);
    if (a < 0 || b < 0 || mkdirat(a, nom, 0700) || mkdirat(b, nom, 0700)) return echec("mkdirat", errno);
    if (chdir("/tmp/sonde-a") || stat(nom, &ici)) return echec("stat_ici", errno);
    if (fstatat(b, nom, &la, AT_SYMLINK_NOFOLLOW) || la.st_ino == ici.st_ino) return echec("fstatat_dirfd", errno);
    if (unlinkat(b, nom, AT_REMOVEDIR)) return echec("unlinkat", errno);
    if (!fstatat(b, nom, &la, 0) || errno != ENOENT) return echec("fstatat_absent", errno);
    if (!faccessat(b, nom, F_OK, 0) || errno != ENOENT) return echec("faccessat_dirfd", errno);
    chdir("/");
    unlinkat(a, nom, AT_REMOVEDIR);
    close(a);
    close(b);
    rmdir("/tmp/sonde-a");
    rmdir("/tmp/sonde-b");

    if (syscall(SYS_listxattr, "/", NULL, 0) >= 0 || errno != ENOTSUP) return echec("listxattr", errno);
    printf("VFS_PROBE_ETAPE descripteurs=ok\n");
    return 0;
}

static int liens(void)
{
#define DOIT(nom, c) do { errno = 0; if (!(c)) return echec("lien_" nom, errno); } while (0)
#define REFUS(nom, c, e) do { errno = 0; if ((c) >= 0 || errno != (e)) return echec("lien_" nom, errno); } while (0)
    struct stat s, u;
    char c[256];
    int fd;
    mkdir("/tmp/liens", 0755); mkdir("/tmp/liens/vrai", 0755); mkdir("/tmp/liens/vrai/fond", 0755);
    DOIT("base", (fd = open("/tmp/liens/vrai/f", O_CREAT | O_WRONLY | O_TRUNC, 0640)) >= 0 && write(fd, "bonjour", 7) == 7 && !close(fd));
    DOIT("creation", !symlink("vrai/f", "/tmp/liens/f") && !symlink("/tmp/liens/vrai/fond", "/tmp/liens/fond"));
    REFUS("existe", symlink("x", "/tmp/liens/f"), EEXIST);
    REFUS("vide", symlink("", "/tmp/liens/vide"), ENOENT);
    DOIT("lecture", lit("/tmp/liens/f") == 7 && !strcmp(tampon, "bonjour"));
    DOIT("stat", !stat("/tmp/liens/f", &s) && S_ISREG(s.st_mode) && s.st_size == 7);
    DOIT("lstat", !lstat("/tmp/liens/f", &u) && S_ISLNK(u.st_mode) && u.st_size == 6 && u.st_ino != s.st_ino);
    memset(c, 0, sizeof c);
    DOIT("readlink", readlink("/tmp/liens/f", c, sizeof c) == 6 && !strcmp(c, "vrai/f"));
    REFUS("readlink_fichier", readlink("/tmp/liens/vrai/f", c, sizeof c), EINVAL);
    REFUS("readlink_absent", readlink("/tmp/liens/rien", c, sizeof c), ENOENT);
    DOIT("milieu", lit("/tmp/liens/fond/../f") == 7);
    DOIT("dossier", !chdir("/tmp/liens/fond") && getcwd(c, sizeof c) && !strcmp(c, "/tmp/liens/vrai/fond") && !chdir("/"));
    DOIT("creer_dedans", (fd = open("/tmp/liens/fond/n", O_CREAT | O_EXCL | O_WRONLY, 0600)) >= 0 && !close(fd) && !access("/tmp/liens/vrai/fond/n", F_OK));
    DOIT("cree_cible", !symlink("vrai/neuf", "/tmp/liens/neuf") && (fd = open("/tmp/liens/neuf", O_CREAT | O_WRONLY, 0600)) >= 0 && !close(fd) && !lstat("/tmp/liens/vrai/neuf", &s) && S_ISREG(s.st_mode));
    REFUS("nofollow", open("/tmp/liens/f", O_RDONLY | O_NOFOLLOW), ELOOP);
    REFUS("excl", open("/tmp/liens/f", O_CREAT | O_EXCL | O_WRONLY, 0600), EEXIST);
    DOIT("boucle_creation", !symlink("b", "/tmp/liens/a") && !symlink("a", "/tmp/liens/b"));
    REFUS("boucle", open("/tmp/liens/a", O_RDONLY), ELOOP);
    REFUS("boucle_stat", stat("/tmp/liens/a/x", &s), ELOOP);
    DOIT("casse", !symlink("absent", "/tmp/liens/casse"));
    REFUS("casse_stat", stat("/tmp/liens/casse", &s), ENOENT);
    int d = open("/tmp/liens", O_RDONLY | O_DIRECTORY);
    DOIT("at", d >= 0 && !symlinkat("vrai", d, "v") && readlinkat(d, "v", c, sizeof c) == 4 && !fstatat(d, "v/f", &s, 0) && !fstatat(d, "v", &s, AT_SYMLINK_NOFOLLOW) && S_ISLNK(s.st_mode));
    close(d);
    DOIT("chmod", !chmod("/tmp/liens/f", 0600) && !stat("/tmp/liens/vrai/f", &s) && (s.st_mode & 0777) == 0600);
    DIR *r = opendir("/tmp/liens");
    int vus = 0;
    for (struct dirent *e; r && (e = readdir(r));) vus += e->d_type == DT_LNK;
    if (r) closedir(r);
    DOIT("readdir", vus == 7);
    DOIT("rename", !rename("/tmp/liens/f", "/tmp/liens/g") && !lstat("/tmp/liens/g", &s) && S_ISLNK(s.st_mode) && !access("/tmp/liens/vrai/f", F_OK));
    REFUS("rmdir", rmdir("/tmp/liens/fond"), ENOTDIR);
    DOIT("unlink", !unlink("/tmp/liens/g") && !access("/tmp/liens/vrai/f", F_OK) && !unlink("/tmp/liens/fond") && !access("/tmp/liens/vrai/fond/n", F_OK));
    int st = 0;
    DOIT("programme", !symlink("/proc/self/exe", "/tmp/liens/moi-proc") && readlink("/proc/self/exe", c, sizeof c - 1) > 0);
    memset(c, 0, sizeof c); readlink("/proc/self/exe", c, sizeof c - 1);
    DOIT("programme_lien", !symlink(c, "/tmp/liens/moi"));
    pid_t p = fork();
    if (!p) { execl("/tmp/liens/moi", "moi", "sors-42", (char *)0); _exit(1); }
    DOIT("execution", p > 0 && waitpid(p, &st, 0) == p && WIFEXITED(st) && WEXITSTATUS(st) == 42);
    if (!access("/proc/bouchaud/journal", F_OK)) {
        DOIT("trace_creation", !symlink("/proc/bouchaud/journal", "/tmp/liens/trace"));
        p = fork();
        if (!p) _exit(setgid(1000) || setuid(1000) || open("/tmp/liens/trace", O_RDONLY) >= 0 || errno != EACCES);
        DOIT("trace", p > 0 && waitpid(p, &st, 0) == p && st == 0);
    }
    printf("VFS_PROBE_ETAPE liens=ok\n");
    return 0;
}

int main(int argc, char **argv)
{
    if (argc > 1 && !strcmp(argv[1], "sors-42")) return 42;
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (lit("/proc/mounts") <= 0) return echec("mounts_illisible", 0);
    if (!strstr(tampon, " /dev ") || !strstr(tampon, " /proc "))
        return echec("montages_absents", 0);
    printf("VFS_PROBE_ETAPE montages=ok\n");

    long avant = champ_kb("MemFree:");
    size_t n = 32u << 20;
    volatile char *p = malloc(n);
    for (size_t i = 0; i < n; i += 4096) p[i] = 1;
    long apres = champ_kb("MemFree:");
    printf("VFS_PROBE_MEMFREE avant_kb=%ld apres_kb=%ld\n", avant, apres);
    if (avant <= 0 || apres <= 0 || avant - apres < 24 * 1024)
        return echec("meminfo_fige", avant - apres);
    printf("VFS_PROBE_ETAPE vivant=ok\n");

    if (lit("/proc/uptime") <= 0) return echec("uptime", 0);
    double u0 = atof(tampon);
    usleep(300000);
    lit("/proc/uptime");
    if (atof(tampon) <= u0) return echec("uptime_fige", 0);
    printf("VFS_PROBE_ETAPE uptime=ok\n");

    if (lit("/proc/self/status") <= 0) return echec("status", 0);
    char attendu[32];
    snprintf(attendu, sizeof attendu, "Pid:\t%d\n", (int)getpid());
    if (!strstr(tampon, attendu)) return echec("status_pid", getpid());
    printf("VFS_PROBE_ETAPE status=ok\n");

    int fd = open("/dev/null", O_WRONLY);
    if (fd < 0 || write(fd, "x", 1) != 1) return echec("dev_null", errno);
    close(fd);
    fd = open("/dev/zero", O_RDONLY);
    char z[8] = {1, 1, 1, 1, 1, 1, 1, 1};
    if (fd < 0 || read(fd, z, 8) != 8 || z[0] || z[7]) return echec("dev_zero", errno);
    close(fd);
    printf("VFS_PROBE_ETAPE devfs=ok\n");

    {   /* La JVM et `ps` : un processus nomme par son pid dit ce qu'il execute. */
        char chemin[64], exe[256] = {0}, cwd[256] = {0};
        snprintf(chemin, sizeof chemin, "/proc/%d/cmdline", (int)getpid());
        if (lit(chemin) <= 0 || !strstr(tampon, "vfs-probe")) return echec("cmdline", errno);
        snprintf(chemin, sizeof chemin, "/proc/%d/exe", (int)getpid());
        if (readlink(chemin, exe, sizeof exe - 1) <= 0 || strcmp(exe, "/bin/vfs-probe")) return echec("exe", errno);
        if (chdir("/proc") && chdir("/bin")) return echec("chdir", errno);
        if (readlink("/proc/self/cwd", cwd, sizeof cwd - 1) <= 0 || cwd[0] != '/' || !cwd[1]) return echec("cwd", errno);
        if (readlink("/proc/self/fd-absent", cwd, sizeof cwd) >= 0) return echec("lien_absent", 0);
        chdir("/");
    }
    if (lit("/proc/cpuinfo") <= 0 || !strstr(tampon, "processor")) return echec("union_cpuinfo", 0);
    printf("VFS_PROBE_ETAPE union=ok\n");

    if (open("/proc/nexiste-pas", O_RDONLY) >= 0 || errno != ENOENT) return echec("inconnu", errno);
    printf("VFS_PROBE_ETAPE inconnu=ok\n");
    if (dossiers_montes()) return 1;
    if (descripteurs()) return 1;
    if (nettoyage_cache()) return 1;
    if (liens()) return 1;
    if (trace_noyau()) return 1;
    if (traversee()) return 1;
    printf("VFS_PROBE_OK\n");
    return 0;
}
