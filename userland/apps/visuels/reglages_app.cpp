// BOUCHAUD_VISUELS_REGLAGES_V1 : /bin/visuels-reglages, la fenetre Reglages.
//
// L'interface est celle de BouchaudVisuels (blocs intacts de ajustes/main.cpp, voir
// extrait_reglages.sh). Seules les PAGES sont ecrites ici : elles montrent
// l'etat de Bouchaud OS lu dans /proc/bouchaud/systeme, relu chaque seconde.
#include "reglages_extrait.inc"
#include "compat/polices.h"

#include <poll.h>
#include <sys/mman.h>
#include <unistd.h>
#include <fstream>

namespace {

// ================= L'etat de la machine
std::multimap<std::string, std::string> g_etat;
std::string g_brut;

std::wstring large(const std::string& s) {
    std::wstring w;
    for (size_t i = 0; i < s.size();) {
        unsigned char c = s[i];
        int n = c < 0x80 ? 0 : c < 0xE0 ? 1 : c < 0xF0 ? 2 : 3;
        uint32_t v = n == 0 ? c : c & (0x3F >> n);
        for (int k = 1; k <= n && i + k < s.size(); k++) v = v << 6 | (s[i + k] & 0x3F);
        w += (wchar_t)v;
        i += n + 1;
    }
    return w;
}

std::string etroit(const std::wstring& w) {
    std::string s;
    for (uint32_t v : w) {
        if (v < 0x80) s += (char)v;
        else if (v < 0x800) { s += (char)(0xC0 | v >> 6); s += (char)(0x80 | (v & 0x3F)); }
        else { s += (char)(0xE0 | v >> 12); s += (char)(0x80 | (v >> 6 & 0x3F)); s += (char)(0x80 | (v & 0x3F)); }
    }
    return s;
}

bool lit_etat() {
    const char* chemin = getenv("VISUELS_ETAT");
    std::ifstream f(chemin ? chemin : "/proc/bouchaud/systeme");
    std::string tout((std::istreambuf_iterator<char>(f)), std::istreambuf_iterator<char>());
    if (tout == g_brut) return false;
    g_brut = tout;
    g_etat.clear();
    for (size_t d = 0; d < tout.size();) {
        size_t fin = tout.find('\n', d);
        if (fin == std::string::npos) fin = tout.size();
        std::string l = tout.substr(d, fin - d);
        size_t e = l.find('=');
        if (e != std::string::npos) g_etat.insert({ l.substr(0, e), l.substr(e + 1) });
        d = fin + 1;
    }
    return true;
}

std::string brut(const char* cle, const char* defaut = "") {
    auto it = g_etat.find(cle);
    return it == g_etat.end() ? defaut : it->second;
}
long nombre(const char* cle) { return atol(brut(cle, "0").c_str()); }
std::wstring texte(const char* cle) { return large(brut(cle, "inconnu")); }
// Sans le conseil entre parentheses, qui s'adresse au terminal.
std::wstring texte_bref(const char* cle) {
    std::wstring t = texte(cle);
    return t.substr(0, t.find(L" ("));
}
std::wstring oui_non(const char* cle, const wchar_t* oui, const wchar_t* non) {
    if (!g_etat.count(cle)) return L"inconnu";
    return nombre(cle) ? oui : non;
}
std::vector<std::string> champs(const std::string& s) {
    std::vector<std::string> r;
    size_t d = 0;
    for (;;) {
        size_t t = s.find('\t', d);
        r.push_back(s.substr(d, t == std::string::npos ? t : t - d));
        if (t == std::string::npos) return r;
        d = t + 1;
    }
}

// ================= Briques de page
aj::Row ligne(const std::wstring& libelle, const std::wstring& valeur, const std::wstring& detail = L"") {
    aj::Row r;
    r.label = libelle;
    r.detail = detail;
    r.value = [valeur] { return valeur; };
    return r;
}
aj::Group groupe(const std::wstring& titre, std::vector<aj::Row> lignes) {
    aj::Group g;
    g.title = titre;
    g.rows = std::move(lignes);
    return g;
}
std::wstring entier(long v, const wchar_t* unite = L"") { return std::to_wstring(v) + unite; }
std::wstring duree(long s) {
    if (s < 60) return entier(s, L" s");
    if (s < 3600) return entier(s / 60, L" min");
    return entier(s / 3600, L" h ") + entier(s / 60 % 60, L" min");
}

// ================= Des phrases entieres
// Leurs lignes coupent un texte long ; une explication se lit jusqu'au bout.
const float MARGE_PHRASE = 34;
extern int LARGEUR;
std::vector<std::wstring> coupe(const std::wstring& texte, IDWriteTextFormat* police, float largeur) {
    std::vector<std::wstring> lignes;
    std::wstring l;
    for (size_t i = 0; i < texte.size();) {
        size_t f = std::min(texte.find(L' ', i), texte.size());
        std::wstring essai = l.empty() ? texte.substr(i, f - i) : l + L' ' + texte.substr(i, f - i);
        if (!l.empty() && TextWidth(essai, police) > largeur) { lignes.push_back(l); essai = texte.substr(i, f - i); }
        l = essai;
        i = f + 1;
    }
    if (!l.empty()) lignes.push_back(l);
    return lignes;
}
// `niveau` : bien, inconnu, attention, grave.
aj::Row phrase(const std::string& niveau, const std::wstring& dit, const std::wstring& conseil) {
    float l = LARGEUR - SIDE_W - 2 * PAD - MARGE_PHRASE - 14;
    auto haut = coupe(dit, g_tfBody, l), bas = coupe(conseil, g_tfSmall, l);
    aj::Row r;
    r.kind = aj::Kind::Custom;
    r.height = 20 + 18.f * haut.size() + 15.f * bas.size() + (bas.empty() ? 0 : 3);
    UINT32 teinte = niveau == "grave" ? 0xFF3B30 : niveau == "attention" ? 0xFF9500 : niveau == "bien" ? 0x34C759 : 0x8E8E93;
    r.draw = [=](aj::Ctx& c, D2D1_RECT_F z) {
        c.br->SetColor(Rgb(teinte));
        c.dc->FillRoundedRectangle(D2D1::RoundedRect(D2D1::RectF(z.left + 13, z.top + 14, z.left + 23, z.top + 24), 5, 5), c.br);
        float y = z.top + 10;
        for (auto& s : haut) { aj::Text(c, s, D2D1::RectF(z.left + MARGE_PHRASE, y, z.right - 4, y + 18), c.body, c.text); y += 18; }
        y += 3;
        for (auto& s : bas) { aj::Text(c, s, D2D1::RectF(z.left + MARGE_PHRASE, y, z.right - 4, y + 15), c.note, c.text2); y += 15; }
    };
    return r;
}

// ================= Les reglages
int g_canal = -1;
void envoie(int fd, uint16_t genre, const void* charge, uint32_t n);
// Demande au bureau, et note la valeur sans attendre la prochaine lecture.
void regle(const char* cle_bureau, int valeur, const char* cle_etat, int valeur_etat) {
    auto it = g_etat.find(cle_etat);
    if (it != g_etat.end()) it->second = std::to_string(valeur_etat);
    if (g_canal < 0) return;
    char t[48];
    int n = snprintf(t, sizeof t, "visuels:%s=%d", cle_bureau, valeur);
    envoie(g_canal, 3, t, n);
}
aj::Row curseur(const std::wstring& libelle, std::function<float()> lire, std::function<void(float)> ecrire) {
    aj::Row r;
    r.kind = aj::Kind::Slider;
    r.label = libelle;
    r.min = 0;
    r.max = 100;
    r.getF = std::move(lire);
    r.setF = std::move(ecrire);
    return r;
}

// ================= Wi-Fi et Bluetooth
// Le noyau ne garde que le dernier resultat : on garde ici celui de chaque
// recherche.
std::vector<std::string> g_reseaux, g_appareils;
bool g_wifi_cherche = false, g_bt_cherche = false;
// Voir « Le panneau ».
enum Panneau { AUCUN, P_WIFI, P_BLUETOOTH };
Panneau g_panneau = AUCUN;

// La demande en cours de saisie : le nom choisi, le mot de passe tape.
std::string g_choisi, g_secret;
bool g_montre_secret = false;
std::wstring g_radio_message;
bool g_radio_message_bt = false;  // il parle du Bluetooth, et non du Wi-Fi
long g_radio_vue = -1;

std::wstring explique(const std::string& m) {
    if (m.find("introuvable") != std::string::npos) return L"Ce réseau n'est plus à portée.";
    if (m.find("sans issue") != std::string::npos || m.find("MIC") != std::string::npos || m.find("4-way") != std::string::npos)
        return L"Pas de réponse du réseau. Vérifie le mot de passe.";
    if (m.find("non geree") != std::string::npos) return L"La sécurité de ce réseau n'est pas encore prise en charge.";
    return large(m);
}

void oublie_secret() {
    std::fill(g_secret.begin(), g_secret.end(), '\0');
    g_secret.clear();
    g_choisi.clear();
    g_montre_secret = false;
}

// Genre 9 : une demande radio (voir `gui::protocole::Genre::ReglageRadio`).
// La radio ne fait qu'une chose a la fois : demandee pendant une recherche, une
// connexion part des que celle-ci finit.
std::string g_differee;
bool occupee() { long n = nombre("radio.en_cours"); return !g_differee.empty() || (n != 0 && n != 3 && n != 7); }
void demande_radio(std::string charge) {
    if (nombre("radio.en_cours")) { g_differee.swap(charge); std::fill(charge.begin(), charge.end(), '\0'); return; }
    if (g_canal >= 0) envoie(g_canal, 9, charge.data(), charge.size());
    std::fill(charge.begin(), charge.end(), '\0');
}

void rejoint() {
    size_t n = g_secret.size();
    if (g_choisi.empty() || g_choisi.size() > 32 || occupee() || (n != 0 && (n < 8 || n > 63))) return;
    demande_radio(std::string{ '\1', (char)g_choisi.size() } + g_choisi + g_secret);
    g_radio_message.clear();
    auto it = g_etat.find("radio.en_cours");
    if (it != g_etat.end()) it->second = "12";
    oublie_secret();
}

// Le champ du mot de passe : des points, sauf si on demande a le voir.
void dessine_champ(aj::Ctx& c, D2D1_RECT_F r) {
    D2D1_RECT_F f = D2D1::RectF(r.left + 12, r.top + 7, r.right - 12, r.bottom - 7);
    c.br->SetColor(c.dark ? D2D1::ColorF(0, 0, 0, 0.28f) : D2D1::ColorF(1, 1, 1, 1));
    c.dc->FillRoundedRectangle(D2D1::RoundedRect(f, 7, 7), c.br);
    c.br->SetColor(c.accent);
    c.dc->DrawRoundedRectangle(D2D1::RoundedRect(f, 7, 7), c.br, 1.5f);
    std::wstring t = g_montre_secret ? large(g_secret) : std::wstring(g_secret.size(), L'•');
    D2D1_RECT_F z = D2D1::RectF(f.left + 11, f.top, f.right - 11, f.bottom);
    if (t.empty()) aj::Text(c, L"Mot de passe", z, c.body, c.text3);
    else aj::Text(c, t, z, c.body, c.text);
    float x = z.left + (t.empty() ? 0 : TextWidth(t, c.body)) + 1;
    if (x < z.right) {
        c.br->SetColor(c.accent);
        c.dc->FillRectangle(D2D1::RectF(x, f.top + 7, x + 1.5f, f.bottom - 7), c.br);
    }
}

aj::Group groupe_saisie() {
    aj::Row champ;
    champ.kind = aj::Kind::Custom;
    champ.height = 46;
    champ.draw = dessine_champ;
    aj::Row voir;
    voir.kind = aj::Kind::Toggle;
    voir.label = L"Afficher le mot de passe";
    voir.get = [] { return g_montre_secret; };
    voir.set = [](bool v) { g_montre_secret = v; };
    aj::Row ok;
    ok.kind = aj::Kind::Button;
    ok.label = L"8 caractères au moins";
    ok.button = L"Se connecter";
    ok.enabled = g_secret.size() >= 8;
    ok.click = rejoint;
    aj::Row non;
    non.kind = aj::Kind::Button;
    non.label = L"";
    non.button = L"Annuler";
    non.noLine = true;
    non.click = oublie_secret;
    return groupe(L"Rejoindre « " + large(g_choisi) + L" »", { champ, voir, ok, non });
}

// Taper cherche une page ; Entree ouvre celle dont le nom commence ainsi (le
// premier de ses mots-cles, sans accent), sinon la premiere trouvee.
int meilleure_page() {
    std::wstring q = g_search.text;
    for (auto& ch : q) ch = towlower(ch);
    for (int i : g_sideVisible) if (SidebarItems()[i].keywords.rfind(q, 0) == 0) return i;
    return g_sideVisible[0];
}
bool cherche(uint32_t unicode, uint32_t code) {
    std::wstring& t = g_search.text;
    if (g_panneau) return false;
    if (code == 1 && !t.empty() && !g_sideVisible.empty()) { int page = meilleure_page(); t.clear(); SelectSide(page); }
    else if (code == 8) { t.clear(); g_searchFocus = false; }
    else if (code == 2) { if (!t.empty()) t.pop_back(); }
    else if (code == 0 && unicode >= 32 && unicode != 127 && t.size() < 24) { t += (wchar_t)unicode; g_searchFocus = true; }
    else return false;
    UpdateSideVisible();
    return true;
}

// Une touche. Vrai si l'image change.
bool touche(uint32_t unicode, uint32_t code) {
    if (g_choisi.empty()) return cherche(unicode, code);
    // Les codes de `gui::protocole` : caractere, entree, retour, echappement.
    if (code == 1) { if (g_secret.size() >= 8) rejoint(); }
    else if (code == 8) oublie_secret();
    else if (code == 2) { if (!g_secret.empty()) g_secret.pop_back(); }
    else if (code == 0 && unicode >= 32 && unicode < 127 && g_secret.size() < 63) g_secret += (char)unicode;
    else return false;
    ShowPage();
    return true;
}

void retient_recherches() {
    if (long n = nombre("radio.terminees"); n != g_radio_vue) {
        // Une action vient de finir : son echec se dit, une fois.
        bool premiere = g_radio_vue < 0;
        g_radio_vue = n;
        long a = nombre("radio.action");
        if (!premiere && (a == 12 || a == 14)) g_radio_message_bt = a == 14, g_radio_message = nombre("radio.reussie") ? L"" : explique(brut("radio.message"));
    }
    long action = nombre("radio.action");
    if (nombre("radio.en_cours") || (action != 3 && action != 7)) return;
    auto& liste = action == 3 ? g_reseaux : g_appareils;
    (action == 3 ? g_wifi_cherche : g_bt_cherche) = true;
    liste.clear();
    auto plage = g_etat.equal_range("radio.ligne");
    for (auto it = plage.first; it != plage.second; ++it) liste.push_back(it->second);
    // Le plus proche d'abord ; un reseau a plusieurs bornes n'a qu'une ligne ;
    // les appareils sans nom, qu'on ne peut pas choisir, a la fin.
    auto sans_nom = [&](const std::string& s) {
        size_t e = action == 3 ? 0 : s.find(' ', s.find(" type=") + 1);
        return action == 3 ? s[0] == ' ' : e == std::string::npos || e + 1 >= s.size();
    };
    auto signal = [](const std::string& s) { size_t p = s.rfind(" rssi="); return p == std::string::npos ? -999 : atoi(s.c_str() + p + 6); };
    std::stable_sort(liste.begin(), liste.end(), [&](const std::string& a, const std::string& b) {
        bool na = sans_nom(a), nb = sans_nom(b);
        return na != nb ? nb : signal(a) > signal(b);
    });
    if (action == 3) {
        std::vector<std::string> vus, une_fois;
        for (auto& s : liste) {
            std::string nom = s.substr(0, s.rfind(" canal="));
            if (std::find(vus.begin(), vus.end(), nom) != vus.end()) continue;
            vus.push_back(nom);
            une_fois.push_back(s);
        }
        liste.swap(une_fois);
    }
}

aj::Row bouton(const std::wstring& libelle, const wchar_t* texte_bouton, int action) {
    aj::Row r;
    r.kind = aj::Kind::Button;
    r.label = libelle;
    long en_cours = nombre("radio.en_cours");
    r.button = en_cours == action ? L"En cours…" : texte_bouton;
    r.enabled = en_cours == 0;
    r.click = [action] {
        if (nombre("radio.en_cours")) return;
        regle("radio", action, "radio.en_cours", action);
    };
    return r;
}

/// La radio allumee se dit ; eteinte ou en panne, elle s'allume d'un bouton.
aj::Row radio(const std::wstring& libelle, const char* etat, int action) {
    const std::string e = brut(etat);
    if (e.rfind("prêt", 0) == 0 || e.rfind("connecté", 0) == 0) return ligne(libelle, L"Allumée");
    aj::Row r = bouton(libelle, L"Allumer", action);
    r.detail = texte_bref(etat);
    return r;
}

std::wstring force(int rssi) {
    return rssi >= -55 ? L"Signal excellent" : rssi >= -67 ? L"Signal bon" : rssi >= -78 ? L"Signal moyen" : L"Signal faible";
}

// « nom canal=36 rssi=-60 Wpa2 »
aj::Group groupe_reseaux() {
    std::vector<aj::Row> l;
    for (auto& s : g_reseaux) {
        size_t c = s.rfind(" canal="), r = s.rfind(" rssi=");
        if (c == std::string::npos || r == std::string::npos || r < c) continue;
        std::string nom = s.substr(0, c);
        int rssi = atoi(s.c_str() + r + 6);
        size_t espace = s.find(' ', r + 6);
        std::string securite = espace == std::string::npos ? "" : s.substr(espace + 1);
        bool ouvert = securite.find("Ouvert") != std::string::npos;
        std::wstring detail = force(rssi) + (ouvert ? L" · réseau ouvert" : L" · protégé");
        if (nom.empty() || nom == "?") { l.push_back(ligne(L"Réseau masqué", L"", detail)); continue; }
        if (nombre("wifi.connecte") && nom == brut("wifi.reseau")) { if (!g_panneau) l.push_back(ligne(large(nom), L"Connecté", detail)); continue; }
        aj::Row b;
        b.kind = aj::Kind::Button;
        b.label = large(nom);
        b.detail = detail;
        b.button = L"Rejoindre";
        b.enabled = !occupee();
        b.click = [nom, ouvert] {
            oublie_secret();
            g_radio_message.clear();
            g_choisi = nom;
            if (ouvert) rejoint();
            else g_scroll = g_scrollTarget = 0;
        };
        l.push_back(b);
    }
    if (l.empty()) l.push_back(ligne(g_wifi_cherche ? L"Aucun réseau trouvé" : g_panneau ? L"Recherche en cours…" : L"Lance une recherche", L""));
    return groupe(g_panneau && nombre("wifi.connecte") ? L"Autres réseaux" : L"Réseaux à proximité", l);
}

// « aa:bb:cc:dd:ee:ff rssi=-60 nom »
aj::Group groupe_appareils() {
    std::vector<aj::Row> l;
    for (auto& s : g_appareils) {
        size_t r = s.find(" rssi=");
        if (r != 17) continue;
        int rssi = atoi(s.c_str() + r + 6);
        size_t espace = s.find(' ', r + 6);
        std::string nom = espace == std::string::npos ? "" : s.substr(espace + 1);
        int genre = 0;
        if (!nom.compare(0, 5, "type=")) {
            genre = atoi(nom.c_str() + 5);
            size_t e = nom.find(' ');
            nom = e == std::string::npos ? "" : nom.substr(e + 1);
        }
        std::string adresse = s.substr(0, 17);
        // Sans nom, rien ne dit que c'est un clavier ou une souris.
        if (nom.empty() && g_panneau) continue;
        if (nom.empty()) { l.push_back(ligne(L"Appareil sans nom", force(rssi), large(adresse))); continue; }
        aj::Row b;
        b.kind = aj::Kind::Button;
        b.label = large(nom);
        b.detail = force(rssi) + L" · " + large(adresse);
        b.button = L"Connecter";
        b.enabled = !occupee() && !g_etat.count("bluetooth.appareil");
        b.click = [adresse, genre] {
            std::string charge = "\3";
            for (int i = 0; i < 6; i++) charge += (char)strtol(adresse.substr(i * 3, 2).c_str(), nullptr, 16);
            g_radio_message.clear();
            demande_radio(charge + (char)genre);
        };
        l.push_back(b);
    }
    if (l.empty()) l.push_back(ligne(g_bt_cherche ? L"Aucun appareil trouvé" : g_panneau ? L"Recherche en cours…" : L"Lance une recherche", L""));
    return groupe(L"Appareils à proximité", l);
}

// ================= Le panneau : une radio, sans le reste des Reglages
// Ouvert par un appui long sur son bouton. La recherche part seule et se
// refait, sauf pendant la saisie d'un mot de passe.

bool allumee(const char* etat) {
    const std::string e = brut(etat);
    return e.rfind("prêt", 0) == 0 || e.rfind("connecté", 0) == 0;
}

void envoie_differee() {
    if (g_differee.empty() || nombre("radio.en_cours")) return;
    std::string charge;
    charge.swap(g_differee);
    int action = charge[0] == '\1' ? 12 : charge[0] == '\3' ? 14 : 0;
    demande_radio(std::move(charge));
    if (auto it = g_etat.find("radio.en_cours"); action && it != g_etat.end()) it->second = std::to_string(action);
}

void cherche_seul() {
    static time_t derniere = 0;
    bool bt = g_panneau == P_BLUETOOTH;
    if (!g_panneau || !g_choisi.empty() || nombre("radio.en_cours") || !allumee(bt ? "bluetooth.etat" : "wifi.etat")) return;
    if (derniere && time(nullptr) - derniere < 20) return;
    derniere = time(nullptr);
    regle("radio", bt ? 7 : 3, "radio.en_cours", bt ? 7 : 3);
}

aj::Row interrupteur(const std::wstring& libelle, const char* cle, const char* etat, int allume, int eteint) {
    aj::Row b;
    b.kind = aj::Kind::Toggle;
    b.label = libelle;
    long en_cours = nombre("radio.en_cours");
    b.detail = en_cours == allume ? L"Allumage…" : en_cours == eteint ? L"Extinction…" : L"";
    b.get = [=] { long c = nombre("radio.en_cours"); return c == allume || (c != eteint && allumee(etat)); };
    b.set = [=](bool v) { if (!nombre("radio.en_cours")) regle(cle, v, "radio.en_cours", v ? allume : eteint); };
    return b;
}

aj::Page page_panneau() {
    aj::Page p;
    bool bt = g_panneau == P_BLUETOOTH;
    if (!g_choisi.empty()) { p.groups.push_back(groupe_saisie()); return p; }
    std::vector<aj::Row> l = { bt ? interrupteur(L"Bluetooth", "bluetooth", "bluetooth.etat", 6, 17) : interrupteur(L"Wi‑Fi", "wifi", "wifi.etat", 15, 16) };
    long en_cours = nombre("radio.en_cours");
    if (!bt && nombre("wifi.connecte")) {
        aj::Row b = bouton(g_etat.count("wifi.reseau") ? texte("wifi.reseau") : std::wstring(L"Réseau"), L"Oublier", 13);
        b.detail = L"Connecté";
        b.click = [] { demande_radio("\2"); };
        l.push_back(b);
    } else if (bt && g_etat.count("bluetooth.appareil")) {
        auto c = champs(brut("bluetooth.appareil"));
        aj::Row b = bouton(large(c[0]), L"Déconnecter", 0);
        b.enabled = true;
        b.button = L"Déconnecter";
        b.detail = c.size() > 1 && c[1] == "1" ? L"Connecté" : L"Connexion en cours…";
        b.click = [] { demande_radio("\4"); };
        l.push_back(b);
    } else if (!g_differee.empty() || en_cours == 12 || en_cours == 4 || en_cours == 14) l.push_back(ligne(L"Connexion en cours…", L""));
    else if (g_radio_message_bt == bt && !g_radio_message.empty()) l.push_back(ligne(L"Connexion impossible", L"", g_radio_message));
    p.groups.push_back(groupe(L"", l));
    if (!allumee(bt ? "bluetooth.etat" : "wifi.etat")) return p;
    aj::Group g = bt ? groupe_appareils() : groupe_reseaux();
    if (en_cours == (bt ? 7 : 3)) g.title += L" · recherche…";
    p.groups.push_back(g);
    if (bt) p.groups.push_back(groupe(L"", { ligne(L"Votre appareil n'est pas l\u00e0 ?", L"", L"Mettez-le en mode appairage, pr\u00e8s de l'ordinateur") }));
    return p;
}

// ================= Les pages
// Ce que le systeme constate, ce qu'il propose ; la personne decide.
aj::Group groupe_constats() {
    std::vector<aj::Row> l;
    int soucis = 0;
    auto plage = g_etat.equal_range("constat");
    for (auto it = plage.first; it != plage.second; ++it) {
        auto c = champs(it->second);
        if (c.size() < 4) continue;
        soucis += c[0] != "bien";
        l.push_back(phrase(c[0], large(c[1]), large(c[2])));
        if (c[3].empty()) continue;
        aj::Row b;
        b.kind = aj::Kind::Button;
        b.noLine = true;
        b.button = L"Ouvrir " + large(c[3]);
        b.click = [nom = c[3]] { if (g_canal >= 0) envoie(g_canal, 14, nom.data(), nom.size()); };
        l.push_back(b);
    }
    if (l.empty()) l.push_back(ligne(L"Aucune mesure pour l'instant", L""));
    return groupe(soucis == 0 ? L"Tout va bien" : soucis == 1 ? L"Un point mérite votre attention" : L"Plusieurs points méritent votre attention", l);
}

aj::Page page_systeme() {
    aj::Page p;
    p.groups.push_back(groupe_constats());
    std::vector<aj::Row> arretees;
    auto plage = g_etat.equal_range("incident");
    for (auto it = plage.first; it != plage.second && arretees.size() < 6; ++it) {
        auto c = champs(it->second);
        if (c.size() == 3) arretees.push_back(phrase("attention", large(c[0]) + L", " + large(c[2]), large(c[1])));
    }
    // Une seule est deja dans les constats.
    if (arretees.size() > 1) p.groups.push_back(groupe(L"Applications arrêtées depuis un jour", arretees));
    p.groups.push_back(groupe(L"Bouchaud OS", {
        ligne(L"Version", large(brut("systeme.version", "inconnue").substr(0, 12))),
        ligne(L"Emplacement de démarrage", texte("systeme.emplacement")),
        ligne(L"Santé", oui_non("systeme.sain", L"Confirmée", L"En cours de vérification")),
        ligne(L"Allumé depuis", duree(nombre("systeme.allume_s"))),
        ligne(L"Programmes en marche", entier(nombre("processus.nombre"))),
    }));
    return p;
}

aj::Page page_wifi() {
    if (g_panneau) return page_panneau();
    aj::Page p;
    if (!g_choisi.empty()) p.groups.push_back(groupe_saisie());
    std::vector<aj::Row> l;
    if (nombre("radio.en_cours") == 12 || nombre("radio.en_cours") == 4) l.push_back(ligne(L"Connexion", L"Connexion en cours…"));
    else if (nombre("wifi.connecte")) {
        aj::Row b = bouton(g_etat.count("wifi.reseau") ? texte("wifi.reseau") : std::wstring(L"Réseau"), L"Oublier", 13);
        b.detail = L"Connecté";
        b.click = [] { demande_radio("\2"); };
        l.push_back(b);
    } else l.push_back(ligne(L"Connexion", L"Non connecté", g_radio_message_bt ? L"" : g_radio_message));
    p.groups.push_back(groupe(L"Wi‑Fi", l));
    p.groups.push_back(groupe(L"", {
        ligne(L"Internet passe par", oui_non("reseau.par_wifi", L"le Wi‑Fi", L"le câble"), L"Le Wi‑Fi prend le relais quand le câble est débranché"),
        bouton(L"Réseaux", L"Rechercher", 3),
        radio(L"Radio Wi‑Fi", "wifi.etat", 1),
    }));
    p.groups.push_back(groupe_reseaux());
    return p;
}

aj::Page page_bluetooth() {
    if (g_panneau) return page_panneau();
    aj::Page p;
    if (g_etat.count("bluetooth.appareil")) {
        auto c = champs(brut("bluetooth.appareil"));
        aj::Row b;
        b.kind = aj::Kind::Button;
        b.label = large(c[0]);
        b.detail = c.size() > 1 && c[1] == "1" ? L"Connecté" : L"Connexion en cours…";
        b.button = L"Déconnecter";
        b.click = [] { demande_radio("\4"); };
        p.groups.push_back(groupe(L"Mon appareil", { b }));
    } else if (g_radio_message_bt && !g_radio_message.empty()) p.groups.push_back(groupe(L"", { ligne(L"Connexion impossible", L"", g_radio_message) }));
    p.groups.push_back(groupe(L"Bluetooth", {
        radio(L"Radio Bluetooth", "bluetooth.etat", 6),
        bouton(L"Appareils", L"Rechercher", 7),
    }));
    p.groups.push_back(groupe_appareils());
    return p;
}

aj::Page page_reseau() {
    aj::Page p;
    p.groups.push_back(groupe(L"Réseau", {
        ligne(L"Adresse obtenue", oui_non("reseau.bail", L"Oui", L"Non")),
        ligne(L"Adresse de cet ordinateur", g_etat.count("reseau.adresse") ? texte("reseau.adresse") : std::wstring(L"aucune")),
        ligne(L"Internet passe par", oui_non("reseau.par_wifi", L"le Wi‑Fi", L"le câble")),
        ligne(L"Paquets reçus par câble", entier(nombre("reseau.cable_recus"))),
    }));
    return p;
}

aj::Page page_son() {
    aj::Page p;
    std::vector<aj::Row> l = { ligne(L"Sortie son", oui_non("son.pret", L"Détectée", L"Absente")) };
    if (g_etat.count("son.volume")) {
        l.push_back(curseur(L"Volume", [] { return (float)nombre("son.volume"); }, [](float v) {
            int n = (int)std::lround(v);
            regle("volume", n, "son.volume", n);
        }));
        aj::Row muet;
        muet.kind = aj::Kind::Toggle;
        muet.label = L"Couper le son";
        muet.get = [] { return nombre("son.muet") != 0; };
        muet.set = [](bool m) { regle("muet", m, "son.muet", m); };
        l.push_back(muet);
    }
    p.groups.push_back(groupe(L"Son", l));

    std::vector<aj::Row> prises;
    auto plage = g_etat.equal_range("son.prise");
    bool choisie = nombre("son.sortie_choisie") != 0;
    for (auto it = plage.first; it != plage.second; ++it) {
        auto c = champs(it->second);
        if (c.size() < 4) continue;
        int noeud = atoi(c[0].c_str());
        std::wstring nom = c[1] == "casque" ? L"Casque" : c[1] == "haut-parleur" ? L"Haut-parleurs"
            : c[1] == "ligne" ? L"Sortie ligne" : c[1] == "écran" ? L"Écran" : L"Autre sortie";
        bool debranchee = c[2] == "0", active = c[3] == "1";
        if (active || debranchee) {
            prises.push_back(ligne(nom, active ? L"En service" : L"Débranchée"));
            continue;
        }
        aj::Row r = ligne(nom, L"");
        r.value = nullptr;
        r.kind = aj::Kind::Button;
        r.button = L"Utiliser";
        r.click = [noeud] { regle("sortie", noeud, "son.sortie_choisie", 1); };
        prises.push_back(r);
    }
    if (prises.size() > 1) {
        aj::Row automatique;
        automatique.kind = aj::Kind::Toggle;
        automatique.label = L"Choisir automatiquement";
        automatique.detail = L"Le casque passe devant dès qu'il est branché";
        automatique.get = [choisie] { return !choisie; };
        automatique.enabled = choisie;
        automatique.set = [](bool) { regle("sortie", 0, "son.sortie_choisie", 0); };
        prises.insert(prises.begin(), automatique);
    }
    if (!prises.empty()) p.groups.push_back(groupe(L"Sortie", prises));
    return p;
}

aj::Page page_ecran() {
    aj::Page p;
    p.groups.push_back(groupe(L"Écran", {
        ligne(L"Résolution", entier(nombre("ecran.largeur"), L" × ") + entier(nombre("ecran.hauteur"))),
    }));
    // La luminosite du bureau va de 20 a 100 ; le curseur de 0 a 100.
    aj::Row lum = curseur(L"Luminosité", [] { return std::max(0.f, (nombre("ecran.luminosite") - 20) * 100 / 80.f); }, [](float v) {
        int n = (int)std::lround(v);
        regle("luminosite", n, "ecran.luminosite", 20 + n * 80 / 100);
    });
    aj::Row sombre;
    sombre.kind = aj::Kind::Toggle;
    sombre.label = L"Mode sombre";
    sombre.get = [] { return nombre("ecran.sombre") != 0; };
    sombre.set = [](bool s) {
        regle("sombre", s, "ecran.sombre", s);
        g_dark = s;
    };
    p.groups.push_back(groupe(L"Affichage", { lum, sombre }));
    return p;
}

aj::Page page_usb() {
    aj::Page p;
    std::vector<aj::Row> appareils;
    auto plage = g_etat.equal_range("usb.appareil");
    for (auto it = plage.first; it != plage.second; ++it) {
        auto c = champs(it->second);
        if (c.size() < 3) continue;
        std::string v = c[0].substr(0, 4);
        std::wstring marque = v == "046d" ? L"Logitech" : v == "8087" ? L"Intel" : v == "045e" ? L"Microsoft" : v == "05ac" ? L"Apple"
            : v == "0781" ? L"SanDisk" : v == "0951" ? L"Kingston" : v == "0bda" ? L"Realtek" : v == "05e3" ? L"Genesys" : L"";
        std::wstring genre = c[1] == "clavier" ? L"Clavier" : c[1] == "souris" ? L"Souris" : c[1] == "concentrateur" ? L"Concentrateur"
            : c[1] == "radio" ? L"Radio Bluetooth" : L"Autre appareil";
        std::wstring debit = c[2] == "low" ? L"1,5 Mb/s" : c[2] == "full" ? L"12 Mb/s" : c[2] == "high" ? L"480 Mb/s"
            : c[2] == "super" ? L"5 Gb/s" : c[2] == "super+" ? L"10 Gb/s" : L"";
        appareils.push_back(ligne(genre, debit, marque.empty() ? large(c[0]) : marque + L" · " + large(c[0])));
    }
    if (appareils.empty()) appareils.push_back(ligne(L"Aucun appareil", L""));
    p.groups.push_back(groupe(L"Appareils branchés", appareils));

    std::vector<aj::Row> l;
    for (auto& [cle, valeur] : g_etat) {
        if (cle.rfind("usb.", 0) || cle == "usb.appareil") continue;
        std::string nom = cle.substr(4);
        for (auto& ch : nom) if (ch == '_') ch = ' ';
        if (!nom.empty()) nom[0] = (char)toupper((unsigned char)nom[0]);
        l.push_back(ligne(large(nom), large(valeur)));
    }
    p.groups.push_back(groupe(L"Mesures", l));
    return p;
}

aj::Page page_materiel() {
    aj::Page p;
    std::vector<aj::Row> l;
    auto etats = g_etat.equal_range("composant");
    for (auto it = etats.first; it != etats.second; ++it) {
        auto c = champs(it->second);
        if (c.size() == 3) l.push_back(phrase(c[0], large(c[1]), large(c[2])));
    }
    if (!l.empty()) l.push_back(phrase("inconnu", L"Un pavé tactile, une caméra ou une batterie ne se voient pas ici.", L""));
    if (!l.empty()) p.groups.push_back(groupe(L"Ce que le système sait faire marcher", l));
    l.clear();
    auto plage = g_etat.equal_range("pci");
    for (auto it = plage.first; it != plage.second; ++it) {
        auto c = champs(it->second);
        if (c.size() < 3) continue;
        long classe = strtol(c[1].c_str(), nullptr, 16), sous = strtol(c[2].c_str(), nullptr, 16);
        const wchar_t* genre = classe == 0x01 ? L"Stockage" : classe == 0x02 ? (sous == 0x80 ? L"Carte Wi‑Fi" : L"Carte réseau")
            : classe == 0x03 ? L"Carte graphique" : classe == 0x04 ? L"Son" : classe == 0x06 ? L"Pont interne"
            : classe == 0x0C ? (sous == 0x03 ? L"Contrôleur USB" : L"Bus série") : classe == 0x08 ? L"Système"
            : classe == 0x10 ? L"Chiffrement" : classe == 0x11 ? L"Capteur" : L"Autre";
        std::string v = c[0].substr(0, 4);
        const wchar_t* marque = v == "1022" || v == "1002" ? L"AMD" : v == "8086" ? L"Intel" : v == "10ec" ? L"Realtek"
            : v == "144d" ? L"Samsung" : v == "1af4" ? L"Virtio" : v == "1234" ? L"QEMU" : L"";
        if (classe == 0x06) continue;  // les ponts n'apprennent rien
        l.push_back(ligne(genre, large(c[0]), marque));
    }
    p.groups.push_back(groupe(L"Composants détectés", l));
    p.groups.push_back(groupe(L"Disque", {
        ligne(L"SSD NVMe", oui_non("disque.nvme", L"Présent", L"Absent")),
        ligne(L"Lu depuis le démarrage", entier(nombre("disque.lu_mo"), L" Mo")),
        ligne(L"Écrit depuis le démarrage", entier(nombre("disque.ecrit_mo"), L" Mo")),
    }));
    return p;
}

// « net.config » : le domaine (net) donne le groupe, le reste le nom.
std::wstring domaine(const std::string& d) {
    static const std::map<std::string, const wchar_t*> m = {
        { "sys", L"Système" }, { "net", L"Réseau" }, { "gui", L"Bureau" }, { "ui", L"Bureau" }, { "web", L"Navigateur" },
        { "browser", L"Navigateur" }, { "audio", L"Son" }, { "wifi", L"Wi‑Fi" }, { "bt", L"Bluetooth" },
        { "usb", L"USB" }, { "storage", L"Stockage" }, { "update", L"Mises à jour" },
    };
    auto it = m.find(d);
    if (it != m.end()) return it->second;
    std::string t = d;
    if (!t.empty()) t[0] = (char)toupper((unsigned char)t[0]);
    return large(t);
}
std::wstring etat_francais(const std::string& e) {
    static const std::map<std::string, const wchar_t*> m = {
        { "inconnu", L"Pas de mesure" }, { "demarrage", L"Démarrage" }, { "actif", L"Actif" }, { "repos", L"Au repos" },
        { "attente", L"En attente" }, { "degrade", L"Dégradé" }, { "reprise", L"Reprise" }, { "arrete", L"Arrêté" },
        { "panne", L"En panne" }, { "indisponible", L"Indisponible" },
    };
    auto it = m.find(e);
    return it == m.end() ? large(e) : it->second;
}

aj::Page page_services() {
    aj::Page p;
    std::vector<std::pair<std::string, std::vector<aj::Row>>> domaines;
    auto plage = g_etat.equal_range("service");
    for (auto it = plage.first; it != plage.second; ++it) {
        auto c = champs(it->second);
        if (c.size() < 5) continue;
        size_t point = c[0].find('.');
        std::string d = c[0].substr(0, point);
        // La ligne du domaine lui-meme (« net ») ne dit rien de plus.
        if (point == std::string::npos && c[1] == "groupe") continue;
        std::string nom = point == std::string::npos ? c[0] : c[0].substr(point + 1);
        std::wstring detail = large(c[3]);
        if (c[4] != "0") detail += (detail.empty() ? L"" : L" · ") + large(c[4]) + L" Mo";
        auto g = std::find_if(domaines.begin(), domaines.end(), [&](auto& x) { return x.first == d; });
        if (g == domaines.end()) { domaines.push_back({ d, {} }); g = domaines.end() - 1; }
        g->second.push_back(ligne(large(nom), etat_francais(c[2]), detail));
    }
    for (auto& g : domaines) p.groups.push_back(groupe(domaine(g.first), g.second));
    return p;
}

// ================= Tout supprimer (BOUCHAUD_EFFACEMENT_V1)
// Deux gestes : demander, puis confirmer en sachant ce qui part. Quitter la page
// ou attendre annule.
bool g_efface = false;
bool g_efface_refuse = false;

aj::Page page_donnees() {
    aj::Page p;
    p.groups.push_back(groupe(L"Où sont vos données", {
        ligne(L"Sur cet ordinateur seulement", L"", L"Aucun compte n'est demandé, et Bouchaud OS n'en envoie aucune copie"),
        ligne(L"Accès des applications", L"", L"L'application Permissions montre et retire chaque accès"),
    }));
    {
        auto bouton = [](const wchar_t* t, const wchar_t* d, const wchar_t* b, int n) {
            aj::Row r;
            r.kind = aj::Kind::Button;
            r.label = t; r.detail = d; r.button = b;
            r.click = [n] {
                char m[32];
                int l = snprintf(m, sizeof m, "visuels:protege=%d", n);
                if (g_canal >= 0) envoie(g_canal, 3, m, l);
            };
            return r;
        };
        bool mot = nombre("protection.mot") == 1;
        auto it = g_etat.find("protection.disque");
        std::string disque = it == g_etat.end() ? "non" : it->second;
        std::vector<aj::Row> l;
        l.push_back(bouton(L"Mot de passe", mot ? L"Demandé à chaque démarrage" : L"Aucun : qui allume cet ordinateur y entre", mot ? L"Changer…" : L"Choisir…", 0));
        if (mot && (disque == "possible" || disque == "non")) l.push_back(bouton(L"Ne plus rien demander", L"", L"Retirer…", 2));
        if (disque == "possible") l.push_back(bouton(L"Chiffrer mes fichiers", L"Un disque volé ne dira plus rien d'eux", L"Chiffrer…", 1));
        else if (disque == "en_cours") l.push_back(ligne(L"Chiffrement de vos fichiers", entier(nombre("protection.chiffre"), L" %"), L"Vous pouvez travailler, et même éteindre"));
        else if (disque == "oui") l.push_back(ligne(L"Vos fichiers sont chiffrés", L"Oui", L"Votre mot de passe, ou la clé de secours, les ouvre"));
        p.groups.push_back(groupe(L"Protection", l));

        // BOUCHAUD_DEMENAGEMENT_V1 : ce qui est encore sur le petit espace.
        double reste = nombre("place.fichiers");
        auto e = g_etat.find("place.etat");
        std::string etat = e == g_etat.end() ? "" : e->second;
        std::vector<aj::Row> place;
        if (etat == "en_cours") place.push_back(ligne(L"Vos fichiers changent d'espace", L"En cours", L"Vous pouvez travailler, et même éteindre"));
        else if (reste > 0) {
            std::wstring combien = entier(reste, reste > 1 ? L" fichiers" : L" fichier");
            place.push_back(bouton(L"Donner plus de place à mes fichiers", L"64 Go au lieu de 64 Mo, avec leurs versions d'avant", L"Déplacer", 3));
            place.push_back(ligne(L"À déplacer", combien, etat == "ouvert" ? L"Un fichier est encore ouvert : fermez-le, puis recommencez"
                : etat == "echec" ? L"Le déplacement n'a pas pu se faire ; rien n'a changé" : L"Ils garderont la même place pour vous"));
        } else if (etat == "fait") place.push_back(ligne(L"Vos fichiers ont tout l'espace", L"64 Go", L"Avec leurs versions d'avant"));
        if (!place.empty()) p.groups.push_back(groupe(L"Place", place));
    }
    if (!g_efface) {
        aj::Row b;
        b.kind = aj::Kind::Button;
        b.label = L"Supprimer toutes mes données";
        b.detail = L"Documents, réglages, mots de passe et applications ajoutées";
        b.button = L"Supprimer…";
        b.click = [] { g_efface = true; g_efface_refuse = false; };
        std::vector<aj::Row> l = { b };
        if (g_efface_refuse) l.push_back(ligne(L"Rien n'a été supprimé", L"", L"Ce système n'est pas installé sur le disque, ou le disque a refusé"));
        p.groups.push_back(groupe(L"Tout supprimer", l));
        return p;
    }
    aj::Row oui, non;
    oui.kind = non.kind = aj::Kind::Button;
    non.label = L"Garder mes données";
    non.button = L"Annuler";
    non.click = [] { g_efface = false; };
    oui.label = L"Tout supprimer, sans retour possible";
    oui.detail = L"L'ordinateur redémarre et revient au premier jour";
    oui.button = L"Supprimer et redémarrer";
    oui.click = [] {
        g_efface = false;
        // Accepte, le bureau redemarre : la suite ne se voit que refusee.
        g_efface_refuse = true;
        if (g_canal >= 0) envoie(g_canal, 17, "TOUT", 4);
    };
    p.groups.push_back(groupe(L"Tout supprimer ?", { non, oui }));
    return p;
}

// ================= Pourquoi, et annuler (BOUCHAUD_HISTORIQUE_V1)
aj::Page page_historique() {
    aj::Page p;
    std::vector<aj::Row> l;
    // BOUCHAUD_POURQUOI_V1 : qui a utilise Internet, qui a modifie quoi.
    std::vector<aj::Row> jours[2], documents;
    auto internet = g_etat.equal_range("internet");
    for (auto it = internet.first; it != internet.second; ++it) {
        auto c = champs(it->second);
        if (c.size() >= 4) jours[c[0] == "1"].push_back(ligne(large(c[1]), large(c[2]), large(c[3])));
    }
    if (jours[0].empty()) jours[0].push_back(ligne(L"Aucun programme", L""));
    p.groups.push_back(groupe(L"Internet, aujourd'hui", jours[0]));
    if (!jours[1].empty()) p.groups.push_back(groupe(L"Internet, hier", jours[1]));
    auto touches = g_etat.equal_range("document");
    for (auto it = touches.first; it != touches.second; ++it) {
        auto c = champs(it->second);
        if (c.size() >= 3) documents.push_back(ligne(large(c[0]), L"", large(c[1]) + L" · " + large(c[2])));
    }
    if (!documents.empty()) p.groups.push_back(groupe(L"Vos derniers documents modifiés, et par qui", documents));
    auto plage = g_etat.equal_range("fait");
    for (auto it = plage.first; it != plage.second; ++it) {
        auto c = champs(it->second);
        if (c.size() < 5) continue;
        std::wstring detail = large(c[3]) + L" · " + large(c[2]);
        if (c[4] != "1") { l.push_back(ligne(large(c[1]), c[4] == "2" ? L"Annulé" : L"", detail)); continue; }
        aj::Row r;
        r.kind = aj::Kind::Button;
        r.label = large(c[1]); r.detail = detail; r.button = L"Annuler";
        std::string n = c[0];
        r.click = [n] {
            std::string m = "visuels:annule=" + n;
            if (g_canal >= 0) envoie(g_canal, 3, m.data(), (uint32_t)m.size());
        };
        l.push_back(r);
    }
    if (l.empty()) l.push_back(ligne(L"Rien n'a encore changé", L"", L"Chaque réglage, installation ou permission s'inscrira ici"));
    p.groups.push_back(groupe(L"Ce qui a changé, et pourquoi", l));
    return p;
}

}  // namespace

// ================= Ce que leur interface demande
std::vector<SideItem>& SidebarItems() {
    static std::vector<SideItem> v = {
        { L"Wi‑Fi", 0xE701, 0x007AFF, page_wifi, 0, L"wifi reseau sans fil", L"wifi" },
        { L"Bluetooth", 0xE702, 0x007AFF, page_bluetooth, 0, L"bluetooth appairage", L"bluetooth" },
        { L"Réseau", 0xE774, 0x007AFF, page_reseau, 0, L"reseau ethernet cable adresse", L"reseau" },
        { L"Système", 0xE770, 0x8E8E93, page_systeme, 1, L"systeme sante diagnostic lenteur chaleur version memoire processeur", L"systeme" },
        { L"Services", 0xE9D9, 0x34C759, page_services, 1, L"services processus pilotes", L"services" },
        { L"Historique", 0xE81C, 0x5856D6, page_historique, 1, L"historique pourquoi annuler changement retour internet document modifié", L"historique" },
        { L"Données", 0xE72E, 0x007AFF, page_donnees, 1, L"donnees confidentialite vie privee supprimer effacer mot de passe chiffrement protection", L"donnees" },
        { L"Écran", 0xE706, 0x007AFF, page_ecran, 2, L"ecran luminosite apparence sombre", L"ecran" },
        { L"Son", 0xE767, 0xFF2D55, page_son, 2, L"son volume audio", L"son" },
        { L"USB", 0xE88E, 0x8E8E93, page_usb, 3, L"usb clavier souris cle", L"usb" },
        { L"Matériel", 0xE950, 0xFF9500, page_materiel, 3, L"materiel pilote composants pci disque ssd", L"materiel" },
    };
    return v;
}
int SidebarIndexFor(const std::wstring& id) {
    auto& v = SidebarItems();
    for (int i = 0; i < (int)v.size(); i++) if (v[i].id == id) return i;
    return -1;
}
std::wstring SymbolFor(const std::wstring& l) {
    static const std::map<std::wstring, std::wstring> m = {
        { L"Wi‑Fi", L"wifi" }, { L"Bluetooth", L"" }, { L"Réseau", L"globe" }, { L"Système", L"desktopcomputer" },
        { L"Services", L"gearshape.fill" }, { L"Écran", L"sun.max.fill" }, { L"Son", L"speaker.wave.3.fill" },
        { L"USB", L"cable.connector" }, { L"Données", L"hand.raised.fill" }, { L"Historique", L"clock.fill" }, { L"Matériel", L"internaldrive.fill" },
    };
    auto it = m.find(l);
    return it == m.end() ? L"" : it->second;
}
namespace sys {
const Info& About() { static Info i; i.fullName = L"Bouchaud OS"; return i; }
ID2D1Bitmap* AccountPicture() { return nullptr; }
}
namespace aj {
std::wstring Setting(const wchar_t* cle, const wchar_t* defaut) {
    if (!wcscmp(cle, L"ocultar_windows")) return L"1";
    return defaut;
}
void SetSetting(const wchar_t*, const std::wstring&) {}
D2D1_COLOR_F Accent() { return Rgb(g_dark ? 0x0A84FF : 0x007AFF); }
}
// La fenetre est celle de Bouchaud : pas de coins decoupes, pas de scene
// floue hors ecran, pas de theme Golden Gate ni Leopard.
namespace tahoe {
bool Leopard() { return false; }
bool Golden() { return false; }
float Radius(HWND) { return 0; }
D2D1_COLOR_F Tint(D2D1_COLOR_F base) { return base; }
void SetPanel(HWND, D2D1_RECT_F, float) {}
bool PushWindowClip(ID2D1DeviceContext*, D2D1_SIZE_F, float) { return false; }
ID2D1DeviceContext* SceneBegin(ID2D1DeviceContext*, int, D2D1_SIZE_F, float) { return nullptr; }
void SceneEnd(int) {}
const wchar_t* SceneError() { return L""; }
void SceneDraw(ID2D1DeviceContext*, int, D2D1_RECT_F, float, D2D1_COLOR_F) {}
}
void Log(const wchar_t*, ...) {}
void TextField::SetText(const std::wstring& t, bool) { text = t; }
void TextField::Draw(ID2D1DeviceContext* dc, IDWriteTextFormat* tf, D2D1_RECT_F r, ID2D1Brush* encre, ID2D1Brush*, ID2D1Brush* trait, bool, bool) {
    dc->DrawText(text.c_str(), (UINT32)text.size(), tf, r, encre);
    float x = std::min(r.left + TextWidth(text, tf) + 1, r.right), m = (r.top + r.bottom) / 2;
    if (g_searchFocus) dc->FillRectangle(D2D1::RectF(x, m - 8, x + 1.5f, m + 8), trait);
}

// ================= La fenetre
namespace {
/// La fenetre du panneau porte deja son titre et n'a pas de barre laterale :
/// les leurs restent hors de l'image montree, en haut et a gauche.
int g_cache = 0, g_bord = 0;
int LARGEUR = 800, HAUTEUR = 540;  // au lancement (window_manager.rs), puis la fenetre
plutovg_surface_t* g_toile;
plutovg_surface_t* g_ecran;
}
namespace gfx {
IDWriteFactory* dw = new IDWriteFactory;
ID2D1DeviceContext* Begin(float) {
    static ID2D1DeviceContext* dc = new ID2D1DeviceContext;
    dc->Attach(g_toile, 1.f);
    return dc;
}
void End(double*) {}
}

namespace {
float MaxScroll() { return std::max(0.f, g_contentH - (HAUTEUR - TOOL_H)); }

// Leur barre laterale est un verre transparent, floute par Windows. Ici la
// fenetre est opaque : leur dessin est pose sur la couleur de cette barre.
void dessine(plutovg_surface_t* ecran) {
    Render();
    plutovg_canvas_t* c = plutovg_canvas_create(ecran);
    D2D1_COLOR_F f = g_dark ? Rgb(0x2B2A2E) : Rgb(0xE6E6EA);
    plutovg_canvas_set_rgb(c, f.r, f.g, f.b);
    plutovg_canvas_rect(c, 0, 0, LARGEUR, HAUTEUR);
    plutovg_canvas_fill(c);
    plutovg_canvas_set_texture(c, g_toile, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
    plutovg_canvas_new_path(c);
    plutovg_canvas_rect(c, 0, 0, LARGEUR, HAUTEUR);
    plutovg_canvas_fill(c);
    plutovg_canvas_destroy(c);
}

void montre(int page) {
    g_hist.clear();
    g_histAt = -1;
    g_hist.push_back({ page, {} });
    g_histAt = 0;
    g_scroll = g_scrollTarget = 0;
    ShowPage();
}

void envoie(int fd, uint16_t genre, const void* charge, uint32_t n) {
    static uint32_t serie = 1;
    uint8_t d[16 + 128];
    uint32_t magie = 0x55474F42u, s = serie++;
    uint16_t version = 1;
    if (n > 128) return;
    memcpy(d, &magie, 4); memcpy(d + 4, &version, 2); memcpy(d + 6, &genre, 2);
    memcpy(d + 8, &n, 4); memcpy(d + 12, &s, 4);
    memcpy(d + 16, charge, n);
    (void)!write(fd, d, 16 + n);
}

// Au journal, lu par les bancs : la page montree et ses boutons.
void raconte() {
    static std::string vu;
    std::string t = "REGLAGES_PAGE id=" + etroit(SidebarItems()[g_hist[g_histAt].side].id) + "\n";
    for (auto& h : g_hits) {
        aj::Row* r = h.kind == H_BUTTON ? RowOf(h) : nullptr;
        if (!r) continue;
        t += "REGLAGES_BOUTON x=" + std::to_string((int)(h.r.left + h.r.right) / 2 - g_bord) + " y=" + std::to_string((int)(h.r.top + h.r.bottom) / 2 - g_cache)
            + " texte=" + etroit(r->button) + "\n";
    }
    if (t != vu) { vu = t; fputs(t.c_str(), stderr); }
}

Hit g_glisse;  // le curseur tenu par le bouton
bool g_glissant = false;

bool clic(float x, float y) {
    const Hit* h = HitAt({ x, y });
    if (!h) return false;
    if (h->kind == H_LIGHT && h->a == 0) exit(0);  // le bouton rouge ferme
    if (h->kind == H_SEARCH) { g_searchFocus = true; return true; }
    if (h->kind == H_SIDE) { oublie_secret(); g_efface = g_efface_refuse = false; SelectSide(h->a); return true; }
    if (h->kind == H_SLIDER) { g_glisse = *h; g_glissant = true; SliderTo(g_glisse, x); return true; }
    if (h->kind == H_TOGGLE) {
        aj::Row* r = RowOf(*h);
        if (!r || !r->set || !r->get) return false;
        r->set(!r->get());
        return true;
    }
    if (h->kind == H_BUTTON) {
        aj::Row* r = RowOf(*h);
        if (!r || !r->enabled || !r->click) return false;
        r->click();
        ShowPage();
        return true;
    }
    if (h->kind == H_BACK) { Go(-1); return true; }
    if (h->kind == H_FWD) { Go(1); return true; }
    return false;
}

// La fenetre change de taille (agrandie, restauree, tiree par un bord) :
// leur mise en page suit.
void taille(int l, int h) {
    if (g_toile) plutovg_surface_destroy(g_toile);
    if (g_ecran) plutovg_surface_destroy(g_ecran);
    LARGEUR = l;
    HAUTEUR = h;
    bouchaud_fenetre_largeur = l;
    bouchaud_fenetre_hauteur = h;
    g_toile = plutovg_surface_create(l, h);
    g_ecran = plutovg_surface_create(l, h);
}

void prepare() {
    idioma::SetCode(L"fr");
    const char* icones = getenv("VISUELS_ICONES");
    std::string dossier = std::string(icones ? icones : "/usr/share/visuels/icones") + "/simbolos";
    simbolo::Dir() = std::wstring(dossier.begin(), dossier.end());
    g_tahoe = true;
    SIDE_W = 215; SIDE_ROW = 32; ROW_H = 42;
    SEARCH_Y = 18; ACCOUNT_Y = 56;  // sans les boutons au-dessus, la liste remonte
    lit_etat();
    retient_recherches();
    g_dark = nombre("ecran.sombre") != 0 || !g_etat.count("ecran.sombre");
    CreateFormats();
    if (g_panneau) {
        g_bord = 16;
        SIDE_W = g_bord;
        g_cache = (int)TOOL_H;
        LARGEUR = 380 + g_bord;
        HAUTEUR = 560 + g_cache;
    }
    taille(LARGEUR, HAUTEUR);
    UpdateSideVisible();
}
}  // namespace

int main(int argc, char** argv) {
    if (!polices::charge()) { fprintf(stderr, "VISUELS_REGLAGES polices illisibles\n"); return 1; }
    const char* depart = getenv("VISUELS_PAGE");
    if (getenv("VISUELS_PANNEAU")) g_panneau = depart && !strcmp(depart, "bluetooth") ? P_BLUETOOTH : P_WIFI;
    prepare();
    int page = depart ? SidebarIndexFor(large(depart)) : -1;
    montre(page < 0 ? SidebarIndexFor(L"systeme") : page);

    if (argc == 3 && !strcmp(argv[1], "--image")) {
        if (const char* choisi = getenv("VISUELS_CHOISI")) { g_choisi = choisi; g_secret = "motdepasse"; ShowPage(); }
        dessine(g_ecran);
        return plutovg_surface_write_to_png(g_ecran, argv[2]) ? 0 : 1;
    }
    auto env = [](const char* n) { const char* v = getenv(n); return v ? atoi(v) : 0; };
    int canal = env("BO_GUI_FD"), sfd = env("BO_SURFACE_FD");
    int aw = env("BO_SURFACE_WIDTH"), ah = env("BO_SURFACE_HEIGHT"), pas = env("BO_SURFACE_STRIDE");
    if (!canal || aw < LARGEUR - g_bord || ah < HAUTEUR - g_cache || pas < aw * 4) { fprintf(stderr, "VISUELS_REGLAGES environnement absent\n"); return 1; }
    void* m = mmap(nullptr, (size_t)pas * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (m == MAP_FAILED) { perror("VISUELS_REGLAGES mmap"); return 1; }
    auto presente = [&] {
        dessine(g_ecran);
        const unsigned char* src = plutovg_surface_get_data(g_ecran);
        for (int y = 0; y < HAUTEUR - g_cache; y++)
            memcpy((char*)m + (size_t)y * pas, src + (y + g_cache) * plutovg_surface_get_stride(g_ecran) + g_bord * 4, (LARGEUR - g_bord) * 4);
        uint32_t t[6] = { 1, 0, 0, 0, (uint32_t)(LARGEUR - g_bord), (uint32_t)(HAUTEUR - g_cache) };
        envoie(canal, 6, t, 24);
        raconte();
    };
    g_canal = canal;
    uint32_t bonjour[2] = { 1, (uint32_t)getpid() };
    envoie(canal, 1, bonjour, 8);
    cherche_seul();
    presente();
    fprintf(stderr, "VISUELS_REGLAGES_PRET pid=%d lignes=%zu\n", (int)getpid(), g_etat.size());
    std::vector<uint8_t> recu;
    bool appuye = false;
    time_t relu = time(nullptr);
    for (;;) {
        pollfd f = { canal, POLLIN, 0 };
        int pret = poll(&f, 1, 1000);
        bool redessine = false;
        if (time(nullptr) - relu >= 2) {
            relu = time(nullptr);
            if (lit_etat()) {
                retient_recherches();
                envoie_differee();
                cherche_seul();
                g_dark = nombre("ecran.sombre") != 0;
                ShowPage();
                redessine = true;
            }
        }
        if (pret > 0) {
            uint8_t tampon[1024];
            ssize_t n = read(canal, tampon, sizeof tampon);
            if (n <= 0) usleep(20000);
            else recu.insert(recu.end(), tampon, tampon + n);
        }
        while (recu.size() >= 16) {
            uint16_t genre; uint32_t taille_msg;
            memcpy(&genre, &recu[6], 2); memcpy(&taille_msg, &recu[8], 4);
            if (taille_msg > 65536) { recu.clear(); break; }
            if (recu.size() < 16 + taille_msg) break;
            if (genre == 0x104 && taille_msg >= 16) {
                int32_t x, y; uint32_t boutons;
                memcpy(&x, &recu[20], 4); memcpy(&y, &recu[24], 4); memcpy(&boutons, &recu[28], 4);
                x += g_bord;
                y += g_cache;
                bool bas = (boutons & 1) != 0;
                if (bas && !appuye) redessine |= clic((float)x, (float)y);
                else if (bas && g_glissant) { SliderTo(g_glisse, (float)x); redessine = true; }
                if (!bas) g_glissant = false;
                appuye = bas;
            } else if (genre == 0x103 && taille_msg >= 20) {
                uint32_t code, unicode, appui;
                memcpy(&code, &recu[20], 4); memcpy(&unicode, &recu[28], 4); memcpy(&appui, &recu[32], 4);
                if (appui) redessine |= touche(unicode, code);
            } else if (genre == 0x105 && taille_msg >= 16) {
                int32_t delta, x;
                memcpy(&delta, &recu[20], 4); memcpy(&x, &recu[24], 4);
                float pas_molette = delta > 0 ? -60.f : 60.f;
                if (x > SIDE_W) g_scroll = g_scrollTarget = std::clamp(g_scroll + pas_molette, 0.f, MaxScroll());
                redessine = true;
            } else if (genre == 0x101 && taille_msg >= 12) {
                uint32_t l, h;
                memcpy(&l, &recu[20], 4); memcpy(&h, &recu[24], 4);
                l = std::min(l, (uint32_t)aw); h = std::min(h, (uint32_t)ah);
                if (l >= 320 && h >= 300 && ((int)l != LARGEUR - g_bord || (int)h != HAUTEUR - g_cache)) {
                    taille((int)l + g_bord, (int)h + g_cache);
                    ShowPage();  // les phrases se recoupent a la nouvelle largeur
                    g_scroll = g_scrollTarget = std::clamp(g_scroll, 0.f, MaxScroll());
                    redessine = true;
                }
            } else if (genre == 0x106) {
                return 0;
            }
            recu.erase(recu.begin(), recu.begin() + 16 + taille_msg);
        }
        if (redessine) presente();
    }
}
