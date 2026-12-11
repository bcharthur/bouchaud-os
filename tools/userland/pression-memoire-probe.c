/*
 * PRESSION-MEMOIRE : kreclaimd et la restitution du cache de pages, vus d'un programme.
 *
 *   1. Remplit le cache de pages PROPRES : mmap d'un gros fichier du disque, lecture de chaque page,
 *      munmap -- les pages restent en cache, recuperables (MemFree baisse, MemAvailable non).
 *   2. Lance un fil « temoin » qui s'endort 1 ms en boucle et note son plus long retard : un
 *      systeme dont la recuperation affame les autres taches le montrerait ici.
 *   3. Exerce la pression : alloue et touche de la memoire anonyme par blocs de 4 Mio jusqu'a ce
 *      qu'il ne reste que ~20 Mio libres (en comptant le cache comme libre). Sans restitution du
 *      cache, on ne pourrait pas depasser (libre initial - taille du cache).
 *   4. Rend tout, et verifie que la memoire revient.
 *
 * Verdicts imprimes : PRESSION_RESTITUTION (anonyme obtenu > libre initial - cache + 16 Mio),
 * PRESSION_FAMINE (retard max du temoin < 3 s), PRESSION_RETOUR (memoire rendue apres liberation).
 * Les compteurs de kreclaimd (campagnes, pages rendues) sont lus dans le journal noyau par le banc.
 */
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

static long meminfo(const char *cle)
{
    FILE *f = fopen("/proc/meminfo", "r");
    if (!f) return -1;
    char l[128];
    long v = -1;
    size_t n = strlen(cle);
    while (fgets(l, sizeof l, f)) {
        if (!strncmp(l, cle, n)) { v = strtol(l + n, NULL, 10); break; }
    }
    fclose(f);
    return v; /* kB */
}

static double maintenant(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static volatile int fin_temoin = 0;
static volatile double retard_max = 0;
static volatile long ticks = 0;

static void *temoin(void *a)
{
    (void)a;
    double dernier = maintenant();
    while (!fin_temoin) {
        struct timespec d = {0, 1000000};
        nanosleep(&d, NULL);
        double t = maintenant();
        if (t - dernier > retard_max) retard_max = t - dernier;
        dernier = t;
        ticks++;
    }
    return NULL;
}

int main(int argc, char **argv)
{
    const char *chemin = argc > 1 ? argv[1] : "/data/gros.bin";
    /* kreclaimd attend 5 s apres le demarrage que le bureau s'installe : on le laisse arriver. */
    { struct timespec att = {8, 0}; nanosleep(&att, NULL); }
    long libre0 = meminfo("MemFree:");
    long dispo0 = meminfo("MemAvailable:");
    printf("PRESSION_DEBUT libre_kb=%ld disponible_kb=%ld\n", libre0, dispo0);

    int fd = open(chemin, O_RDONLY);
    if (fd < 0) { printf("PRESSION_ERREUR open %s\n", chemin); return 2; }
    struct stat st;
    fstat(fd, &st);
    size_t taille = st.st_size;
    unsigned char *m = mmap(NULL, taille, PROT_READ, MAP_PRIVATE, fd, 0);
    if (m == MAP_FAILED) { printf("PRESSION_ERREUR mmap\n"); return 2; }
    unsigned long somme = 0;
    for (size_t o = 0; o < taille; o += 4096) somme += m[o];
    munmap(m, taille);
    close(fd);
    long libre1 = meminfo("MemFree:"), dispo1 = meminfo("MemAvailable:");
    printf("PRESSION_CACHE_REMPLI octets=%zu libre_kb=%ld disponible_kb=%ld somme=%lu\n", taille, libre1, dispo1, somme);

    pthread_t th;
    pthread_create(&th, NULL, temoin, NULL);

    const size_t bloc = 4u << 20;
    size_t nb = 0, max_blocs = 512;
    unsigned char *blocs[512];
    double debut = maintenant();
    while (nb < max_blocs) {
        long libre = meminfo("MemFree:");
        long dispo = meminfo("MemAvailable:");
        if (dispo >= 0 && dispo < 20 * 1024) break;
        unsigned char *p = mmap(NULL, bloc, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (p == MAP_FAILED) break;
        for (size_t o = 0; o < bloc; o += 4096) p[o] = 1;
        blocs[nb++] = p;
        if (nb % 8 == 0) printf("PRESSION_PAS blocs=%zu libre_kb=%ld disponible_kb=%ld\n", nb, libre, dispo);
    }
    double duree = maintenant() - debut;
    long anon_kb = (long)(nb * bloc / 1024);
    long libre2 = meminfo("MemFree:");
    printf("PRESSION_MAX anonyme_kb=%ld libre_kb=%ld duree_s=%.2f\n", anon_kb, libre2, duree);

    for (size_t i = 0; i < nb; i++) munmap(blocs[i], bloc);
    fin_temoin = 1;
    pthread_join(th, NULL);
    struct timespec d = {1, 0};
    nanosleep(&d, NULL);
    long libre3 = meminfo("MemFree:");
    printf("PRESSION_RENDU libre_kb=%ld (initial %ld) temoin_ticks=%ld retard_max_ms=%.0f\n", libre3, libre0, ticks, retard_max * 1000);

    long cache_kb = (long)(taille / 1024);
    int ok_rest = anon_kb > libre0 - cache_kb + 16 * 1024;
    int ok_famine = ticks > 100 && retard_max < 3.0;
    int ok_retour = libre3 > libre0 - 24 * 1024;
    printf("PRESSION_RESTITUTION %s anonyme_kb=%ld seuil_kb=%ld\n", ok_rest ? "OK" : "ECHEC", anon_kb, libre0 - cache_kb + 16 * 1024);
    printf("PRESSION_FAMINE %s\n", ok_famine ? "OK" : "ECHEC");
    printf("PRESSION_RETOUR %s\n", ok_retour ? "OK" : "ECHEC");
    puts(ok_rest && ok_famine && ok_retour ? "PRESSION_OK" : "PRESSION_ECHEC");
    return 0;
}
