#include "polices.h"

// Les quatre graisses, incluses dans le binaire (assets/wacos/polices, OFL).
#define POLICE(nom, fichier) \
    asm(".section .rodata\n.global " #nom "\n" #nom ":\n.incbin \"" fichier "\"\n.global " #nom "_fin\n" #nom "_fin:\n.previous\n"); \
    extern "C" const unsigned char nom[], nom##_fin[];
POLICE(lato_regular, "assets/wacos/polices/Lato-Regular.ttf")
POLICE(lato_medium, "assets/wacos/polices/Lato-Medium.ttf")
POLICE(lato_semibold, "assets/wacos/polices/Lato-Semibold.ttf")
POLICE(lato_bold, "assets/wacos/polices/Lato-Bold.ttf")
// Les icones : WacOS demande les SF Symbols (Apple) ou, a defaut, Segoe Fluent
// (Microsoft). Aucun des deux n'est redistribuable : Material Icons (Apache 2.0).
POLICE(icones_ttf, "assets/wacos/polices/MaterialIcons-Regular.ttf")

namespace polices {
namespace {
plutovg_font_face_t* g_face[4];
plutovg_font_face_t* g_icones;
// Point de code Segoe Fluent demande par WacOS -> glyphe Material.
const struct { wchar_t segoe, material; } ICONES[] = {
    { 0xE701, 0xE63E }, { 0xE768, 0xE037 }, { 0xE769, 0xE034 }, { 0xE72D, 0xE1E2 }, { 0xE7C4, 0xE871 }, { 0xEC15, 0xE307 },
    { 0xE793, 0xEB37 }, { 0xE722, 0xE412 }, { 0xE708, 0xEF44 }, { 0xE706, 0xE430 }, { 0xE767, 0xE050 }, { 0xE74F, 0xE04E },
    { 0xE892, 0xE020 }, { 0xE893, 0xE01F }, { 0xE7F5, 0xE055 }, { 0xE72E, 0xE897 }, { 0xE721, 0xE8B6 }, { 0xEC4F, 0xE405 },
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
bool charge() {
    const unsigned char* debut[4] = { lato_regular, lato_medium, lato_semibold, lato_bold };
    const unsigned char* fin[4] = { lato_regular_fin, lato_medium_fin, lato_semibold_fin, lato_bold_fin };
    for (int i = 0; i < 4; i++) g_face[i] = plutovg_font_face_load_from_data(debut[i], (unsigned)(fin[i] - debut[i]), 0, nullptr, nullptr);
    g_icones = plutovg_font_face_load_from_data(icones_ttf, (unsigned)(icones_ttf_fin - icones_ttf), 0, nullptr, nullptr);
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
