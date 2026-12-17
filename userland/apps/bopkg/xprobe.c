/* Sonde : un serveur X (Xvfb) et un client X (xclock) tournent-ils sur Bouchaud OS ?
 * Lance Xvfb avec un tampon d'ecran en fichier, attend la prise, lance xclock,
 * puis compte les pixels non nuls du tampon. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static pid_t lance(char *const argv[]) {
    pid_t p = fork();
    if (p == 0) { setenv("DISPLAY", ":0", 1); execv(argv[0], argv); fprintf(stderr, "XPROBE_EXEC_ECHEC %s\n", argv[0]); _exit(127); }
    return p;
}
static int prise_ouverte(void) {
    int fd = socket(AF_UNIX, SOCK_STREAM, 0); if (fd < 0) return 0;
    struct sockaddr_un a = { .sun_family = AF_UNIX }; strcpy(a.sun_path, "/tmp/.X11-unix/X0");
    int ok = connect(fd, (struct sockaddr *)&a, sizeof a) == 0; close(fd); return ok;
}
static void dort(int ms) { struct timespec t = {ms / 1000, (ms % 1000) * 1000000L}; nanosleep(&t, 0); }

int main(void) {
    mkdir("/tmp", 0777); mkdir("/tmp/.X11-unix", 01777); mkdir("/tmp/xfb", 0777);
    char *xvfb[] = { "/usr/bin/Xvfb", ":0", "-screen", "0", "640x480x24", "-fbdir", "/tmp/xfb", "-nolisten", "tcp", "-ac", "-nolock", NULL };
    pid_t sx = lance(xvfb);
    int pret = 0;
    for (int i = 0; i < 300 && !pret; i++) { dort(100); pret = prise_ouverte(); int st; if (waitpid(sx, &st, WNOHANG) > 0) { printf("XPROBE_XVFB_MORT status=%d\n", st); return 1; } }
    printf("XPROBE_PRISE %s\n", pret ? "ok" : "absente");
    if (!pret) { kill(sx, SIGKILL); return 1; }
    dort(1500);
    char *clock[] = { "/usr/bin/xclock", "-display", ":0", "-geometry", "300x300+20+20", "-update", "1", NULL };
    pid_t sc = lance(clock);
    dort(6000);
    int st; pid_t r = waitpid(sc, &st, WNOHANG);
    printf("XPROBE_CLIENT %s\n", r == 0 ? "vivant" : "mort");
    int fd = open("/tmp/xfb/Xvfb_screen0", O_RDONLY);
    if (fd < 0) { printf("XPROBE_FB absent\n"); }
    else {
        off_t n = lseek(fd, 0, SEEK_END); lseek(fd, 0, SEEK_SET);
        unsigned char *b = malloc(n); ssize_t k = 0, t; while (k < n && (t = read(fd, b + k, n - k)) > 0) k += t;
        long non_nuls = 0, blancs = 0; for (off_t i = 3200; i + 3 < k; i += 4) { if (b[i] | b[i+1] | b[i+2]) non_nuls++; if (b[i] == 255 && b[i+1] == 255 && b[i+2] == 255) blancs++; }
        printf("XPROBE_FB octets=%ld non_nuls=%ld blancs=%ld\n", (long)k, non_nuls, blancs);
    }
    kill(sc, SIGTERM); kill(sx, SIGTERM); dort(500); kill(sc, SIGKILL); kill(sx, SIGKILL);
    printf("XPROBE_FIN\n");
    return 0;
}
