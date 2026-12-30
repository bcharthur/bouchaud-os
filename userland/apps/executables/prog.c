/*
 * PROG -- installer et lancer un programme telecharge (Linux ou Windows).
 *
 *   prog quoi FICHIER       dit ce que c'est, d'apres son contenu
 *   prog installe FICHIER   le copie dans /home/atelier/Applications/NOM
 *   prog retire NOM         l'efface
 *   prog pret NOM           0 s'il peut etre lance, sinon dit ce qui manque
 *   app-NOM                 (lien vers ce programme) le lance
 *
 * Tant qu'il est dans Téléchargements, un programme n'a que le profil « non
 * fiable » (src/kernel/security/profile.rs). L'installer est le geste par
 * lequel l'utilisateur lui donne celui d'une application ordinaire.
 *
 * Sortie : une phrase en francais, prete a etre affichee par Logiciels.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <ftw.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#include "format.h"

static const char *racine(void)
{
    const char *r = getenv("PROG_RACINE");
    /* Le volume durable de l'atelier ; /persist est borne a 64 Mio. */
    return r ? r : access("/home/atelier", W_OK) == 0 ? "/home/atelier/Applications" : "/Applications";
}
static const char *liens(void) { const char *l = getenv("PROG_LIENS"); return l ? l : "/usr/bin"; }
static int echec(const char *m) { printf("%s\n", m); return 1; }

static int lit_format(const char *chemin, struct format *f)
{
    static uint8_t tete[1 << 16];
    struct stat s;
    int fd = open(chemin, O_RDONLY | O_CLOEXEC);
    if (fd < 0 || fstat(fd, &s) || !S_ISREG(s.st_mode)) { if (fd >= 0) close(fd); return -1; }
    size_t n = 0;
    for (ssize_t k; n < sizeof tete && (k = read(fd, tete + n, sizeof tete - n)) > 0;) n += (size_t)k;
    *f = fmt_reconnait(tete, n, (uint64_t)s.st_size);
    if (f->loin_l) {
        uint32_t l = f->loin_l;     /* 64 octets au plus */
        if (pread(fd, tete, l, (off_t)f->loin) == (ssize_t)l) fmt_interprete(f, tete, l);
        else f->genre = FMT_ABIME;
    }
    close(fd);
    return 0;
}

static const char *wine(void)
{
    static const char *const ou[] = { "/usr/bin/wine", "/usr/bin/wine64", 0 };
    for (int i = 0; ou[i]; i++) if (!access(ou[i], X_OK)) return ou[i];
    return 0;
}

/* Ce qui empeche de le lancer ici, ou NULL. */
static const char *manque(const struct format *f)
{
    switch (f->genre) {
    case FMT_LINUX: case FMT_APPIMAGE:
        if (!f->interprete[0] || !access(f->interprete, X_OK)) return 0;
        return f->libc == FMT_GLIBC ? "Il manque la bibliothèque système glibc." : "Il manque l'éditeur de liens de ce programme.";
    case FMT_SCRIPT: return access("/bin/sh", X_OK) ? "Il manque un interpréteur de commandes." : 0;
    case FMT_WINDOWS: case FMT_WINDOWS_32: return wine() ? 0 : "Il faut d'abord installer le paquet wine.";
    case FMT_AUTRE_MACHINE: return "Programme prévu pour un autre processeur.";
    case FMT_BIBLIOTHEQUE: return "C'est une bibliothèque, pas un programme.";
    case FMT_ABIME: return "Fichier incomplet ou abîmé : téléchargez-le à nouveau.";
    default: return "Ce fichier n'est pas un programme.";
    }
}
static const char *genre_fr(const struct format *f)
{
    static const char *const g[] = { "inconnu", "programme Linux", "AppImage Linux", "script", "programme Windows",
        "programme Windows 32 bits", "autre processeur", "bibliothèque", "abîmé" };
    return g[f->genre];
}

static int efface(const char *p, const struct stat *s, int t, struct FTW *w) { (void)s; (void)t; (void)w; return remove(p); }
static int efface_tout(const char *d) { return nftw(d, efface, 16, FTW_DEPTH | FTW_PHYS); }

static int copie(const char *de, const char *vers)
{
    char tmp[600];
    snprintf(tmp, sizeof tmp, "%s.partiel", vers);
    int a = open(de, O_RDONLY | O_CLOEXEC), b = open(tmp, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0700), ok = a >= 0 && b >= 0;
    static char t[1 << 18];
    for (ssize_t n; ok && (n = read(a, t, sizeof t)) != 0;) {
        if (n < 0) { ok = 0; break; }
        for (ssize_t o = 0; o < n;) {
            ssize_t k = write(b, t + o, (size_t)(n - o));
            if (k <= 0) { ok = 0; break; }
            o += k;
        }
    }
    if (ok && (fchmod(b, 0755) || fsync(b))) ok = 0;
    if (a >= 0) close(a);
    if (b >= 0 && close(b)) ok = 0;
    if (ok && rename(tmp, vers)) ok = 0;
    if (!ok) unlink(tmp);
    return ok;
}

static int nom_sur(const char *nom) { char n[80]; return fmt_nom(nom, n, sizeof n) && !strcmp(n, nom); }

static int lie(const char *nom)
{
    char l[200], moi[300];
    ssize_t k = readlink("/proc/self/exe", moi, sizeof moi - 1);
    snprintf(moi + (k > 0 ? k : 0), sizeof moi - (size_t)(k > 0 ? k : 0), "%s", k > 0 ? "" : "/bin/prog");
    mkdir("/usr", 0755);
    mkdir(liens(), 0755);
    snprintf(l, sizeof l, "%s/app-%s", liens(), nom);
    unlink(l);
    return symlink(moi, l);
}

static int installe(const char *fichier)
{
    struct format f;
    char nom[80], d[300], p[400];
    const char *base = strrchr(fichier, '/');
    if (lit_format(fichier, &f)) return echec("Fichier illisible.");
    if (!fmt_nom(base ? base + 1 : fichier, nom, sizeof nom)) return echec("Nom de fichier inutilisable.");
    const char *m = manque(&f);
    int lancable = f.genre >= FMT_LINUX && f.genre <= FMT_WINDOWS_32;
    if (!lancable) return echec(m);
    mkdir(racine(), 0755);
    snprintf(d, sizeof d, "%s/%s", racine(), nom);
    if (mkdir(d, 0755) && errno != EEXIST) return echec("Impossible de créer le dossier de l'application.");
    snprintf(p, sizeof p, "%s/programme", d);
    if (!copie(fichier, p)) { efface_tout(d); return echec("Copie impossible : espace insuffisant ?"); }
    if (f.genre == FMT_APPIMAGE && !m) {
        /* Sans FUSE, une AppImage sait se deplier elle-meme. Elle n'a pas le
         * droit d'ecrire parmi les programmes : elle depose, on range. */
        char depot[320], de[400], vers[400];
        snprintf(depot, sizeof depot, "%s/.depot", racine());
        snprintf(de, sizeof de, "%s/squashfs-root", depot);
        snprintf(vers, sizeof vers, "%s/squashfs-root", d);
        efface_tout(depot);
        efface_tout(vers);
        if (mkdir(depot, 0700)) { efface_tout(d); return echec("Impossible de préparer le dépliage."); }
        pid_t e = fork();
        int st = 1;
        if (!e) {
            int nul = open("/dev/null", O_WRONLY);
            if (nul >= 0) dup2(nul, 1);
            if (chdir(depot)) _exit(126);
            execl(p, p, "--appimage-extract", (char *)0);
            _exit(127);
        }
        int rate = e < 0 || waitpid(e, &st, 0) != e || st || rename(de, vers);
        efface_tout(depot);
        if (rate) { efface_tout(d); return echec("Cette AppImage n'a pas pu être dépliée."); }
    }
    if (lie(nom)) return echec("Application copiée, mais son lanceur n'a pas pu être créé.");
    if (m) printf("%s installé (%s). %s\n", nom, genre_fr(&f), m);
    else printf("%s installé (%s).\n", nom, genre_fr(&f));
    return 0;
}

static int retire(const char *nom)
{
    char p[400];
    if (!nom_sur(nom)) return echec("Nom refusé.");
    snprintf(p, sizeof p, "%s/app-%s", liens(), nom);
    unlink(p);
    snprintf(p, sizeof p, "%s/%s", racine(), nom);
    if (efface_tout(p)) return echec("Cette application n'est pas installée.");
    printf("%s désinstallé.\n", nom);
    return 0;
}

static int pret(const char *nom)
{
    struct format f;
    char p[400];
    if (!nom_sur(nom)) return echec("Nom refusé.");
    snprintf(p, sizeof p, "%s/%s/programme", racine(), nom);
    if (lit_format(p, &f)) return echec("Cette application n'est pas installée.");
    const char *m = manque(&f);
    if (m) return echec(m);
    /* Les liens vivent en memoire : refaits a chaque demarrage. */
    return lie(nom) ? echec("Lanceur impossible à créer.") : 0;
}

/* Le serveur d'affichage est un tampon en memoire : il ne sait pas recevoir
 * l'image d'une carte. VirtualGL dessine sur le noeud de rendu et y depose
 * l'image finie. Noms nus : le chargeur musl ne les trouve pas et les ignore. */
static void carte_graphique(void)
{
    if (access("/dev/dri/renderD128", R_OK | W_OK) || access("/lib/x86_64-linux-gnu/libvglfaker.so", R_OK)) return;
    setenv("LD_PRELOAD", "libdlfaker.so:libvglfaker.so", 1);
    setenv("VGL_DISPLAY", "egl", 1);
    setenv("VGL_COMPRESS", "proxy", 1);
    setenv("VGL_LOGO", "0", 1);
}

/* BOUCHAUD_VULKAN_INSTALLE_V1 : la carte AMD, sinon le processeur. L'image
 * passe par la memoire (le serveur X n'a pas de carte) et se copie avec le
 * moteur 3D : le noyau n'offre pas le moteur de copie aux programmes. */
static void vulkan(void)
{
    setenv("VK_DRIVER_FILES", "/usr/share/vulkan/icd.d/radeon_icd.json:/usr/share/vulkan/icd.d/lvp_icd.json", 1);
    setenv("MESA_VK_WSI_DEBUG", "sw", 1);
    setenv("RADV_DEBUG", "nodma", 1);
}

static int lance(const char *nom, char **argv)
{
    struct format f;
    static char d[300], p[400], v[400];
    if (!nom_sur(nom)) return echec("Nom refusé.");
    snprintf(d, sizeof d, "%s/%s", racine(), nom);
    snprintf(p, sizeof p, "%s/programme", d);
    if (lit_format(p, &f)) return echec("Cette application n'est pas installée.");
    const char *m = manque(&f);
    if (m) return echec(m);
    if (chdir(d)) return echec("Dossier de l'application inaccessible.");
    /* Reglages et sauvegardes : durables, et gardes apres une desinstallation. */
    static char maison[320];
    snprintf(maison, sizeof maison, "%s/.maison", racine());
    mkdir(maison, 0700);
    setenv("HOME", maison, 1);
    if (f.genre == FMT_WINDOWS || f.genre == FMT_WINDOWS_32) {
        const char *w = wine();
        snprintf(v, sizeof v, "%s/%s", racine(), ".wine");
        setenv("WINEPREFIX", v, 0);
        /* Sans ces deux modules (.NET, moteur HTML), Wine arrete le premier
         * lancement sur une question ; ces programmes-la ne sont pas pris en charge. */
        setenv("WINEDLLOVERRIDES", "mscoree,mshtml=", 0);
        setenv("WINEDEBUG", "fixme-all", 0);
        char *a[] = { (char *)w, p, 0 };
        execv(w, a);
    } else {
        if (f.genre == FMT_APPIMAGE) {
            snprintf(v, sizeof v, "%s/squashfs-root", d);
            setenv("APPDIR", v, 1); setenv("APPIMAGE", p, 1);
            snprintf(p, sizeof p, "%.380s/AppRun", v);
        }
        argv[0] = p;
        carte_graphique();
        vulkan();
        execv(p, argv);
    }
    fprintf(stderr, "PROG_LANCE nom=%s errno=%d\n", nom, errno);
    return echec("Le programme n'a pas pu démarrer.");
}

/* L'environnement du bureau decrit la machine nue : bibliotheques musl, Qt et
 * SDL sur le framebuffer, Python du systeme. Un programme Linux ordinaire y
 * prendrait la mauvaise libz et n'ouvrirait aucune fenetre : ne passe que ce
 * qui vaut partout. */
static void environnement(void)
{
    static const char *const garde[] = {
        "DISPLAY", "PATH", "HOME", "USER", "SHELL", "TERM", "LANG", "TMPDIR",
        "XDG_RUNTIME_DIR", "FONTCONFIG_FILE", "PROG_RACINE", "PROG_LIENS",
    };
    char *v[sizeof garde / sizeof *garde];
    for (size_t i = 0; i < sizeof v / sizeof *v; i++) {
        const char *x = getenv(garde[i]);
        v[i] = x ? strdup(x) : NULL;
    }
    clearenv();
    for (size_t i = 0; i < sizeof v / sizeof *v; i++) if (v[i]) setenv(garde[i], v[i], 1);
}

int main(int argc, char **argv)
{
    const char *moi = strrchr(argv[0], '/');
    moi = moi ? moi + 1 : argv[0];
    environnement();
    if (!strncmp(moi, "app-", 4)) return lance(moi + 4, argv);
    if (argc == 3 && !strcmp(argv[1], "quoi")) {
        struct format f;
        if (lit_format(argv[2], &f)) return echec("Fichier illisible.");
        const char *m = manque(&f);
        printf("%s%s%s\n", genre_fr(&f), m ? " : " : "", m ? m : "");
        return m != 0;
    }
    if (argc == 3 && !strcmp(argv[1], "installe")) return installe(argv[2]);
    if (argc == 3 && !strcmp(argv[1], "retire")) return retire(argv[2]);
    if (argc == 3 && !strcmp(argv[1], "pret")) return pret(argv[2]);
    fprintf(stderr, "usage : prog quoi|installe FICHIER ; prog retire|pret NOM\n");
    return 2;
}
