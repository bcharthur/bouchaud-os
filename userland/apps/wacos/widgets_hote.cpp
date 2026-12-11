// BOUCHAUD_WACOS_WIDGETS_V1 : les widgets de WacOS, compiles SANS MODIFICATION.
// Ce fichier inclut leur `widgets.cpp` tel quel et ne fournit que ce que le
// reste du Shell Windows lui donnait : une surface, les reglages, le theme.
#include "../../../third_party/wacos/src/shell/widgets.cpp"
#include "compat/polices.h"

namespace {
bool g_sombre = false;
std::map<ui::GpuSurface*, std::pair<plutovg_surface_t*, ID2D1DeviceContext*>> g_surfaces;
backdrop::Style g_style;
}

namespace shell { std::wstring Setting(const wchar_t*, const wchar_t* def) { return def; } }
namespace backdrop {
const Style& Current() { return g_style; }
void Set(HWND, float, float, float, D2D1_COLOR_F) {}
}
namespace ui {
IDWriteFactory* dw = new IDWriteFactory;
std::wstring family = L"SF Pro Text";
bool Dark() { return g_sombre; }
float Scale(HWND) { return 1.f; }
std::wstring IconStyle() { return L"padrao"; }
D2D1_COLOR_F Accent() { return D2D1::ColorF(0.04f, 0.52f, 1.f); }
float TextWidth(IDWriteTextFormat* tf, const std::wstring& s) { return polices::largeur(s, tf->size, tf->weight); }
ID2D1DeviceContext* GpuBegin(GpuSurface& s, int w, int h, float scale) {
    auto& e = g_surfaces[&s];
    if (e.first) plutovg_surface_destroy(e.first);
    else e.second = new ID2D1DeviceContext;
    e.first = plutovg_surface_create(w, h);
    e.second->Attach(e.first, scale);
    return e.second;
}
void GpuEnd(GpuSurface&) {}
}

// Rend les widgets sur un fond et ecrit une image (banc hote).
int main(int argc, char** argv) {
    if (argc < 3) { fprintf(stderr, "usage: widgets dossier-polices sortie.png\n"); return 2; }
    if (!polices::charge(argv[1])) { fprintf(stderr, "polices introuvables\n"); return 1; }
    idioma::SetCode(L"fr");
    g_style.liquid = true;  // theme Tahoe
    Widget liste[] = { { K_CLOCK, L"relogio", L"Relógio", SMALL, SMALL }, { K_CALENDAR, L"calendario", L"Calendário", SMALL, SMALL },
                       { K_WORLD, L"mundial", L"Relógio Mundial", MEDIUM, SMALL } };
    const int L = 760, H = 420;
    plutovg_surface_t* ecran = plutovg_surface_create(L, H);
    plutovg_canvas_t* c = plutovg_canvas_create(ecran);
    plutovg_gradient_stop_t fond[] = { { 0, { 0.28f, 0.17f, 0.74f, 1 } }, { 1, { 0.03f, 0.16f, 0.52f, 1 } } };
    plutovg_canvas_set_linear_gradient(c, 0, 0, L, H, PLUTOVG_SPREAD_METHOD_PAD, fond, 2, nullptr);
    plutovg_canvas_fill_rect(c, 0, 0, L, H);
    for (int theme = 0; theme < 2; theme++) {
        g_sombre = g_dark = theme == 1;
        float x = 24, y = 24 + theme * (SMALL + GAP);
        for (auto& w : liste) {
            w.wnd = reinterpret_cast<HWND>(1);
            Paint(w);  // la fonction de WacOS
            plutovg_surface_t* s = g_surfaces[&w.s].first;
            if (g_sombre) {  // le verre sombre que backdrop.cpp posait derriere
                plutovg_canvas_set_rgba(c, 0.10f, 0.10f, 0.11f, 0.55f);
                plutovg_canvas_new_path(c);
                plutovg_canvas_round_rect(c, x, y, w.w, w.h, WidgetRadius(), WidgetRadius());
                plutovg_canvas_fill(c);
            } else if (w.kind == K_CLOCK) {
                plutovg_canvas_set_rgba(c, 0.96f, 0.95f, 1.0f, 0.30f);
                plutovg_canvas_new_path(c);
                plutovg_canvas_round_rect(c, x, y, w.w, w.h, WidgetRadius(), WidgetRadius());
                plutovg_canvas_fill(c);
            }
            plutovg_canvas_save(c);
            plutovg_canvas_set_texture(c, s, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
            plutovg_matrix_t m; plutovg_matrix_init_translate(&m, x, y);
            plutovg_paint_t* unused = nullptr; (void)unused;
            plutovg_canvas_translate(c, x, y);
            plutovg_canvas_set_texture(c, s, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
            plutovg_canvas_new_path(c);
            plutovg_canvas_rect(c, 0, 0, w.w, w.h);
            plutovg_canvas_fill(c);
            plutovg_canvas_restore(c);
            x += w.w + GAP;
        }
    }
    plutovg_canvas_destroy(c);
    return plutovg_surface_write_to_png(ecran, argv[2]) ? 0 : 1;
}
