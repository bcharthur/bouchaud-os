// Compare les deux versions de la règle de rejeu avec la même suite de pixels.
#include "BouchaudTampons.h"

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

using namespace BouchaudTampons;

static constexpr int largeur = 960;
static constexpr int hauteur = 640;
static constexpr int barre = 36;
static constexpr int trames = 240;

template<typename T>
static Rect rectangle_a_rejouer(T const& tampons, int arriere, Rect dommage)
{
    // Le dernier argument a été ajouté par l'optimisation.
    if constexpr (requires { tampons.rejeu(arriere, largeur, hauteur, dommage); })
        return tampons.rejeu(arriere, largeur, hauteur, dommage);
    else
        return tampons.rejeu(arriere, largeur, hauteur);
}

int main()
{
    std::array<std::vector<uint32_t>, 2> surfaces;
    for (auto& pixels : surfaces)
        pixels.resize(largeur * hauteur);
    auto tampons = Client::negocie(2, true);
    uint64_t octets = 0;

    for (int trame = 0; trame < trames; ++trame) {
        int arriere = tampons.choisit();
        if (arriere < 0)
            std::abort();
        int haut = trame == 0 ? 0 : barre;
        Rect dommage { 0, haut, largeur, hauteur - haut };
        auto rejeu = rectangle_a_rejouer(tampons, arriere, dommage);
        for (int y = rejeu.y; y < rejeu.y + rejeu.h; ++y) {
            auto offset = y * largeur + rejeu.x;
            std::copy_n(surfaces[tampons.face].begin() + offset, rejeu.w, surfaces[arriere].begin() + offset);
            octets += sizeof(uint32_t) * rejeu.w;
        }
        tampons.rejeu_fait(arriere);
        std::fill(surfaces[arriere].begin() + haut * largeur, surfaces[arriere].end(), trame + 1u);
        int ancienne_face = tampons.face;
        tampons.annonce(arriere, dommage);
        if (ancienne_face >= 0 && !tampons.libere(ancienne_face))
            std::abort();
        auto const& publiee = surfaces[tampons.face];
        for (int y = 0; y < hauteur; ++y) {
            auto attendu = y < barre ? 1u : trame + 1u;
            for (int x = 0; x < largeur; ++x) {
                if (publiee[y * largeur + x] != attendu)
                    std::abort();
            }
        }
    }
    std::printf("frames=%d width=%d height=%d toolbar=%d replay_bytes=%llu\n",
        trames, largeur, hauteur, barre, static_cast<unsigned long long>(octets));
}
