// BOUCHAUD_CADENCE_AFFICHAGE_V1
//
// Le prochain battement du Compositor, cale sur la grille de l'ecran.
// Logique pure, en microsecondes : tools/ladybird/chrome/test_cadence_grille.cpp
#pragma once

class CadenceGrille {
public:
    // Un battement commence : son creneau est servi. C'est note ici, jamais
    // devine d'apres l'heure : une peinture longue n'est pas un creneau servi.
    void sert() { m_servi = true; }

    // Delai avant le prochain battement. Plusieurs demandes dans un meme
    // battement (video, puis defilement) visent toutes le meme creneau.
    long long delai_us(long long maintenant, long long periode)
    {
        if (!m_connue) {
            m_connue = true;
            m_echeance = maintenant;
            m_servi = true;
        }
        if (m_servi) {
            m_servi = false;
            m_echeance += periode;
        }
        auto const retard = maintenant - m_echeance;
        if (retard <= 0)
            return -retard;
        // Peu de retard : on sert ce creneau tout de suite, la grille reste.
        if (retard * 2 < periode)
            return 0;
        m_echeance += (retard / periode + 1) * periode;
        return m_echeance - maintenant;
    }

private:
    long long m_echeance { 0 };
    bool m_connue { false };
    bool m_servi { false };
};
