// Banc d'essai hote de BouchaudChamp.
//
//     g++ -std=c++20 -Wall -Wextra -Werror -o champ test_champ.cpp && ./champ

#include "BouchaudChamp.h"

#include <cstdio>

using namespace BouchaudChamp;

static int echecs = 0;

static void verifie(bool condition, char const* cas)
{
    std::printf("  %s %s\n", condition ? "ok    " : "ECHEC ", cas);
    echecs += !condition;
}

static Champ avec(char const* texte)
{
    Champ c;
    c.pose(texte);
    return c;
}

// Une police a chasse variable : « i » 4 pixels, « W » 16, le reste 9.
static int mesure(std::string_view s)
{
    int total = 0;
    for (unsigned char o : s)
        total += (o & 0xc0) == 0x80 ? 0 : o == 'i' ? 4 : o == 'W' ? 16 : 9;
    return total;
}

int main()
{
    {
        auto c = avec("abc");
        c.applique(Gauche, 0, 0);
        c.applique(Caractere, 'X', 0);
        verifie(c.texte == "abXc" && c.caret == 3, "fleche gauche puis frappe : insere au curseur");
        c.applique(Supprimer, 0, 0);
        c.applique(Retour, 0, 0);
        verifie(c.texte == "ab", "Suppr efface a droite, Retour a gauche");
        c.applique(Debut, 0, 0);
        c.applique(Droite, 0, 0);
        verifie(c.caret == 1, "Debut puis droite");
    }
    {
        auto c = avec("été");
        c.applique(Gauche, 0, 0);
        verifie(c.caret == 3, "la fleche saute un accent entier");
        c.applique(Retour, 0, 0);
        verifie(c.texte == "éé", "Retour efface un caractere, pas un octet");
        c.applique(Caractere, 0xe7, 0);
        verifie(c.texte == "éçé", "une lettre accentuee se tape");
        c.applique(Caractere, 0x20ac, AltGr);
        verifie(c.texte == "éç€é", "AltGr compose un caractere");
    }
    {
        auto c = avec("https://exemple.fr/page");
        c.applique(Gauche, 0, Controle);
        verifie(c.texte.substr(c.caret) == "page", "Ctrl+gauche : debut du mot");
        c.applique(Gauche, 0, Controle | Maj);
        verifie(c.selection() == "fr/", "Ctrl+Maj+gauche etend la selection");
        c.applique(Caractere, 'b', 0);
        verifie(c.texte == "https://exemple.bpage", "la frappe remplace la selection");
        verifie(!c.applique(Caractere, 'k', Controle) && c.texte == "https://exemple.bpage", "Ctrl+lettre n'ecrit rien");
        c.applique(Retour, 0, Controle);
        verifie(c.texte == "https://exemple.page", "Ctrl+Retour efface le mot");
    }
    {
        auto c = avec("abcd");
        c.applique(Debut, 0, Maj);
        verifie(c.tout_selectionne(), "Maj+Debut selectionne jusqu'au debut");
        c.applique(Droite, 0, 0);
        verifie(!c.a_une_selection() && c.caret == 4, "la fleche replie la selection sur son bord");
        c.selectionne_tout();
        c.applique(Retour, 0, 0);
        verifie(c.est_vide() && c.caret == 0, "Retour efface la selection");
        c.applique(Retour, 0, 0);
        c.applique(Supprimer, 0, 0);
        c.applique(Gauche, 0, 0);
        verifie(c.est_vide(), "un champ vide supporte toutes les touches");
    }
    {
        auto c = avec("");
        c.colle("https://a.fr\nhttps://b.fr\t\x01");
        verifie(c.texte == "https://a.frhttps://b.fr", "les controles colles sont jetes");
        c.pose("a\xe2\x80\xae" "b\xef\xbb\xbf" "c");
        verifie(c.texte == "abc", "les marques qui renversent le texte sont jetees");
        c.pose("a\xc0\x8a" "b\xff" "\xe2\x82");
        verifie(c.texte == "ab", "un UTF-8 invalide est jete");
    }
    {
        auto c = avec("WiWi");
        verifie(c.position_a(0, mesure) == 0 && c.position_a(7, mesure) == 0, "clic sur la moitie gauche d'un W");
        verifie(c.position_a(9, mesure) == 1, "clic sur sa moitie droite");
        verifie(c.position_a(17, mesure) == 1 && c.position_a(19, mesure) == 2, "clic sur un i etroit");
        verifie(c.position_a(500, mesure) == 4, "clic apres le texte");
        c.selectionne_mot(1);
        verifie(c.tout_selectionne(), "double clic : le mot");
        c.pose("un deux");
        c.selectionne_mot(4);
        verifie(c.selection() == "deux", "double clic : le mot sous le curseur");
    }
    {
        // Ou qu'on soit dans une longue adresse, le curseur reste visible.
        auto c = avec("https://exemple.fr/un/chemin/tres/long/WWWW/iiii/fin");
        bool visible = true;
        for (int tour = 0; tour < 2; ++tour) {
            for (size_t n = 0; n < c.texte.size() + 2; ++n) {
                c.suit_curseur(120, true, mesure);
                visible = visible && c.premier <= c.caret
                    && mesure(std::string_view(c.texte).substr(c.premier, c.caret - c.premier)) <= 120;
                c.applique(tour == 0 ? Gauche : Droite, 0, 0);
            }
        }
        verifie(visible, "le curseur reste dans le champ dans les deux sens");
        verifie(c.position_a(0, mesure) == c.premier, "le clic compte depuis le premier caractere visible");
        c.suit_curseur(120, false, mesure);
        verifie(c.premier == 0, "sans foyer, le debut de l'adresse se voit");
    }
    std::printf("%s\n", echecs ? "ECHEC" : "BouchaudChamp : OK");
    return echecs != 0;
}
