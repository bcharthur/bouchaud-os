#include "polices.h"

#include <cstdlib>
#include <string>

namespace polices {
namespace {
plutovg_font_face_t* g_face[4];
plutovg_font_face_t* g_icones;
// Point de code Segoe Fluent demande par BouchaudVisuels -> glyphe Material.
const struct { wchar_t segoe, material; } ICONES[] = {
    { 0xE701, 0xE63E }, { 0xE768, 0xE037 }, { 0xE769, 0xE034 }, { 0xE72D, 0xE1E2 }, { 0xE7C4, 0xE871 }, { 0xEC15, 0xE307 },
    { 0xE793, 0xEB37 }, { 0xE722, 0xE412 }, { 0xE708, 0xEF44 }, { 0xE706, 0xE430 }, { 0xE767, 0xE050 }, { 0xE74F, 0xE04E },
    { 0xE892, 0xE020 }, { 0xE893, 0xE01F }, { 0xE7F5, 0xE055 }, { 0xE72E, 0xE897 }, { 0xE81C, 0xE889 }, { 0xE721, 0xE8B6 }, { 0xEC4F, 0xE405 },
    { 0xE713, 0xE429 }, { 0xE702, 0xE1A7 }, { 0xE77B, 0xE7FD }, { 0xE774, 0xE894 }, { 0xE770, 0xE30A }, { 0xE9D9, 0xE9E4 },
    { 0xE88E, 0xE1E0 }, { 0xE950, 0xE322 },
};
wchar_t icone(const std::wstring& s) {
    if (s.size() == 1)
        for (auto& i : ICONES) if (i.segoe == s[0]) return i.material;
    return 0;
}
// Le trait d'union insecable de « Wi‑Fi » manque a Lato.
std::wstring lisible(std::wstring s) {
    for (auto& c : s) if (c == 0x2011) c = L'-';
    return s;
}
int rang(int graisse) { return graisse >= 700 ? 3 : graisse >= 600 ? 2 : graisse >= 500 ? 1 : 0; }
}
// Les polices sont sur le disque, une fois pour tous les programmes BouchaudVisuels
// (assets/visuels/polices : Lato, OFL). Les icones : BouchaudVisuels demande les SF Symbols
// (Apple) ou Segoe Fluent (Microsoft), qui ne se redistribuent pas ; Material
// Icons (Apache 2.0) les remplace.
bool charge() {
    const char* env = getenv("VISUELS_POLICES");
    const std::string dossier = std::string(env ? env : "/usr/share/visuels/polices") + "/";
    auto lit = [&](const char* fichier) { return plutovg_font_face_load_from_file((dossier + fichier).c_str(), 0); };
    const char* noms[4] = { "Lato-Regular.ttf", "Lato-Medium.ttf", "Lato-Semibold.ttf", "Lato-Bold.ttf" };
    for (int i = 0; i < 4; i++) g_face[i] = lit(noms[i]);
    g_icones = lit("MaterialIcons-Regular.ttf");
    return g_face[0] != nullptr;
}
plutovg_font_face_t* face(int graisse) { auto* f = g_face[rang(graisse)]; return f ? f : g_face[0]; }
float largeur(const std::wstring& brut, float taille, int graisse) {
    if (g_icones && icone(brut)) return taille;
    const std::wstring s = lisible(brut);
    auto* f = face(graisse);
    return f ? plutovg_font_face_text_extents(f, taille, s.data(), (int)s.size(), PLUTOVG_TEXT_ENCODING_UTF32, nullptr) : 0;
}
void ecrit(plutovg_canvas_t* c, const std::wstring& brut, float taille, int graisse, float x, float base) {
    std::wstring s = lisible(brut);
    auto* f = face(graisse);
    if (g_icones && icone(brut)) {  // un carre cadratin, centre comme une capitale
        s = std::wstring(1, icone(brut));
        f = g_icones;
        base += taille * 0.14f;
    }
    if (!f) return;
    plutovg_canvas_set_font(c, f, taille);
    plutovg_canvas_new_path(c);
    plutovg_canvas_set_fill_rule(c, PLUTOVG_FILL_RULE_NON_ZERO);
    plutovg_canvas_fill_text(c, s.data(), (int)s.size(), PLUTOVG_TEXT_ENCODING_UTF32, x, base);
}
}
