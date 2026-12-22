// BOUCHAUD_FLUIDITE_V1 -- le flou en taille reduite contre le flou exact.
//
// Le code compare est celui de Ladybird (`chrome/FlouReduit.h`). Image de travail :
// damier, texte simule et degrade, 1918x200, fond opaque. Seuil : ecart moyen
// sous 1 niveau et ecart maximal sous 6 niveaux sur 255, hors de la portee du
// bord ou les deux flous lisent du vide.
#include "chrome/FlouReduit.h"
#include <core/SkBitmap.h>
#include <core/SkCanvas.h>
#include <core/SkImage.h>
#include <core/SkImageFilter.h>
#include <core/SkPixmap.h>
#include <core/SkPaint.h>
#include <core/SkSamplingOptions.h>
#include <effects/SkImageFilters.h>
#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>

// Ce que fait `DisplayListPlayerSkia::play_command(ApplyBackdropFilter)`.
static void joue_reduit(SkCanvas& c, float s)
{
    SkImageInfo info;
    size_t pas;
    auto* px = static_cast<uint32_t const*>(c.accessTopLayerPixels(&info, &pas));
    auto z = c.getDeviceClipBounds();
    auto t0 = std::chrono::steady_clock::now();
    auto f = FlouReduit::calcule(px, pas / 4, info.width(), info.height(), z.x(), z.y(), z.width(), z.height(), s);
    auto t1 = std::chrono::steady_clock::now();
    auto grand = FlouReduit::agrandit(f, z.x(), z.y(), z.width(), z.height());
    auto t2 = std::chrono::steady_clock::now();
    SkPaint p;
    p.setBlendMode(SkBlendMode::kSrc);
    auto image = SkImages::RasterFromPixmapCopy({ info.makeWH(z.width(), z.height()), grand.data(), size_t(z.width()) * 4 });
    c.drawImage(image, z.x(), z.y(), {}, &p);
    auto t3 = std::chrono::steady_clock::now();
    auto us = [](auto d) { return static_cast<long>(std::chrono::duration_cast<std::chrono::microseconds>(d).count()); };
    std::printf("   calcul_us=%ld agrandit_us=%ld pose_us=%ld\n", us(t1 - t0), us(t2 - t1), us(t3 - t2));
}

static SkBitmap joue(float s, bool exact, double& ms)
{
    SkBitmap b;
    b.allocN32Pixels(1918, 830);
    SkCanvas c(b);
    c.clear(SK_ColorWHITE);
    std::srand(7);
    for (int i = 0; i < 3000; ++i) {
        SkPaint p;
        p.setColor(SkColorSetRGB(std::rand() % 256, std::rand() % 256, std::rand() % 256));
        c.drawRect(SkRect::MakeXYWH(std::rand() % 1918, std::rand() % 830, 3 + std::rand() % 90, 2 + std::rand() % 40), p);
    }
    auto t = std::chrono::steady_clock::now();
    c.save();
    c.clipRect(SkRect::MakeXYWH(0, 300, 1918, 200), true);
    if (exact) {
        auto f = SkImageFilters::Blur(s, s, nullptr);
        c.saveLayer(SkCanvas::SaveLayerRec(nullptr, nullptr, f.get(), 0));
        c.restore();
    } else
        joue_reduit(c, s);
    c.restore();
    ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t).count();
    return b;
}

int main()
{
    int echecs = 0;
    for (float s : { 8.f, 10.f, 12.f, 16.f, 24.f, 32.f, 48.f }) {
        double exact_ms, reduit_ms;
        joue(s, true, exact_ms);
        auto a = joue(s, true, exact_ms);
        joue(s, false, reduit_ms);
        auto b = joue(s, false, reduit_ms);
        long total = 0, n = 0;
        int pire = 0;
        int const marge = static_cast<int>(3 * s);
        for (int y = 300; y < 500; ++y)
            for (int x = marge; x < 1918 - marge; ++x) {
                auto p = a.getColor(x, y), q = b.getColor(x, y);
                for (int d : { 0, 8, 16 }) {
                    int e = std::abs(static_cast<int>(p >> d & 255) - static_cast<int>(q >> d & 255));
                    pire = std::max(pire, e), total += e, ++n;
                }
            }
        double moyen = double(total) / n;
        bool ok = moyen < 1.0 && pire < 6;
        echecs += !ok;
        std::printf("%s ecart_type=%.0f exact_ms=%.2f reduit_ms=%.2f moyen=%.3f pire=%d\n", ok ? "OK" : "ECHEC", s, exact_ms, reduit_ms, moyen, pire);
    }
    return echecs != 0;
}
