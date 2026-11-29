// Compare les deux versions de la règle de rejeu avec la même suite de pixels.
#include "BouchaudTampons.h"

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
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

template<typename R, typename Copie>
static void rejoue(R retard, R dommage, Copie copie)
{
    if constexpr (requires { pour_chaque_bande(retard, dommage, copie); })
        pour_chaque_bande(retard, dommage, copie);
    else if (!retard.vide())
        copie(retard);
}

int main(int argc, char** argv)
{
    bool mobile = argc == 2 && std::strcmp(argv[1], "mobile") == 0;
    if (argc > 1 && !mobile)
        return 2;
    std::vector<uint32_t> reference(largeur * hauteur);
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
        if (mobile && trame > 0)
            dommage = Rect { trame % 2, haut, largeur - 1, hauteur - haut };
        auto retard = rectangle_a_rejouer(tampons, arriere, dommage);
        rejoue(retard, dommage, [&](Rect r) {
            for (int y = r.y; y < r.y + r.h; ++y) {
                auto offset = y * largeur + r.x;
                std::copy_n(surfaces[tampons.face].begin() + offset, r.w, surfaces[arriere].begin() + offset);
                octets += sizeof(uint32_t) * r.w;
            }
        });
        tampons.rejeu_fait(arriere);
        for (int y = dommage.y; y < dommage.y + dommage.h; ++y) {
            auto offset = y * largeur + dommage.x;
            std::fill_n(surfaces[arriere].begin() + offset, dommage.w, trame + 1u);
            std::fill_n(reference.begin() + offset, dommage.w, trame + 1u);
        }
        int ancienne_face = tampons.face;
        tampons.annonce(arriere, dommage);
        if (ancienne_face >= 0 && !tampons.libere(ancienne_face))
            std::abort();
        auto const& publiee = surfaces[tampons.face];
        if (publiee != reference)
            std::abort();
    }
    std::printf("frames=%d width=%d height=%d toolbar=%d replay_bytes=%llu\n",
        trames, largeur, hauteur, barre, static_cast<unsigned long long>(octets));
}
