/*
 * GROUPES-PROBE -- groupes de processus, sessions et ^C d'un pseudo-terminal
 * (BOUCHAUD_GROUPES_PROCESSUS_V1).
 *
 *   setsid       un fils devient chef de session et de groupe (pid == sid == pgid)
 *   kill(-pgid)  signale le groupe VISE, jamais l'appelant : le pere survit ;
 *                le fils ET son petit-fils meurent de SIGTERM
 *   ESRCH        kill(-pgid) d'un groupe inexistant
 *   setpgid      un pere place son fils dans un groupe neuf
 *   ^C           0x03 ecrit sur le maitre d'un pty (ISIG) tue le groupe
 *                au premier plan de l'esclave (SIGINT) ; le pere n'est pas touche
 *   brut         ISIG efface : 0x03 est une donnee, personne n'est signale
 *
 *     GROUPES_PROBE_OK        GROUPES_PROBE_FAIL raison=...
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

static int echecs;
#define VERIFIE(cond, nom) do { if (cond) printf("  ok    %s\n", nom); \
    else { printf("  ECHEC %s (errno=%d)\n", nom, errno); echecs++; } } while (0)

static void attends_ms(int ms) { struct timespec t = {0, ms * 1000000L}; nanosleep(&t, 0); }

/* Le processus est-il mort de ce signal, dans le delai ? */
static int mort_de(pid_t p, int sig, int ms) {
    for (int i = 0; i < ms / 10; i++) {
        int st;
        pid_t r = waitpid(p, &st, WNOHANG);
        if (r == p) return WIFSIGNALED(st) && WTERMSIG(st) == sig;
        if (r < 0) return 0;
        attends_ms(10);
    }
    return 0;
}

static int groupe_tue(void) {
    int tube[2];
    if (pipe(tube) < 0) return 0;
    pid_t fils = fork();
    if (fils == 0) {
        close(tube[0]);
        pid_t s = setsid();
        int ok = s == getpid() && getpgrp() == getpid() && getsid(0) == getpid();
        if (!ok) _exit(3);
        if (fork() == 0) { for (;;) pause(); } /* petit-fils : meme groupe, tient le tube */
        if (write(tube[1], "x", 1) != 1) _exit(4);
        for (;;) pause();
    }
    close(tube[1]);
    char c;
    int pret = read(tube[0], &c, 1) == 1;
    VERIFIE(pret, "setsid : le fils est chef de session et de groupe");
    VERIFIE(getpgid(fils) == fils && getsid(fils) == fils, "getpgid / getsid d'un autre processus");
    VERIFIE(kill(-fils, SIGTERM) == 0, "kill(-pgid, SIGTERM)");
    int mort = mort_de(fils, SIGTERM, 3000);
    VERIFIE(mort, "le chef du groupe meurt de SIGTERM");
    /* Le petit-fils tenait l'extremite d'ecriture : EOF = il est mort lui aussi. */
    int flags = fcntl(tube[0], F_GETFL);
    fcntl(tube[0], F_SETFL, flags | O_NONBLOCK);
    int eof = 0;
    for (int i = 0; i < 300 && !eof; i++) { eof = read(tube[0], &c, 1) == 0; if (!eof) attends_ms(10); }
    VERIFIE(eof, "le petit-fils du groupe est mort aussi");
    VERIFIE(kill(-999999, SIGTERM) < 0 && errno == ESRCH, "kill(-pgid) d'un groupe absent : ESRCH");
    return 1;
}

static void setpgid_pere(void) {
    pid_t fils = fork();
    if (fils == 0) { for (;;) pause(); }
    VERIFIE(setpgid(fils, fils) == 0 && getpgid(fils) == fils, "setpgid(fils, fils) par le pere");
    kill(-fils, SIGKILL);
    mort_de(fils, SIGKILL, 3000);
}

static int pty_ouvre(int *maitre, int *esclave) {
    int m = open("/dev/ptmx", O_RDWR | O_NOCTTY), zero = 0, n = 0;
    if (m < 0 || ioctl(m, TIOCSPTLCK, &zero) < 0 || ioctl(m, TIOCGPTN, &n) < 0) return 0;
    char nom[32];
    snprintf(nom, sizeof nom, "/dev/pts/%d", n);
    int s = open(nom, O_RDWR | O_NOCTTY);
    if (s < 0) return 0;
    *maitre = m; *esclave = s;
    return 1;
}

static void ctrl_c(int brut) {
    int m, s;
    if (!pty_ouvre(&m, &s)) { VERIFIE(0, "pty : ouverture"); return; }
    if (brut) {
        struct termios t;
        tcgetattr(s, &t);
        t.c_lflag &= ~(ISIG | ICANON | ECHO);
        tcsetattr(s, TCSANOW, &t);
    }
    int tube[2];
    if (pipe(tube) < 0) return;
    pid_t fils = fork();
    if (fils == 0) {
        close(tube[0]);
        setsid();
        ioctl(s, TIOCSCTTY, 0);            /* terminal de controle (Linux) ; ignore sinon */
        tcsetpgrp(s, getpgrp());           /* premier plan : mon groupe */
        if (write(tube[1], "x", 1) != 1) _exit(4);
        if (brut) { char b; if (read(s, &b, 1) == 1 && b == 3) _exit(42); _exit(1); }
        for (;;) pause();
    }
    close(tube[1]);
    char c;
    read(tube[0], &c, 1);
    attends_ms(50);
    write(m, "\003", 1);
    if (brut) {
        int st; pid_t r = 0;
        for (int i = 0; i < 300 && r == 0; i++) { r = waitpid(fils, &st, WNOHANG); if (!r) attends_ms(10); }
        VERIFIE(r == fils && WIFEXITED(st) && WEXITSTATUS(st) == 42, "ISIG efface : 0x03 est une donnee, personne n'est signale");
    } else {
        VERIFIE(mort_de(fils, SIGINT, 3000), "^C sur le maitre : SIGINT au groupe au premier plan");
    }
    kill(-fils, SIGKILL);
    waitpid(fils, 0, WNOHANG);
    close(m); close(s);
}

int main(void) {
    printf("groupes-probe : groupes, sessions et ^C\n");
    groupe_tue();
    setpgid_pere();
    ctrl_c(0);
    ctrl_c(1);
    VERIFIE(1, "le pere a survecu a tous les signaux de groupe");
    if (echecs) { printf("GROUPES_PROBE_FAIL raison=%d_verification(s)\n", echecs); return 1; }
    printf("GROUPES_PROBE_OK\n");
    return 0;
}
