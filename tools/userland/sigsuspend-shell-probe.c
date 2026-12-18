/* Le shell attend un job en debloquant SIGCHLD dans sigsuspend.
 * Le gestionnaire doit tourner avant EINTR, avec le masque temporaire.
 * Le masque initial revient au retour du gestionnaire. */
#define _GNU_SOURCE
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>

static volatile sig_atomic_t recus;
static void fin(int sig)
{
    sigset_t masque;
    if (sig != SIGCHLD || sigprocmask(SIG_SETMASK, NULL, &masque) ||
        sigismember(&masque, SIGUSR1) || !sigismember(&masque, SIGCHLD) ||
        !sigismember(&masque, SIGUSR2)) _exit(10);
    recus++;
}

int main(void)
{
    struct sigaction action = { .sa_handler = fin };
    sigemptyset(&action.sa_mask);
    sigaddset(&action.sa_mask, SIGUSR2);
    sigset_t initial, attente, apres;
    sigemptyset(&attente);
    sigemptyset(&initial);
    sigaddset(&initial, SIGCHLD);
    sigaddset(&initial, SIGUSR1);
    if (sigaction(SIGCHLD, &action, NULL) || sigprocmask(SIG_SETMASK, &initial, NULL)) return 1;
    alarm(8);
    for (int i = 1; i <= 8; ++i) {
        pid_t fils = fork();
        if (fils < 0) return 2;
        if (!fils) _exit(23);
        if (i % 2) usleep(10000);
        if (sigsuspend(&attente) != -1 || errno != EINTR || recus != i) {
            printf("SIGSUSPEND_SHELL_ECHEC tour=%d recus=%d\n", i, (int)recus);
            return 3;
        }
        if (sigprocmask(SIG_SETMASK, NULL, &apres) || !sigismember(&apres, SIGCHLD) ||
            !sigismember(&apres, SIGUSR1) || sigismember(&apres, SIGUSR2)) return 4;
        int statut;
        if (waitpid(fils, &statut, 0) != fils || !WIFEXITED(statut) ||
            WEXITSTATUS(statut) != 23) return 5;
    }
    puts("SIGSUSPEND_SHELL_OK");
    return 0;
}
