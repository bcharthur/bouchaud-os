#pragma once

// BOUCHAUD_CHROME_CHAMP_V2 : une ligne de texte qu'on edite.
//
// Le chrome a deux champs, la barre d'adresse et la barre de recherche. Les
// deux partagent cette table de touches ; aucun n'edite son texte lui-meme.
//
// Le texte est en UTF-8, le curseur et l'ancre sont des positions en OCTETS
// toujours posees sur un debut de caractere. La selection est l'intervalle
// entre l'ancre et le curseur ; vide quand ils se confondent.
//
// Ce fichier ne connait ni police ni pixel : la mesure est fournie par
// l'appelant. `test_champ.cpp` l'exerce donc sur l'hote.

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

namespace BouchaudChamp {

// Les valeurs de `CodeTouche` et `Modificateur` (BouchaudChrome.h), verifiees
// la-bas par des `static_assert`.
enum Touche : uint32_t {
    Caractere = 0,
    Retour = 2,
    Gauche = 6,
    Droite = 7,
    Debut = 9,
    Fin = 10,
    Supprimer = 13,
};
enum Modif : uint32_t {
    Maj = 1,
    Controle = 2,
    Alt = 4,
    AltGr = 8,
};

/// Un caractere qu'on accepte dans un champ. Les controles, et les marques
/// invisibles qui renversent ou cachent du texte, montreraient une adresse et
/// en visiteraient une autre.
constexpr bool acceptable(uint32_t c)
{
    if (c < 0x20 || (c >= 0x7f && c < 0xa0) || c > 0x10ffff || (c >= 0xd800 && c < 0xe000))
        return false;
    return !((c >= 0x200b && c <= 0x200f) || (c >= 0x2028 && c <= 0x202e)
        || (c >= 0x2060 && c <= 0x206f) || c == 0xfeff);
}

inline void ajoute_utf8(std::string& sortie, uint32_t c)
{
    if (c < 0x80) {
        sortie += static_cast<char>(c);
    } else if (c < 0x800) {
        sortie += static_cast<char>(0xc0 | (c >> 6));
        sortie += static_cast<char>(0x80 | (c & 0x3f));
    } else if (c < 0x10000) {
        sortie += static_cast<char>(0xe0 | (c >> 12));
        sortie += static_cast<char>(0x80 | ((c >> 6) & 0x3f));
        sortie += static_cast<char>(0x80 | (c & 0x3f));
    } else {
        sortie += static_cast<char>(0xf0 | (c >> 18));
        sortie += static_cast<char>(0x80 | ((c >> 12) & 0x3f));
        sortie += static_cast<char>(0x80 | ((c >> 6) & 0x3f));
        sortie += static_cast<char>(0x80 | (c & 0x3f));
    }
}

/// Garde les caracteres acceptables d'un texte venu d'ailleurs ; un octet qui
/// ne forme pas de l'UTF-8 est jete.
inline std::string nettoie(std::string_view brut)
{
    std::string propre;
    size_t i = 0;
    while (i < brut.size()) {
        auto const tete = static_cast<uint8_t>(brut[i]);
        size_t const taille = tete < 0x80 ? 1 : (tete >> 5) == 6 ? 2 : (tete >> 4) == 14 ? 3 : (tete >> 3) == 30 ? 4 : 0;
        if (taille == 0 || i + taille > brut.size()) {
            ++i;
            continue;
        }
        uint32_t c = taille == 1 ? tete : tete & (0xff >> (taille + 1));
        bool valide = true;
        for (size_t k = 1; k < taille; ++k) {
            auto const suite = static_cast<uint8_t>(brut[i + k]);
            valide = valide && (suite & 0xc0) == 0x80;
            c = (c << 6) | (suite & 0x3f);
        }
        // Une forme trop longue cacherait un controle sous deux octets.
        constexpr uint32_t minimum[] = { 0, 0, 0x80, 0x800, 0x10000 };
        if (!valide || c < minimum[taille]) {
            ++i;
            continue;
        }
        if (acceptable(c))
            ajoute_utf8(propre, c);
        i += taille;
    }
    return propre;
}

struct Champ {
    std::string texte;
    size_t caret { 0 };
    size_t ancre { 0 };
    /// Premier octet dessine : le defilement horizontal du champ.
    size_t premier { 0 };

    bool est_vide() const { return texte.empty(); }
    size_t selection_debut() const { return std::min(caret, ancre); }
    size_t selection_fin() const { return std::max(caret, ancre); }
    bool a_une_selection() const { return caret != ancre; }
    bool tout_selectionne() const { return !texte.empty() && selection_debut() == 0 && selection_fin() == texte.size(); }
    std::string_view selection() const
    {
        return std::string_view(texte).substr(selection_debut(), selection_fin() - selection_debut());
    }

    void pose(std::string_view valeur)
    {
        texte = nettoie(valeur);
        caret = ancre = texte.size();
        premier = 0;
    }

    void selectionne_tout()
    {
        ancre = 0;
        caret = texte.size();
    }

    void deselectionne() { ancre = caret; }

    /// Remplace la selection, ou insere au curseur.
    void colle(std::string_view valeur)
    {
        efface_selection();
        auto const propre = nettoie(valeur);
        texte.insert(caret, propre);
        caret += propre.size();
        ancre = caret;
    }

    void efface_selection()
    {
        auto const debut = selection_debut();
        texte.erase(debut, selection_fin() - debut);
        caret = ancre = debut;
        premier = std::min(premier, caret);
    }

    size_t precedent(size_t i) const
    {
        if (i == 0)
            return 0;
        --i;
        while (i > 0 && suite(i))
            --i;
        return i;
    }

    size_t suivant(size_t i) const
    {
        if (i >= texte.size())
            return texte.size();
        ++i;
        while (i < texte.size() && suite(i))
            ++i;
        return i;
    }

    /// Ctrl+fleche : le debut du mot de gauche, la fin du mot de droite. Dans
    /// une adresse, « / », « . » et « ? » separent les mots.
    size_t mot_precedent(size_t i) const
    {
        while (i > 0 && !de_mot(precedent(i)))
            i = precedent(i);
        while (i > 0 && de_mot(precedent(i)))
            i = precedent(i);
        return i;
    }
    size_t mot_suivant(size_t i) const
    {
        while (i < texte.size() && !de_mot(i))
            i = suivant(i);
        while (i < texte.size() && de_mot(i))
            i = suivant(i);
        return i;
    }

    /// Double clic : le mot sous la position.
    void selectionne_mot(size_t i)
    {
        ancre = caret = std::min(i, texte.size());
        if (caret == texte.size() || !de_mot(caret))
            ancre = precedent(caret);
        while (ancre > 0 && de_mot(precedent(ancre)))
            ancre = precedent(ancre);
        while (caret < texte.size() && de_mot(caret))
            caret = suivant(caret);
    }

    void pose_curseur(size_t i, bool etend)
    {
        caret = std::min(i, texte.size());
        if (!etend)
            ancre = caret;
    }

    /// Applique UNE touche de saisie. Rend true si le champ l'a consommee.
    ///
    /// Entree et Echap ne sont PAS consommees : elles ne veulent pas dire la
    /// meme chose dans une barre d'adresse et dans une barre de recherche.
    bool applique(uint32_t code, uint32_t code_point, uint32_t modifiers)
    {
        bool const maj = modifiers & Maj;
        bool const mots = modifiers & Controle;
        switch (code) {
        case Caractere:
            // Ctrl+lettre est un raccourci, jamais une lettre. AltGr en est
            // une : c'est ainsi que s'ecrivent « @ » et « # ».
            if (((modifiers & (Controle | Alt)) && !(modifiers & AltGr)) || !acceptable(code_point))
                return false;
            {
                std::string lettre;
                ajoute_utf8(lettre, code_point);
                colle(lettre);
            }
            return true;
        case Retour:
            if (!a_une_selection())
                ancre = mots ? mot_precedent(caret) : precedent(caret);
            efface_selection();
            return true;
        case Supprimer:
            if (!a_une_selection())
                ancre = mots ? mot_suivant(caret) : suivant(caret);
            efface_selection();
            return true;
        case Gauche:
            // Sans Maj, une selection se replie sur son bord ; elle ne fait
            // pas en plus un pas.
            if (!maj && !mots && a_une_selection())
                pose_curseur(selection_debut(), false);
            else
                pose_curseur(mots ? mot_precedent(caret) : precedent(caret), maj);
            return true;
        case Droite:
            if (!maj && !mots && a_une_selection())
                pose_curseur(selection_fin(), false);
            else
                pose_curseur(mots ? mot_suivant(caret) : suivant(caret), maj);
            return true;
        case Debut:
            pose_curseur(0, maj);
            return true;
        case Fin:
            pose_curseur(texte.size(), maj);
            return true;
        default:
            return false;
        }
    }

    /// Fait defiler le champ pour que le curseur soit visible. `mesure` rend
    /// la largeur d'un morceau dans la police DESSINEE.
    template<typename Mesure>
    void suit_curseur(int largeur, bool actif, Mesure&& mesure)
    {
        std::string_view const tout(texte);
        if (!actif || mesure(tout) <= largeur) {
            premier = 0;
            return;
        }
        premier = std::min(premier, texte.size());
        while (premier > 0 && suite(premier))
            --premier;
        if (caret < premier)
            premier = caret;
        while (premier < caret && mesure(tout.substr(premier, caret - premier)) > largeur)
            premier = suivant(premier);
        // Apres un effacement, ne pas laisser de vide a droite.
        while (premier > 0 && mesure(tout.substr(precedent(premier))) <= largeur)
            premier = precedent(premier);
    }

    /// La position la plus proche de `x`, compte depuis le bord du texte.
    template<typename Mesure>
    size_t position_a(int x, Mesure&& mesure) const
    {
        std::string_view const tout(texte);
        auto i = std::min(premier, texte.size());
        int gauche = 0;
        while (i < texte.size()) {
            auto const apres = suivant(i);
            int const droite = mesure(tout.substr(premier, apres - premier));
            if (x < (gauche + droite) / 2)
                break;
            gauche = droite;
            i = apres;
        }
        return i;
    }

private:
    bool suite(size_t i) const { return (static_cast<uint8_t>(texte[i]) & 0xc0) == 0x80; }
    bool de_mot(size_t i) const
    {
        auto const c = static_cast<uint8_t>(texte[i]);
        return c >= 0x80 || c == '_' || (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
    }
};

}
