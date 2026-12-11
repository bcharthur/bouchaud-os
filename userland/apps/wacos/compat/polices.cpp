#include "polices.h"

// Les quatre graisses, incluses dans le binaire (assets/wacos/polices, OFL).
#define POLICE(nom, fichier) \
    asm(".section .rodata\n.global " #nom "\n" #nom ":\n.incbin \"" fichier "\"\n.global " #nom "_fin\n" #nom "_fin:\n.previous\n"); \
    extern "C" const unsigned char nom[], nom##_fin[];
POLICE(lato_regular, "assets/wacos/polices/Lato-Regular.ttf")
POLICE(lato_medium, "assets/wacos/polices/Lato-Medium.ttf")
POLICE(lato_semibold, "assets/wacos/polices/Lato-Semibold.ttf")
POLICE(lato_bold, "assets/wacos/polices/Lato-Bold.ttf")

namespace polices {
namespace {
plutovg_font_face_t* g_face[4];
int rang(int graisse) { return graisse >= 700 ? 3 : graisse >= 600 ? 2 : graisse >= 500 ? 1 : 0; }
}
bool charge() {
    const unsigned char* debut[4] = { lato_regular, lato_medium, lato_semibold, lato_bold };
    const unsigned char* fin[4] = { lato_regular_fin, lato_medium_fin, lato_semibold_fin, lato_bold_fin };
    for (int i = 0; i < 4; i++) g_face[i] = plutovg_font_face_load_from_data(debut[i], (unsigned)(fin[i] - debut[i]), 0, nullptr, nullptr);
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
