// Banc hote de l'edition de Notes (userland/apps/notes/edition.h) : ce que
// fait chaque touche, sans ecran.
#include "../../userland/apps/notes/edition.h"

#include <cstdio>
#include <string>

static int echecs = 0;
static void verifie(bool ok, char const* cas)
{
    std::printf("  %s %s\n", ok ? "ok    " : "ECHEC ", cas);
    echecs += !ok;
}

struct Texte {
    ed_historique h {};
    ed_texte e {};
    explicit Texte(char const* s, size_t max = 4096)
    {
        e.t = static_cast<char*>(std::calloc(max + 1, 1));
        e.max = max;
        e.n = strlen(s);
        memcpy(e.t, s, e.n);
        e.h = &h;
        ed_va(&e, e.n, 0);
    }
    ~Texte() { ed_oublie_depuis(&h, 0); std::free(h.pas); std::free(e.t); }
    Texte& k(uint32_t code, uint32_t mods = 0, uint32_t u = 0) { ed_touche(&e, code, u, mods); return *this; }
    Texte& tape(char const* s) { for (; *s; s++) k(T_CAR, 0, static_cast<unsigned char>(*s)); return *this; }
    std::string s() const { return { e.t, e.n }; }
    std::string choix() const { return { e.t + ed_debut(&e), ed_fin(&e) - ed_debut(&e) }; }
};

int main()
{
    {
        Texte t("une phrase");
        t.k(T_GAUCHE).k(T_GAUCHE).tape("X");
        verifie(t.s() == "une phraXse", "les fleches circulent dans une phrase");
        t.k(T_DEBUT).k(T_DROITE).k(T_SUPPR);
        verifie(t.s() == "ue phraXse", "Debut, droite, Suppr");
        t.k(T_FIN).k(T_RETOUR);
        verifie(t.s() == "ue phraXs", "Fin, Retour");
    }
    {
        Texte t("\xc3\xa9t\xc3\xa9");
        t.k(T_GAUCHE).k(T_RETOUR);
        verifie(t.s() == "\xc3\xa9\xc3\xa9", "un accent est un seul caractere");
        t.k(T_CAR, M_ALTGR, 0x20ac);
        verifie(t.s() == "\xc3\xa9\xe2\x82\xac\xc3\xa9", "AltGr+E ecrit l'euro");
        t.k(T_CAR, M_CTRL, 'b');
        verifie(t.s().size() == 7, "Ctrl+lettre n'ecrit rien");
    }
    {
        Texte t("un deux  trois");
        t.k(T_GAUCHE, M_CTRL);
        verifie(t.e.c == 9, "Ctrl+gauche : debut du mot");
        t.k(T_GAUCHE, M_CTRL | M_MAJ);
        verifie(t.choix() == "deux  ", "Ctrl+Maj+gauche : choisit le mot");
        t.tape("2 ");
        verifie(t.s() == "un 2 trois", "taper remplace la selection");
        t.k(T_DEBUT, M_CTRL).k(T_DROITE, M_CTRL);
        verifie(t.e.c == 3, "Ctrl+droite : mot suivant");
        t.k(T_SUPPR, M_CTRL);
        verifie(t.s() == "un trois", "Ctrl+Suppr efface le mot");
        ed_choisit_mot(&t.e, 5);
        verifie(t.choix() == "trois", "double clic : le mot");
        t.k(T_DROITE);
        verifie(!ed_choisi(&t.e) && t.e.c == 8, "la fleche replie la selection");
    }
    {
        Texte t("");
        t.tape("bonjour le monde");
        ed_annule(&t.e);
        verifie(t.s() == "bonjour le ", "annuler retire le dernier mot");
        ed_annule(&t.e); ed_annule(&t.e);
        verifie(t.s().empty() && !ed_annule(&t.e), "annuler jusqu'au vide");
        while (ed_retablit(&t.e)) { }
        verifie(t.s() == "bonjour le monde", "retablir rend tout");
        ed_annule(&t.e);
        t.tape("toi");
        verifie(t.s() == "bonjour le toi" && !ed_retablit(&t.e), "ecrire apres annuler oublie la suite");
        t.k(T_DEBUT, M_MAJ).k(T_RETOUR);
        ed_annule(&t.e);
        verifie(t.s() == "bonjour le toi", "un effacement s'annule");
    }
    {
        Texte t("Chat chat CHAT \xc3\x89t\xc3\xa9"), q("chat"), r("chien"), v("\xc3\xa9T\xc3\x89");
        size_t rang;
        ed_va(&t.e, 0, 0);
        verifie(ed_compte(&t.e, &q.e, &rang) == 3, "la recherche ignore la casse");
        verifie(ed_cherche(&t.e, &q.e, 1, 0) == 5 && ed_cherche(&t.e, &q.e, 11, 0) == 0, "suivant, puis reprend au debut");
        verifie(ed_cherche(&t.e, &q.e, 4, 1) == 0, "precedent");
        verifie(ed_cherche(&t.e, &v.e, 0, 0) == 15, "la casse des accents aussi");
        verifie(ed_remplace_tout(&t.e, &q.e, &r.e) == 3 && t.s() == "chien chien chien \xc3\x89t\xc3\xa9", "remplacer tout");
        ed_annule(&t.e);
        verifie(t.s() == "Chat chat CHAT \xc3\x89t\xc3\xa9", "un seul annuler defait tout le remplacement");
        ed_retablit(&t.e);
        verifie(t.s().rfind("chien chien chien", 0) == 0, "un seul retablir le refait");
    }
    {
        Texte t("abc", 4);
        verifie(ed_touche(&t.e, T_CAR, 'd', 0) == 1 && ed_touche(&t.e, T_CAR, 'e', 0) == -1 && t.s() == "abcd", "un texte plein refuse sans deborder");
        Texte v("");
        for (uint32_t c = 0; c <= T_MENU; c++) for (uint32_t m = 0; m < 16; m++) if (c != T_CAR) v.k(c, m);
        verifie(v.s().empty(), "un texte vide supporte toutes les touches");
    }
    // Au hasard : le curseur reste sur un caractere, et tout s'annule.
    {
        Texte t("");
        uint32_t x = 12345;
        bool sain = true;
        uint32_t const lettres[] = { 'a', ' ', 0xe9, 0x20ac, 'Z', 0x1f600 };
        for (int i = 0; i < 20000; i++) {
            x = x * 1664525u + 1013904223u;
            uint32_t const r = x >> 8;
            if (r % 11 == 0) ed_annule(&t.e);
            else if (r % 13 == 0) ed_retablit(&t.e);
            else if (r % 17 == 0) ed_insere(&t.e, "\n", 1);
            else t.k(r % 2 ? uint32_t(T_CAR) : (r >> 4) % T_MENU, (r % 2 ? 0 : (r >> 9) & 3), lettres[(r >> 5) % 6]);
            sain = sain && t.e.c <= t.e.n && t.e.a <= t.e.n && !ed_suite(&t.e, t.e.c) && !ed_suite(&t.e, t.e.a)
                && strlen(t.e.t) == t.e.n;
        }
        verifie(sain, "vingt mille touches au hasard laissent un texte sain");
        while (ed_annule(&t.e)) { }
        verifie(t.s().empty(), "tout annuler rend le document de depart");
    }
    std::printf("%s\n", echecs ? "ECHEC" : "edition de Notes : OK");
    return echecs != 0;
}
