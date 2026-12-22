// Un fichier supprime ou remplace vit tant qu'un descripteur ou une projection
// le designe (POSIX unlink/rename). BOUCHAUD_SUPPRIME_OUVERT_V1
//
// Le RAMFS rendait son noeud des l'unlink : le fichier cree juste apres prenait
// le meme numero, et ses ecritures apparaissaient chez l'ancien lecteur. Le
// cache HTTP de Ladybird fait exactement cela.
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

enum { PAGE = 4096, PAGES = 4, TAILLE = PAGE * PAGES };
static char dossier[64];
static int echecs;

static const char* nom(const char* n)
{
    static char t[4][128];
    static int i;
    char* s = t[i++ & 3];
    snprintf(s, 128, "%s/%s", dossier, n);
    return s;
}

static int cree(const char* n, char c)
{
    static char bloc[TAILLE];
    memset(bloc, c, sizeof bloc);
    int fd = open(nom(n), O_CREAT | O_TRUNC | O_RDWR, 0600);
    if (fd < 0 || write(fd, bloc, sizeof bloc) != TAILLE)
        perror(n), _exit(2);
    return fd;
}

static int tout(const volatile char* p, char c)
{
    for (int i = 0; i < TAILLE; i += 512)
        if (p[i] != c)
            return 0;
    return 1;
}

static void verdict(const char* cas, int bon)
{
    printf("SUPPRIME_OUVERT cas=%s %s\n", cas, bon ? "OK" : "FAUX");
    echecs += !bon;
}

static int relit(int fd, char c)
{
    static char lu[TAILLE];
    return pread(fd, lu, TAILLE, 0) == TAILLE && tout(lu, c);
}

static void projection(const char* cas, int drapeaux, int renomme, int prefaute)
{
    int a = cree("a", 'A');
    volatile char* p = mmap(0, TAILLE, PROT_READ, drapeaux, a, 0);
    close(a);
    if (p == MAP_FAILED)
        return verdict(cas, 0);
    if (prefaute)
        (void)p[0];
    int b;
    if (renomme) {
        b = cree("b", 'B');
        rename(nom("b"), nom("a"));
        close(cree("c", 'C'));
    } else {
        unlink(nom("a"));
        b = cree("b", 'B');
    }
    volatile char* q = mmap(0, TAILLE, PROT_READ, MAP_SHARED, b, 0);
    int bon = tout(p, 'A') && q != MAP_FAILED && tout(q, 'B') && relit(b, 'B');
    munmap((void*)p, TAILLE);
    // La fin de l'ancien ne doit rien recopier dans le nouveau.
    bon = bon && tout(q, 'B') && relit(b, 'B');
    munmap((void*)q, TAILLE);
    close(b);
    unlink(nom("a")), unlink(nom("b")), unlink(nom("c"));
    verdict(cas, bon);
}

int main(int argc, char** argv)
{
    snprintf(dossier, sizeof dossier, "%s/supprime-ouvert", argc > 1 ? argv[1] : "/tmp");
    mkdir(dossier, 0700);

    int a = cree("a", 'A');
    unlink(nom("a"));
    int b = cree("b", 'B');
    struct stat s;
    verdict("descripteur", relit(a, 'A') && relit(b, 'B') && fstat(a, &s) == 0 && s.st_size == TAILLE);
    verdict("ecriture", pwrite(a, "Z", 1, 0) == 1 && relit(b, 'B'));
    close(a);
    verdict("fermeture", relit(b, 'B') && access(nom("a"), F_OK) != 0);
    close(b), unlink(nom("b"));

    projection("partagee-supprimee", MAP_SHARED, 0, 1);
    projection("partagee-supprimee-sans-faute", MAP_SHARED, 0, 0);
    projection("partagee-remplacee", MAP_SHARED, 1, 1);
    projection("privee-supprimee", MAP_PRIVATE, 0, 0);
    projection("privee-remplacee", MAP_PRIVATE, 1, 0);

    // La projection heritee par `fork` survit au pere qui la retire.
    a = cree("a", 'A');
    volatile char* p = mmap(0, TAILLE, PROT_READ, MAP_PRIVATE, a, 0);
    close(a);
    int t[2];
    if (pipe(t))
        return 2;
    pid_t fils = fork();
    if (!fils) {
        char c;
        (void)!read(t[0], &c, 1);
        _exit(!tout(p, 'A'));
    }
    munmap((void*)p, TAILLE);
    unlink(nom("a"));
    b = cree("b", 'B');
    (void)!write(t[1], "x", 1);
    int statut = 1;
    waitpid(fils, &statut, 0);
    verdict("fork", statut == 0);
    close(b), unlink(nom("b"));

    // Les noeuds sont bien rendus : bien plus de tours que la table n'en tient.
    int tours = 0;
    for (; tours < 70000; ++tours) {
        int fd = open(nom("r"), O_CREAT | O_RDWR, 0600);
        if (fd < 0 || unlink(nom("r")) || write(fd, "x", 1) != 1)
            break;
        if (tours % 8 == 0) {
            void* m = mmap(0, PAGE, PROT_READ, tours % 16 ? MAP_SHARED : MAP_PRIVATE, fd, 0);
            if (m == MAP_FAILED || *(volatile char*)m != 'x' || munmap(m, PAGE))
                break;
        }
        close(fd);
    }
    printf("SUPPRIME_OUVERT tours=%d\n", tours);
    verdict("fuite", tours == 70000);
    rmdir(dossier);
    puts(echecs ? "SUPPRIME_OUVERT_ECHEC" : "SUPPRIME_OUVERT_OK");
    return echecs != 0;
}
