// BOUCHAUD_VISUELS_COMPAT_V1 : le sous-ensemble de Direct2D que BouchaudVisuels dessine,
// rasterise par plutovg (d2d.cpp). Memes noms, memes unites (DIP).
#pragma once
#include <windows.h>
#include <dwrite.h>
#include <vector>
#include <cmath>
#include "plutovg.h"

struct D2D1_COLOR_F { float r, g, b, a; };
typedef D2D1_COLOR_F D2D_COLOR_F;
struct D2D1_POINT_2F { float x, y; };
typedef D2D1_POINT_2F D2D_POINT_2F;
struct D2D1_SIZE_F { float width, height; };
struct D2D1_SIZE_U { UINT32 width, height; };
struct D2D1_RECT_F { float left, top, right, bottom; };
typedef D2D1_RECT_F D2D_RECT_F;
struct D2D1_ROUNDED_RECT { D2D1_RECT_F rect; float radiusX, radiusY; };
struct D2D1_ELLIPSE { D2D1_POINT_2F point; float radiusX, radiusY; };
struct D2D1_GRADIENT_STOP { float position; D2D1_COLOR_F color; };
struct D2D1_MATRIX_3X2_F { float _11, _12, _21, _22, _31, _32; };
struct D2D1_BEZIER_SEGMENT { D2D1_POINT_2F point1, point2, point3; };
struct D2D1_QUADRATIC_BEZIER_SEGMENT { D2D1_POINT_2F point1, point2; };
enum D2D1_SWEEP_DIRECTION { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1_SWEEP_DIRECTION_CLOCKWISE };
enum D2D1_ARC_SIZE { D2D1_ARC_SIZE_SMALL, D2D1_ARC_SIZE_LARGE };
struct D2D1_ARC_SEGMENT { D2D1_POINT_2F point; D2D1_SIZE_F size; float rotationAngle; D2D1_SWEEP_DIRECTION sweepDirection; D2D1_ARC_SIZE arcSize; };
enum D2D1_FIGURE_BEGIN { D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW };
enum D2D1_FIGURE_END { D2D1_FIGURE_END_OPEN, D2D1_FIGURE_END_CLOSED };
enum D2D1_FILL_MODE { D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING };
enum D2D1_CAP_STYLE { D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_SQUARE, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_TRIANGLE };
enum D2D1_COMBINE_MODE { D2D1_COMBINE_MODE_UNION, D2D1_COMBINE_MODE_INTERSECT, D2D1_COMBINE_MODE_XOR, D2D1_COMBINE_MODE_EXCLUDE };
enum D2D1_DRAW_TEXT_OPTIONS { D2D1_DRAW_TEXT_OPTIONS_NONE = 0, D2D1_DRAW_TEXT_OPTIONS_CLIP = 2, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT = 4 };
enum D2D1_ANTIALIAS_MODE { D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ANTIALIAS_MODE_ALIASED };
enum D2D1_TEXT_ANTIALIAS_MODE { D2D1_TEXT_ANTIALIAS_MODE_DEFAULT, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE };
struct D2D1_STROKE_STYLE_PROPERTIES { D2D1_CAP_STYLE startCap, endCap, dashCap; };
struct D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { D2D1_POINT_2F startPoint, endPoint; };
struct D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { D2D1_POINT_2F center, gradientOriginOffset; float radiusX, radiusY; };

enum D2D1_LINE_JOIN { D2D1_LINE_JOIN_MITER, D2D1_LINE_JOIN_BEVEL, D2D1_LINE_JOIN_ROUND };
namespace D2D1 {
struct ColorF : D2D1_COLOR_F {
    ColorF(float R, float G, float B, float A = 1) : D2D1_COLOR_F{ R, G, B, A } {}
    ColorF(UINT32 rgb, float A = 1) : D2D1_COLOR_F{ ((rgb >> 16) & 255) / 255.f, ((rgb >> 8) & 255) / 255.f, (rgb & 255) / 255.f, A } {}
    enum { Black = 0, White = 0xFFFFFF };
};
inline D2D1_POINT_2F Point2F(float x = 0, float y = 0) { return { x, y }; }
inline D2D1_SIZE_F SizeF(float w = 0, float h = 0) { return { w, h }; }
inline D2D1_SIZE_U SizeU(UINT32 w = 0, UINT32 h = 0) { return { w, h }; }
inline D2D1_RECT_F RectF(float l = 0, float t = 0, float r = 0, float b = 0) { return { l, t, r, b }; }
inline D2D1_ROUNDED_RECT RoundedRect(const D2D1_RECT_F& r, float x, float y) { return { r, x, y }; }
inline D2D1_ELLIPSE Ellipse(const D2D1_POINT_2F& c, float x, float y) { return { c, x, y }; }
inline D2D1_STROKE_STYLE_PROPERTIES StrokeStyleProperties(D2D1_CAP_STYLE a = D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE b = D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE c = D2D1_CAP_STYLE_FLAT, D2D1_LINE_JOIN = D2D1_LINE_JOIN_MITER) { return { a, b, c }; }
inline D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES LinearGradientBrushProperties(D2D1_POINT_2F a, D2D1_POINT_2F b) { return { a, b }; }
inline D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES RadialGradientBrushProperties(D2D1_POINT_2F c, D2D1_POINT_2F o, float rx, float ry) { return { c, o, rx, ry }; }
inline D2D1_BEZIER_SEGMENT BezierSegment(D2D1_POINT_2F a, D2D1_POINT_2F b, D2D1_POINT_2F c) { return { a, b, c }; }
inline D2D1_QUADRATIC_BEZIER_SEGMENT QuadraticBezierSegment(D2D1_POINT_2F a, D2D1_POINT_2F b) { return { a, b }; }
inline D2D1_ARC_SEGMENT ArcSegment(D2D1_POINT_2F p, D2D1_SIZE_F s, float rot, D2D1_SWEEP_DIRECTION d, D2D1_ARC_SIZE a) { return { p, s, rot, d, a }; }
struct Matrix3x2F : D2D1_MATRIX_3X2_F {
    Matrix3x2F(float a = 1, float b = 0, float c = 0, float d = 1, float e = 0, float f = 0) : D2D1_MATRIX_3X2_F{ a, b, c, d, e, f } {}
    static Matrix3x2F Identity() { return {}; }
    static Matrix3x2F Translation(float x, float y) { return { 1, 0, 0, 1, x, y }; }
    static Matrix3x2F Scale(float x, float y, D2D1_POINT_2F c = { 0, 0 }) { return { x, 0, 0, y, c.x - x * c.x, c.y - y * c.y }; }
    static Matrix3x2F Rotation(float deg, D2D1_POINT_2F c = { 0, 0 }) {
        float a = deg * 3.14159265358979f / 180, co = std::cos(a), si = std::sin(a);
        return { co, si, -si, co, c.x - co * c.x + si * c.y, c.y - si * c.x - co * c.y };
    }
};
// A applique d'abord `a`, puis `b` (convention vecteur-ligne de Direct2D).
inline Matrix3x2F operator*(const D2D1_MATRIX_3X2_F& a, const D2D1_MATRIX_3X2_F& b) {
    return { a._11 * b._11 + a._12 * b._21, a._11 * b._12 + a._12 * b._22, a._21 * b._11 + a._22 * b._21,
             a._21 * b._12 + a._22 * b._22, a._31 * b._11 + a._32 * b._21 + b._31, a._31 * b._12 + a._32 * b._22 + b._32 };
}
}

struct ID2D1Resource : BouchaudRef {};
struct ID2D1Brush : ID2D1Resource { float opacity = 1; void SetOpacity(float o) { opacity = o; } };
struct ID2D1SolidColorBrush : ID2D1Brush {
    D2D1_COLOR_F color{ 0, 0, 0, 1 };
    void SetColor(const D2D1_COLOR_F& c) { color = c; }
    D2D1_COLOR_F GetColor() { return color; }
};
struct ID2D1GradientStopCollection : ID2D1Resource { std::vector<D2D1_GRADIENT_STOP> stops; };
struct ID2D1LinearGradientBrush : ID2D1Brush {
    D2D1_POINT_2F start, end; std::vector<D2D1_GRADIENT_STOP> stops;
    void SetStartPoint(D2D1_POINT_2F p) { start = p; }
    void SetEndPoint(D2D1_POINT_2F p) { end = p; }
};
struct ID2D1RadialGradientBrush : ID2D1Brush { D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES p; std::vector<D2D1_GRADIENT_STOP> stops; };
struct ID2D1StrokeStyle : ID2D1Resource { D2D1_STROKE_STYLE_PROPERTIES p{}; };

struct ID2D1GeometrySink;
struct ID2D1Geometry : ID2D1Resource {
    // Une geometrie est une suite de chemins, chacun ajoute ou retranche.
    struct Part { plutovg_path_t* path; D2D1_COMBINE_MODE mode; };
    std::vector<Part> parts;
    D2D1_FILL_MODE fill = D2D1_FILL_MODE_ALTERNATE;
    ~ID2D1Geometry() override { for (auto& p : parts) plutovg_path_destroy(p.path); }
    HRESULT CombineWithGeometry(ID2D1Geometry* other, D2D1_COMBINE_MODE mode, const D2D1_MATRIX_3X2_F*, ID2D1GeometrySink* sink);
    HRESULT CombineWithGeometry(ID2D1Geometry* o, D2D1_COMBINE_MODE m, const D2D1_MATRIX_3X2_F* t, float, ID2D1GeometrySink* s) { return CombineWithGeometry(o, m, t, s); }
};
struct ID2D1GeometrySink : BouchaudRef {
    ID2D1Geometry* target = nullptr;
    plutovg_path_t* path = nullptr;
    D2D1_POINT_2F at{};
    void SetFillMode(D2D1_FILL_MODE m) { target->fill = m; }
    void BeginFigure(D2D1_POINT_2F p, D2D1_FIGURE_BEGIN) { plutovg_path_move_to(path, p.x, p.y); at = p; }
    void AddLine(D2D1_POINT_2F p) { plutovg_path_line_to(path, p.x, p.y); at = p; }
    void AddLines(const D2D1_POINT_2F* p, UINT32 n) { for (UINT32 i = 0; i < n; i++) AddLine(p[i]); }
    void AddBezier(const D2D1_BEZIER_SEGMENT& s) { plutovg_path_cubic_to(path, s.point1.x, s.point1.y, s.point2.x, s.point2.y, s.point3.x, s.point3.y); at = s.point3; }
    void AddBezier(const D2D1_BEZIER_SEGMENT* s) { AddBezier(*s); }
    void AddQuadraticBezier(const D2D1_QUADRATIC_BEZIER_SEGMENT& s) { plutovg_path_quad_to(path, s.point1.x, s.point1.y, s.point2.x, s.point2.y); at = s.point2; }
    void AddArc(const D2D1_ARC_SEGMENT& a) {
        plutovg_path_arc_to(path, a.size.width, a.size.height, a.rotationAngle * 3.14159265f / 180, a.arcSize == D2D1_ARC_SIZE_LARGE, a.sweepDirection == D2D1_SWEEP_DIRECTION_CLOCKWISE, a.point.x, a.point.y);
        at = a.point;
    }
    void EndFigure(D2D1_FIGURE_END e) { if (e == D2D1_FIGURE_END_CLOSED) plutovg_path_close(path); }
    HRESULT Close() { return S_OK; }
};
struct ID2D1PathGeometry : ID2D1Geometry {
    HRESULT GetBounds(const D2D1_MATRIX_3X2_F*, D2D1_RECT_F* r);
    HRESULT Open(ID2D1GeometrySink** s) {
        auto* k = new ID2D1GeometrySink; k->target = this; k->path = plutovg_path_create();
        parts.push_back({ k->path, D2D1_COMBINE_MODE_UNION }); *s = k; return S_OK;
    }
};
struct ID2D1RectangleGeometry : ID2D1Geometry {};
struct ID2D1RoundedRectangleGeometry : ID2D1Geometry {};
struct ID2D1EllipseGeometry : ID2D1Geometry {};
struct ID2D1Factory : ID2D1Resource {
    HRESULT CreatePathGeometry(ID2D1PathGeometry** o) { *o = new ID2D1PathGeometry; return S_OK; }
    HRESULT CreateStrokeStyle(const D2D1_STROKE_STYLE_PROPERTIES& p, const float*, UINT32, ID2D1StrokeStyle** o) { *o = new ID2D1StrokeStyle; (*o)->p = p; return S_OK; }
    HRESULT CreateEllipseGeometry(const D2D1_ELLIPSE& e, ID2D1EllipseGeometry** o) {
        auto* g = new ID2D1EllipseGeometry; auto* p = plutovg_path_create();
        plutovg_path_add_ellipse(p, e.point.x, e.point.y, e.radiusX, e.radiusY); g->parts.push_back({ p, D2D1_COMBINE_MODE_UNION }); *o = g; return S_OK;
    }
    HRESULT CreateRectangleGeometry(const D2D1_RECT_F& r, ID2D1RectangleGeometry** o) {
        auto* g = new ID2D1RectangleGeometry; auto* p = plutovg_path_create();
        plutovg_path_add_rect(p, r.left, r.top, r.right - r.left, r.bottom - r.top);
        g->parts.push_back({ p, D2D1_COMBINE_MODE_UNION }); *o = g; return S_OK;
    }
    HRESULT CreateRoundedRectangleGeometry(const D2D1_ROUNDED_RECT& r, ID2D1RoundedRectangleGeometry** o) {
        auto* g = new ID2D1RoundedRectangleGeometry; auto* p = plutovg_path_create();
        plutovg_path_add_round_rect(p, r.rect.left, r.rect.top, r.rect.right - r.rect.left, r.rect.bottom - r.rect.top, r.radiusX, r.radiusY);
        g->parts.push_back({ p, D2D1_COMBINE_MODE_UNION }); *o = g; return S_OK;
    }
};

struct ID2D1Bitmap : ID2D1Resource { D2D1_SIZE_F GetSize() const { return { 1, 1 }; } };
// Les calques de BouchaudVisuels servent a l'opacite d'ensemble et a la decoupe.
struct ID2D1Layer : ID2D1Resource {};
struct D2D1_LAYER_PARAMETERS { D2D1_RECT_F contentBounds; ID2D1Geometry* geometricMask; float opacity; };
enum D2D1_PRIMITIVE_BLEND { D2D1_PRIMITIVE_BLEND_SOURCE_OVER, D2D1_PRIMITIVE_BLEND_ADD };
enum D2D1_INTERPOLATION_MODE { D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
namespace D2D1 {
inline D2D1_RECT_F InfiniteRect() { return { -1e7f, -1e7f, 1e7f, 1e7f }; }
inline D2D1_MATRIX_3X2_F IdentityMatrix() { return { 1, 0, 0, 1, 0, 0 }; }
inline D2D1_LAYER_PARAMETERS LayerParameters(D2D1_RECT_F r = InfiniteRect(), ID2D1Geometry* g = nullptr, D2D1_ANTIALIAS_MODE = D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_MATRIX_3X2_F = IdentityMatrix(), float o = 1) { return { r, g, o }; }
inline D2D1_LAYER_PARAMETERS LayerParameters1(D2D1_RECT_F r = InfiniteRect(), ID2D1Geometry* g = nullptr, D2D1_ANTIALIAS_MODE a = D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_MATRIX_3X2_F m = IdentityMatrix(), float o = 1) { return LayerParameters(r, g, a, m, o); }
}
struct ID2D1Bitmap1 : ID2D1Bitmap {};

enum { DXGI_FORMAT_B8G8R8A8_UNORM = 87 };
enum D2D1_ALPHA_MODE { D2D1_ALPHA_MODE_PREMULTIPLIED };
struct D2D1_PIXEL_FORMAT { int format; D2D1_ALPHA_MODE alphaMode; };
namespace D2D1 { inline D2D1_PIXEL_FORMAT PixelFormat(int f, D2D1_ALPHA_MODE a) { return { f, a }; } }
struct D2D1_BITMAP_PROPERTIES { D2D1_PIXEL_FORMAT pixelFormat; float dpiX, dpiY; };
namespace D2D1 { inline D2D1_BITMAP_PROPERTIES BitmapProperties(D2D1_PIXEL_FORMAT f, float x = 96, float y = 96) { return { f, x, y }; } }
const D2D1_INTERPOLATION_MODE D2D1_BITMAP_INTERPOLATION_MODE_LINEAR = D2D1_INTERPOLATION_MODE_LINEAR;

struct ID2D1RenderTarget : ID2D1Resource {
    plutovg_surface_t* surface = nullptr;
    plutovg_canvas_t* canvas = nullptr;
    float scale = 1;
    D2D1_MATRIX_3X2_F transform{ 1, 0, 0, 1, 0, 0 };
    void Attach(plutovg_surface_t*, float scale);   // d2d.cpp
    void BeginDraw() {}
    HRESULT EndDraw() { return S_OK; }
    void Clear(const D2D1_COLOR_F& c = { 0, 0, 0, 0 });
    void SetTransform(const D2D1_MATRIX_3X2_F& m);
    void GetTransform(D2D1_MATRIX_3X2_F* m) { *m = transform; }
    void SetAntialiasMode(D2D1_ANTIALIAS_MODE) {}
    void SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE) {}
    void PushAxisAlignedClip(const D2D1_RECT_F&, D2D1_ANTIALIAS_MODE);
    void PopAxisAlignedClip();
    void DrawLine(D2D1_POINT_2F, D2D1_POINT_2F, ID2D1Brush*, float w = 1, ID2D1StrokeStyle* = nullptr);
    void DrawRectangle(const D2D1_RECT_F&, ID2D1Brush*, float w = 1, ID2D1StrokeStyle* = nullptr);
    void FillRectangle(const D2D1_RECT_F&, ID2D1Brush*);
    void DrawRoundedRectangle(const D2D1_ROUNDED_RECT&, ID2D1Brush*, float w = 1, ID2D1StrokeStyle* = nullptr);
    void FillRoundedRectangle(const D2D1_ROUNDED_RECT&, ID2D1Brush*);
    void DrawEllipse(const D2D1_ELLIPSE&, ID2D1Brush*, float w = 1, ID2D1StrokeStyle* = nullptr);
    void FillEllipse(const D2D1_ELLIPSE&, ID2D1Brush*);
    void DrawGeometry(ID2D1Geometry*, ID2D1Brush*, float w = 1, ID2D1StrokeStyle* = nullptr);
    void FillGeometry(ID2D1Geometry*, ID2D1Brush*);
    void DrawText(const wchar_t*, UINT32, IDWriteTextFormat*, const D2D1_RECT_F&, ID2D1Brush*, D2D1_DRAW_TEXT_OPTIONS = D2D1_DRAW_TEXT_OPTIONS_NONE);
    void DrawTextW(const wchar_t* s, UINT32 n, IDWriteTextFormat* f, const D2D1_RECT_F& r, ID2D1Brush* b, D2D1_DRAW_TEXT_OPTIONS o = D2D1_DRAW_TEXT_OPTIONS_NONE) { DrawText(s, n, f, r, b, o); }
    void DrawTextLayout(D2D1_POINT_2F, IDWriteTextLayout*, ID2D1Brush*, D2D1_DRAW_TEXT_OPTIONS = D2D1_DRAW_TEXT_OPTIONS_NONE);
    HRESULT CreateSolidColorBrush(const D2D1_COLOR_F& c, ID2D1SolidColorBrush** o) { *o = new ID2D1SolidColorBrush; (*o)->color = c; return S_OK; }
    HRESULT CreateGradientStopCollection(const D2D1_GRADIENT_STOP* s, UINT32 n, ID2D1GradientStopCollection** o) { *o = new ID2D1GradientStopCollection; (*o)->stops.assign(s, s + n); return S_OK; }
    HRESULT CreateLinearGradientBrush(const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES& p, ID2D1GradientStopCollection* s, ID2D1LinearGradientBrush** o) {
        *o = new ID2D1LinearGradientBrush; (*o)->start = p.startPoint; (*o)->end = p.endPoint; (*o)->stops = s->stops; return S_OK;
    }
    HRESULT CreateRadialGradientBrush(const D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES& p, ID2D1GradientStopCollection* s, ID2D1RadialGradientBrush** o) {
        *o = new ID2D1RadialGradientBrush; (*o)->p = p; (*o)->stops = s->stops; return S_OK;
    }
    void GetFactory(ID2D1Factory** f);
    std::vector<float> calques;  // opacite a retablir a chaque PopLayer
    float opacite = 1;
    HRESULT CreateLayer(const void*, ID2D1Layer** o) { *o = new ID2D1Layer; return S_OK; }
    void GetDpi(float* x, float* y) const { *x = *y = 96 * scale; }
    HRESULT CreateBitmap(D2D1_SIZE_U, const void*, unsigned, const D2D1_BITMAP_PROPERTIES&, ID2D1Bitmap** o) { *o = nullptr; return E_FAIL; }
    void PushLayer(const D2D1_LAYER_PARAMETERS&, ID2D1Layer*);
    void PopLayer();
    // Le « plus clair » de Direct2D n'existe pas ici : dessin normal.
    void SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND) {}
    // Les pochettes d'album : pas encore de lecteur multimedia a interroger.
    void DrawBitmap(ID2D1Bitmap*, const D2D1_RECT_F&, float = 1, D2D1_INTERPOLATION_MODE = D2D1_INTERPOLATION_MODE_LINEAR) {}
};
struct ID2D1DeviceContext : ID2D1RenderTarget {};
struct ID2D1DCRenderTarget : ID2D1RenderTarget {};
