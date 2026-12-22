// BOUCHAUD_FLUIDITE_V1 -- le flou en taille reduite contre le vrai gaussien.
// EXIGE: skia
//
// Le code compare est celui de Ladybird (`chrome/FlouReduit.h`). Image de travail :
// 3 000 rectangles colores, 1918x200, fond opaque.
//
// CSS demande un gaussien. Le flou de Skia en est une approximation (jusqu'a 8
// niveaux d'ecart) : il ne peut pas servir de reference. Le gaussien est calcule
// ici en double precision. Seuils sur 255 : ecart moyen sous 0,5 et maximal sous
// 2, et jamais plus loin du gaussien que Skia.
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
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <vector>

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

enum class Flou { Aucun, Skia, Reduit };

static SkBitmap joue(float s, Flou flou, double& ms)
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
    if (flou == Flou::Aucun)
        return b;
    auto t = std::chrono::steady_clock::now();
    c.save();
    c.clipRect(SkRect::MakeXYWH(0, 300, 1918, 200), true);
    if (flou == Flou::Skia) {
        auto f = SkImageFilters::Blur(s, s, nullptr);
        c.saveLayer(SkCanvas::SaveLayerRec(nullptr, nullptr, f.get(), 0));
        c.restore();
    } else
        joue_reduit(c, s);
    c.restore();
    ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t).count();
    return b;
}

// Les lignes 300 a 499 de `b`, floutees ; trois voies par pixel.
static std::vector<double> gaussien(SkBitmap const& b, double s)
{
    int const l = b.width(), r = static_cast<int>(std::ceil(4 * s));
    std::vector<double> noyau(r + 1), milieu(l * 200 * 3), sortie(l * 200 * 3);
    double total = 0;
    for (int i = 0; i <= r; ++i)
        noyau[i] = std::exp(-i * i / (2 * s * s)), total += i ? 2 * noyau[i] : noyau[i];
    for (auto& n : noyau)
        n /= total;
    for (int y = 0; y < 200; ++y)
        for (int d = -r; d <= r; ++d)
            for (int x = 0; x < l; ++x) {
                auto p = b.getColor(x, std::clamp(300 + y + d, 0, b.height() - 1));
                for (int v = 0; v < 3; ++v)
                    milieu[(y * l + x) * 3 + v] += noyau[std::abs(d)] * (p >> 8 * v & 255);
            }
    for (int y = 0; y < 200; ++y)
        for (int x = 0; x < l; ++x)
            for (int d = -r; d <= r; ++d)
                for (int v = 0; v < 3; ++v)
                    sortie[(y * l + x) * 3 + v] += noyau[std::abs(d)] * milieu[(y * l + std::clamp(x + d, 0, l - 1)) * 3 + v];
    return sortie;
}

struct Ecart {
    double moyen = 0, pire = 0;
};

static Ecart ecart(SkBitmap const& b, std::vector<double> const& juste, int marge)
{
    Ecart e;
    long n = 0;
    for (int y = 0; y < 200; ++y)
        for (int x = marge; x < b.width() - marge; ++x)
            for (int v = 0; v < 3; ++v, ++n) {
                double d = std::abs((b.getColor(x, 300 + y) >> 8 * v & 255) - juste[(y * b.width() + x) * 3 + v]);
                e.moyen += d, e.pire = std::max(e.pire, d);
            }
    e.moyen /= n;
    return e;
}

int main()
{
    int echecs = 0;
    for (float s : { 8.f, 10.f, 12.f, 16.f, 24.f, 32.f, 48.f }) {
        double rien, skia_ms, reduit_ms;
        auto juste = gaussien(joue(s, Flou::Aucun, rien), s);
        joue(s, Flou::Skia, skia_ms);
        auto skia = ecart(joue(s, Flou::Skia, skia_ms), juste, static_cast<int>(4 * s));
        joue(s, Flou::Reduit, reduit_ms);
        auto reduit = ecart(joue(s, Flou::Reduit, reduit_ms), juste, static_cast<int>(4 * s));
        bool ok = reduit.moyen < 0.5 && reduit.pire < 2 && reduit.moyen <= skia.moyen && reduit.pire <= skia.pire;
        echecs += !ok;
        std::printf("%s ecart_type=%.0f skia_ms=%.2f reduit_ms=%.2f reduit=%.3f/%.1f skia=%.3f/%.1f\n", ok ? "OK" : "ECHEC", s, skia_ms, reduit_ms, reduit.moyen, reduit.pire, skia.moyen, skia.pire);
    }
    return echecs != 0;
}
