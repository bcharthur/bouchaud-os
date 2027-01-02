/*
 * Bouchaud OS -- une image de video mise a la taille de l'ecran.
 * BOUCHAUD_ECHELLE_VIDEO_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// Releve sur le Trigkey (YouTube en plein ecran, 2026-12-23) : 33 ms de peinture
// par image et trois coeurs, dont 82 % dans `bilerp_clamp_8888`. Skia relit
// quatre pixels et refait les deux interpolations pour CHAQUE pixel. Ici, chaque
// ligne de la source est elargie une fois, puis deux lignes elargies sont
// melangees. Meme filtre bilineaire, centres de pixels alignes, bords repetes ;
// 64 niveaux de melange (Skia : 16). Une image reduite de moitie ou plus est d'abord
// moyennee par blocs de 2 : deux pixels voisins ne suffisent plus a la resumer.
// Une video 1080p dans 958 pixels passait la limite de deux pixels et retombait
// sur Skia : 56 % du Compositor (Trigkey, 2026-12-31). Prouve par `test_echelle_video.cpp`.

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <immintrin.h>
#include <vector>

class EchelleVideo {
public:
    /// Pixels de quatre octets. `echange` inverse les octets 0 et 2 (RGBA/BGRA).
    /// Les pas sont en octets. Faux : dimensions refusees, rien n'est ecrit.
    bool dessine(void const* source, size_t source_pas, int sl, int sh,
        void* cible, size_t cible_pas, int dl, int dh, bool echange, bool vectoriel = avx2())
    {
        if (!source || !cible || sl < 2 || sh < 1 || dl < 1 || dh < 1 || sl > MAX || sh > MAX || dl > MAX || dh > MAX)
            return false;
        while ((sl >= 2 * dl && sl >= 4) || (sh >= 2 * dh && sh >= 2)) {
            bool const large = sl >= 2 * dl && sl >= 4;
            bool const haute = sh >= 2 * dh && sh >= 2;
            auto const l = large ? sl / 2 : sl;
            auto const h = haute ? sh / 2 : sh;
            // La seconde passe ecrit sur place : jamais devant ce qu'il lui reste a lire.
            if (m_moitie.size() < static_cast<size_t>(l) * static_cast<size_t>(h))
                m_moitie.resize(static_cast<size_t>(l) * static_cast<size_t>(h));
            for (int y = 0; y < h; ++y) {
                auto const* a = static_cast<uint8_t const*>(source) + source_pas * static_cast<size_t>(haute ? 2 * y : y);
                moitie(a, haute ? a + source_pas : a, reinterpret_cast<uint8_t*>(m_moitie.data() + static_cast<size_t>(y) * static_cast<size_t>(l)), l, large, vectoriel);
            }
            source = m_moitie.data();
            source_pas = static_cast<size_t>(l) * 4;
            sl = l;
            sh = h;
        }
        prepare(sl, dl);
        for (auto& ligne : m_lignes)
            ligne.resize(static_cast<size_t>(dl) + 8);
        int tient[2] { -1, -1 };
        for (int y = 0; y < dh; ++y) {
            int haut, poids;
            place(y, sh, dh, haut, poids);
            auto const bas = std::min(haut + 1, sh - 1);
            // La ligne du bas devient celle du haut quand on avance d'une ligne.
            if (tient[0] != haut && tient[1] == haut) {
                std::swap(m_lignes[0], m_lignes[1]);
                std::swap(tient[0], tient[1]);
            }
            for (int i = 0; i < 2; ++i) {
                auto const voulue = i == 0 ? haut : bas;
                if (tient[i] == voulue || (i == 1 && poids == 0))
                    continue;
                elargit(static_cast<uint8_t const*>(source) + source_pas * static_cast<size_t>(voulue), m_lignes[i].data(), dl, echange, vectoriel);
                tient[i] = voulue;
            }
            auto* sortie = static_cast<uint8_t*>(cible) + cible_pas * static_cast<size_t>(y);
            if (poids == 0)
                std::memcpy(sortie, m_lignes[0].data(), static_cast<size_t>(dl) * 4);
            else
                melange(reinterpret_cast<uint8_t const*>(m_lignes[0].data()), reinterpret_cast<uint8_t const*>(m_lignes[1].data()), sortie, dl * 4, poids, vectoriel);
        }
        return true;
    }

    static bool avx2()
    {
        static bool const presente = __builtin_cpu_supports("avx2");
        return presente;
    }

    /// Un plan de `2 l` octets sur `2 h` lignes, moyenne par blocs de 2 : `l` octets sur `h`
    /// lignes. `sortie` peut etre `source`, ou un endroit avant elle.
    static void moitie_plan(uint8_t const* source, int l, int h, uint8_t* sortie, bool vectoriel = avx2())
    {
        for (int y = 0; y < h; ++y) {
            auto const* a = source + static_cast<size_t>(y) * 4 * static_cast<size_t>(l);
            auto const* b = a + 2 * static_cast<size_t>(l);
            auto* s = sortie + static_cast<size_t>(y) * static_cast<size_t>(l);
            for (int x = vectoriel ? moitie_plan_avx2(a, b, s, l) : 0; x < l; ++x)
                s[x] = static_cast<uint8_t>((a[2 * x] + a[2 * x + 1] + b[2 * x] + b[2 * x + 1] + 2) >> 2);
        }
    }

private:
    static constexpr int MAX = 16384;

    __attribute__((target("avx2"))) static int moitie_plan_avx2(uint8_t const* a, uint8_t const* b, uint8_t* sortie, int l)
    {
        auto const un = _mm256_set1_epi8(1);
        auto const deux = _mm256_set1_epi16(2);
        auto const seize = [&](int i) __attribute__((target("avx2"), always_inline)) {
            auto const h = _mm256_maddubs_epi16(_mm256_loadu_si256(reinterpret_cast<__m256i const*>(a + i)), un);
            auto const d = _mm256_maddubs_epi16(_mm256_loadu_si256(reinterpret_cast<__m256i const*>(b + i)), un);
            return _mm256_srli_epi16(_mm256_add_epi16(_mm256_add_epi16(h, d), deux), 2);
        };
        int x = 0;
        for (; x + 32 <= l; x += 32)
            _mm256_storeu_si256(reinterpret_cast<__m256i*>(sortie + x),
                _mm256_permute4x64_epi64(_mm256_packus_epi16(seize(2 * x), seize(2 * x + 32)), _MM_SHUFFLE(3, 1, 2, 0)));
        return x;
    }

    /// Le voisin de gauche (ou du haut) de `i`, et le poids sur 64 du suivant.
    static void place(int i, int source, int cible, int& voisin, int& poids)
    {
        auto const position = ((2 * static_cast<int64_t>(i) + 1) * source * 64 + cible) / (2 * static_cast<int64_t>(cible)) - 32;
        auto const bornee = std::clamp<int64_t>(position, 0, static_cast<int64_t>(source - 1) * 64);
        voisin = static_cast<int>(bornee / 64);
        poids = static_cast<int>(bornee % 64);
    }

    void prepare(int sl, int dl)
    {
        if (m_sl == sl && m_dl == dl)
            return;
        m_voisins.resize(static_cast<size_t>(dl));
        m_poids.resize(static_cast<size_t>(dl));
        for (int x = 0; x < dl; ++x) {
            int voisin, poids;
            place(x, sl, dl, voisin, poids);
            // Toujours deux pixels lisibles : le dernier est le second d'une paire.
            if (voisin == sl - 1) {
                --voisin;
                poids = 64;
            }
            m_voisins[static_cast<size_t>(x)] = voisin;
            m_poids[static_cast<size_t>(x)] = 0x0001000100010001ull * static_cast<uint64_t>((64 - poids) | (poids << 8));
        }
        m_sl = sl;
        m_dl = dl;
    }

    void elargit(uint8_t const* source, uint32_t* sortie, int dl, bool echange, bool vectoriel) const
    {
        int x = vectoriel ? elargit_avx2(source, sortie, dl, echange) : 0;
        for (; x < dl; ++x) {
            auto const* p = source + static_cast<size_t>(m_voisins[static_cast<size_t>(x)]) * 4;
            auto const poids = static_cast<int>(m_poids[static_cast<size_t>(x)] >> 8 & 0xff);
            auto* o = reinterpret_cast<uint8_t*>(sortie + x);
            for (int c = 0; c < 4; ++c) {
                auto const d = echange && c != 3 ? 2 - c : c;
                o[c] = static_cast<uint8_t>((p[d] * (64 - poids) + p[d + 4] * poids + 32) >> 6);
            }
        }
    }

    __attribute__((target("avx2"))) int elargit_avx2(uint8_t const* source, uint32_t* sortie, int dl, bool echange) const
    {
        auto const ordre = echange
            ? _mm256_setr_epi8(2, 6, 1, 5, 0, 4, 3, 7, 10, 14, 9, 13, 8, 12, 11, 15, 2, 6, 1, 5, 0, 4, 3, 7, 10, 14, 9, 13, 8, 12, 11, 15)
            : _mm256_setr_epi8(0, 4, 1, 5, 2, 6, 3, 7, 8, 12, 9, 13, 10, 14, 11, 15, 0, 4, 1, 5, 2, 6, 3, 7, 8, 12, 9, 13, 10, 14, 11, 15);
        auto const demi = _mm256_set1_epi16(32);
        auto const* v = m_voisins.data();
        auto const quatre = [&](int x) __attribute__((target("avx2"), always_inline)) {
            auto const paire = [&](int i) __attribute__((target("avx2"), always_inline)) {
                auto const a = _mm_loadl_epi64(reinterpret_cast<__m128i const*>(source + static_cast<size_t>(v[i]) * 4));
                auto const b = _mm_loadl_epi64(reinterpret_cast<__m128i const*>(source + static_cast<size_t>(v[i + 1]) * 4));
                return _mm_unpacklo_epi64(a, b);
            };
            auto const pixels = _mm256_shuffle_epi8(_mm256_inserti128_si256(_mm256_castsi128_si256(paire(x)), paire(x + 2), 1), ordre);
            auto const poids = _mm256_loadu_si256(reinterpret_cast<__m256i const*>(m_poids.data() + x));
            return _mm256_srli_epi16(_mm256_add_epi16(_mm256_maddubs_epi16(pixels, poids), demi), 6);
        };
        int x = 0;
        for (; x + 8 <= dl; x += 8) {
            auto const huit = _mm256_permute4x64_epi64(_mm256_packus_epi16(quatre(x), quatre(x + 4)), _MM_SHUFFLE(3, 1, 2, 0));
            _mm256_storeu_si256(reinterpret_cast<__m256i*>(sortie + x), huit);
        }
        return x;
    }

    static void melange(uint8_t const* haut, uint8_t const* bas, uint8_t* sortie, int octets, int poids, bool vectoriel)
    {
        int i = vectoriel ? melange_avx2(haut, bas, sortie, octets, poids) : 0;
        for (; i < octets; ++i)
            sortie[i] = static_cast<uint8_t>((haut[i] * (64 - poids) + bas[i] * poids + 32) >> 6);
    }

    __attribute__((target("avx2"))) static int melange_avx2(uint8_t const* haut, uint8_t const* bas, uint8_t* sortie, int octets, int poids)
    {
        auto const p = _mm256_set1_epi16(static_cast<short>((64 - poids) | (poids << 8)));
        auto const demi = _mm256_set1_epi16(32);
        int i = 0;
        for (; i + 32 <= octets; i += 32) {
            auto const h = _mm256_loadu_si256(reinterpret_cast<__m256i const*>(haut + i));
            auto const b = _mm256_loadu_si256(reinterpret_cast<__m256i const*>(bas + i));
            auto const un = _mm256_srli_epi16(_mm256_add_epi16(_mm256_maddubs_epi16(_mm256_unpacklo_epi8(h, b), p), demi), 6);
            auto const deux = _mm256_srli_epi16(_mm256_add_epi16(_mm256_maddubs_epi16(_mm256_unpackhi_epi8(h, b), p), demi), 6);
            _mm256_storeu_si256(reinterpret_cast<__m256i*>(sortie + i), _mm256_packus_epi16(un, deux));
        }
        return i;
    }

    /// Une ligne de `l` pixels, moyenne exacte de deux lignes, et de deux colonnes si `large`.
    static void moitie(uint8_t const* a, uint8_t const* b, uint8_t* sortie, int l, bool large, bool vectoriel)
    {
        int x = vectoriel ? (large ? moitie_large_avx2(a, b, sortie, l) : moitie_avx2(a, b, sortie, l)) : 0;
        for (; x < l; ++x)
            for (int c = 0; c < 4; ++c) {
                auto const i = static_cast<size_t>(x) * 4 + static_cast<size_t>(c);
                auto const g = static_cast<size_t>(x) * 8 + static_cast<size_t>(c);
                sortie[i] = static_cast<uint8_t>(large ? (a[g] + a[g + 4] + b[g] + b[g + 4] + 2) >> 2 : (a[i] + b[i] + 1) >> 1);
            }
    }

    __attribute__((target("avx2"))) static int moitie_avx2(uint8_t const* a, uint8_t const* b, uint8_t* sortie, int l)
    {
        int x = 0;
        for (; x + 8 <= l; x += 8)
            _mm256_storeu_si256(reinterpret_cast<__m256i*>(sortie + x * 4),
                _mm256_avg_epu8(_mm256_loadu_si256(reinterpret_cast<__m256i const*>(a + x * 4)), _mm256_loadu_si256(reinterpret_cast<__m256i const*>(b + x * 4))));
        return x;
    }

    __attribute__((target("avx2"))) static int moitie_large_avx2(uint8_t const* a, uint8_t const* b, uint8_t* sortie, int l)
    {
        auto const zero = _mm256_setzero_si256();
        auto const deux = _mm256_set1_epi16(2);
        auto const quatre = [&](int octets) __attribute__((target("avx2"), always_inline)) {
            auto const h = _mm256_loadu_si256(reinterpret_cast<__m256i const*>(a + octets));
            auto const d = _mm256_loadu_si256(reinterpret_cast<__m256i const*>(b + octets));
            auto const bas = _mm256_add_epi16(_mm256_unpacklo_epi8(h, zero), _mm256_unpacklo_epi8(d, zero));
            auto const haut = _mm256_add_epi16(_mm256_unpackhi_epi8(h, zero), _mm256_unpackhi_epi8(d, zero));
            auto const somme = _mm256_add_epi16(_mm256_unpacklo_epi64(bas, haut), _mm256_unpackhi_epi64(bas, haut));
            return _mm256_srli_epi16(_mm256_add_epi16(somme, deux), 2);
        };
        int x = 0;
        for (; x + 8 <= l; x += 8)
            _mm256_storeu_si256(reinterpret_cast<__m256i*>(sortie + x * 4),
                _mm256_permute4x64_epi64(_mm256_packus_epi16(quatre(x * 8), quatre(x * 8 + 32)), _MM_SHUFFLE(3, 1, 2, 0)));
        return x;
    }

    std::vector<uint32_t> m_moitie;
    int m_sl { 0 };
    int m_dl { 0 };
    std::vector<int> m_voisins;
    std::vector<uint64_t> m_poids; // (64 - w, w), quatre fois
    std::vector<uint32_t> m_lignes[2];
};
