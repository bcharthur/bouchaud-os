#include <core/SkPixmap.h>
#include <cstdio>
class SkSurface;
extern "C" bool actual_read(SkSurface*, SkPixmap const&, int, int) asm("__real__ZN9SkSurface10readPixelsERK8SkPixmapii");
extern "C" bool viewport_read(SkSurface*, SkPixmap const&, int, int) asm("__wrap__ZN9SkSurface10readPixelsERK8SkPixmapii");
bool viewport_read(SkSurface* surface, SkPixmap const& dst, int x, int y)
{
    static bool injected = false;
    if (!injected && dst.width() >= 1000 && dst.height() >= 500) {
        injected = true;
        std::fprintf(stderr, "SURFACE_TEST_REJECT_FIRST_VIEWPORT w=%d h=%d\n", dst.width(), dst.height());
        return false;
    }
    return actual_read(surface, dst, x, y);
}
extern "C" void recover(void*) asm("__real__ZN10Compositor12ContextState23disable_gpu_publicationEv");
extern "C" void observed_recovery(void*) asm("__wrap__ZN10Compositor12ContextState23disable_gpu_publicationEv");
void observed_recovery(void* state)
{
    std::fprintf(stderr, "SURFACE_TEST_DISABLE_GPU_PUBLICATION\n");
    recover(state);
}
