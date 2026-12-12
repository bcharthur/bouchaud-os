// BOUCHAUD_VISUELS_COMPAT_V1 : le dessin. Chaque appel Direct2D de BouchaudVisuels devient
// un appel plutovg sur une surface ARGB premultipliee.
#include <d2d1.h>
#include <algorithm>
#include <string>
#include <vector>
#include "polices.h"

namespace {

void applique_matrice(ID2D1RenderTarget* rt) {
    plutovg_canvas_reset_matrix(rt->canvas);
    plutovg_canvas_scale(rt->canvas, rt->scale, rt->scale);
    const D2D1_MATRIX_3X2_F& t = rt->transform;
    plutovg_matrix_t m = { t._11, t._12, t._21, t._22, t._31, t._32 };
    plutovg_canvas_transform(rt->canvas, &m);
}

void degrade(plutovg_canvas_t* c, const std::vector<D2D1_GRADIENT_STOP>& s, float opacite, std::vector<plutovg_gradient_stop_t>& out) {
    (void)c;
    for (auto& g : s) out.push_back({ g.position, { g.color.r, g.color.g, g.color.b, g.color.a * opacite } });
}

void pinceau(plutovg_canvas_t* c, ID2D1Brush* b) {
    if (auto* s = dynamic_cast<ID2D1SolidColorBrush*>(b)) {
        plutovg_canvas_set_rgba(c, s->color.r, s->color.g, s->color.b, s->color.a * s->opacity);
    } else if (auto* l = dynamic_cast<ID2D1LinearGradientBrush*>(b)) {
        std::vector<plutovg_gradient_stop_t> st; degrade(c, l->stops, l->opacity, st);
        plutovg_canvas_set_linear_gradient(c, l->start.x, l->start.y, l->end.x, l->end.y, PLUTOVG_SPREAD_METHOD_PAD, st.data(), (int)st.size(), nullptr);
    } else if (auto* r = dynamic_cast<ID2D1RadialGradientBrush*>(b)) {
        std::vector<plutovg_gradient_stop_t> st; degrade(c, r->stops, r->opacity, st);
        float rayon = r->p.radiusX > 0 ? r->p.radiusX : 1;
        // Ellipse : un cercle de rayon radiusX, ecrase verticalement autour du centre.
        plutovg_matrix_t m; plutovg_matrix_init_translate(&m, r->p.center.x, r->p.center.y);
        plutovg_matrix_scale(&m, 1, (r->p.radiusY > 0 ? r->p.radiusY : rayon) / rayon);
        plutovg_matrix_translate(&m, -r->p.center.x, -r->p.center.y);
        plutovg_canvas_set_radial_gradient(c, r->p.center.x, r->p.center.y, rayon, r->p.center.x + r->p.gradientOriginOffset.x,
            r->p.center.y + r->p.gradientOriginOffset.y, 0, PLUTOVG_SPREAD_METHOD_PAD, st.data(), (int)st.size(), &m);
    }
}

void trait(plutovg_canvas_t* c, float w, ID2D1StrokeStyle* s) {
    plutovg_canvas_set_line_width(c, w);
    auto cap = s && s->p.startCap == D2D1_CAP_STYLE_ROUND ? PLUTOVG_LINE_CAP_ROUND : s && s->p.startCap == D2D1_CAP_STYLE_SQUARE ? PLUTOVG_LINE_CAP_SQUARE : PLUTOVG_LINE_CAP_BUTT;
    plutovg_canvas_set_line_cap(c, cap);
    plutovg_canvas_set_line_join(c, PLUTOVG_LINE_JOIN_MITER);
}

template <class F> void remplit(ID2D1RenderTarget* rt, ID2D1Brush* b, F chemin) {
    plutovg_canvas_new_path(rt->canvas); chemin(); pinceau(rt->canvas, b);
    plutovg_canvas_set_fill_rule(rt->canvas, PLUTOVG_FILL_RULE_NON_ZERO);
    plutovg_canvas_fill(rt->canvas);
}
template <class F> void trace(ID2D1RenderTarget* rt, ID2D1Brush* b, float w, ID2D1StrokeStyle* s, F chemin) {
    plutovg_canvas_new_path(rt->canvas); chemin(); pinceau(rt->canvas, b); trait(rt->canvas, w, s);
    plutovg_canvas_stroke(rt->canvas);
}

// ---- texte
std::vector<std::wstring> lignes_de(const std::wstring& s, const IDWriteTextFormat& f, float largeur) {
    std::vector<std::wstring> out;
    std::wstring ligne;
    size_t i = 0;
    auto pousse = [&] { out.push_back(ligne); ligne.clear(); };
    while (i <= s.size()) {
        if (i == s.size()) { pousse(); break; }
        if (s[i] == L'\n') { pousse(); i++; continue; }
        size_t j = i;
        while (j < s.size() && s[j] != L' ' && s[j] != L'\n') j++;
        while (j < s.size() && s[j] == L' ') j++;
        std::wstring mot = s.substr(i, j - i);
        if (f.wrapping == DWRITE_WORD_WRAPPING_WRAP && !ligne.empty() && polices::largeur(ligne + mot, f.size, f.weight) > largeur + 0.5f) pousse();
        ligne += mot; i = j;
    }
    if (f.ellipsis)
        for (auto& l : out)
            if (polices::largeur(l, f.size, f.weight) > largeur + 0.5f) {
                while (!l.empty() && polices::largeur(l + L"…", f.size, f.weight) > largeur) l.pop_back();
                l += L"…";
            }
    return out;
}

void dessine_texte(ID2D1RenderTarget* rt, const std::wstring& s, const IDWriteTextFormat& f, const D2D1_RECT_F& r, ID2D1Brush* b, bool decoupe) {
    plutovg_font_face_t* face = polices::face(f.weight);
    if (!face) return;
    float asc = 0, desc = 0, gap = 0;
    plutovg_font_face_get_metrics(face, f.size, &asc, &desc, &gap, nullptr);
    float interligne = asc - desc + gap;
    auto lignes = lignes_de(s, f, r.right - r.left);
    float haut = interligne * lignes.size();
    float y = r.top;
    if (f.paragraph == DWRITE_PARAGRAPH_ALIGNMENT_CENTER) y += (r.bottom - r.top - haut) / 2;
    else if (f.paragraph == DWRITE_PARAGRAPH_ALIGNMENT_FAR) y = r.bottom - haut;
    plutovg_canvas_save(rt->canvas);
    if (decoupe) { plutovg_canvas_new_path(rt->canvas); plutovg_canvas_clip_rect(rt->canvas, r.left, r.top, r.right - r.left, r.bottom - r.top); }
    pinceau(rt->canvas, b);
    for (auto& l : lignes) {
        float w = polices::largeur(l, f.size, f.weight);
        float x = r.left;
        if (f.align == DWRITE_TEXT_ALIGNMENT_CENTER) x += (r.right - r.left - w) / 2;
        else if (f.align == DWRITE_TEXT_ALIGNMENT_TRAILING) x = r.right - w;
        polices::ecrit(rt->canvas, l, f.size, f.weight, x, y + asc);
        y += interligne;
    }
    plutovg_canvas_restore(rt->canvas);
}

}  // namespace

HRESULT IDWriteTextLayout::GetMetrics(DWRITE_TEXT_METRICS* m) {
    *m = {};
    auto lignes = lignes_de(text, *this, maxWidth > 0 ? maxWidth : 1e9f);
    float asc = 0, desc = 0, gap = 0;
    if (auto* f = polices::face(weight)) plutovg_font_face_get_metrics(f, size, &asc, &desc, &gap, nullptr);
    for (auto& l : lignes) m->width = std::max(m->width, polices::largeur(l, size, weight));
    m->widthIncludingTrailingWhitespace = m->width;
    m->height = (asc - desc + gap) * lignes.size();
    m->lineCount = (UINT32)lignes.size();
    m->layoutWidth = maxWidth; m->layoutHeight = maxHeight;
    return S_OK;
}

HRESULT ID2D1Geometry::CombineWithGeometry(ID2D1Geometry* other, D2D1_COMBINE_MODE mode, const D2D1_MATRIX_3X2_F*, ID2D1GeometrySink* sink) {
    ID2D1Geometry* dest = sink->target;
    for (auto& p : parts) dest->parts.push_back({ plutovg_path_clone(p.path), p.mode });
    for (auto& p : other->parts) dest->parts.push_back({ plutovg_path_clone(p.path), mode });
    return S_OK;
}

void ID2D1RenderTarget::Attach(plutovg_surface_t* s, float sc) {
    if (canvas) plutovg_canvas_destroy(canvas);
    surface = s; scale = sc; canvas = plutovg_canvas_create(s);
    transform = { 1, 0, 0, 1, 0, 0 };
    applique_matrice(this);
}
void ID2D1RenderTarget::Clear(const D2D1_COLOR_F& c) {
    plutovg_color_t k = { c.r, c.g, c.b, c.a };
    plutovg_surface_clear(surface, &k);
}
void ID2D1RenderTarget::SetTransform(const D2D1_MATRIX_3X2_F& m) { transform = m; applique_matrice(this); }
void ID2D1RenderTarget::PushAxisAlignedClip(const D2D1_RECT_F& r, D2D1_ANTIALIAS_MODE) {
    plutovg_canvas_save(canvas);
    plutovg_canvas_new_path(canvas);
    plutovg_canvas_clip_rect(canvas, r.left, r.top, r.right - r.left, r.bottom - r.top);
}
void ID2D1RenderTarget::PopAxisAlignedClip() { plutovg_canvas_restore(canvas); applique_matrice(this); }
void ID2D1RenderTarget::PushLayer(const D2D1_LAYER_PARAMETERS& p, ID2D1Layer*) {
    plutovg_canvas_save(canvas);
    calques.push_back(opacite);
    opacite *= p.opacity;
    plutovg_canvas_set_opacity(canvas, opacite);
    if (p.geometricMask) {
        plutovg_canvas_new_path(canvas);
        for (auto& part : p.geometricMask->parts) plutovg_canvas_add_path(canvas, part.path);
        plutovg_canvas_clip(canvas);
    }
}
void ID2D1RenderTarget::PopLayer() {
    plutovg_canvas_restore(canvas);
    if (!calques.empty()) { opacite = calques.back(); calques.pop_back(); }
    applique_matrice(this);
}
HRESULT ID2D1PathGeometry::GetBounds(const D2D1_MATRIX_3X2_F*, D2D1_RECT_F* r) {
    *r = { 1e9f, 1e9f, -1e9f, -1e9f };
    for (auto& part : parts) {
        plutovg_rect_t e;
        plutovg_path_extents(part.path, &e, true);
        r->left = std::min(r->left, e.x); r->top = std::min(r->top, e.y);
        r->right = std::max(r->right, e.x + e.w); r->bottom = std::max(r->bottom, e.y + e.h);
    }
    return S_OK;
}
void ID2D1RenderTarget::DrawLine(D2D1_POINT_2F a, D2D1_POINT_2F z, ID2D1Brush* b, float w, ID2D1StrokeStyle* s) {
    trace(this, b, w, s, [&] { plutovg_canvas_move_to(canvas, a.x, a.y); plutovg_canvas_line_to(canvas, z.x, z.y); });
}
void ID2D1RenderTarget::DrawRectangle(const D2D1_RECT_F& r, ID2D1Brush* b, float w, ID2D1StrokeStyle* s) {
    trace(this, b, w, s, [&] { plutovg_canvas_rect(canvas, r.left, r.top, r.right - r.left, r.bottom - r.top); });
}
void ID2D1RenderTarget::FillRectangle(const D2D1_RECT_F& r, ID2D1Brush* b) {
    remplit(this, b, [&] { plutovg_canvas_rect(canvas, r.left, r.top, r.right - r.left, r.bottom - r.top); });
}
static void rond(plutovg_canvas_t* c, const D2D1_ROUNDED_RECT& r) {
    float w = r.rect.right - r.rect.left, h = r.rect.bottom - r.rect.top;
    plutovg_canvas_round_rect(c, r.rect.left, r.rect.top, w, h, std::min(r.radiusX, w / 2), std::min(r.radiusY, h / 2));
}
void ID2D1RenderTarget::DrawRoundedRectangle(const D2D1_ROUNDED_RECT& r, ID2D1Brush* b, float w, ID2D1StrokeStyle* s) { trace(this, b, w, s, [&] { rond(canvas, r); }); }
void ID2D1RenderTarget::FillRoundedRectangle(const D2D1_ROUNDED_RECT& r, ID2D1Brush* b) { remplit(this, b, [&] { rond(canvas, r); }); }
void ID2D1RenderTarget::DrawEllipse(const D2D1_ELLIPSE& e, ID2D1Brush* b, float w, ID2D1StrokeStyle* s) {
    trace(this, b, w, s, [&] { plutovg_canvas_ellipse(canvas, e.point.x, e.point.y, e.radiusX, e.radiusY); });
}
void ID2D1RenderTarget::FillEllipse(const D2D1_ELLIPSE& e, ID2D1Brush* b) {
    remplit(this, b, [&] { plutovg_canvas_ellipse(canvas, e.point.x, e.point.y, e.radiusX, e.radiusY); });
}
void ID2D1RenderTarget::DrawGeometry(ID2D1Geometry* g, ID2D1Brush* b, float w, ID2D1StrokeStyle* s) {
    for (auto& p : g->parts) trace(this, b, w, s, [&] { plutovg_canvas_add_path(canvas, p.path); });
}
void ID2D1RenderTarget::FillGeometry(ID2D1Geometry* g, ID2D1Brush* b) {
    bool unions = true;
    for (auto& p : g->parts) unions = unions && p.mode == D2D1_COMBINE_MODE_UNION;
    if (g->parts.size() == 1) {
        plutovg_canvas_new_path(canvas);
        plutovg_canvas_add_path(canvas, g->parts[0].path);
        pinceau(canvas, b);
        plutovg_canvas_set_fill_rule(canvas, g->fill == D2D1_FILL_MODE_WINDING ? PLUTOVG_FILL_RULE_NON_ZERO : PLUTOVG_FILL_RULE_EVEN_ODD);
        plutovg_canvas_fill(canvas);
        return;
    }
    // Plusieurs formes : on compose le masque a part, puis on le pose d'un bloc
    // (une couleur translucide ne doit pas s'additionner aux recouvrements).
    int w = plutovg_surface_get_width(surface), h = plutovg_surface_get_height(surface);
    plutovg_surface_t* masque = plutovg_surface_create(w, h);
    plutovg_canvas_t* c = plutovg_canvas_create(masque);
    plutovg_matrix_t m; plutovg_canvas_get_matrix(canvas, &m); plutovg_canvas_set_matrix(c, &m);
    for (size_t i = 0; i < g->parts.size(); i++) {
        auto mode = g->parts[i].mode;
        plutovg_canvas_set_operator(c, i == 0 || mode == D2D1_COMBINE_MODE_UNION ? PLUTOVG_OPERATOR_SRC_OVER
            : mode == D2D1_COMBINE_MODE_EXCLUDE ? PLUTOVG_OPERATOR_DST_OUT : mode == D2D1_COMBINE_MODE_INTERSECT ? PLUTOVG_OPERATOR_DST_IN : PLUTOVG_OPERATOR_XOR);
        plutovg_canvas_set_rgba(c, 1, 1, 1, 1);
        plutovg_canvas_new_path(c);
        plutovg_canvas_add_path(c, g->parts[i].path);
        plutovg_canvas_fill(c);
    }
    plutovg_canvas_destroy(c);
    D2D1_COLOR_F k{ 1, 1, 1, 1 };
    if (auto* s = dynamic_cast<ID2D1SolidColorBrush*>(b)) { k = s->color; k.a *= s->opacity; }
    // La teinte remplace le blanc du masque (surface premultipliee).
    unsigned char* d = plutovg_surface_get_data(masque);
    int pas = plutovg_surface_get_stride(masque);
    for (int y = 0; y < h; y++) {
        uint32_t* l = (uint32_t*)(d + y * pas);
        for (int x = 0; x < w; x++) {
            uint32_t a = (uint32_t)((l[x] >> 24) * k.a + 0.5f);
            l[x] = a << 24 | (uint32_t)(k.r * a + 0.5f) << 16 | (uint32_t)(k.g * a + 0.5f) << 8 | (uint32_t)(k.b * a + 0.5f);
        }
    }
    plutovg_canvas_save(canvas);
    plutovg_canvas_reset_matrix(canvas);
    plutovg_canvas_set_texture(canvas, masque, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
    plutovg_canvas_paint(canvas);
    plutovg_canvas_restore(canvas);
    applique_matrice(this);
    plutovg_surface_destroy(masque);
}
void ID2D1RenderTarget::DrawText(const wchar_t* s, UINT32 n, IDWriteTextFormat* f, const D2D1_RECT_F& r, ID2D1Brush* b, D2D1_DRAW_TEXT_OPTIONS o) {
    dessine_texte(this, std::wstring(s, n), *f, r, b, o & D2D1_DRAW_TEXT_OPTIONS_CLIP);
}
void ID2D1RenderTarget::DrawTextLayout(D2D1_POINT_2F p, IDWriteTextLayout* l, ID2D1Brush* b, D2D1_DRAW_TEXT_OPTIONS o) {
    D2D1_RECT_F r = { p.x, p.y, p.x + l->maxWidth, p.y + l->maxHeight };
    dessine_texte(this, l->text, *l, r, b, o & D2D1_DRAW_TEXT_OPTIONS_CLIP);
}
void ID2D1RenderTarget::GetFactory(ID2D1Factory** f) { *f = new ID2D1Factory; }
