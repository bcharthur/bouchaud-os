/*
 * ASSAUT -- un programme quelconque peut-il arreter la machine ?
 * (BOUCHAUD_ASSAUT_APPELS_V1)
 *
 *     assaut PREMIERE_GRAINE MANCHES [APPELS] [ENSEMBLE] [-v]
 *
 * ENSEMBLE manches tournent a la fois (1 d'office) : les courses entre coeurs
 * ne se voient qu'a plusieurs, mais ne se rejouent pas a coup sur.
 *
 * Chaque manche est un processus jetable qui lance des appels systeme au hasard
 * avec de mauvais arguments : adresses du noyau, page coupee en deux, longueurs
 * demesurees, descripteurs de tous les genres. Tout refus est normal ; seuls
 * comptent une panique, une machine muette, ou un processus impossible a tuer.
 * Meme graine, memes appels : `assaut GRAINE 1 400 1 -v` rejoue une manche en
 * ecrivant chaque appel avant de le lancer.
 *
 * Journal : ASSAUT_MANCHE graine= , ASSAUT_INTUABLE graine= , ASSAUT_FIN manches=
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pty.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define NATIF 0x424f0000ul
static uint64_t etat;
static uint64_t hasard(void) { etat ^= etat << 13; etat ^= etat >> 7; etat ^= etat << 17; return etat; }
static uint64_t un(uint64_t n) { return hasard() % n; }

static int descripteurs[64], nd;
static void garde(int fd) { if (fd >= 0 && nd < 64) descripteurs[nd++] = fd; }
static uint8_t *page, *coupee, *lecture;
static long moi;

static void prepare(void)
{
    static const char *const fichiers[] = { "/dev/null", "/dev/zero", "/dev/urandom", "/dev/fb0", "/dev/tty", "/dev/ptmx",
        "/dev/input/event0", "/dev/input/mice", "/dev/dri/card0", "/dev/dri/renderD128", "/dev/dsp", "/dev/snd/controlC0",
        "/dev/snd/pcmC0D0p", "/dev/web", "/proc/self/maps", "/proc/meminfo", "/proc/self/stat", "/sys", "/", "." };
    int p[2];
    mkdir("/tmp", 0777); mkdir("/tmp/assaut", 0777);
    if (chdir("/tmp/assaut") != 0) _exit(3);
    page = mmap(0, 1 << 16, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    coupee = mmap(0, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    lecture = mmap(0, 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (page == MAP_FAILED || coupee == MAP_FAILED || lecture == MAP_FAILED) _exit(3);
    munmap(coupee + 4096, 4096);
    for (int i = 0; i < 1 << 13; i++) ((uint64_t *)page)[i] = un(4) ? un(4096) : hasard();
    garde(open("f", O_RDWR | O_CREAT, 0644));
    if (nd) (void)!write(descripteurs[0], page, 8192);
    for (size_t i = 0; i < sizeof fichiers / sizeof *fichiers; i++) garde(open(fichiers[i], (un(2) ? O_RDWR : O_RDONLY) | O_NONBLOCK));
    if (pipe(p) == 0) { garde(p[0]); garde(p[1]); }
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, p) == 0) { garde(p[0]); garde(p[1]); }
    garde(socket(AF_INET, SOCK_STREAM, 0)); garde(socket(AF_INET, SOCK_DGRAM, 0)); garde(socket(AF_UNIX, SOCK_DGRAM, 0));
    garde(socket(AF_NETLINK, SOCK_RAW, 0));
    garde(eventfd(0, 0)); garde(epoll_create1(0)); garde(timerfd_create(CLOCK_MONOTONIC, 0)); garde(memfd_create("m", 0));
    if (openpty(&p[0], &p[1], 0, 0, 0) == 0) { garde(p[0]); garde(p[1]); }
}

static uint64_t argument(void)
{
    static const char *const chemins[] = { "f", "", ".", "..", "/", "d", "d/e", "/tmp/assaut/f", "/tmp/assaut/d", "f/x", "/proc/self/fd/3",
        "/proc/self/exe", "/proc/1/maps", "/dev", "\xff\xfe", "/dev/input", "/proc/self/task/0" };
    static const uint64_t bornes[] = { 0, 1, 2, 7, 8, 15, 16, 24, 63, 64, 255, 4095, 4096, 4097, 65535, 65536, 1 << 20,
        0x7fffffff, 0x80000000, 0xffffffff, 0x100000000, 1ull << 40, 1ull << 47, (1ull << 47) - 1, (1ull << 47) - 4096, 1ull << 48, 1ull << 62,
        1ull << 63, ~0ull, ~0ull - 1, ~0ull - 21, ~0ull - 99, ~0ull - 4095, 0xffff800000000000, 0xffffffff80000000, 0xffffffff80100000,
        0x444444440000, 0x8000000000, 0x1000, 0xb8000, 0xfee00000 };
    static char longue[5000];
    switch (un(12)) {
    case 0: case 1: case 2: return nd ? (uint64_t)descripteurs[un((uint64_t)nd)] : 0;
    case 3: case 4: return bornes[un(sizeof bornes / sizeof *bornes)];
    case 5: case 6: return (uint64_t)(page + un(1 << 16));
    case 7: return (uint64_t)(page + (un(1 << 13) & ~7ull));
    case 8: return (uint64_t)(coupee + 4096 - un(64));
    case 9: if (!longue[0]) memset(longue, 'A', sizeof longue - 1);
            return (uint64_t)(un(8) ? chemins[un(sizeof chemins / sizeof *chemins)] : longue);
    case 10: return un(2) ? un(256) : (uint64_t)lecture;
    default: return un(3) ? un(1 << 20) : hasard();
    }
}

/* Hors du tirage : ce qui termine la manche, ou vise d'autres processus qu'elle. */
static int ecarte(long n)
{
    switch (n) {
    case SYS_exit: case SYS_exit_group: case SYS_pause: case SYS_rt_sigsuspend: case SYS_rt_sigreturn: case SYS_kill: case SYS_tkill: case SYS_tgkill:
    case SYS_vfork: case SYS_reboot: case SYS_execve: case SYS_execveat: case SYS_rt_sigtimedwait: return 1;
    }
    return n == (long)(NATIF + 0x52);
}

static void manche(uint64_t graine, long appels, int bavard)
{
    etat = graine * 0x9E3779B97F4A7C15ull + 0x1234567;
    moi = getpid();
    setpgid(0, 0);
    prepare();
    /* Une manche insiste sur quelques appels : les etats profonds demandent
     * plusieurs appels de suite sur le meme objet. */
    long choisis[12];
    for (int i = 0; i < 12; i++) do choisis[i] = un(6) ? (long)un(335) : un(3) ? (long)(NATIF + un(0xB0)) : (long)(424 + un(40)); while (ecarte(choisis[i]));
    for (long i = 0; i < appels; i++) {
        long n = choisis[un(12)];
        uint64_t a[6];
        for (int k = 0; k < 6; k++) a[k] = argument();
        if (n == SYS_clone && un(2)) a[1] = 0;                       /* une pile saine une fois sur deux */
        if (n == SYS_fork || n == SYS_clone || n == SYS_clone3) { static int nes; if (++nes > 20) continue; }
        if (n == SYS_nanosleep || n == SYS_clock_nanosleep || n == SYS_alarm) continue;
        if (bavard) {
            char l[200];
            int t = snprintf(l, sizeof l, "ASSAUT_APPEL %ld n=%#lx %#lx %#lx %#lx %#lx %#lx %#lx\n", i, n, a[0], a[1], a[2], a[3], a[4], a[5]);
            (void)!write(2, l, (size_t)t);
        }
        long r = syscall(n, a[0], a[1], a[2], a[3], a[4], a[5]);
        if ((n == SYS_fork || n == SYS_clone || n == SYS_clone3) && r == 0) syscall(SYS_exit, 0);
        if (r >= 3 && r < 1024 && nd < 60 && (n == SYS_open || n == SYS_openat || n == SYS_dup || n == SYS_socket)) garde((int)r);
    }
}

static long libre_kio(void)
{
    char l[128]; long v = -1;
    FILE *f = fopen("/proc/meminfo", "r");
    while (f && fgets(l, sizeof l, f)) if (sscanf(l, "MemAvailable: %ld", &v) == 1 || (v < 0 && sscanf(l, "MemFree: %ld", &v) == 1)) {}
    if (f) fclose(f);
    return v;
}

int main(int argc, char **argv)
{
    uint64_t debut = argc > 1 ? strtoull(argv[1], 0, 10) : 1;
    long manches = argc > 2 ? atol(argv[2]) : 100, appels = argc > 3 ? atol(argv[3]) : 400;
    int ensemble = argc > 4 ? atoi(argv[4]) : 1, bavard = argc > 5, intuables = 0, tuees = 0;
    if (ensemble < 1 || ensemble > 16) ensemble = 1;
    long avant = libre_kio();
    for (uint64_t g = debut; g < debut + (uint64_t)manches; g += (uint64_t)ensemble) {
        char l[64];
        pid_t e[16];
        int st, reste = ensemble;
        (void)!write(2, l, (size_t)snprintf(l, sizeof l, "ASSAUT_MANCHE graine=%lu\n", g));
        for (int k = 0; k < ensemble; k++) {
            e[k] = fork();
            if (e[k] == 0) { manche(g + (uint64_t)k, appels, bavard); _exit(0); }
            if (e[k] < 0) { fprintf(stderr, "ASSAUT_FORK_REFUSE %s\n", strerror(errno)); return 2; }
        }
        for (int t = 0; t < 600 && reste; t++) {
            for (int k = 0; k < ensemble; k++) {
                if (!e[k]) continue;
                if (t == 200) { kill(-e[k], SIGKILL); kill(e[k], SIGKILL); tuees++; }
                if (waitpid(e[k], &st, WNOHANG) == e[k]) { kill(-e[k], SIGKILL); e[k] = 0; reste--; }
            }
            if (reste) usleep(10000);
        }
        while (waitpid(-1, &st, WNOHANG) > 0) ;
        if (reste) { fprintf(stderr, "ASSAUT_INTUABLE graine=%lu nombre=%d\n", g, reste); intuables++; }
    }
    fprintf(stderr, "ASSAUT_FIN manches=%ld tuees=%d intuables=%d memoire_kio=%ld->%ld\n", manches, tuees, intuables, avant, libre_kio());
    return intuables != 0;
}
