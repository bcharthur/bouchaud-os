// BOUCHAUD_MEMFD_CREUX_ATOMIQUE_V1 -- un memfd change de mode (ordinaire <->
// creux) pendant qu'une ecriture est en cours : aucun octet ne doit se perdre.
//
// Les deux invariants tiennent quel que soit l'ordre des appels, donc aussi
// sous Linux, qui sert de temoin :
//
//   agrandissement  `pwrite` de 2 Mio contre `ftruncate` a 8 Mio : la taille
//                   finale est 8 Mio et les 2 Mio sont relisibles.
//   troncature      `writev` de deux octets contre `ftruncate(0)` puis `write` de
//                   8192 octets, en O_APPEND (sans lui, Linux ne serialise pas
//                   la position d'un memfd) : ces 8192 octets sont relisibles.
//                   `writev` court et `sendfile` sont les seuls appels qui
//                   jugent le mode sans tenir deja le verrou.
//
// La fenetre est large sans toucher au noyau : le premier copie 2 Mio depuis
// l'utilisateur juste apres avoir juge le mode ; le second attend le verrou,
// commun a tous les memfd, derriere la troncature PUIS une grosse ecriture dans
// un autre memfd, pendant laquelle les 8192 octets s'ecrivent.
//
// Sortie : MEMFD_MODE_OK, ou MEMFD_MODE_ECHEC et le nombre de tours fautifs.
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <time.h>
#include <unistd.h>

#ifndef SYS_memfd_create
#define SYS_memfd_create 319
#endif

#define CREUX (8UL << 20)
#define GROS (2UL << 20)
#define PETIT 8192UL
#define TOURS 200

static unsigned char donnees[GROS], retenue[GROS], lu[2 * GROS], petit[PETIT];
static atomic_int parti;
static int fd, autre, delai_us, refus;

static void attend_us(long us)
{
    struct timespec a, b;
    clock_gettime(CLOCK_MONOTONIC, &a);
    do
        clock_gettime(CLOCK_MONOTONIC, &b);
    while ((b.tv_sec - a.tv_sec) * 1000000L + (b.tv_nsec - a.tv_nsec) / 1000 < us);
}

static void attend_depart(long us)
{
    while (!atomic_load(&parti))
        ;
    attend_us(us);
}

static void *agrandit(void *rien)
{
    attend_depart(delai_us);
    if (ftruncate(fd, CREUX) != 0)
        refus++;
    return rien;
}

static int tour_agrandissement(int i)
{
    pthread_t fil;
    struct stat etat;
    delai_us = i * 3 % 600;
    if (pthread_create(&fil, NULL, agrandit, NULL) != 0)
        exit(2);
    atomic_store(&parti, 1);
    if (pwrite(fd, donnees, GROS, 0) != (ssize_t)GROS)
        refus++;
    pthread_join(fil, NULL);
    return fstat(fd, &etat) == 0 && etat.st_size == (off_t)CREUX
        && pread(fd, lu, GROS, 0) == (ssize_t)GROS && memcmp(lu, donnees, GROS) == 0;
}

static void *tronque_puis_ecrit(void *rien)
{
    attend_depart(50);
    if (ftruncate(fd, 0) != 0 || write(fd, petit, PETIT) != (ssize_t)PETIT)
        refus++;
    return rien;
}

static void *occupe_le_verrou(void *rien)
{
    attend_depart(90);
    if (pwrite(autre, donnees, GROS, 0) != (ssize_t)GROS)
        refus++;
    return rien;
}

static void *ecrit_deux_octets(void *rien)
{
    // Deux vecteurs : avec un seul, le noyau passe par `write`.
    struct iovec v[2] = { { "A", 1 }, { "A", 1 } };
    attend_depart(100 + delai_us);
    if (writev(fd, v, 2) != 2)
        refus++;
    return rien;
}

static int tour_troncature(int i)
{
    pthread_t f1, f2, f3;
    delai_us = i % 20 * 10;
    autre = (int)syscall(SYS_memfd_create, "autre", 0);
    if (autre < 0 || ftruncate(autre, CREUX) != 0)
        refus++;
    if (ftruncate(fd, CREUX) != 0 || fcntl(fd, F_SETFL, O_APPEND) != 0)
        refus++;
    if (pthread_create(&f1, NULL, tronque_puis_ecrit, NULL) != 0
        || pthread_create(&f2, NULL, ecrit_deux_octets, NULL) != 0
        || pthread_create(&f3, NULL, occupe_le_verrou, NULL) != 0)
        exit(2);
    atomic_store(&parti, 1);
    // Loin du debut : en retard, elle ne peut pas recouvrir les octets comptes.
    if (pwrite(fd, retenue, GROS, 1UL << 20) != (ssize_t)GROS)
        refus++;
    pthread_join(f1, NULL);
    pthread_join(f2, NULL);
    pthread_join(f3, NULL);
    close(autre);
    ssize_t n = pread(fd, lu, sizeof lu, 0);
    unsigned long vus = 0;
    for (ssize_t k = 0; k < n; k++)
        vus += lu[k] == 'B';
    return vus == PETIT;
}

static int joue(const char *nom, int (*tour)(int))
{
    int perdus = 0;
    refus = 0;
    for (int i = 0; i < TOURS; i++) {
        // Un memfd neuf : un tour fautif ne deteint pas sur le suivant.
        fd = (int)syscall(SYS_memfd_create, "mode", 0);
        if (fd < 0)
            exit(2);
        atomic_store(&parti, 0);
        perdus += !tour(i);
        close(fd);
    }
    printf("MEMFD_MODE %s tours=%d perdus=%d refus=%d\n", nom, TOURS, perdus, refus);
    return perdus + refus;
}

int main(void)
{
    setvbuf(stdout, NULL, _IOLBF, 0);
    memset(donnees, 'A', GROS);
    memset(retenue, 'H', GROS);
    memset(petit, 'B', PETIT);
    int fautes = joue("agrandissement", tour_agrandissement);
    fautes += joue("troncature", tour_troncature);
    puts(fautes ? "MEMFD_MODE_ECHEC" : "MEMFD_MODE_OK");
    return fautes != 0;
}
