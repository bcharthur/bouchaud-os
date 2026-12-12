// BOUCHAUD_VISUELS_COMPAT_V1 : les polices. BouchaudVisuels demande SF Pro (Apple, non
// redistribuable) puis Inter ; Bouchaud embarque Lato (OFL).
#pragma once
#include <string>
#include "plutovg.h"
namespace polices {
bool charge();  // les polices sont dans le binaire
plutovg_font_face_t* face(int graisse);
float largeur(const std::wstring& s, float taille, int graisse);
void ecrit(plutovg_canvas_t* c, const std::wstring& s, float taille, int graisse, float x, float base);
}
