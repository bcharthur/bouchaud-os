/*
 * Bouchaud OS -- un coeur, ou plusieurs, pour dessiner la page ?
 * BOUCHAUD_REPARTITION_V1
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */
#pragma once

// Releve sur le Trigkey (YouTube, 720p60, 2026-12-31) : la video en copie directe, une
// image entiere se dessine en 3,6 a 5,4 ms sur un coeur, contre 6,5 ms en huit bandes et
// 170 % de processeur. Chaque bande refait ses calques, ses flous et ses marges. On
// dessine donc seul, et on mesure ; a plusieurs quand c'est trop long, puis on reessaie,
// de moins en moins souvent tant que cela reste trop long. `test_repartition.cpp`.

#include <cstdint>

class Repartition {
public:
    /// Ce qu'un coeur peut prendre : il reste de quoi tenir cent images par seconde.
    static constexpr int64_t SEUL_MAX_US = 7'000;
    static constexpr int ATTENTE_MIN = 30;
    static constexpr int ATTENTE_MAX = 960;

    /// Cette zone, a plusieurs ?
    bool a_plusieurs()
    {
        if (m_restantes == 0)
            return false;
        --m_restantes;
        return true;
    }

    /// Une zone vient d'etre dessinee par un seul coeur.
    void note(int64_t duree_us)
    {
        if (duree_us <= SEUL_MAX_US) {
            // Une image longue isolee (fil interrompu) ne pese pas longtemps.
            if (m_attente > ATTENTE_MIN)
                m_attente /= 2;
            return;
        }
        m_restantes = m_attente;
        m_attente = m_attente * 2 > ATTENTE_MAX ? ATTENTE_MAX : m_attente * 2;
    }

private:
    int m_restantes { 0 };
    int m_attente { ATTENTE_MIN };
};
