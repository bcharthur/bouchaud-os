/* Claude Code en mode INTERACTIF, dans un vrai pseudo-terminal : le cas du
 * terminal de RustRover, que `claude -p` n'eprouve pas (mode brut, taille,
 * lecture du clavier, dessin de l'interface).
 *
 *   terminal-probe SAISIE ATTENDU SECONDES COMMANDE [ARGUMENTS...]
 *
 * Attend que l'ecran se taise, tape SAISIE puis Entree, attend ATTENDU, laisse
 * le programme AU REPOS et mesure son processeur (une boucle d'evenements qui
 * tourne a vide occupe un coeur entier), puis verifie qu'il repond encore
 * (`encore` -> SECONDE_REPONSE_OK), enfin Ctrl+C deux fois et la fin.
 *   musl-gcc -O2 -static -Wall -Wextra -Werror
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static char vu[1 << 20];
static size_t n;

static double maintenant(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

/* Lit jusqu'a `motif` (NULL : jusqu'a `calme` secondes sans rien, apres un
 * premier affichage). Rend 0 a l'echeance ou a la fin du programme. */
static int lis(int maitre, const char *motif, double calme, double delai)
{
    double fin = maintenant() + delai, dernier = maintenant();
    size_t debut = n;
    while (maintenant() < fin) {
        struct pollfd p = { maitre, POLLIN, 0 };
        if (poll(&p, 1, 100) > 0) {
            ssize_t l = read(maitre, vu + n, sizeof vu - 1 - n);
            if (l <= 0)
                return 0;
            n += l;
            vu[n] = 0;
            dernier = maintenant();
        }
        if (motif ? memmem(vu + debut, n - debut, motif, strlen(motif)) != NULL
                  : n > debut + 200 && maintenant() - dernier > calme)
            return 1;
    }
    return 0;
}

/* Le texte affiche, sans les sequences d'echappement, pour le journal. */
static void montre(const char *titre)
{
    printf("TERMINAL_ECRAN %s\n", titre);
    for (size_t i = 0, large = 0; i < n; i++) {
        unsigned char c = vu[i];
        if (c == 27) {
            if (vu[i + 1] == '[')
                for (i += 2; i < n && (vu[i] < '@' || vu[i] > '~'); i++);
            else if (vu[i + 1] == ']')
                for (; i < n && vu[i] != 7 && !(vu[i] == 27 && vu[i + 1] == '\\'); i++);
            else
                i++;
        } else if (c == '\n' || c == '\r') {
            if (large)
                putchar('\n');
            large = 0;
        } else if (c >= ' ' && c < 127) {
            putchar(c);
            large++;
        }
    }
    putchar('\n');
}

/* utime + stime du processus, en secondes ; -1 si illisible. */
static double processeur(pid_t pid)
{
    char nom[64], l[1024];
    snprintf(nom, sizeof nom, "/proc/%d/stat", pid);
    int f = open(nom, O_RDONLY);
    ssize_t r = f < 0 ? -1 : read(f, l, sizeof l - 1);
    if (f >= 0)
        close(f);
    if (r <= 0)
        return -1;
    l[r] = 0;
    unsigned long u, s;
    char *p = strrchr(l, ')');
    if (!p || sscanf(p + 1, " %*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %lu %lu", &u, &s) != 2)
        return -1;
    return (double)(u + s) / sysconf(_SC_CLK_TCK);
}

#define REPOS_S 10.0
#define REPOS_MAX 25.0 /* % d'un coeur ; l'emballement en prend 100 */

int main(int argc, char **argv)
{
    if (argc < 5)
        return 2;
    double delai = atof(argv[3]);
    int maitre = posix_openpt(O_RDWR | O_NOCTTY);
    if (maitre < 0 || grantpt(maitre) || unlockpt(maitre)) {
        perror("pty");
        return 1;
    }
    struct winsize taille = { 40, 120, 0, 0 };
    ioctl(maitre, TIOCSWINSZ, &taille);
    pid_t fils = fork();
    if (!fils) {
        setsid();
        int esclave = open(ptsname(maitre), O_RDWR);
        ioctl(esclave, TIOCSCTTY, 0);
        for (int i = 0; i < 3; i++)
            dup2(esclave, i);
        close(maitre);
        if (esclave > 2)
            close(esclave);
        setenv("TERM", "xterm-256color", 1);
        execv(argv[4], argv + 4);
        _exit(127);
    }
    int pret = lis(maitre, NULL, 2.0, delai);
    montre("depart");
    size_t debut = n;
    if (write(maitre, argv[1], strlen(argv[1])) < 0)
        pret = 0;
    usleep(500000);
    int saisie = pret && write(maitre, "\r", 1) == 1 && lis(maitre, argv[2], 0, delai);
    memmove(vu, vu + debut, n - debut + 1);
    n -= debut;
    montre("reponse");
    lis(maitre, "\001jamais", 0, 5); /* fin du dessin, taches de fin de tour */
    double cpu = processeur(fils), depuis = maintenant();
    lis(maitre, "\001jamais", 0, REPOS_S);
    double cpu2 = processeur(fils), part = 100 * (cpu2 - cpu) / (maintenant() - depuis);
    int repos = cpu >= 0 && cpu2 >= cpu && part < REPOS_MAX;
    printf("TERMINAL_REPOS cpu_pct=%.1f max=%.0f\n", part, REPOS_MAX);
    int encore = write(maitre, "encore", 6) == 6;
    usleep(500000);
    encore = encore && write(maitre, "\r", 1) == 1 && lis(maitre, "SECONDE_REPONSE_OK", 0, delai);
    for (int i = 0; i < 2; i++) {
        if (write(maitre, "\003", 1) < 0)
            break;
        usleep(400000);
    }
    int statut = -1;
    double fin = maintenant() + 15;
    while (maintenant() < fin && waitpid(fils, &statut, WNOHANG) == 0)
        lis(maitre, "\001jamais", 0, 0.2);
    int sorti = statut != -1 && WIFEXITED(statut) && WEXITSTATUS(statut) == 0;
    if (statut == -1)
        kill(fils, SIGKILL);
    int tout = pret && saisie && repos && encore && sorti;
    printf("TERMINAL_%s pret=%d reponse=%d repos=%d encore=%d sortie_propre=%d\n", tout ? "OK" : "ECHEC", pret, saisie, repos, encore, sorti);
    return !tout;
}
