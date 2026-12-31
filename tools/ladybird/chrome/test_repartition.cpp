// g++ -std=c++20 test_repartition.cpp && ./a.out
#include "Repartition.h"
#include <cassert>
#include <cstdio>

// `duree` us sur un coeur, pendant `images` images : combien ont ete dessinees seul ?
static int seules(Repartition& r, int images, int64_t duree)
{
    int n = 0;
    for (int i = 0; i < images; ++i) {
        if (r.a_plusieurs())
            continue;
        ++n;
        r.note(duree);
    }
    return n;
}

int main()
{
    // Une page legere ne reveille jamais un autre coeur.
    Repartition r;
    assert(seules(r, 10'000, 5'400) == 10'000);
    // Une page lourde : au plus un essai long par millier d'images, passe le debut.
    assert(seules(r, 2'000, 25'000) <= 7);
    assert(seules(r, 9'600, 25'000) <= 11);
    // Redevenue legere, elle revient a un coeur, et y reste.
    int essais = 0;
    while (r.a_plusieurs())
        ++essais;
    assert(essais <= Repartition::ATTENTE_MAX);
    r.note(4'000);
    assert(seules(r, 5'000, 4'000) == 5'000);
    // Une image longue isolee ne coute que trente images a plusieurs.
    r.note(20'000);
    assert(seules(r, 1'000, 4'000) == 1'000 - Repartition::ATTENTE_MIN);
    puts("REPARTITION_OK");
}
