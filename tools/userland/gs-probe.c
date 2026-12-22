/* Le GS du programme : `arch_prctl(ARCH_SET_GS)`, par fil, garde a travers les
 * appels systeme, les preemptions, les signaux et les changements de coeur ;
 * jamais une adresse du noyau. Windows 64 bits (Wine) y range chaque fil.
 *   gcc -pthread -O2 gs-probe.c     Meme verdict attendu sous Linux. */
#define _GNU_SOURCE
#include <asm/prctl.h>
#include <errno.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define FILS 12
static int fautes;
static volatile int fin;
#define VERIFIE(c, quoi) do { if (!(c)) { printf("GS_PROBE_FAUX %s errno=%d\n", quoi, errno); __atomic_add_fetch(&fautes, 1, __ATOMIC_RELAXED); } } while (0)

static long pose(uint64_t a) { return syscall(SYS_arch_prctl, ARCH_SET_GS, a); }
static uint64_t rend(void) { uint64_t a = 1; syscall(SYS_arch_prctl, ARCH_GET_GS, &a); return a; }
static inline uint64_t lit(void) { uint64_t v; __asm__ volatile("movq %%gs:0x30, %0" : "=r"(v)); return v; }

static void signale(int s) { (void)s; if (lit() == 0) fautes++; }

static void *fil(void *n) {
    uint64_t bloc[16];
    memset(bloc, 0, sizeof bloc);
    bloc[6] = 0xB0C0000 + (uintptr_t)n;
    VERIFIE(!pose((uintptr_t)bloc), "pose-fil");
    struct timespec un = { 0, 200000 };
    for (unsigned long i = 0; !fin; i++) {
        if (lit() != bloc[6]) { VERIFIE(0, "melange-entre-fils"); break; }
        if (i % 4096 == 0) sched_yield();
        if (i % 65536 == 0) nanosleep(&un, 0);
        if (i % 100000 == 0) raise(SIGUSR1);
    }
    return 0;
}

int main(void) {
    static uint64_t bloc[16];
    bloc[6] = 77;
    signal(SIGUSR1, signale);
    VERIFIE(rend() == 0, "nul-au-depart");
    VERIFIE(!pose((uintptr_t)bloc) && rend() == (uintptr_t)bloc && lit() == 77, "pose");
    uint64_t noyau[] = { 0xffff800000000000ull, 0xffffffff80000000ull, 1ull << 63 };
    for (unsigned i = 0; i < 3; i++)
        VERIFIE(pose(noyau[i]) == -1 && errno == EPERM && lit() == 77, "adresse-noyau-refusee");
    pid_t p = fork();
    if (!p) { bloc[6] = 78; _exit(lit() != 78); }
    int e = 1; waitpid(p, &e, 0);
    VERIFIE(!e && lit() == 77, "fork");
    pthread_t t[FILS];
    for (uintptr_t i = 0; i < FILS; i++) VERIFIE(!pthread_create(&t[i], 0, fil, (void *)(i + 1)), "fil");
    for (int i = 0; i < 40; i++) { usleep(50000); VERIFIE(lit() == 77, "principal"); }
    fin = 1;
    for (int i = 0; i < FILS; i++) pthread_join(t[i], 0);
    printf(fautes ? "GS_PROBE_ECHEC fautes=%d\n" : "GS_PROBE_OK\n", fautes);
    return fautes != 0;
}
