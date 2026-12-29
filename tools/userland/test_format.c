/* Reconnaissance des programmes telecharges : vrais fichiers de l'hote, fichiers
 * construits, coupures et octets au hasard.
 *   cc -fsanitize=address,undefined -I userland/apps/executables tools/userland/test_format.c && ./a.out */
#include "format.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>

static uint8_t d[4096];
static void met(size_t o, uint64_t v, int n) { while (n--) { d[o++] = (uint8_t)v; v >>= 8; } }
static size_t elf(const char *interp, int type, int machine, uint64_t entree)
{
    memset(d, 0, sizeof d); memcpy(d, "\177ELF\2\1\1", 7);
    met(16, type, 2); met(18, machine, 2); met(24, entree, 8); met(32, 64, 8); met(54, 56, 2); met(56, 2, 2);
    met(64, 2, 4); met(64 + 8, 0x200, 8); met(64 + 32, 16, 8);
    size_t l = interp ? strlen(interp) + 1 : 0;
    met(120, l ? 3 : 1, 4); met(120 + 8, 0x300, 8); met(120 + 32, l, 8);
    if (l) memcpy(d + 0x300, interp, l);
    return 0x400;
}
static size_t pe(int machine, int magie, int traits, int sous_systeme)
{
    memset(d, 0, sizeof d); memcpy(d, "MZ", 2); met(60, 0x80, 4); memcpy(d + 0x80, "PE\0\0", 4);
    met(0x84, machine, 2); met(0x86, 1, 2); met(0x94, 240, 2); met(0x96, traits, 2);
    met(0x98, magie, 2); met(0x98 + 68, sous_systeme, 2);
    met(0x98 + 240 + 16, 0x200, 4); met(0x98 + 240 + 20, 0x200, 4);
    return 0x400;
}
#define EST(n, g) assert(fmt_reconnait(d, n, n).genre == (g))

int main(int argc, char **argv)
{
    size_t n = elf("/lib64/ld-linux-x86-64.so.2", 3, 62, 0x1000);
    struct format f = fmt_reconnait(d, n, n);
    assert(f.genre == FMT_LINUX && f.libc == FMT_GLIBC && !strcmp(f.interprete, "/lib64/ld-linux-x86-64.so.2"));
    for (size_t k = 0; k < n - 0x100; k++) (void)fmt_reconnait(d, k, k);
    EST(0x305, FMT_ABIME);                                       /* coupe avant la fin de l'interprete */
    /* L'interprete apres les octets examines : a relire, pas « abime ». */
    f = fmt_reconnait(d, 0x300, n);
    assert(f.genre == FMT_LINUX && f.loin == 0x300 && f.loin_l == 28 && !f.interprete[0]);
    assert(fmt_interprete(&f, d + 0x300, f.loin_l) && f.libc == FMT_GLIBC && !f.loin_l);
    f = fmt_reconnait(d, 0x300, n); assert(!fmt_interprete(&f, d + 0x300, 5) && f.genre == FMT_ABIME);
    memcpy(d + 8, "AI\2", 3); EST(n, FMT_APPIMAGE);
    n = elf("/lib/ld-musl-x86_64.so.1", 3, 62, 0x1000); assert(fmt_reconnait(d, n, n).libc == FMT_MUSL);
    n = elf(0, 2, 62, 0x1000); f = fmt_reconnait(d, n, n); assert(f.genre == FMT_LINUX && f.libc == FMT_STATIQUE);
    n = elf(0, 3, 62, 0); EST(n, FMT_BIBLIOTHEQUE);
    n = elf(0, 2, 183, 0x1000); EST(n, FMT_AUTRE_MACHINE);
    n = pe(0x8664, 0x20b, 0x22, 2); f = fmt_reconnait(d, n, n); assert(f.genre == FMT_WINDOWS && !f.console);
    EST(0x3ff, FMT_ABIME);
    n = pe(0x8664, 0x20b, 0x22, 3); assert(fmt_reconnait(d, n, n).console);
    n = pe(0x14c, 0x10b, 0x102, 2); EST(n, FMT_WINDOWS_32);
    n = pe(0xaa64, 0x20b, 0x22, 2); EST(n, FMT_AUTRE_MACHINE);
    n = pe(0x8664, 0x20b, 0x2022, 2); EST(n, FMT_BIBLIOTHEQUE);
    met(60, 0xfffffff0u, 4); EST(n, FMT_ABIME);
    memcpy(d, "#!/bin/sh\n", 10); EST(10, FMT_SCRIPT);
    memcpy(d, "bonjour", 7); EST(7, FMT_INCONNU); EST(0, FMT_INCONNU);

    srand(1);
    for (int t = 0; t < 400000; t++) {
        n = t & 1 ? elf("/lib64/ld-linux-x86-64.so.2", 3, 62, 1) : pe(0x8664, 0x20b, 0x22, 2);
        for (int k = 0; k < 6; k++) d[rand() % 0x200] = (uint8_t)rand();
        size_t m = (size_t)rand() % (n + 1);
        uint8_t *juste = malloc(m ? m : 1); memcpy(juste, d, m);
        (void)fmt_reconnait(juste, m, rand() & 1 ? m : (uint64_t)m + 100000); free(juste);
    }

    char nom[32];
    assert(fmt_nom("Mon Jeu (v2).AppImage", nom, sizeof nom) && !strcmp(nom, "Mon-Jeu-v2"));
    assert(fmt_nom("../../etc/passwd", nom, sizeof nom) && !strchr(nom, '/') && nom[0] != '.');
    assert(fmt_nom("setup.exe", nom, sizeof nom) && !strcmp(nom, "setup"));
    assert(!fmt_nom("...", nom, sizeof nom) && !fmt_nom("", nom, sizeof nom));
    assert(fmt_nom("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", nom, sizeof nom) && strlen(nom) == 31);

    for (int i = 1; i < argc; i++) {
        static uint8_t gros[1 << 16]; FILE *x = fopen(argv[i], "rb"); assert(x);
        size_t lu = fread(gros, 1, sizeof gros, x); fseek(x, 0, SEEK_END);
        f = fmt_reconnait(gros, lu, (uint64_t)ftell(x)); fclose(x);
        printf("%s genre=%d libc=%d %s\n", argv[i], f.genre, f.libc, f.interprete);
    }
    puts("test_format: OK");
}
