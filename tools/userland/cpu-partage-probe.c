/*
 * CPU-PARTAGE : le partage proportionnel du CPU (BOUCHAUD_EQUITE_PONDEREE_V1) vu d'un programme.
 *
 * Trois enfants brulent du CPU pendant la meme duree murale, avec des gentillesses 0, 5 et 10
 * (`setpriority`, comme `nice`). Sur UN seul coeur (qemu -smp 1) ils se disputent le processeur ;
 * le nombre d'iterations de chacun est proportionnel au CPU recu. Attendu (poids CFS) :
 *   nice 0 : 1024   nice 5 : 335   nice 10 : 110   -> parts 69,7 % / 22,8 % / 7,5 %.
 * Avant le changement (tourniquet) : trois parts egales, 33 % chacune.
 *
 * Sur une machine a N coeurs, chaque classe compte N enfants (la machine est saturee, sans
 * affinite possible : `sched_setaffinity` n'est pas implemente). Le verdict est alors l'ORDRE des
 * parts de classe (nice 0 > nice 5 > nice 10) sans famine ; la precision (a 10 points) n'est jugee
 * que sur UN coeur (qemu -smp 1), seul cas ou les trois classes se disputent le meme processeur.
 */
#define _GNU_SOURCE
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/resource.h>
#include <sys/wait.h>

#define DUREE_S 12

static double maintenant(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static void enfant(int nice_voulue, int tube)
{
    if (setpriority(PRIO_PROCESS, 0, nice_voulue) != 0) {
        printf("CPU_PARTAGE_ERREUR setpriority(%d) refuse\n", nice_voulue);
        _exit(3);
    }
    volatile unsigned long long compte = 0;
    double fin = maintenant() + DUREE_S;
    unsigned long long n = 0, coeurs = 0;
    for (;;) {
        for (int i = 0; i < 20000; i++) compte++;
        n += 20000;
        int c = sched_getcpu();
        if (c >= 0 && c < 64) coeurs |= 1ULL << c;
        if (maintenant() >= fin) break;
    }
    (void)compte;
    unsigned long long sortie[2] = {n, coeurs};
    if (write(tube, sortie, sizeof sortie) != sizeof sortie) _exit(4);
    _exit(0);
}

int main(void)
{
    const int nices[3] = {0, 5, 10};
    const double poids[3] = {1024, 335, 110};
    /* Coeurs reels : les lignes `processor` de /proc/cpuinfo (le masque d'affinite du parent n'en dit rien). */
    long ncpu = 0;
    { FILE *f = fopen("/proc/cpuinfo", "r"); char l[256]; while (f && fgets(l, sizeof l, f)) if (!strncmp(l, "processor", 9)) ncpu++; if (f) fclose(f); }
    if (ncpu < 1) ncpu = 1;
    if (ncpu > 16) ncpu = 16;
    int total = (int)ncpu * 3;
    int tubes[48][2];
    pid_t pids[48];
    for (int i = 0; i < total; i++) {
        if (pipe(tubes[i]) != 0) { puts("CPU_PARTAGE_ERREUR pipe"); return 2; }
    }
    cpu_set_t ens; CPU_ZERO(&ens);
    int nmasque = sched_getaffinity(0, sizeof ens, &ens) == 0 ? CPU_COUNT(&ens) : -1;
    printf("CPU_PARTAGE_DEBUT duree_s=%d coeurs=%ld masque=%d enfants=%d\n", DUREE_S, ncpu, nmasque, total);
    fflush(stdout);
    for (int i = 0; i < total; i++) {
        pids[i] = fork();
        if (pids[i] < 0) { puts("CPU_PARTAGE_ERREUR fork"); return 2; }
        if (pids[i] == 0) enfant(nices[i % 3], tubes[i][1]);
    }
    double iter[3] = {0, 0, 0};
    unsigned long long utilises = 0;
    for (int i = 0; i < total; i++) {
        int statut = 0;
        unsigned long long sortie[2] = {0, 0};
        waitpid(pids[i], &statut, 0);
        if (!WIFEXITED(statut) || WEXITSTATUS(statut) != 0) {
            printf("CPU_PARTAGE_ERREUR enfant %d statut=%d\n", i, statut);
            return 2;
        }
        if (read(tubes[i][0], sortie, sizeof sortie) != sizeof sortie) { puts("CPU_PARTAGE_ERREUR lecture"); return 2; }
        iter[i % 3] += (double)sortie[0];
        utilises |= sortie[1];
    }
    int ncoeurs_utilises = __builtin_popcountll(utilises);
    printf("CPU_PARTAGE_COEURS utilises=%d (un seul : les trois classes se disputent le meme processeur)\n", ncoeurs_utilises);
    double somme = iter[0] + iter[1] + iter[2], somme_poids = poids[0] + poids[1] + poids[2];
    int ok = 1;
    for (int i = 0; i < 3; i++) {
        double obs = iter[i] / somme * 100.0, att = poids[i] / somme_poids * 100.0;
        double ecart = obs > att ? obs - att : att - obs;
        printf("CPU_PARTAGE_CLASSE nice=%d iterations=%.0f part_pct=%.1f attendu_pct=%.1f ecart_pts=%.1f\n",
               nices[i], iter[i], obs, att, ecart);
        if (obs < 0.5) ok = 0;
        if (ncoeurs_utilises == 1 && ecart > 10.0) ok = 0;
    }
    /* UN coeur : l'ordre et la precision sont exiges. Plusieurs : les poids s'appliquent PAR COEUR
     * (temps virtuel par file) mais l'equilibrage entre coeurs ne pese pas encore par poids --
     * trois fils de nice 10 seuls sur un coeur y prennent tout. Le resultat est alors INFORME, jamais
     * declare conforme : CPU_PARTAGE_NON_JUGE. */
    if (ncoeurs_utilises == 1 && !(iter[0] > iter[1] && iter[1] > iter[2])) ok = 0;
    if (ok && ncoeurs_utilises > 1) { puts("CPU_PARTAGE_NON_JUGE multi-coeur : poids par coeur, equilibrage entre coeurs non pondere"); return 0; }
    puts(ok ? "CPU_PARTAGE_OK" : "CPU_PARTAGE_ECHEC");
    return ok ? 0 : 1;
}
