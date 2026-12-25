/*
 * /bin/fond-frame et /bin/fonds-ecran -- les deux programmes de frame-rust.
 *
 * `fond-frame`, lance par le bureau, prepare OpenGL puis devient le lecteur.
 * Les liens de Mesa vivent en memoire : `bopkg fige` les refait a chaque
 * demarrage depuis /home/atelier/.opengl.
 * `fonds-ecran`, lance par l'icone, demarre l'application (ou lui demande de se
 * rouvrir) et donne au bureau l'adresse de sa page.
 * Tous deux perdent les droits du systeme en passant sous /usr/lib/frame
 * (profil « installee », src/kernel/security/profile.rs).
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#define MAISON "/home/atelier/Applications/.maison"
/* La session, en memoire : voir `ordre.rs`. */
#define SESSION "/tmp/fonds"

/* L'environnement du bureau designe les bibliotheques musl. */
static void prepare(void)
{
    static const char *const garde[] = {
        "BO_GUI_FD", "BO_SURFACE_FD", "BO_SURFACE_WIDTH", "BO_SURFACE_HEIGHT", "BO_SURFACE_STRIDE",
        "BO_SURFACE_TAMPONS", "BO_FOND_HAUTEUR", "BO_FOND_GRAINE", "BO_ECRAN_LARGEUR", "BO_ECRAN_HAUTEUR",
    };
    enum { N = sizeof garde / sizeof *garde };
    char *v[N];
    for (int i = 0; i < N; i++) { const char *x = getenv(garde[i]); v[i] = x ? strdup(x) : 0; }
    clearenv();
    for (int i = 0; i < N; i++) if (v[i]) setenv(garde[i], v[i], 1);
    mkdir("/home/atelier/Applications", 0755);
    mkdir(MAISON, 0700);
    /* Une application n'a pas le droit de creer ces dossiers elle-meme. */
    mkdir(MAISON "/.config", 0700);
    mkdir(MAISON "/.local", 0700);
    mkdir(MAISON "/.local/share", 0700);
    mkdir(SESSION, 0700);
    setenv("HOME", MAISON, 1);
    setenv("PATH", "/usr/bin:/bin", 1);
    setenv("LANG", "C.UTF-8", 1);
    setenv("XDG_RUNTIME_DIR", SESSION, 1);
    setenv("BO_FONDS_ADRESSE", SESSION "/adresse", 1);
}

/* Un fond doit etre a l'heure, pas rapide : a la vitesse maximale, chacune de ses
 * images coutait des watts pris aux applications. Au pire, rien ne change. */
static void plafonne(uint32_t part)
{
    struct { uint32_t taille, regle; uint64_t drapeaux; int32_t gentil; uint32_t priorite;
             uint64_t duree, echeance, periode; uint32_t mini, maxi; } a = { .taille = 56, .drapeaux = 0x58, .maxi = part };
    if (syscall(SYS_sched_setattr, 0, &a, 0)) printf("FRAME_FOND plafond refuse errno=%d\n", errno);
}

static int lecteur(void)
{
    pid_t p = fork();
    if (!p) {
        execl("/bin/bopkg", "bopkg", "fige", "/usr/share/bouchaud/opengl.liste", "/home/atelier/.opengl", (char *)0);
        _exit(127);
    }
    int s = -1;
    while (p > 0 && waitpid(p, &s, 0) < 0 && errno == EINTR) {}
    if (s) { printf("FRAME_FOND opengl indisponible statut=%d\n", s); return 1; }
    prepare();
    setenv("EGL_PLATFORM", "surfaceless", 1);
    plafonne(700);
    execl("/usr/lib/frame/frame-fond", "frame-fond", (char *)0);
    printf("FRAME_FOND lancement impossible errno=%d\n", errno);
    return 1;
}

/* Au premier lancement : en francais, soixante images par seconde. */
static void premiers_reglages(void)
{
    char o[4096];
    mkdir(MAISON "/.config/frame-rust", 0700);
    int de = open("/usr/lib/frame/reglages.json", O_RDONLY);
    int vers = open(MAISON "/.config/frame-rust/settings.json", O_WRONLY | O_CREAT | O_EXCL, 0600);
    ssize_t n = de < 0 || vers < 0 ? 0 : read(de, o, sizeof o);
    if (n > 0 && write(vers, o, n) != n) printf("FONDS reglages non poses\n");
    if (de >= 0) close(de);
    if (vers >= 0) close(vers);
}

static int application(void)
{
    char adresse[256];
    prepare();
    premiers_reglages();
    int v = open(SESSION "/verrou", O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    if (v >= 0 && !flock(v, LOCK_EX | LOCK_NB)) {
        /* Personne ne sert encore la page. */
        unlink(SESSION "/adresse");
        pid_t p = fork();
        if (!p) {
            setsid();
            flock(v, LOCK_UN);
            execl("/usr/lib/frame/frame-ui", "frame-ui", (char *)0);
            _exit(127);
        }
    } else {
        int f = open(SESSION "/ouvre", O_WRONLY | O_CREAT, 0600);
        if (f >= 0) close(f);
    }
    if (v >= 0) close(v);
    for (int i = 0; i < 300; i++, usleep(100000)) {
        int f = open(SESSION "/adresse", O_RDONLY);
        if (f < 0) continue;
        ssize_t n = read(f, adresse, sizeof adresse);
        close(f);
        if (n <= 0) continue;
        if (syscall(0x424f01, adresse, n)) { printf("FONDS fenetre refusee errno=%d\n", errno); return 1; }
        return 0;
    }
    printf("FONDS l'application n'a pas demarre\n");
    return 1;
}

int main(int c, char **v)
{
    return c && strstr(v[0], "fonds-ecran") ? application() : lecteur();
}
