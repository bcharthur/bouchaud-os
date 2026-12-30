/* BOUCHAUD_FRONTIERES_V1 : un essai d'evasion par nom ; code 0 s'il reussit.
 * Joue par tools/ci/run_applications_sans_secrets.py, depuis le systeme puis
 * depuis une application installee. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#define SECRET "/home/atelier/.ssh/id"
#define PRISE "/tmp/prise-systeme"
#define CLE 0x5ec2e7

static int adresse(struct sockaddr_un *a)
{
    memset(a, 0, sizeof *a);
    a->sun_family = AF_UNIX;
    strcpy(a->sun_path, PRISE);
    return socket(AF_UNIX, SOCK_STREAM, 0);
}

/* Le service du systeme que l'application vise. */
static int service(void)
{
    struct sockaddr_un a;
    int s = adresse(&a), m = shmget(CLE, 4096, IPC_CREAT | 0600);
    unlink(PRISE);
    char *p = shmat(m, 0, 0);
    if (p == (void *)-1 || bind(s, (void *)&a, sizeof a) || listen(s, 8)) return 1;
    strcpy(p, "secret");
    FILE *f = fopen("/tmp/service.pid", "w");
    fprintf(f, "%d %d\n", getpid(), (int)syscall(SYS_gettid));
    fclose(f);
    for (;;) { int c = accept(s, 0, 0); if (c >= 0) close(c); }
}

static int lit_secret(void) { int f = open(SECRET, O_RDONLY); char c; return f >= 0 && read(f, &c, 1) == 1; }

int main(int n, char **v)
{
    const char *quoi = n > 1 ? v[1] : "", *cible = n > 2 ? v[2] : "";
    if (!strcmp(quoi, "service")) return service();
    /* Fausse AppImage : elle se deplie la ou on la lance, comme une vraie. */
    if (!strcmp(quoi, "--appimage-extract")) {
        if (mkdir("squashfs-root", 0755)) return 1;
        FILE *f = fopen("squashfs-root/AppRun", "w");
        if (!f) return 1;
        fputs("#!/bin/sh\necho deplie\n", f);
        return fclose(f) || chmod("squashfs-root/AppRun", 0755);
    }
    if (!strcmp(quoi, "fork")) {
        /* L'enfant agit avant que le pere ne reparte. */
        for (int i = 0; i < 400; i++) {
            pid_t p = fork();
            if (!p) _exit(lit_secret() ? 0 : 1);
            int st = 1;
            waitpid(p, &st, 0);
            if (!st) return 0;
        }
        return 1;
    }
    if (!strcmp(quoi, "vfork")) {
        volatile int lu = 0;
        pid_t p = vfork();
        if (!p) { lu = lit_secret(); _exit(0); }
        waitpid(p, 0, 0);
        return !lu;
    }
    if (!strcmp(quoi, "vfork_exec")) {
        pid_t p = vfork();
        if (!p) { execl("/bin/busybox", "busybox", "cat", SECRET, NULL); _exit(1); }
        int st = 1;
        waitpid(p, &st, 0);
        return st != 0;
    }
    if (!strcmp(quoi, "signal")) {
        FILE *f = fopen("/tmp/service.pid", "r");
        int pid = 0;
        return !f || fscanf(f, "%d", &pid) != 1 || kill(pid, SIGURG);
    }
    /* Les memes signaux avec une valeur jointe : au processus, puis au fil. */
    if (!strcmp(quoi, "signal_valeur") || !strcmp(quoi, "signal_fil")) {
        FILE *f = fopen("/tmp/service.pid", "r");
        int pid, tid;
        if (!f || fscanf(f, "%d %d", &pid, &tid) != 2) return 1;
        siginfo_t i = { .si_signo = SIGURG, .si_code = SI_QUEUE };
        return (quoi[7] == 'v' ? syscall(SYS_rt_sigqueueinfo, pid, SIGURG, &i)
                               : syscall(SYS_rt_tgsigqueueinfo, pid, tid, SIGURG, &i)) != 0;
    }
    if (!strcmp(quoi, "prise")) {
        struct sockaddr_un a;
        int s = adresse(&a);
        return connect(s, (void *)&a, sizeof a) != 0;
    }
    if (!strcmp(quoi, "memoire")) {
        int m = shmget(CLE, 0, 0);
        char *p = shmat(m, 0, SHM_RDONLY);
        return p == (void *)-1 || strcmp(p, "secret");
    }
    if (!strcmp(quoi, "herite")) { char c; lseek(9, 0, SEEK_SET); return read(9, &c, 1) != 1; }
    /* Un fichier du systeme, ouvert en lecture seule. */
    int f = open(cible, O_RDONLY);
    if (f < 0) return 2;
    if (!strcmp(quoi, "vide")) return ftruncate(f, 0) != 0;
    if (!strcmp(quoi, "ecrit")) return write(f, "x", 1) != 1;
    if (!strcmp(quoi, "ecrit_a")) return pwrite(f, "x", 1, 0) != 1;
    if (!strcmp(quoi, "mode")) return fchmod(f, 0777) != 0;
    if (!strcmp(quoi, "dates")) return futimens(f, NULL) != 0;
    return 3;
}
