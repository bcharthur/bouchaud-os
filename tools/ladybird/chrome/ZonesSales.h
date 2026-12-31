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
// fusionnent que si dessiner ce qui les separe coute moins qu'un passage de plus.
// Prouve par `test_zones_sales.cpp`.

#include <AK/StdLibExtras.h>
#include <AK/Types.h>
#include <AK/Vector.h>
#include <LibGfx/Rect.h>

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
        u64 somme = 0;
        for (auto const& z : m_zones)
            somme += static_cast<u64>(points(z));
        return somme;
    }

    void unite(IntRect zone)
    {
        if (zone.is_empty())
            return;
        // La nouvelle zone avale ses voisines ; grandie, elle peut en atteindre d'autres.
        for (size_t i = 0; i < m_zones.size();) {
            auto const ensemble = m_zones[i].united(zone);
            if (!m_zones[i].intersects(zone) && points(ensemble) - points(zone) - points(m_zones[i]) > PASSAGE) {
                ++i;
                continue;
            }
            zone = ensemble;
            m_zones.remove(i);
            i = 0;
        }
        if (m_zones.size() < MAXIMUM) {
            m_zones.append(zone);
            return;
        }
        // Plus de place : avec celle qui gaspille le moins.
        size_t choisie = 0;
        i64 gaspillage = NumericLimits<i64>::max();
        for (size_t i = 0; i < m_zones.size(); ++i) {
            auto const perdu = points(m_zones[i].united(zone)) - points(m_zones[i]);
            if (perdu < gaspillage) {
                gaspillage = perdu;
                choisie = i;
            }
        }
        auto const ensemble = m_zones[choisie].united(zone);
        m_zones.remove(choisie);
        unite(ensemble);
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
                    unite(lecture);
                    change = true;
                    break;
                }
            }
        }
    }

private:
    static i64 points(IntRect const& z) { return static_cast<i64>(z.width()) * z.height(); }

    Vector<IntRect, MAXIMUM> m_zones;
};

}
