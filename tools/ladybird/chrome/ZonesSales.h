/*
 * Bouchaud OS -- ce qui a change dans une image, en quelques rectangles separes.
 * BOUCHAUD_ZONES_SALES_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// Releve sur le Trigkey (YouTube, video et panneau anime a droite, 2026-12-31) : un seul
// rectangle englobait les deux, donc presque toute la page. 11,2 ms de dessin par image,
// contre 1,5 a 4,2 pour la video seule. Les zones restent disjointes ; deux zones ne
// fusionnent que si dessiner ce qui les separe coute moins qu'un passage de plus. Un
// rectangle donne peut finir reparti sur plusieurs zones ; jamais une lecture de flou.
// Prouve par `test_zones_sales.cpp`.

// Le banc hote apporte ses propres types.
#if __has_include(<AK/Vector.h>)
#    include <AK/StdLibExtras.h>
#    include <AK/Types.h>
#    include <AK/Vector.h>
#    include <LibGfx/Rect.h>
#endif

namespace Gfx {

class ZonesSales {
public:
    static constexpr size_t MAXIMUM = 4;
    /// Un passage de plus : 0,3 ms, soit cinquante mille points de page.
    static constexpr i64 PASSAGE = 50'000;

    ZonesSales() = default;
    ZonesSales(IntRect zone) { unite(zone); }
    ZonesSales(IntPoint coin, IntSize taille)
        : ZonesSales(IntRect { coin, taille })
    {
    }

    Vector<IntRect, MAXIMUM> const& zones() const { return m_zones; }
    size_t nombre() const { return m_zones.size(); }
    bool is_empty() const { return m_zones.is_empty(); }

    IntRect englobe() const
    {
        IntRect tout;
        for (auto const& z : m_zones)
            tout = tout.is_empty() ? z : tout.united(z);
        return tout;
    }

    u64 aire() const
    {
        return static_cast<u64>(somme(m_zones));
    }

    /// Une zone qui en chevauche d'autres perd ce qu'elles couvrent deja : le rectangle
    /// commun a la video et a l'ombre du panneau voisin, seize colonnes, coutait la page.
    void unite(IntRect zone)
    {
        if (zone.is_empty())
            return;
        Vector<IntRect, 16> restes;
        restes.append(zone);
        for (auto const& z : m_zones) {
            Vector<IntRect, 16> suite;
            for (auto const& r : restes)
                sans(r, z, suite);
            restes = move(suite);
        }
        Vector<IntRect, 16> toutes;
        for (auto const& z : m_zones)
            toutes.append(z);
        for (auto const& r : restes)
            toutes.append(r);
        // Les deux qui gaspillent le moins, tant qu'un passage de plus coute davantage.
        while (toutes.size() > 1) {
            size_t premiere = 0;
            size_t seconde = 1;
            i64 gaspillage = NumericLimits<i64>::max();
            auto const avant = somme(toutes);
            for (size_t i = 0; i < toutes.size(); ++i) {
                for (size_t j = i + 1; j < toutes.size(); ++j) {
                    // Reunies, elles peuvent en avaler d'autres : tout compte.
                    auto essai = toutes;
                    avale(essai, toutes[i].united(toutes[j]));
                    auto const perdu = somme(essai) - avant;
                    if (perdu < gaspillage) {
                        gaspillage = perdu;
                        premiere = i;
                        seconde = j;
                    }
                }
            }
            if (gaspillage > PASSAGE && toutes.size() <= MAXIMUM)
                break;
            avale(toutes, toutes[premiere].united(toutes[seconde]));
        }
        m_zones = {};
        for (auto const& z : toutes)
            m_zones.append(z);
    }

    void unite(ZonesSales const& autres)
    {
        for (auto const& z : autres.m_zones)
            unite(z);
    }

    /// Un point de plus sur chaque bord (anticrenelage), sans sortir de `limite`.
    void borde(IntRect limite, int marge)
    {
        auto const anciennes = move(m_zones);
        m_zones = {};
        for (auto z : anciennes) {
            z.inflate(marge, marge, marge, marge);
            z.intersect(limite);
            unite(z);
        }
    }

    /// Une zone qui touche une de ces lectures la prend en entier (flou d'arriere-plan).
    template<typename Lectures>
    void prend_en_entier(Lectures const& lectures, IntRect limite)
    {
        for (bool change = true; change;) {
            change = false;
            for (auto lecture : lectures) {
                lecture.intersect(limite);
                for (auto const& z : m_zones) {
                    if (!z.intersects(lecture) || z.contains(lecture))
                        continue;
                    avale(m_zones, lecture);
                    change = true;
                    break;
                }
            }
        }
    }

private:
    static i64 points(IntRect const& z) { return static_cast<i64>(z.width()) * z.height(); }

    template<typename Zones>
    static i64 somme(Zones const& zones)
    {
        i64 total = 0;
        for (auto const& z : zones)
            total += points(z);
        return total;
    }

    /// `zone` sans `autre` : au plus quatre morceaux disjoints.
    static void sans(IntRect zone, IntRect const& autre, Vector<IntRect, 16>& morceaux)
    {
        if (!zone.intersects(autre)) {
            morceaux.append(zone);
            return;
        }
        auto commun = zone;
        commun.intersect(autre);
        auto ajoute = [&](int gauche, int haut, int droite, int bas) {
            if (droite > gauche && bas > haut)
                morceaux.append(IntRect { gauche, haut, droite - gauche, bas - haut });
        };
        ajoute(zone.x(), zone.y(), zone.right(), commun.y());
        ajoute(zone.x(), commun.bottom(), zone.right(), zone.bottom());
        ajoute(zone.x(), commun.y(), commun.x(), commun.bottom());
        ajoute(commun.right(), commun.y(), zone.right(), commun.bottom());
    }

    /// `zone` entre d'un seul tenant, avec toutes celles qu'elle touche.
    template<typename Zones>
    static void avale(Zones& zones, IntRect zone)
    {
        for (size_t i = 0; i < zones.size();) {
            if (!zones[i].intersects(zone)) {
                ++i;
                continue;
            }
            zone = zone.united(zones[i]);
            zones.remove(i);
            i = 0;
        }
        zones.append(zone);
    }

    Vector<IntRect, MAXIMUM> m_zones;
};

}
