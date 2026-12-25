/* coeur-libre-probe -- deux calculs coinces sur un coeur physique doivent se
 * separer d'eux-memes (BOUCHAUD_COEUR_PHYSIQUE_LIBRE_V1).
 *
 * Un calcul par fil materiel ; puis tous s'arretent sauf deux, choisis parce
 * qu'ils partagent un coeur physique. Ils ne dorment jamais : rien d'autre que
 * le battement du quantum ne peut les separer. Chacun calcule dans des registres
 * (entiers et flottants) dont le resultat est connu : une migration qui en
 * perdrait un se verrait.
 * Sortie : COEUR_LIBRE separes=N/TOURS serres=M faux=0 */
#define _GNU_SOURCE
#include <cpuid.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>

#define TOURS 40
#define MAX 64
static volatile int actif[MAX], place[MAX], fini;
static int faux;

/* `n` pas en registres seulement ; le resultat ne depend que de `n`. */
static uint64_t calcule(uint64_t n)
{
    uint64_t x = 88172645463325252ull;
    double f = 1.0;
    for (uint64_t i = 0; i < n; i++) {
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        f = f * 0.5 + (double)(x & 1023);
    }
    union { double d; uint64_t u; } v = { f };
    return x ^ v.u;
}

/* L'identite materielle : deux fils d'un coeur ne different que du bit 0. Le
 * numero logique du noyau, lui, suit l'ordre de demarrage. */
static int apic(void)
{
    unsigned a, b, c, d;
    __cpuid(1, a, b, c, d);
    return b >> 24;
}

static void *fil(void *a)
{
    int moi = (int)(intptr_t)a;
    uint64_t pas = 2000000, attendu = calcule(pas);
    while (!fini) {
        if (!actif[moi]) { usleep(2000); continue; }
        if (calcule(pas) != attendu) __sync_fetch_and_add(&faux, 1);
        place[moi] = apic();
    }
    return 0;
}

/* Dans un fil : le programme de l'autorun est tenu au coeur zero, pas ses fils. */
static void *banc(void *rien)
{
    (void)rien;
    int n = (int)sysconf(_SC_NPROCESSORS_ONLN), serres = 0, separes = 0;
    if (n > MAX) n = MAX;
    pthread_t f[MAX];
    for (int i = 0; i < n; i++) pthread_create(&f[i], 0, fil, (void *)(intptr_t)i);
    for (int t = 0; t < TOURS; t++) {
        for (int i = 0; i < n; i++) actif[i] = 1;
        usleep(250000);
        int a = -1, b = -1;
        for (int i = 0; i < n && a < 0; i++)
            for (int j = i + 1; j < n; j++)
                if (place[i] != place[j] && place[i] / 2 == place[j] / 2) { a = i; b = j; break; }
        for (int i = 0; i < n; i++) actif[i] = i == a || i == b;
        if (a < 0) continue;
        serres++;
        usleep(400000);
        int apart = place[a] / 2 != place[b] / 2, x = place[a], y = place[b];
        separes += apart;
        if (!apart) { usleep(600000); printf("COEUR_LIBRE_RESTE tour=%d apic=%d,%d puis=%d,%d\n", t, x, y, place[a], place[b]); }
    }
    fini = 1;
    for (int i = 0; i < n; i++) pthread_join(f[i], 0);
    printf("COEUR_LIBRE separes=%d/%d serres=%d faux=%d coeurs=%d\n", separes, TOURS, serres, faux, n);
    return 0;
}

int main(void)
{
    pthread_t f;
    if (pthread_create(&f, 0, banc, 0)) return 2;
    return pthread_join(f, 0);
}
