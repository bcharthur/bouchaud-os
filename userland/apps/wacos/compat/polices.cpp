#include "polices.h"

namespace polices {
namespace {
plutovg_font_face_t* g_face[4];
int rang(int graisse) { return graisse >= 700 ? 3 : graisse >= 600 ? 2 : graisse >= 500 ? 1 : 0; }
}
bool charge(const char* dossier) {
    const char* noms[4] = { "Lato-Regular.ttf", "Lato-Medium.ttf", "Lato-Semibold.ttf", "Lato-Bold.ttf" };
    for (int i = 0; i < 4; i++) g_face[i] = plutovg_font_face_load_from_file((std::string(dossier) + "/" + noms[i]).c_str(), 0);
    return g_face[0] != nullptr;
}
plutovg_font_face_t* face(int graisse) { auto* f = g_face[rang(graisse)]; return f ? f : g_face[0]; }
float largeur(const std::wstring& s, float taille, int graisse) {
    auto* f = face(graisse);
    return f ? plutovg_font_face_text_extents(f, taille, s.data(), (int)s.size(), PLUTOVG_TEXT_ENCODING_UTF32, nullptr) : 0;
}
void ecrit(plutovg_canvas_t* c, const std::wstring& s, float taille, int graisse, float x, float base) {
    auto* f = face(graisse);
    if (!f) return;
    plutovg_canvas_set_font(c, f, taille);
    plutovg_canvas_new_path(c);
    plutovg_canvas_set_fill_rule(c, PLUTOVG_FILL_RULE_NON_ZERO);
    plutovg_canvas_fill_text(c, s.data(), (int)s.size(), PLUTOVG_TEXT_ENCODING_UTF32, x, base);
}
}
