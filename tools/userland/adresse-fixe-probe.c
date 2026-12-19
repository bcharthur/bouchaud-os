/* BOUCHAUD_FENETRE_BASSE_V1 : un ET_EXEC ordinaire de Linux (non PIE, lie vers
 * 0x400000) tourne, et la fenetre basse n'ouvre rien d'autre.
 *
 *   musl-gcc -O2 -static -no-pie adresse-fixe-probe.c -o adresse-fixe-probe
 *
 * Sous un demarrage BIOS, le noyau occupe cette fenetre : execve rend ENOEXEC
 * et le banc attend ce refus, pas ce programme. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#define PAGE 4096ul
static int echecs;
static void cas(const char *nom, int ok)
{
    printf("ADRESSE_FIXE %s=%s errno=%d\n", nom, ok ? "PASS" : "FAIL", errno);
    if (!ok) echecs++;
}
static volatile int initialisee = 41;
static volatile char zeros[3 * PAGE];

static int refuse_mmap(uintptr_t adresse, size_t n, int prot, int attendu)
{
    errno = 0;
    void *p = mmap((void *)adresse, n, prot, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    return p == MAP_FAILED && (!attendu || errno == attendu);
}
static int refuse_munmap(uintptr_t adresse, size_t n)
{
    errno = 0;
    return syscall(SYS_munmap, adresse, n) == -1 && errno == EINVAL;
}

int main(int argc, char **argv)
{
    if (argc > 1 && !strcmp(argv[1], "relance")) {
        puts("ADRESSE_FIXE relance=PASS errno=0");
        return 7;
    }
    cas("image_sous_512_gio", (uintptr_t)main < 1ul << 39 && (uintptr_t)&initialisee < 1ul << 39);
    int z = 0;
    for (size_t i = 0; i < sizeof zeros; i += 512) z |= zeros[i];
    cas("donnees_et_bss", initialisee == 41 && !z);

    /* Copie sur ecriture dans la fenetre basse, puis exec de la meme image. */
    pid_t fils = fork();
    if (!fils) {
        initialisee = 99; zeros[PAGE] = 5;
        _exit(initialisee == 99 && zeros[PAGE] == 5 ? 0 : 1);
    }
    int etat = -1;
    waitpid(fils, &etat, 0);
    cas("fork_cow", etat == 0 && initialisee == 41 && zeros[PAGE] == 0);
    fils = fork();
    if (!fils) { execl("/proc/self/exe", argv[0], "relance", NULL); _exit(1); }
    waitpid(fils, &etat, 0);
    cas("fork_exec", WIFEXITED(etat) && WEXITSTATUS(etat) == 7);

    /* Projections fixes dans la fenetre : ecrire, proteger, rendre. */
    char *bas = mmap((void *)0x7000000000ul, 4 * PAGE, PROT_READ | PROT_WRITE,
                     MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    int ok = bas == (char *)0x7000000000ul;
    if (ok) { bas[0] = 1; bas[3 * PAGE] = 2; ok = bas[0] + bas[3 * PAGE] == 3 && !munmap(bas, 4 * PAGE); }
    cas("mmap_bas", ok);

    /* Jamais l'adresse nulle, jamais le noyau, jamais W+X. */
    cas("zero_interdit", refuse_mmap(PAGE, PAGE, PROT_READ, 0) && refuse_mmap(0x10000, PAGE, PROT_READ, 0)
        && refuse_mmap(0xff000, 2 * PAGE, PROT_READ, 0));
    cas("bord_interdit", refuse_mmap((1ul << 39) - PAGE, 2 * PAGE, PROT_READ, 0)
        && refuse_mmap(1ul << 39, PAGE, PROT_READ, 0));
    cas("wx_refuse", refuse_mmap(0x7000000000ul, PAGE, PROT_READ | PROT_WRITE | PROT_EXEC, EACCES));
    errno = 0;
    cas("wx_mprotect_refuse", mprotect((void *)((uintptr_t)main & -PAGE), PAGE,
        PROT_READ | PROT_WRITE | PROT_EXEC) == -1 && errno == EACCES);
    /* Retirer des pages du noyau : refuse, et la machine continue. */
    ok = refuse_munmap(0, PAGE) && refuse_munmap(0x8000, 3 * PAGE) && refuse_munmap(0x200000, 1ul << 46);
    for (int i = 1; i < 512 && ok; i++)
        if (i < 128 || i >= 192)
            ok = refuse_munmap(((uintptr_t)i << 39) | (i >= 256 ? 0xffff000000000000ul : 0), PAGE);
    cas("munmap_noyau_refuse", ok);

    /* Page de fichier deja lue, puis rendue inscriptible : copie privee. Le
     * fichier et l'autre projection gardent l'original ; le code, jamais. */
    int soi = open("/proc/self/exe", O_RDONLY);
    char *un = mmap(NULL, 2 * PAGE, PROT_READ, MAP_PRIVATE, soi, 0);
    char *deux = mmap(NULL, 2 * PAGE, PROT_READ, MAP_PRIVATE, soi, 0);
    ok = soi >= 0 && un != MAP_FAILED && deux != MAP_FAILED && un[0] == 0x7f && deux[0] == 0x7f && un[1] == 'E';
    errno = 0;
    ok = ok && !mprotect(un, PAGE, PROT_READ | PROT_WRITE);
    if (ok) { un[0] = 1; char lu = 0; ok = un[0] == 1 && un[1] == 'E' && deux[0] == 0x7f && pread(soi, &lu, 1, 0) == 1 && lu == 0x7f; }
    cas("page_propre_privatisee", ok);

    /* `/proc/self/fd/N` nomme ce qui est ouvert, racine comprise. */
    char lien[64], cible[256];
    int racine = open("/", O_RDONLY | O_DIRECTORY);
    snprintf(lien, sizeof lien, "/proc/self/fd/%d", racine);
    ssize_t n = readlink(lien, cible, sizeof cible);
    cas("lien_fd_racine", racine >= 0 && n == 1 && cible[0] == '/');

    /* Creer et relire A TRAVERS ce lien, comme Claude Code pour ses taches. */
    mkdir("/tmp/travers", 0700);
    int dossier = open("/tmp/travers", O_RDONLY | O_DIRECTORY);
    snprintf(lien, sizeof lien, "/proc/self/fd/%d/f", dossier);
    int f = open(lien, O_WRONLY | O_CREAT | O_EXCL, 0600);
    struct stat par_lien, direct;
    ok = dossier >= 0 && f >= 0 && !lstat(lien, &par_lien) && !stat("/tmp/travers/f", &direct)
        && par_lien.st_ino == direct.st_ino && par_lien.st_dev == direct.st_dev && !unlink(lien)
        && stat("/tmp/travers/f", &direct) && errno == ENOENT;
    cas("traverse_lien_fd", ok);

    /* Executer par un lien juge la CIBLE : sans bit x, refuse comme en direct. */
    int copie = open("/tmp/sans-x", O_RDWR | O_CREAT | O_TRUNC, 0600);
    char bloc[4096];
    lseek(soi, 0, SEEK_SET);
    while ((n = read(soi, bloc, sizeof bloc)) > 0)
        if (write(copie, bloc, n) != n)
            break;
    snprintf(lien, sizeof lien, "/proc/self/fd/%d", copie);
    char *const relance[] = { lien, "relance", NULL }, *const vide[] = { NULL };
    errno = 0;
    pid_t interdit = fork();
    if (!interdit) {
        execve(lien, relance, vide);
        _exit(errno == EACCES ? 42 : 43);
    }
    int fin_interdit = 0;
    waitpid(interdit, &fin_interdit, 0);
    cas("exec_lien_sans_x_refuse", copie >= 0 && WIFEXITED(fin_interdit) && WEXITSTATUS(fin_interdit) == 42);

    /* Un appel systeme ne lit ni n'ecrit a travers le noyau. */
    int nul = open("/dev/null", O_WRONLY), src = open("/dev/zero", O_RDONLY);
    errno = 0;
    cas("ecriture_0x8000_refusee", src < 0 || (syscall(SYS_read, src, 0x8000ul, 16) == -1 && errno == EFAULT));
    (void)nul;

    /* Le tas grandit, puis s'arrete sans sortir de l'espace utilisateur. */
    uintptr_t tas = syscall(SYS_brk, 0);
    uintptr_t plus = syscall(SYS_brk, tas + 64 * PAGE);
    ok = tas < 1ul << 39 && plus == tas + 64 * PAGE;
    if (ok) { ((volatile char *)tas)[0] = 3; ok = ((volatile char *)tas)[0] == 3; }
    ok = ok && (uintptr_t)syscall(SYS_brk, 1ul << 40) == plus && (uintptr_t)syscall(SYS_brk, ~0ul) == plus;
    cas("brk_borne", ok && (uintptr_t)syscall(SYS_brk, tas) == tas);

    printf("ADRESSE_FIXE_%s echecs=%d\n", echecs ? "FAIL" : "PASS", echecs);
    return echecs != 0;
}
