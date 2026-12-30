/* BOUCHAUD_EXECUTABLES_V1 -- ce qu'est un programme telecharge, d'apres son
 * CONTENU, jamais son nom. Pur : teste sur l'hote par tools/userland/test_format.c.
 * Le fichier vient du reseau : chaque lecture est bornee. */
#pragma once
#include <stddef.h>
#include <stdint.h>
#include <string.h>

enum fmt_genre {
    FMT_INCONNU,
    FMT_LINUX,          /* ELF x86-64, avec ou sans editeur de liens */
    FMT_APPIMAGE,       /* ELF x86-64 portant un systeme de fichiers squashfs */
    FMT_SCRIPT,         /* #! */
    FMT_WINDOWS,        /* PE x86-64 */
    FMT_WINDOWS_32,     /* PE i386 */
    FMT_AUTRE_MACHINE,  /* ELF ou PE d'un autre processeur */
    FMT_BIBLIOTHEQUE,   /* .so, .dll : rien a lancer */
    FMT_ABIME,
};
enum fmt_libc { FMT_STATIQUE, FMT_MUSL, FMT_GLIBC, FMT_LIBC_INCONNUE };
/* `loin`, `loin_l` : ou lire l'interprete quand il est hors des octets examines
 * (`patchelf` le pose a la fin du fichier) ; puis `fmt_interprete`. */
struct format { enum fmt_genre genre; enum fmt_libc libc; char interprete[64]; int console; uint64_t loin; uint32_t loin_l; };

static inline uint64_t fmt_lit(const uint8_t *d, size_t o, int octets)
{
    uint64_t v = 0;
    for (int i = octets; i-- > 0;) v = v << 8 | d[o + i];
    return v;
}

/* `s` : les `l` octets de l'interprete. Faux : illisible, le fichier est abime. */
static inline int fmt_interprete(struct format *f, const uint8_t *s, size_t l)
{
    if (!l || l > sizeof f->interprete || s[l - 1]) { f->genre = FMT_ABIME; return 0; }
    memcpy(f->interprete, s, l);
    f->libc = strstr(f->interprete, "/ld-musl-x86_64") ? FMT_MUSL : strstr(f->interprete, "/ld-linux-x86-64") ? FMT_GLIBC : FMT_LIBC_INCONNUE;
    f->loin_l = 0;
    return 1;
}

static inline struct format fmt_elf(const uint8_t *d, size_t n, uint64_t taille)
{
    struct format f = { FMT_ABIME, FMT_STATIQUE, "", 0, 0, 0 };
    if (n < 64) return f;
    if (d[4] != 2 || d[5] != 1 || fmt_lit(d, 18, 2) != 62) { f.genre = FMT_AUTRE_MACHINE; return f; }
    uint64_t type = fmt_lit(d, 16, 2), debut = fmt_lit(d, 32, 8), pas = fmt_lit(d, 54, 2), nb = fmt_lit(d, 56, 2);
    if ((type != 2 && type != 3) || pas != 56 || !nb || nb > 128 || debut > n || nb * pas > n - debut) return f;
    int dynamique = 0, interprete = 0;
    for (uint64_t i = 0; i < nb; i++) {
        size_t p = debut + i * pas;
        uint32_t genre = fmt_lit(d, p, 4);
        uint64_t o = fmt_lit(d, p + 8, 8), l = fmt_lit(d, p + 32, 8);
        if (o > taille || l > taille - o) return f;      /* telechargement coupe */
        if (genre == 2) dynamique = 1;
        if (genre != 3) continue;
        interprete = 1;
        if (!l || l > sizeof f.interprete) return f;
        if (o > n || l > n - o) { f.loin = o; f.loin_l = (uint32_t)l; f.libc = FMT_LIBC_INCONNUE; }
        else if (!fmt_interprete(&f, d + o, l)) return f;
    }
    /* Une bibliotheque n'a ni interprete ni point d'entree. */
    if (type == 3 && dynamique && !interprete && !fmt_lit(d, 24, 8)) f.genre = FMT_BIBLIOTHEQUE;
    else f.genre = d[8] == 'A' && d[9] == 'I' && (d[10] == 1 || d[10] == 2) ? FMT_APPIMAGE : FMT_LINUX;
    return f;
}

static inline struct format fmt_pe(const uint8_t *d, size_t n, uint64_t taille)
{
    struct format f = { FMT_ABIME, FMT_STATIQUE, "", 0, 0, 0 };
    if (n < 64) return f;
    uint64_t p = fmt_lit(d, 60, 4);
    if (p > n || n - p < 24 + 72 || memcmp(d + p, "PE\0\0", 4)) return f;
    uint64_t machine = fmt_lit(d, p + 4, 2), sections = fmt_lit(d, p + 6, 2), opt = fmt_lit(d, p + 20, 2);
    uint64_t magie = fmt_lit(d, p + 24, 2), table = p + 24 + opt;
    if (opt < 72 || !sections || sections > 96 || table > n || sections * 40 > n - table) return f;
    for (uint64_t i = 0; i < sections; i++) {
        uint64_t l = fmt_lit(d, table + i * 40 + 16, 4), o = fmt_lit(d, table + i * 40 + 20, 4);
        if (l && (o > taille || l > taille - o)) return f;
    }
    f.console = fmt_lit(d, p + 24 + 68, 2) == 3;
    if (fmt_lit(d, p + 22, 2) & 0x2000) f.genre = FMT_BIBLIOTHEQUE;
    else if (machine == 0x8664 && magie == 0x20b) f.genre = FMT_WINDOWS;
    else if (machine == 0x14c && magie == 0x10b) f.genre = FMT_WINDOWS_32;
    else f.genre = FMT_AUTRE_MACHINE;
    return f;
}

/* `d` : les `n` premiers octets du fichier ; `taille` : sa taille entiere. */
static inline struct format fmt_reconnait(const uint8_t *d, size_t n, uint64_t taille)
{
    struct format f = { FMT_INCONNU, FMT_STATIQUE, "", 0, 0, 0 };
    if (n > taille) n = taille;
    if (n >= 4 && !memcmp(d, "\177ELF", 4)) return fmt_elf(d, n, taille);
    if (n >= 2 && !memcmp(d, "MZ", 2)) return fmt_pe(d, n, taille);
    if (n >= 3 && !memcmp(d, "#!", 2)) f.genre = FMT_SCRIPT;
    return f;
}

/* Nom d'application sans danger pour un chemin : [A-Za-z0-9._-], sans point en
 * tete, extension retiree. 0 : rien d'utilisable. */
static inline int fmt_nom(const char *fichier, char *nom, size_t cap)
{
    static const char *const fins[] = { ".AppImage", ".appimage", ".exe", ".EXE", ".bin", ".run", ".sh", ".x86_64", 0 };
    size_t l = strlen(fichier), k = 0;
    for (int i = 0; fins[i]; i++) {
        size_t s = strlen(fins[i]);
        if (l > s && !strcmp(fichier + l - s, fins[i])) { l -= s; break; }
    }
    for (size_t i = 0; i < l && k + 1 < cap; i++) {
        char c = fichier[i];
        int bon = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '_' || c == '-' || (c == '.' && k);
        if (bon) nom[k++] = c;
        else if (k && nom[k - 1] != '-') nom[k++] = '-';
    }
    while (k && (nom[k - 1] == '-' || nom[k - 1] == '.')) k--;
    nom[k] = 0;
    return k > 0;
}
