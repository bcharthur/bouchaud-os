// Sonde de qualification uniquement. Compte les lectures de la zone de la fixture.
#include <core/SkPixmap.h>
#include <core/SkSurface.h>
#include <cstdio>
extern "C" bool actual_read(SkSurface*, SkPixmap const&, int, int) asm("__real__ZN9SkSurface10readPixelsERK8SkPixmapii");
extern "C" bool canvas_read(SkSurface*, SkPixmap const&, int, int) asm("__wrap__ZN9SkSurface10readPixelsERK8SkPixmapii");
bool canvas_read(SkSurface* surface, SkPixmap const& dest, int x, int y)
{
    auto success = actual_read(surface, dest, x, y);
    if (surface->width() == 64 && surface->height() == 32
        && dest.width() == 8 && dest.height() == 8 && x == 4 && y == 5)
        std::fprintf(stderr, "SONDE_CANVAS_8X8 success=%d\n", success);
    return success;
}
