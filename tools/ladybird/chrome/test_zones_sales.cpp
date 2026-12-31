// g++ -std=c++23 -O2 -fsanitize=address,undefined test_zones_sales.cpp && ./a.out
// AK et LibGfx de papier : juste ce que ZonesSales.h emploie, de meme sens.
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <random>
#include <utility>
#include <vector>

#define PAPIER
using i64 = int64_t;
using u64 = uint64_t;
using std::move;
template<typename T>
struct NumericLimits : std::numeric_limits<T> { };
template<typename T, size_t N = 0>
struct Vector : private std::vector<T> {
    using B = std::vector<T>;
    Vector() = default;
    using B::begin, B::end, B::size, B::operator[];
    bool is_empty() const { return B::empty(); }
    void append(T const& t) { B::push_back(t); }
    void remove(size_t i) { B::erase(B::begin() + static_cast<long>(i)); }
};
namespace Gfx {
struct IntPoint { int x = 0, y = 0; };
struct IntSize { int l = 0, h = 0; };
struct IntRect {
    int a = 0, b = 0, l = 0, h = 0;
    IntRect() = default;
    IntRect(int x, int y, int w, int e) : a(x), b(y), l(w), h(e) { }
    IntRect(IntPoint p, IntSize s) : a(p.x), b(p.y), l(s.l), h(s.h) { }
    int width() const { return l; }
    int height() const { return h; }
    int x() const { return a; }
    int y() const { return b; }
    int right() const { return a + l; }
    int bottom() const { return b + h; }
    bool is_empty() const { return l <= 0 || h <= 0; }
    bool intersects(IntRect const& o) const { return a < o.a + o.l && o.a < a + l && b < o.b + o.h && o.b < b + h; }
    bool contains(IntRect const& o) const { return a <= o.a && b <= o.b && a + l >= o.a + o.l && b + h >= o.b + o.h; }
    IntRect united(IntRect const& o) const
    {
        if (is_empty()) return o;
        if (o.is_empty()) return *this;
        int x = std::min(a, o.a), y = std::min(b, o.b);
        return { x, y, std::max(a + l, o.a + o.l) - x, std::max(b + h, o.b + o.h) - y };
    }
    void intersect(IntRect const& o)
    {
        int x = std::max(a, o.a), y = std::max(b, o.b), d = std::min(a + l, o.a + o.l), e = std::min(b + h, o.b + o.h);
        *this = d <= x || e <= y ? IntRect {} : IntRect { x, y, d - x, e - y };
    }
    void inflate(int haut, int droite, int bas, int gauche) { a -= gauche; b -= haut; l += gauche + droite; h += haut + bas; }
};
}
#include "ZonesSales.h"
using namespace Gfx;

int main()
{
    IntRect const page { 0, 0, 1918, 980 };
    // Le cas mesure : la video et le panneau de droite.
    ZonesSales z { IntRect { 15, 67, 1344, 757 } };
    z.unite(IntRect { 1388, 620, 500, 262 });
    assert(z.nombre() == 2 && z.englobe().width() == 1873);
    assert(z.aire() < u64(1873) * 815 * 4 / 5);
    // L'ombre du panneau deborde de seize colonnes sur la video : toujours deux zones.
    ZonesSales o { IntRect { 15, 67, 1344, 757 } };
    o.unite(IntRect { 1342, 500, 592, 420 });
    assert(o.nombre() <= 3 && o.aire() < u64(1344) * 757 + u64(592) * 420 + ZonesSales::PASSAGE);
    z.unite(page);
    assert(z.nombre() == 1 && z.aire() == u64(1918) * 980);
    // Deux petites zones voisines : un seul passage.
    ZonesSales p { IntRect { 10, 10, 20, 20 } };
    p.unite(IntRect { 60, 10, 20, 20 });
    assert(p.nombre() == 1 && ZonesSales { IntRect {} }.is_empty());

    std::mt19937 g { 7 };
    auto r = [&](int n) { return static_cast<int>(g() % static_cast<unsigned>(n)); };
    for (int tour = 0; tour < 200'000; ++tour) {
        ZonesSales s;
        std::vector<IntRect> donnees;
        for (int i = 0, n = r(12); i < n; ++i) {
            IntRect a { r(2100) - 100, r(1100) - 60, r(tour % 3 ? 300 : 1500), r(tour % 3 ? 200 : 900) };
            donnees.push_back(a);
            s.unite(a);
        }
        if (tour % 2)
            s.borde(page, 1);
        std::vector<IntRect> lectures;
        for (int i = 0, n = r(4); i < n; ++i)
            lectures.push_back({ r(1800), r(900), 1 + r(400), 1 + r(200) });
        if (tour % 2)
            s.prend_en_entier(lectures, page);
        assert(s.nombre() <= ZonesSales::MAXIMUM);
        auto const& t = s.zones();
        for (size_t i = 0; i < t.size(); ++i) {
            assert(!t[i].is_empty());
            for (size_t j = 0; j < i; ++j)
                assert(!t[i].intersects(t[j]));
            for (auto l : lectures) {
                l.intersect(page);
                assert(tour % 2 == 0 || !t[i].intersects(l) || t[i].contains(l));
            }
        }
        // Rien de ce qui a change n'est oublie.
        for (auto a : donnees) {
            if (tour % 2)
                a.intersect(page);
            if (a.is_empty())
                continue;
            // Les zones sont disjointes : ce qu'elles en couvrent s'additionne.
            i64 couvert = 0;
            for (auto q : t) {
                q.intersect(a);
                couvert += i64(q.width()) * q.height();
            }
            assert(couvert == i64(a.width()) * a.height());
        }
    }
    puts("ZONES_SALES_OK");
}
