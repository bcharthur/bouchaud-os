// BOUCHAUD_WACOS_CENTRE_V1 : le centre de controle de WacOS.
//
// `central_extrait.inc` (extrait_central.sh) porte SES blocs : etat, grille,
// dessin. Ce fichier fournit ce que Windows leur donnait. Premier jalon : un
// rendu en image sur le PC (`--image`) ; le branchement au bureau suit.
#include "central_extrait.inc"
#include "compat/polices.h"

namespace {
bool g_sombre = true;
backdrop::Style g_style;
plutovg_surface_t* g_toile;
ID2D1DeviceContext* g_dc;
struct Verre { D2D1_RECT_F r; float rayon; D2D1_COLOR_F teinte; };
std::vector<Verre> g_verres;  // les plaques de verre demandees par leur dessin
}

namespace shell {
std::wstring Setting(const wchar_t*, const wchar_t* def) { return def; }
}
namespace backdrop {
const Style& Current() { return g_style; }
bool Real() { return false; }
}
namespace palco { bool On() { return false; } }
namespace tglass {
void Begin() { g_verres.clear(); }
void Rect(D2D1_RECT_F r, float rayon, D2D1_COLOR_F t) { g_verres.push_back({ r, rayon, t }); }
void End(float, bool) {}
}
namespace veil { void Opacity(float) {} }
namespace ui {
IDWriteFactory* dw = new IDWriteFactory;
std::wstring family = L"SF Pro Text";
bool Dark() { return g_sombre; }
float Scale(HWND) { return 1.f; }
IDWriteTextFormat* Format(float taille, DWRITE_FONT_WEIGHT graisse, bool, DWRITE_TEXT_ALIGNMENT alignement) {
    IDWriteTextFormat* f = nullptr;
    dw->CreateTextFormat(family.c_str(), nullptr, graisse, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, taille, L"fr", &f);
    if (f) f->SetTextAlignment(alignement);
    return f;
}
ID2D1Bitmap* Bitmap(ID2D1RenderTarget*, UINT, UINT, const std::vector<BYTE>&) { return nullptr; }
ID2D1DeviceContext* GpuBegin(GpuSurface&, int l, int h, float echelle) {
    if (g_toile) plutovg_surface_destroy(g_toile);
    g_toile = plutovg_surface_create(l, h);
    if (!g_dc) g_dc = new ID2D1DeviceContext;
    g_dc->Attach(g_toile, echelle);
    return g_dc;
}
void GpuEnd(GpuSurface&) {}
void GpuScale(GpuSurface&, float, float, float) {}
}

int main(int argc, char** argv) {
    if (argc != 3 || strcmp(argv[1], "--image")) { fprintf(stderr, "usage: wacos-centre --image sortie.png\n"); return 2; }
    if (!polices::charge()) return 1;
    idioma::SetCode(L"fr");
    // Les SF Symbols d'origine ; absents, les icones Material prennent le relais.
    const char* icones = getenv("WACOS_ICONES");
    std::string dossier = std::string(icones ? icones : "/usr/share/wacos/icones") + "/simbolos";
    simbolo::Dir() = std::wstring(dossier.begin(), dossier.end());
    g_style.liquid = true;  // theme Tahoe
    g_tfBold = ui::Format(13, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, DWRITE_TEXT_ALIGNMENT_LEADING);
    g_tfSmall = ui::Format(11, DWRITE_FONT_WEIGHT_NORMAL, false, DWRITE_TEXT_ALIGNMENT_LEADING);
    g_tfTile = ui::Format(11, DWRITE_FONT_WEIGHT_MEDIUM, false, DWRITE_TEXT_ALIGNMENT_CENTER);
    g_tfDet = ui::Format(11, DWRITE_FONT_WEIGHT_MEDIUM, false, DWRITE_TEXT_ALIGNMENT_LEADING);
    for (auto* tf : { g_tfBold, g_tfSmall, g_tfDet }) {
        tf->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        tf->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    }
    g_st.radio[0] = 1; g_st.radio[1] = 0; g_st.ssid = L"Maison"; g_st.volume = 0.6f; g_st.bright = 0.8f;
    g_open = true;
    g_openAt = anim::Now() - 5000;  // animation terminee
    PaintTahoe();                   // la fonction de WacOS

    const int L = 380, H = (int)PanelH() + 60;
    plutovg_surface_t* ecran = plutovg_surface_create(L, H);
    plutovg_canvas_t* c = plutovg_canvas_create(ecran);
    plutovg_gradient_stop_t fond[] = { { 0, { 0.28f, 0.17f, 0.74f, 1 } }, { 1, { 0.03f, 0.16f, 0.52f, 1 } } };
    plutovg_canvas_set_linear_gradient(c, 0, 0, L, H, PLUTOVG_SPREAD_METHOD_PAD, fond, 2, nullptr);
    plutovg_canvas_fill_rect(c, 0, 0, L, H);
    plutovg_canvas_translate(c, 36, 30);
    for (auto& v : g_verres) {
        plutovg_canvas_set_rgba(c, v.teinte.r, v.teinte.g, v.teinte.b, v.teinte.a);
        plutovg_canvas_new_path(c);
        plutovg_canvas_round_rect(c, v.r.left, v.r.top, v.r.right - v.r.left, v.r.bottom - v.r.top, v.rayon, v.rayon);
        plutovg_canvas_fill(c);
    }
    plutovg_canvas_set_texture(c, g_toile, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
    plutovg_canvas_new_path(c);
    plutovg_canvas_rect(c, 0, 0, plutovg_surface_get_width(g_toile), plutovg_surface_get_height(g_toile));
    plutovg_canvas_fill(c);
    plutovg_canvas_destroy(c);
    return plutovg_surface_write_to_png(ecran, argv[2]) ? 0 : 1;
}
