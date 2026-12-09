// Banc hote de BouchaudChargement (machine a etats + segment indetermine).
//     g++ -std=c++20 -Wall -Wextra -Werror -o chargement test_chargement.cpp && ./chargement
#include "BouchaudChargement.h"

#include <cstdio>
#include <initializer_list>

using namespace BouchaudChargement;

static int echecs = 0;
#define VERIFIE(cond, msg)                                              \
    do {                                                                \
        if (!(cond)) {                                                  \
            std::printf("ECHEC %s:%d %s\n", __FILE__, __LINE__, msg);   \
            ++echecs;                                                   \
        }                                                               \
    } while (0)

int main()
{
    // Le segment reste dans le champ, quel que soit le tic et la largeur.
    for (int largeur : { 31, 100, 640, 1000, 3000 }) {
        int visibles = 0;
        for (uint64_t t = 0; t < 20000; ++t) {
            auto s = segment_indetermine(t, largeur);
            VERIFIE(s.gauche >= 0 && s.droite <= largeur, "segment hors champ");
            VERIFIE(s.gauche <= s.droite || s.gauche == s.droite, "segment inverse");
            if (s.droite > s.gauche)
                ++visibles;
        }
        VERIFIE(visibles > 0, "le segment n'apparait jamais");
    }
    // Champ trop etroit : rien.
    auto vide = segment_indetermine(5, 30);
    VERIFIE(vide.droite <= vide.gauche, "champ etroit : rien a peindre");

    // Le segment avance (indetermine, jamais fige) d'un cadencement de 4 tics.
    auto a = segment_indetermine(100, 1000);
    auto b = segment_indetermine(104, 1000);
    VERIFIE(a.gauche != b.gauche || a.droite != b.droite, "le segment est fige");

    // Machine a etats : une fin sans debut n'est pas un chargement.
    Etat e;
    VERIFIE(!e.actif(), "repos non actif");
    VERIFIE(e.termine(1) == Transition::DoublonFin, "fin sans debut");
    VERIFIE(e.commence(10) == Transition::Nouvelle, "debut");
    VERIFIE(e.actif(), "actif apres debut");
    VERIFIE(e.commence(11) == Transition::DoublonDebut, "doublon de debut");
    VERIFIE(!e.lent(10 + TICKS_30S - 1), "pas lent avant 30 s");
    VERIFIE(e.lent(10 + TICKS_30S), "lent apres 30 s");
    VERIFIE(e.termine(100) == Transition::Fin, "fin");
    VERIFIE(!e.actif(), "inactif apres fin");
    VERIFIE(e.affiche_fin(100 + TICKS_FADE - 1), "bande de succes visible");
    VERIFIE(!e.affiche_fin(100 + TICKS_FADE), "bande de succes effacee");
    e.commence(200, true);
    e.arrete();
    VERIFIE(!e.actif() && !e.lent(200 + TICKS_30S), "arret : plus d'animation");

    if (echecs == 0)
        std::printf("test_chargement: ok\n");
    return echecs ? 1 : 0;
}
