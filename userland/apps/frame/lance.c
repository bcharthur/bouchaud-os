/*
 * /bin/fond-frame -- prepare OpenGL, puis devient le lecteur de fonds.
 *
 * Les liens de Mesa vivent en memoire : `bopkg fige` les refait a chaque
 * demarrage depuis /home/atelier/.opengl. Le lecteur perd ensuite les droits du
 * systeme (profil « installee », src/kernel/security/profile.rs).
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

int main(void)
{
    static const char *const garde[] = {
        "BO_GUI_FD", "BO_SURFACE_FD", "BO_SURFACE_WIDTH", "BO_SURFACE_HEIGHT", "BO_SURFACE_STRIDE",
        "BO_SURFACE_TAMPONS", "BO_FOND_HAUTEUR", "BO_FOND_GRAINE",
    };
    enum { N = sizeof garde / sizeof *garde };
    static const char *const maison = "/home/atelier/Applications/.maison";
    char *v[N];
    pid_t p = fork();
    if (!p) {
        execl("/bin/bopkg", "bopkg", "fige", "/usr/share/bouchaud/opengl.liste", "/home/atelier/.opengl", (char *)0);
        _exit(127);
    }
    int s = -1;
    while (p > 0 && waitpid(p, &s, 0) < 0 && errno == EINTR) {}
    if (s) { printf("FRAME_FOND opengl indisponible statut=%d\n", s); return 1; }
    /* L'environnement du bureau designe les bibliotheques musl. */
    for (int i = 0; i < N; i++) { const char *x = getenv(garde[i]); v[i] = x ? strdup(x) : 0; }
    clearenv();
    for (int i = 0; i < N; i++) if (v[i]) setenv(garde[i], v[i], 1);
    mkdir("/home/atelier/Applications", 0755);
    mkdir(maison, 0700);
    setenv("HOME", maison, 1);
    setenv("EGL_PLATFORM", "surfaceless", 1);
    execl("/usr/lib/frame/frame-fond", "frame-fond", (char *)0);
    printf("FRAME_FOND lancement impossible errno=%d\n", errno);
    return 1;
}
