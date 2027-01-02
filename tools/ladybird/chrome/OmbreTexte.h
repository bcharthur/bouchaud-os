/*
 * Bouchaud OS -- l'ombre d'un texte, floutee une fois.
 * BOUCHAUD_OMBRE_TEXTE_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// Les cinq etiquettes du lecteur de YouTube coutaient 840 us a CHAQUE image de la video
// (Trigkey, 2026-12-31) : leur flou etait refait a l'identique. Il est garde ici, avec
// tout ce dont il depend ; une ombre differente en quoi que ce soit est une autre ombre.
// `test_ombre_texte.cpp` exige les memes octets que le dessin direct.

#include <algorithm>
#include <cmath>
#include <core/SkCanvas.h>
#include <core/SkColorFilter.h>
#include <core/SkFont.h>
#include <core/SkImage.h>
#include <core/SkSurface.h>
#include <core/SkSurfaceProps.h>
#include <cstddef>
#include <cstdint>
#include <span>
#include <vector>

class OmbresDeTexte {
public:
    static constexpr size_t GARDEES_MAX = 32;
    static constexpr int64_t PIXELS_MAX = 128 * 1024;

    /// Tout ce qui fait l'ombre, sauf la police et les lettres.
    struct Forme {
        SkIRect zone; // les lettres, large : la limite du calque
        SkPoint ou;
        float echelle;
        float sigma;
        SkColor couleur;
        float ascendante { 0 };
        bool operator==(Forme const&) const = default;
    };

    /// Pose l'ombre que `dessine(toile)` peindrait SANS sa teinte, et la teinte : appliquee
    /// avant d'etre gardee, elle s'arrondirait une fois de plus. Faux : rien n'est pose, a dessiner
    /// directement (page tournee, agrandie ou a cheval sur les pixels, ombre immense).
    template<typename Dessine>
    bool pose(SkCanvas& toile, SkFont const& police, std::span<std::byte const> lettres, Forme const& forme, Dessine&& dessine)
    {
        auto const m = toile.getTotalMatrix();
        if (!m.isTranslate() || m.getTranslateX() != std::floor(m.getTranslateX()) || m.getTranslateY() != std::floor(m.getTranslateY()))
            return false;
        // Le flou sort de la limite du calque : trois ecarts types, et l'arrondi.
        auto const deborde = static_cast<int>(std::ceil(std::min(forme.sigma, 1000.f) * 3)) + 2;
        auto const zone = forme.zone.makeOutset(deborde, deborde);
        if (zone.isEmpty() || zone.width64() * zone.height64() > PIXELS_MAX)
            return false;
        SkPaint teinte;
        teinte.setColorFilter(SkColorFilters::Blend(forme.couleur, SkBlendMode::kSrcIn));
        ++m_heure;
        for (auto& o : m_ombres) {
            if (o.forme == forme && o.police == police && std::ranges::equal(o.lettres, lettres)) {
                o.vue = m_heure;
                toile.drawImage(o.image, zone.x(), zone.y(), {}, &teinte);
                return true;
            }
        }
        auto surface = SkSurfaces::Raster(SkImageInfo::MakeN32Premul(zone.width(), zone.height()));
        if (!surface)
            return false;
        surface->getCanvas()->translate(-zone.x(), -zone.y());
        dessine(*surface->getCanvas());
        Ombre neuve { forme, police, { lettres.begin(), lettres.end() }, surface->makeImageSnapshot(), m_heure };
        toile.drawImage(neuve.image, zone.x(), zone.y(), {}, &teinte);
        if (m_ombres.size() < GARDEES_MAX)
            m_ombres.push_back(std::move(neuve));
        else
            *std::ranges::min_element(m_ombres, {}, &Ombre::vue) = std::move(neuve);
        return true;
    }

private:
    struct Ombre {
        Forme forme;
        SkFont police;
        std::vector<std::byte> lettres;
        sk_sp<SkImage> image;
        uint64_t vue;
    };
    std::vector<Ombre> m_ombres;
    uint64_t m_heure { 0 };
};
