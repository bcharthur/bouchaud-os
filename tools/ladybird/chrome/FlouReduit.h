/*
 * Bouchaud OS -- flou gaussien large, calcule en taille reduite.
 * BOUCHAUD_FLUIDITE_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// Un flou large n'a plus de detail fin : le calculer sur une image `echelle`
// fois plus petite, puis l'agrandir en lineaire, donne le meme resultat a
// moins d'un niveau pres (`test_flou_reduit.cpp`), pour une fraction du cout.
// Moyenne par blocs, puis gaussien separable. La moyenne et l'interpolation
// etalent deja un peu : leur variance est retiree de celle du gaussien.
//
// Aucune dependance : le banc de l'hote compile ce fichier tel quel.

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace FlouReduit {

struct Image {
    int echelle { 1 };
    // Origine et taille en blocs ; l'origine en pixels vaut `x * echelle`.
    int x { 0 }, y { 0 }, largeur { 0 }, hauteur { 0 };
    std::vector<uint32_t> pixels;
};

/// 1 : trop fin pour etre reduit sans que cela se voie.
inline int echelle_pour(float ecart_type)
{
    return ecart_type >= 32 ? 8 : ecart_type >= 16 ? 4 : ecart_type >= 8 ? 2 : 1;
}

/// `source` : pixels 32 bits premultiplies de toute la surface (`pas` en
/// pixels). Rend l'image reduite et floutee qui couvre la zone demandee, avec
/// un bloc de marge pour l'interpolation. Hors de la surface, le bord est prolonge.
inline Image calcule(uint32_t const* source, size_t pas, int surface_l, int surface_h,
    int zone_x, int zone_y, int zone_l, int zone_h, float ecart_type)
{
    int const e = echelle_pour(ecart_type);
    float const variance = ecart_type * ecart_type / float(e * e) - (1.f - 1.f / float(e * e)) / 12.f - 1.f / 6.f;
    float const s = std::sqrt(std::max(variance, 0.05f));
    int const rayon = static_cast<int>(std::ceil(3.f * s));

    auto plancher = [](int v, int d) { return v >= 0 ? v / d : -((-v + d - 1) / d); };
    Image r;
    r.echelle = e;
    r.x = plancher(zone_x, e) - 1;
    r.y = plancher(zone_y, e) - 1;
    r.largeur = plancher(zone_x + zone_l - 1, e) + 2 - r.x;
    r.hauteur = plancher(zone_y + zone_h - 1, e) + 2 - r.y;

    // 1. Moyenne par blocs, la zone elargie du rayon. Quatre voies de 16 bits.
    int const gl = r.largeur + 2 * rayon, gh = r.hauteur + 2 * rayon;
    std::vector<float> grille(static_cast<size_t>(gl) * gh * 4);
    std::vector<uint32_t> sommes(static_cast<size_t>(gl) * 4);
    int const blocs_l = (surface_l + e - 1) / e, blocs_h = (surface_h + e - 1) / e;
    int const bx0 = std::clamp(r.x - rayon, 0, blocs_l - 1), bx1 = std::clamp(r.x - rayon + gl - 1, 0, blocs_l - 1);
    int ligne_faite = -1, bloc_fait = -1;
    for (int j = 0; j < gh; ++j) {
        int const by = std::clamp(r.y - rayon + j, 0, blocs_h - 1);
        float* sortie = &grille[static_cast<size_t>(j) * gl * 4];
        if (by == bloc_fait) {
            std::copy_n(&grille[static_cast<size_t>(ligne_faite) * gl * 4], static_cast<size_t>(gl) * 4, sortie);
            continue;
        }
        int const y0 = by * e, y1 = std::min(y0 + e, surface_h);
        std::fill(sommes.begin(), sommes.end(), 0u);
        for (int y = y0; y < y1; ++y) {
            uint32_t const* l = source + static_cast<size_t>(y) * pas;
            for (int bx = bx0; bx <= bx1; ++bx) {
                int const x0 = bx * e, x1 = std::min(x0 + e, surface_l);
                // Deux voies par mot : 16 pixels de 255 tiennent dans 16 bits.
                uint32_t rb = 0, ga = 0;
                for (int x = x0; x < x1; ++x) {
                    rb += l[x] & 0x00ff00ffu;
                    ga += l[x] >> 8 & 0x00ff00ffu;
                }
                uint32_t* c = &sommes[static_cast<size_t>(bx - bx0) * 4];
                c[0] += rb & 0xffff, c[1] += ga & 0xffff, c[2] += rb >> 16, c[3] += ga >> 16;
            }
        }
        for (int i = 0; i < gl; ++i) {
            int const bx = std::clamp(r.x - rayon + i, 0, blocs_l - 1);
            float const n = 1.f / float((std::min(bx * e + e, surface_l) - bx * e) * (y1 - y0));
            for (int v = 0; v < 4; ++v)
                sortie[i * 4 + v] = float(sommes[static_cast<size_t>(bx - bx0) * 4 + v]) * n;
        }
        ligne_faite = j, bloc_fait = by;
    }

    // 2. Gaussien separable.
    std::vector<float> noyau(static_cast<size_t>(rayon) + 1);
    float total = 0;
    for (int i = 0; i <= rayon; ++i) {
        noyau[i] = std::exp(-float(i * i) / (2.f * s * s));
        total += i ? 2.f * noyau[i] : noyau[i];
    }
    for (auto& n : noyau)
        n /= total;
    std::vector<float> milieu(static_cast<size_t>(gl) * r.hauteur * 4, 0.f);
    for (int j = 0; j < r.hauteur; ++j) {
        float* o = &milieu[static_cast<size_t>(j) * gl * 4];
        for (int k = -rayon; k <= rayon; ++k) {
            float const n = noyau[std::abs(k)];
            float const* i = &grille[static_cast<size_t>(j + rayon + k) * gl * 4];
            for (int x = 0; x < gl * 4; ++x)
                o[x] += n * i[x];
        }
    }
    r.pixels.resize(static_cast<size_t>(r.largeur) * r.hauteur);
    std::vector<float> ligne(static_cast<size_t>(r.largeur) * 4);
    for (int j = 0; j < r.hauteur; ++j) {
        std::fill(ligne.begin(), ligne.end(), 0.f);
        for (int k = -rayon; k <= rayon; ++k) {
            float const n = noyau[std::abs(k)];
            float const* i = &milieu[(static_cast<size_t>(j) * gl + rayon + k) * 4];
            for (int x = 0; x < r.largeur * 4; ++x)
                ligne[x] += n * i[x];
        }
        for (int x = 0; x < r.largeur; ++x) {
            auto octet = [&](int v) { return static_cast<uint32_t>(std::clamp(ligne[x * 4 + v] + 0.5f, 0.f, 255.f)); };
            r.pixels[static_cast<size_t>(j) * r.largeur + x] = octet(0) | octet(1) << 8 | octet(2) << 16 | octet(3) << 24;
        }
    }
    return r;
}

/// Agrandit en lineaire la zone demandee de `r` : `zone_l * zone_h` pixels.
inline std::vector<uint32_t> agrandit(Image const& r, int zone_x, int zone_y, int zone_l, int zone_h)
{
    int const e = r.echelle;
    std::vector<uint32_t> sortie(static_cast<size_t>(zone_l) * zone_h);
    std::vector<float> ligne(static_cast<size_t>(r.largeur) * 4);
    // Centre du pixel `i` en unites de blocs : bloc de gauche et part du suivant.
    auto place = [e](int i, int origine, int limite, int& bloc, float& part) {
        float const c = (float(i - origine * e) + 0.5f) / float(e) - 0.5f;
        bloc = std::clamp(static_cast<int>(std::floor(c)), 0, limite - 2);
        part = std::clamp(c - float(bloc), 0.f, 1.f);
    };
    std::vector<int> blocs(zone_l);
    std::vector<float> parts(zone_l);
    for (int x = 0; x < zone_l; ++x)
        place(zone_x + x, r.x, r.largeur, blocs[x], parts[x]);
    for (int y = 0; y < zone_h; ++y) {
        int b;
        float f;
        place(zone_y + y, r.y, r.hauteur, b, f);
        auto const* haut = reinterpret_cast<uint8_t const*>(&r.pixels[static_cast<size_t>(b) * r.largeur]);
        auto const* bas = haut + static_cast<size_t>(r.largeur) * 4;
        for (int i = 0; i < r.largeur * 4; ++i)
            ligne[i] = float(haut[i]) + f * (float(bas[i]) - float(haut[i])) + 0.5f;
        auto* o = reinterpret_cast<uint8_t*>(&sortie[static_cast<size_t>(y) * zone_l]);
        for (int x = 0; x < zone_l; ++x) {
            float const* g = &ligne[static_cast<size_t>(blocs[x]) * 4];
            float const p = parts[x];
            for (int v = 0; v < 4; ++v)
                o[x * 4 + v] = static_cast<uint8_t>(static_cast<int>(g[v] + p * (g[v + 4] - g[v])));
        }
    }
    return sortie;
}

}
