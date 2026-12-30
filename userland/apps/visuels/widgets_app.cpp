// BOUCHAUD_WIDGETS_RAPIDES_V1 : /bin/visuels-widgets, les widgets du bureau.
//
// Trois cartes : reglages rapides (Wi-Fi, Bluetooth, son, apparence, luminosite,
// volume), calendrier, anneaux d'etat. L'etat vient de /proc/bouchaud/rapide,
// relu chaque seconde ; un geste repart en titre « visuels:cle=valeur »
// (src/gui/visuels_centre.rs). Rien n'est affiche qui ne soit lu.
//
//   sous le bureau : surface partagee (ARGB premultiplie)
//   sur un PC      : visuels-widgets --image sortie.png [fichier d'etat]
#include "compat/polices.h"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <fstream>
#include <map>
#include <poll.h>
#include <string>
#include <sys/mman.h>
#include <unistd.h>

namespace {
// La disposition, partagee avec `src/gui/visuels_widgets.rs` (verre sous les cartes).
const int LARGEUR = 356, HAUTEUR = 516;
struct Carte { float y, h; };
const Carte RAPIDE{ 0, 172 }, MOIS{ 188, 196 }, ETAT{ 400, 116 };
const float RAYON = 26;

bool g_sombre = true;
std::map<std::string, std::string> g_etat;
int g_mois = 0;  // decalage du mois montre
struct Couleur { float r, v, b, a = 1; };
const Couleur BLEU{ .04f, .52f, 1 }, ROUGE{ 1, .27f, .23f }, VERT{ .19f, .82f, .35f }, ORANGE{ 1, .62f, .04f }, VIOLET{ .75f, .35f, .95f };
Couleur encre(float a = 1) { return g_sombre ? Couleur{ 1, 1, 1, a } : Couleur{ .08f, .08f, .10f, a }; }

long nombre(const char* cle, long defaut = -1) {
    auto i = g_etat.find(cle);
    return i == g_etat.end() || i->second.empty() ? defaut : strtol(i->second.c_str(), nullptr, 10);
}
// UTF-8 vers les points de code qu'attendent les polices.
std::wstring large(const std::string& s) {
    std::wstring r;
    for (size_t i = 0; i < s.size();) {
        unsigned char c = s[i];
        int n = c < 0x80 ? 1 : c < 0xE0 ? 2 : c < 0xF0 ? 3 : 4;
        wchar_t p = n == 1 ? c : c & (0x7F >> n);
        for (int k = 1; k < n && i + k < s.size(); k++) p = (p << 6) | (s[i + k] & 0x3F);
        r += p; i += n;
    }
    return r;
}

// ---- Dessin ----
plutovg_canvas_t* g_c;
void teinte(Couleur c) { plutovg_canvas_set_rgba(g_c, c.r, c.v, c.b, c.a); }
void rond(float x, float y, float r, Couleur c) {
    teinte(c); plutovg_canvas_new_path(g_c); plutovg_canvas_arc(g_c, x, y, r, 0, 2 * (float)M_PI, false); plutovg_canvas_fill(g_c);
}
void pave(float x, float y, float l, float h, float r, Couleur c) {
    teinte(c); plutovg_canvas_new_path(g_c); plutovg_canvas_round_rect(g_c, x, y, l, h, r, r); plutovg_canvas_fill(g_c);
}
void arc(float x, float y, float r, float epais, float part, Couleur c) {
    teinte(c); plutovg_canvas_set_line_width(g_c, epais); plutovg_canvas_set_line_cap(g_c, PLUTOVG_LINE_CAP_ROUND);
    plutovg_canvas_new_path(g_c);
    plutovg_canvas_arc(g_c, x, y, r, -(float)M_PI / 2, -(float)M_PI / 2 + 2 * (float)M_PI * std::clamp(part, 0.001f, .9999f), false);
    plutovg_canvas_stroke(g_c);
}
void texte(const std::wstring& s, float taille, int graisse, float x, float base, Couleur c) {
    teinte(c); polices::ecrit(g_c, s, taille, graisse, x, base);
}
void centre(std::wstring s, float taille, int graisse, float x, float base, Couleur c, float place = 1e9f) {
    if (polices::largeur(s, taille, graisse) > place) {
        while (s.size() > 1 && polices::largeur(s + L"…", taille, graisse) > place) s.pop_back();
        s += L"…";
    }
    texte(s, taille, graisse, x - polices::largeur(s, taille, graisse) / 2, base, c);
}

// ---- Reglages rapides ----
enum Bouton { WIFI, BLUETOOTH, SON, SOMBRE, NB_BOUTONS };
enum Glissiere { LUMIERE, VOLUME, NB_GLISSIERES };
const float CX[] = { 50, 134, 50, 134 }, CY[] = { 42, 42, 122, 122 }, R = 27;
const float GX[] = { 194, 272 }, GY = 14, GL = 68, GH = 144;

float g_valeur[NB_GLISSIERES] = { 1, .5f };
int g_tenue = -1;  // glissiere sous le doigt

bool allume(int b) {
    switch (b) {
    case WIFI: return nombre("wifi.allume") > 0;
    case BLUETOOTH: return nombre("bluetooth.allume") > 0;
    case SON: return nombre("son.pret") > 0 && nombre("son.muet") <= 0;
    default: return g_sombre;
    }
}
// Une action radio dure : le bouton le dit au lieu de paraitre inerte.
bool occupe(int b) {
    long a = nombre("radio.en_cours", 0);
    return b == WIFI ? (a >= 1 && a <= 5) || a == 12 || a == 13 || a == 15 || a == 16 : b == BLUETOOTH ? a == 6 || a == 7 || a == 17 : false;
}
std::wstring legende(int b) {
    if (occupe(b)) return L"Un instant…";
    switch (b) {
    case WIFI: {
        if (nombre("wifi.present", 1) == 0) return L"Absent";
        auto i = g_etat.find("wifi.reseau");
        return i != g_etat.end() ? large(i->second) : L"Wi-Fi";
    }
    case BLUETOOTH: return nombre("bluetooth.present", 1) == 0 ? L"Absent" : L"Bluetooth";
    case SON: return nombre("son.pret") <= 0 ? L"Pas de son" : nombre("son.muet") > 0 ? L"Muet" : L"Son";
    default: return g_sombre ? L"Sombre" : L"Clair";
    }
}

void rapide() {
    const wchar_t* ICONE[] = { L"\xE701", L"\xE702", L"\xE767", L"\xE708" };
    const Couleur TON[] = { BLEU, BLEU, VERT, VIOLET };
    for (int b = 0; b < NB_BOUTONS; b++) {
        bool a = allume(b);
        rond(CX[b], CY[b], R, a ? TON[b] : encre(.16f));
        const wchar_t* i = b == SON && !a ? L"\xE74F" : ICONE[b];
        centre(i, 26, 400, CX[b], CY[b] + 9, a ? Couleur{ 1, 1, 1 } : encre(.85f));
        if (occupe(b)) arc(CX[b], CY[b], R + 2, 2, .3f, encre(.9f));
        centre(legende(b), 11.5f, 500, CX[b], CY[b] + R + 15, encre(.9f), 80);
    }
    const wchar_t* GLYPHE[] = { L"\xE706", L"\xE767" };
    for (int g = 0; g < NB_GLISSIERES; g++) {
        bool inerte = g == VOLUME && nombre("son.pret") <= 0;
        float v = inerte ? 0 : g_valeur[g], h = GH * v;
        plutovg_canvas_save(g_c);
        plutovg_canvas_new_path(g_c);
        plutovg_canvas_round_rect(g_c, GX[g], GY, GL, GH, 24, 24);
        plutovg_canvas_clip(g_c);
        teinte(encre(.16f));
        plutovg_canvas_new_path(g_c); plutovg_canvas_rect(g_c, GX[g], GY, GL, GH); plutovg_canvas_fill(g_c);
        teinte(g_sombre ? Couleur{ 1, 1, 1, .95f } : Couleur{ 1, 1, 1, 1 });
        plutovg_canvas_new_path(g_c); plutovg_canvas_rect(g_c, GX[g], GY + GH - h, GL, h); plutovg_canvas_fill(g_c);
        plutovg_canvas_restore(g_c);
        centre(g == VOLUME && nombre("son.muet") > 0 ? L"\xE74F" : GLYPHE[g], 26, 400, GX[g] + GL / 2, GY + GH - 18,
               h > 32 ? Couleur{ .25f, .25f, .28f } : encre(.9f));
    }
}

// ---- Calendrier ----
const wchar_t* MOIS_NOMS[] = { L"Janvier", L"Février", L"Mars", L"Avril", L"Mai", L"Juin", L"Juillet", L"Août", L"Septembre", L"Octobre", L"Novembre", L"Décembre" };
const wchar_t* JOURS[] = { L"DIMANCHE", L"LUNDI", L"MARDI", L"MERCREDI", L"JEUDI", L"VENDREDI", L"SAMEDI" };

tm date(int a, int m, int j) { tm t{}; t.tm_year = a - 1900; t.tm_mon = m; t.tm_mday = j; t.tm_hour = 12; t.tm_isdst = -1; mktime(&t); return t; }
int jours_entre(tm a, tm b) { return (int)std::lround(difftime(mktime(&b), mktime(&a)) / 86400); }
// Les jours feries francais, dont ceux que donne Paques (Meeus).
const wchar_t* ferie(const tm& t) {
    int a = t.tm_year + 1900, m = t.tm_mon + 1, j = t.tm_mday;
    static const struct { int m, j; const wchar_t* nom; } FIXES[] = { { 1, 1, L"Jour de l'An" }, { 5, 1, L"Fête du Travail" }, { 5, 8, L"8 Mai" },
        { 7, 14, L"Fête nationale" }, { 8, 15, L"Assomption" }, { 11, 1, L"Toussaint" }, { 11, 11, L"11 Novembre" }, { 12, 25, L"Noël" } };
    for (auto& f : FIXES) if (f.m == m && f.j == j) return f.nom;
    int g = a % 19, s = a / 100, d = (19 * g + s - s / 4 - (s - (s + 8) / 25 + 1) / 3 + 15) % 30;
    int l = (32 + 2 * (s % 4) + 2 * (a % 100 / 4) - d - a % 100 % 4) % 7, n = (g + 11 * d + 22 * l) / 451, p = d + l - 7 * n + 114;
    int ecart = jours_entre(date(a, p / 31 - 1, p % 31 + 1), date(a, m - 1, j));
    return ecart == 1 ? L"Lundi de Pâques" : ecart == 39 ? L"Ascension" : ecart == 50 ? L"Lundi de Pentecôte" : nullptr;
}
const float FLECHES[] = { 296, 326 }, FLECHES_Y = 25;

void mois() {
    float y = MOIS.y;
    time_t brut = time(nullptr);
    tm t = *localtime(&brut);
    tm auj = date(t.tm_year + 1900, t.tm_mon, t.tm_mday);
    texte(JOURS[auj.tm_wday], 12, 700, 18, y + 30, ROUGE);
    texte(std::to_wstring(auj.tm_mday), 62, 400, 14, y + 90, encre());
    char s[8]; strftime(s, sizeof s, "%V", &auj);
    texte(L"Semaine " + std::to_wstring(atoi(s)), 12, 500, 18, y + 113, encre(.6f));
    for (int k = 0; k < 400; k++) {
        tm q = date(auj.tm_year + 1900, auj.tm_mon, auj.tm_mday + k);
        const wchar_t* nom = ferie(q);
        if (!nom) continue;
        pave(18, y + 134, 3, 40, 1.5f, ORANGE);
        texte(nom, 12, 600, 28, y + 150, encre());
        texte(k == 0 ? L"aujourd'hui" : k == 1 ? L"demain" : L"dans " + std::to_wstring(k) + L" jours", 11.5f, 400, 28, y + 168, encre(.6f));
        break;
    }
    tm un = date(auj.tm_year + 1900, auj.tm_mon + g_mois, 1);
    int a = un.tm_year + 1900, nb = date(a, un.tm_mon + 1, 0).tm_mday, avant = (un.tm_wday + 6) % 7;
    texte(std::wstring(MOIS_NOMS[un.tm_mon]) + (a == auj.tm_year + 1900 ? L"" : L" " + std::to_wstring(a)), 14, 700, 152, y + 30, encre());
    centre(L"‹", 22, 500, FLECHES[0], y + FLECHES_Y + 6, encre(.75f));
    centre(L"›", 22, 500, FLECHES[1], y + FLECHES_Y + 6, encre(.75f));
    const float X0 = 160, PAS = 29;
    for (int c = 0; c < 7; c++) centre(std::wstring(1, L"LMMJVSD"[c]), 10.5f, 700, X0 + c * PAS, y + 54, encre(.5f));
    for (int j = 1; j <= nb; j++) {
        int k = avant + j - 1, c = k % 7;
        float cx = X0 + c * PAS, base = y + 75 + k / 7 * 21.5f;
        tm d = date(a, un.tm_mon, j);
        bool ce_jour = !g_mois && j == auj.tm_mday;
        if (ce_jour) rond(cx, base - 4, 10.5f, ROUGE);
        centre(std::to_wstring(j), 12, 600, cx, base, ce_jour ? Couleur{ 1, 1, 1 } : ferie(d) ? ORANGE : encre(c > 4 ? .5f : 1));
    }
}

// ---- Anneaux d'etat ----
void etat() {
    float y = ETAT.y;
    static const struct { const char* cle; const wchar_t *nom, *unite; } A[] = { { "cpu.charge", L"Processeur", L" %" }, { "gpu.charge", L"Graphique", L" %" },
        { "memoire.pct", L"Mémoire", L" %" }, { "cpu.temperature", L"Température", L"°" } };
    for (int i = 0; i < 4; i++) {
        float x = 51 + i * 84.7f;
        long v = nombre(A[i].cle);
        // Une temperature se juge entre 30 et 100 degres.
        float part = v < 0 ? 0 : i == 3 ? (v - 30) / 70.f : v / 100.f;
        arc(x, y + 48, 29, 7, 1, encre(.14f));
        if (v >= 0) arc(x, y + 48, 29, 7, part, part > .92f ? ROUGE : part > .8f ? ORANGE : VERT);
        centre(v < 0 ? L"—" : std::to_wstring(v) + A[i].unite, 14, 700, x, y + 53, encre());
        centre(A[i].nom, 11.5f, 500, x, y + 101, encre(.75f), 82);
    }
}

void compose(plutovg_surface_t* ecran) {
    plutovg_color_t vide = { 0, 0, 0, 0 };
    plutovg_surface_clear(ecran, &vide);
    g_c = plutovg_canvas_create(ecran);
    for (auto& c : { RAPIDE, MOIS, ETAT })
        pave(0, c.y, LARGEUR, c.h, RAYON, g_sombre ? Couleur{ .10f, .10f, .11f, .55f } : Couleur{ .96f, .95f, 1, .50f });
    rapide(); mois(); etat();
    plutovg_canvas_destroy(g_c);
}

// ---- Etat ----
void releve(const char* chemin) {
    std::ifstream f(chemin);
    std::map<std::string, std::string> neuf;
    for (std::string l; std::getline(f, l);)
        if (auto p = l.find('='); p != std::string::npos) neuf[l.substr(0, p)] = l.substr(p + 1);
    if (neuf.empty()) return;
    g_etat = std::move(neuf);
    g_sombre = nombre("ecran.sombre", g_sombre) != 0;
    if (g_tenue != LUMIERE) g_valeur[LUMIERE] = std::clamp((nombre("ecran.luminosite", 100) - 20) / 80.f, 0.f, 1.f);
    if (g_tenue != VOLUME) g_valeur[VOLUME] = std::clamp(nombre("son.volume", 0) / 100.f, 0.f, 1.f);
}

long maintenant_ms() { timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000 + t.tv_nsec / 1000000; }
void put32(uint8_t* p, uint32_t v) { memcpy(p, &v, 4); }
void envoie(int fd, uint16_t genre, const void* charge, uint32_t n) {
    static uint32_t serie = 1;
    uint8_t d[80];
    uint16_t version = 1;
    if (n > 64) n = 64;
    put32(d, 0x55474F42u); memcpy(d + 4, &version, 2); memcpy(d + 6, &genre, 2);
    put32(d + 8, n); put32(d + 12, serie++);
    memcpy(d + 16, charge, n);
    (void)!write(fd, d, 16 + n);
}
void regle(int fd, const char* cle, int valeur) {
    char t[48];
    envoie(fd, 3, t, snprintf(t, sizeof t, "visuels:%s=%d", cle, valeur));
}

// Un appui long sur le Wi-Fi ou le Bluetooth ouvre son panneau ; un appui bref
// bascule la radio, au relachement.
const long APPUI_LONG_MS = 450;
int g_presse = -1;
long g_presse_ms = 0;
void bascule(int fd, int b) {
    if (occupe(b)) return;
    bool a = !allume(b);
    regle(fd, b == WIFI ? "wifi" : "bluetooth", a);
    g_etat["radio.en_cours"] = b == WIFI ? "15" : "6";
}

// Le pointeur, en coordonnees de la surface. Vrai s'il faut redessiner.
bool pointeur(int fd, float x, float y, bool appuye) {
    static bool avant = false;
    bool appui = appuye && !avant;
    avant = appuye;
    if (!appuye) {
        bool t = g_tenue >= 0 || g_presse >= 0;
        // Relache ailleurs : la personne s'est ravisee.
        if (g_presse >= 0 && std::hypot(x - CX[g_presse], y - CY[g_presse]) <= R + 4) bascule(fd, g_presse);
        g_tenue = g_presse = -1;
        return t;
    }
    if (appui) {
        for (int b = 0; b < NB_BOUTONS; b++) {
            if (std::hypot(x - CX[b], y - CY[b]) > R + 4) continue;
            if (b == WIFI || b == BLUETOOTH) { g_presse = b; g_presse_ms = maintenant_ms(); return true; }
            if (occupe(b)) return false;
            bool a = !allume(b);
            switch (b) {
            case SON: if (nombre("son.pret") > 0) { regle(fd, "muet", !a); g_etat["son.muet"] = a ? "0" : "1"; } break;
            default: regle(fd, "sombre", a); g_sombre = a;
            }
            return true;
        }
        for (int g = 0; g < NB_GLISSIERES; g++)
            if (x >= GX[g] && x < GX[g] + GL && y >= GY - 6 && y < GY + GH + 6 && !(g == VOLUME && nombre("son.pret") <= 0)) g_tenue = g;
        for (int s = 0; s < 2; s++)
            if (std::fabs(x - FLECHES[s]) < 15 && std::fabs(y - MOIS.y - FLECHES_Y) < 16) { g_mois += s ? 1 : -1; return true; }
        // La date du jour ramene au mois courant.
        if (g_mois && x < 140 && y > MOIS.y && y < MOIS.y + MOIS.h) { g_mois = 0; return true; }
    }
    if (g_tenue < 0) return false;
    float v = std::clamp((GY + GH - y) / GH, 0.f, 1.f);
    if (std::lround(v * 100) == std::lround(g_valeur[g_tenue] * 100)) return false;
    g_valeur[g_tenue] = v;
    if (g_tenue == VOLUME) g_etat["son.muet"] = "0";
    regle(fd, g_tenue == VOLUME ? "volume" : "luminosite", (int)std::lround(v * 100));
    return true;
}
uint32_t env(const char* s) { const char* v = getenv(s); return v ? (uint32_t)strtoul(v, nullptr, 10) : 0; }
}  // namespace

int main(int argc, char** argv) {
    setenv("TZ", "CET-1CEST,M3.5.0,M10.5.0/3", 0);
    tzset();
    if (!polices::charge()) { fprintf(stderr, "VISUELS_WIDGETS polices illisibles\n"); return 1; }
    const char* theme = getenv("VISUELS_SOMBRE");
    g_sombre = !theme || theme[0] != '0';
    plutovg_surface_t* ecran = plutovg_surface_create(LARGEUR, HAUTEUR);

    if (argc >= 3 && !strcmp(argv[1], "--image")) {
        if (argc > 3) releve(argv[3]);
        compose(ecran);
        return plutovg_surface_write_to_png(ecran, argv[2]) ? 0 : 1;
    }
    const char* ETAT_VIVANT = "/proc/bouchaud/rapide";
    int canal = (int)env("BO_GUI_FD"), sfd = (int)env("BO_SURFACE_FD");
    uint32_t aw = env("BO_SURFACE_WIDTH"), ah = env("BO_SURFACE_HEIGHT"), pas = env("BO_SURFACE_STRIDE");
    if (!canal || aw < LARGEUR || ah < HAUTEUR || pas < aw * 4) { fprintf(stderr, "VISUELS_WIDGETS environnement absent\n"); return 1; }
    void* m = mmap(nullptr, (size_t)pas * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (m == MAP_FAILED) { perror("VISUELS_WIDGETS mmap"); return 1; }
    uint32_t bonjour[2] = { 1, (uint32_t)getpid() };
    envoie(canal, 1, bonjour, 8);
    std::string recu;
    bool premiere = true;
    for (long fin = 0;;) {
        if (long t = maintenant_ms(); t >= fin) { releve(ETAT_VIVANT); fin = t + 1000; }
        compose(ecran);
        const unsigned char* src = plutovg_surface_get_data(ecran);
        for (int y = 0; y < HAUTEUR; y++)
            memcpy((char*)m + (size_t)y * pas, src + y * plutovg_surface_get_stride(ecran), LARGEUR * 4);
        uint32_t trame[6] = { 1, 0, 0, 0, LARGEUR, HAUTEUR };
        envoie(canal, 6, trame, 24);
        if (premiere) fprintf(stderr, "VISUELS_WIDGETS_PRETS pid=%d\n", (int)getpid());
        premiere = false;
        for (bool redessine = false; !redessine;) {
            long attente = fin - maintenant_ms();
            if (g_presse >= 0) {
                long reste = g_presse_ms + APPUI_LONG_MS - maintenant_ms();
                if (reste <= 0) {
                    regle(canal, "panneau", g_presse == BLUETOOTH);
                    g_presse = -1;
                    redessine = true;
                    continue;
                }
                attente = std::min(attente, reste);
            }
            if (attente <= 0) break;
            pollfd f = { canal, POLLIN, 0 };
            if (poll(&f, 1, (int)attente) <= 0) continue;
            char tampon[1024];
            ssize_t n = read(canal, tampon, sizeof tampon);
            if (n <= 0) { usleep(20000); continue; }
            recu.append(tampon, n);
            while (recu.size() >= 16) {
                uint16_t genre; uint32_t taille;
                memcpy(&genre, &recu[6], 2); memcpy(&taille, &recu[8], 4);
                if (taille > 65536) { recu.clear(); break; }
                if (recu.size() < 16 + taille) break;
                if (genre == 0x104 && taille >= 16) {
                    int32_t x, y; uint32_t boutons;
                    memcpy(&x, &recu[20], 4); memcpy(&y, &recu[24], 4); memcpy(&boutons, &recu[28], 4);
                    redessine |= pointeur(canal, (float)x, (float)y, (boutons & 1) != 0);
                } else if (genre == 0x106) return 0;
                recu.erase(0, 16 + taille);
            }
        }
    }
}
