/* musl-gcc -O2 -static tools/ci/test_xbridge_pixels.c -o /tmp/test-xbridge */
#define main xbridge_main
#include "../../userland/apps/xbridge/xbridge.c"
#undef main
#include <assert.h>

int main(void)
{
    /* Pas source et destination distincts, debut XWD non aligne sur 16. */
    uint32_t source[1 + 3 * 13] = {0}, cible[3 * 14] = {0};
    pixels = (const uint8_t *)(source + 1);
    surf = cible;
    fb_pas = 13 * 4; stride = 14 * 4;
    fb_l = vw = 12; fb_h = vh = 3;
    assert(recopie() && !gauche && !haut && droite == 12 && bas == 3);
    assert(!recopie() && !non_nuls());
    source[1 + 13 + 6] = 0xff123456;
    assert(recopie() && gauche == 4 && haut == 1 && droite == 8 && bas == 2);
    assert(cible[14 + 6] == 0xff123456 && non_nuls() == 1);
    source[1 + 13 + 6] = 0x00123456;
    assert(!recopie());
    source[1] = 1; source[1 + 26 + 11] = 2;
    assert(recopie() && !gauche && !haut && droite == 12 && bas == 3);
    assert(cible[12] == 0 && cible[28 + 11] == 0xff000002);
    vw = 8; vh = 2;
    source[1 + 26 + 11] = 3;
    assert(!recopie());
    vw = 12; vh = 3;
    assert(recopie() && gauche == 8 && haut == 2 && droite == 12 && bas == 3);
    uint8_t e[32] = {0};
    put16(e + 16, 5); put16(e + 18, 1); put16(e + 20, 2); put16(e + 22, 1);
    note_degat(e);
    assert(x0 == 4 && x1 == 8 && y0 == 1 && y1 == 2);
    source[1 + 13 + 6] = 4;
    assert(recopie_zone(x0, y0, x1, y1) && cible[14 + 6] == 0xff000004);
    put16(e + 16, 0xffff); put16(e + 18, 0);
    note_degat(e);
    assert(!x0 && !y0 && x1 == 8 && y1 == 2);
    pixels = NULL;
    fb = memfd_create("xwd", 0);
    fb_debut = 4;
    assert(write(fb, source, sizeof source) == sizeof source);
    assert(!recopie());
    assert(pwrite(fb, &source[0], 4, 4) == 4);
    assert(recopie() && cible[0] == 0xff000000);
    assert(!ftruncate(fb, 8) && !recopie());
    puts("XBRIDGE_PIXELS_OK");
}
