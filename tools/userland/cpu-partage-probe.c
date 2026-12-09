/*
 * CPU-PARTAGE : le partage proportionnel du CPU (BOUCHAUD_EQUITE_PONDEREE_V1) vu d'un programme.
 *
 * Trois enfants brulent du CPU pendant la meme duree murale, avec des gentillesses 0, 5 et 10
 * (`setpriority`, comme `nice`). Sur UN seul coeur (qemu -smp 1) ils se disputent le processeur ;
 * le nombre d'iterations de chacun est proportionnel au CPU recu. Attendu (poids CFS) :
 *   nice 0 : 1024   nice 5 : 335   nice 10 : 110   -> parts 69,7 % / 22,8 % / 7,5 %.
 * Avant le changement (tourniquet) : trois parts egales, 33 % chacune.
 *
 * Verdict : chaque part observee a moins de 10 points de la part attendue, et aucun enfant n'est
 * affame (part > 1 %). Les iterations sont imprimees : le verdict se relit.
 */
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
    unsigned long long n = 0;
    for (;;) {
        for (int i = 0; i < 20000; i++) compte++;
        n += 20000;
        if (maintenant() >= fin) break;
    }
    (void)compte;
    if (write(tube, &n, sizeof n) != sizeof n) _exit(4);
    _exit(0);
}

int main(void)
{
    const int nices[3] = {0, 5, 10};
    const double poids[3] = {1024, 335, 110};
    int tubes[3][2];
    pid_t pids[3];
    for (int i = 0; i < 3; i++) {
        if (pipe(tubes[i]) != 0) { puts("CPU_PARTAGE_ERREUR pipe"); return 2; }
    }
    printf("CPU_PARTAGE_DEBUT duree_s=%d\n", DUREE_S);
    fflush(stdout);
    for (int i = 0; i < 3; i++) {
        pids[i] = fork();
        if (pids[i] < 0) { puts("CPU_PARTAGE_ERREUR fork"); return 2; }
        if (pids[i] == 0) enfant(nices[i], tubes[i][1]);
    }
    unsigned long long iter[3] = {0, 0, 0};
    for (int i = 0; i < 3; i++) {
        int statut = 0;
        waitpid(pids[i], &statut, 0);
        if (!WIFEXITED(statut) || WEXITSTATUS(statut) != 0) {
            printf("CPU_PARTAGE_ERREUR enfant %d statut=%d\n", i, statut);
            return 2;
        }
        if (read(tubes[i][0], &iter[i], sizeof iter[i]) != sizeof iter[i]) { puts("CPU_PARTAGE_ERREUR lecture"); return 2; }
    }
    double somme = 0, somme_poids = 0;
    for (int i = 0; i < 3; i++) { somme += iter[i]; somme_poids += poids[i]; }
    int ok = 1;
    for (int i = 0; i < 3; i++) {
        double obs = iter[i] / somme * 100.0, att = poids[i] / somme_poids * 100.0;
        double ecart = obs > att ? obs - att : att - obs;
        printf("CPU_PARTAGE_ENFANT nice=%d iterations=%llu part_pct=%.1f attendu_pct=%.1f ecart_pts=%.1f\n",
               nices[i], iter[i], obs, att, ecart);
        if (ecart > 10.0 || obs < 1.0) ok = 0;
    }
    puts(ok ? "CPU_PARTAGE_OK" : "CPU_PARTAGE_ECHEC");
    return ok ? 0 : 1;
}
