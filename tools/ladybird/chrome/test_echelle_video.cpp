// Preuve hote de `EchelleVideo.h` : contre un bilineaire de reference en
// flottants, vectoriel == scalaire au bit pres, bords, inversion des couleurs.
//   g++ -std=c++20 -O2 -Wall -Wextra -Werror test_echelle_video.cpp && ./a.out [--mesure]
#include "EchelleVideo.h"
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <random>

static int echecs = 0;
#define VERIFIE(c, ...) do { if (!(c)) { ++echecs; std::printf("ECHEC " __VA_ARGS__); std::printf("\n"); } } while (0)

static std::vector<uint32_t> bruit(int l, int h, unsigned graine)
{
    std::mt19937 g(graine);
    std::vector<uint32_t> v(static_cast<size_t>(l) * h);
    for (auto& p : v) p = g();
    return v;
}

static double reference(std::vector<uint32_t> const& s, int sl, int sh, int dl, int dh, int x, int y, int c)
{
    auto fx = std::clamp((x + 0.5) * sl / dl - 0.5, 0.0, sl - 1.0), fy = std::clamp((y + 0.5) * sh / dh - 0.5, 0.0, sh - 1.0);
    int x0 = static_cast<int>(fx), y0 = static_cast<int>(fy), x1 = std::min(x0 + 1, sl - 1), y1 = std::min(y0 + 1, sh - 1);
    auto v = [&](int a, int b) { return static_cast<double>(s[static_cast<size_t>(b) * sl + a] >> (8 * c) & 0xff); };
    auto wx = fx - x0, wy = fy - y0;
    return (v(x0, y0) * (1 - wx) + v(x1, y0) * wx) * (1 - wy) + (v(x0, y1) * (1 - wx) + v(x1, y1) * wx) * wy;
}

// Ce que `dessine` doit faire d'une forte reduction : des moyennes exactes de blocs de 2.
static void moyenne(std::vector<uint32_t>& s, int& sl, int& sh, int dl, int dh)
{
    while ((sl >= 2 * dl && sl >= 4) || (sh >= 2 * dh && sh >= 2)) {
        int const px = sl >= 2 * dl && sl >= 4 ? 2 : 1, py = sh >= 2 * dh && sh >= 2 ? 2 : 1, l = sl / px, h = sh / py;
        std::vector<uint32_t> d(static_cast<size_t>(l) * h);
        for (int y = 0; y < h; ++y)
            for (int x = 0; x < l; ++x)
                for (int c = 0; c < 4; ++c) {
                    unsigned total = 0;
                    for (int j = 0; j < py; ++j)
                        for (int i = 0; i < px; ++i) total += s[static_cast<size_t>(y * py + j) * sl + x * px + i] >> (8 * c) & 0xff;
                    d[static_cast<size_t>(y) * l + x] |= (total + px * py / 2) / (px * py) << (8 * c);
                }
        s = std::move(d);
        sl = l;
        sh = h;
    }
}

int main(int argc, char**)
{
    int const cas[][4] = { { 1280, 720, 1920, 1080 }, { 1920, 1080, 1918, 980 }, { 2560, 1440, 1920, 1080 }, { 640, 360, 1917, 1079 },
        { 2, 1, 33, 7 }, { 3, 5, 3, 5 }, { 17, 9, 8, 5 }, { 854, 480, 1, 1 }, { 426, 240, 1920, 1080 },
        { 1920, 1080, 958, 540 }, { 1920, 1080, 954, 536 }, { 3840, 2160, 958, 540 }, { 1920, 1080, 1900, 270 }, { 1921, 1081, 640, 360 } };
    EchelleVideo e;
    for (auto const& k : cas) {
        int sl = k[0], sh = k[1], dl = k[2], dh = k[3];
        auto s = bruit(sl, sh, 7);
        size_t const pas = dl + 3;
        std::vector<uint32_t> a(pas * dh, 0xdeadbeef), b(a), c(a);
        VERIFIE(e.dessine(s.data(), sl * 4, sl, sh, a.data(), pas * 4, dl, dh, false), "refus %dx%d", dl, dh);
        e.dessine(s.data(), sl * 4, sl, sh, b.data(), pas * 4, dl, dh, false, false);
        e.dessine(s.data(), sl * 4, sl, sh, c.data(), pas * 4, dl, dh, true);
        VERIFIE(a == b, "%dx%d->%dx%d vectoriel != scalaire", sl, sh, dl, dh);
        moyenne(s, sl, sh, dl, dh);
        double pire = 0; bool deborde = false, inverse = true;
        for (int y = 0; y < dh; ++y) {
            for (size_t x = dl; x < pas; ++x) deborde |= a[y * pas + x] != 0xdeadbeef;
            for (int x = 0; x < dl; ++x) {
                auto p = a[y * pas + x], q = c[y * pas + x];
                inverse &= q == ((p & 0xff00ff00) | (p >> 16 & 0xff) | (p & 0xff) << 16);
                if (y % 7 == 0 || dh < 50)
                    for (int o = 0; o < 4; ++o)
                        pire = std::max(pire, std::fabs((p >> (8 * o) & 0xff) - reference(s, sl, sh, dl, dh, x, y, o)));
            }
        }
        // Du bruit pur, le pire cas : 1/128 de position sur chaque axe (2 x 255/128) et deux arrondis.
        VERIFIE(pire <= 5.0, "%dx%d->%dx%d ecart %.2f", sl, sh, dl, dh, pire);
        VERIFIE(!deborde, "%dx%d->%dx%d ecrit hors de la ligne", sl, sh, dl, dh);
        VERIFIE(inverse, "%dx%d->%dx%d couleurs", sl, sh, dl, dh);
        if (sl == dl && sh == dh)
            for (int y = 0; y < dh; ++y) VERIFIE(std::memcmp(&a[y * pas], &s[static_cast<size_t>(y) * sl], dl * 4) == 0, "identite ligne %d", y);
    }
    // Un plan reduit de moitie : exact, meme vectoriel, meme sur place.
    for (auto [l, h] : { std::pair { 960, 540 }, { 480, 270 }, { 33, 3 }, { 7, 1 } }) {
        auto s = bruit(l, h, 5); // 4 l h octets : un plan de 2 l sur 2 h
        auto const* o = reinterpret_cast<uint8_t const*>(s.data());
        std::vector<uint8_t> v(static_cast<size_t>(l) * h), w(v);
        EchelleVideo::moitie_plan(o, l, h, v.data());
        EchelleVideo::moitie_plan(o, l, h, w.data(), false);
        bool exact = v == w;
        for (int y = 0; y < h; ++y)
            for (int x = 0; x < l; ++x) {
                auto const* b = o + 4 * static_cast<size_t>(l) * y + 2 * x;
                exact &= v[static_cast<size_t>(y) * l + x] == (b[0] + b[1] + b[2 * l] + b[2 * l + 1] + 2) / 4;
            }
        auto* place = reinterpret_cast<uint8_t*>(s.data());
        EchelleVideo::moitie_plan(place, l, h, place);
        exact &= std::equal(v.begin(), v.end(), place);
        VERIFIE(exact, "plan %dx%d", l, h);
    }
    std::vector<uint32_t> uni(64 * 36, 0xff336699), sortie(1920 * 1080);
    e.dessine(uni.data(), 64 * 4, 64, 36, sortie.data(), 1920 * 4, 1920, 1080, false);
    VERIFIE(std::all_of(sortie.begin(), sortie.end(), [](auto p) { return p == 0xff336699; }), "aplat altere");
    VERIFIE(!e.dessine(uni.data(), 4, 1, 1, sortie.data(), 4, 1, 1, false), "source d'un pixel acceptee");
    if (argc > 1)
        for (auto const& k : cas) {
            auto [sl, sh, dl, dh] = k;
            if (dl < 900) continue;
            auto s = bruit(sl, sh, 1);
            std::vector<uint32_t> d(static_cast<size_t>(dl) * dh);
            auto t = std::chrono::steady_clock::now();
            for (int i = 0; i < 100; ++i) e.dessine(s.data(), sl * 4, sl, sh, d.data(), dl * 4, dl, dh, true);
            std::printf("%dx%d->%dx%d %.2f ms\n", sl, sh, dl, dh, std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t).count() / 100);
        }
    if (argc > 1) {
        auto s = bruit(1920, 1080, 1);
        std::vector<uint8_t> d(1920 * 1080);
        auto t = std::chrono::steady_clock::now();
        for (int i = 0; i < 100; ++i) EchelleVideo::moitie_plan(reinterpret_cast<uint8_t*>(s.data()), 1920, 1080, d.data());
        std::printf("plan 4K->1080p %.2f ms\n", std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - t).count() / 100);
    }
    std::printf(echecs ? "%d echec(s)\n" : "echelle video : OK\n", echecs);
    return echecs != 0;
}
