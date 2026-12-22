// g++ -std=c++20 -O2 test_cadence_grille.cpp && ./a.out
#include "chrome/CadenceGrille.h"
#include <cstdio>
#include <cstdlib>
#include <initializer_list>

static int fautes = 0;
#define VERIFIE(c) do { if (!(c)) { std::printf("FAUX ligne %d : %s\n", __LINE__, #c); ++fautes; } } while (0)

// Une seconde de battements : deux demandes, l'une au debut (video), l'autre
// apres la peinture (defilement), comme TimerVSyncScheduler les recoit.
static int battements(long long periode, long long peinture, long long reveil)
{
    CadenceGrille g;
    long long t = 0;
    int n = 0;
    t += g.delai_us(t, periode);
    while (t < 1'000'000) {
        ++n;
        g.sert();
        auto const pose = t + 100 + g.delai_us(t + 100, periode);
        t += peinture;
        auto const repose = t + g.delai_us(t, periode);
        VERIFIE(peinture > periode || repose == pose || repose == t);
        // Le minuteur compte en millisecondes, et le reveil a du jeu.
        auto const attente = (repose - t + 500) / 1000 * 1000;
        t += (attente > 1000 ? attente : 1000) + reveil;
    }
    return n;
}

int main()
{
    // Toute peinture qui tient dans la periode garde le rythme de l'ecran.
    for (long long reveil : { 0, 60, 300 })
        for (long long peinture = 200; peinture <= 8500; peinture += 100) {
            auto const n = battements(10'000, peinture, reveil);
            if (n < 98 || n > 101) {
                std::printf("FAUX peinture %lld reveil %lld : %d battements\n", peinture, reveil, n);
                ++fautes;
            }
        }
    // Trop longue : le Compositor suit au mieux, sans tomber a la moitie.
    VERIFIE(battements(10'000, 11'000, 60) >= 75);
    VERIFIE(battements(16'667, 9'000, 60) >= 58 && battements(16'667, 9'000, 60) <= 61);
    // Apres un repos, un seul battement, au plus une periode plus tard.
    CadenceGrille g;
    g.delai_us(0, 10'000);
    g.sert();
    auto const d = g.delai_us(5'003'000, 10'000);
    VERIFIE(d == 7'000 && g.delai_us(5'003'000, 10'000) == d);
    std::puts(fautes ? "CADENCE_GRILLE_ECHEC" : "CADENCE_GRILLE_OK");
    return fautes ? EXIT_FAILURE : EXIT_SUCCESS;
}
