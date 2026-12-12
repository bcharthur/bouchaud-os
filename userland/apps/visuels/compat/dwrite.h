// BOUCHAUD_VISUELS_COMPAT_V1 : DirectWrite, rendu par plutovg (d2d.cpp).
#pragma once
#include <windows.h>
#include <string>

enum DWRITE_FONT_WEIGHT { DWRITE_FONT_WEIGHT_THIN = 100, DWRITE_FONT_WEIGHT_EXTRA_LIGHT = 200, DWRITE_FONT_WEIGHT_LIGHT = 300,
    DWRITE_FONT_WEIGHT_NORMAL = 400, DWRITE_FONT_WEIGHT_REGULAR = 400, DWRITE_FONT_WEIGHT_MEDIUM = 500, DWRITE_FONT_WEIGHT_SEMI_BOLD = 600,
    DWRITE_FONT_WEIGHT_BOLD = 700, DWRITE_FONT_WEIGHT_EXTRA_BOLD = 800, DWRITE_FONT_WEIGHT_BLACK = 900 };
enum DWRITE_FONT_STYLE { DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STYLE_OBLIQUE, DWRITE_FONT_STYLE_ITALIC };
enum DWRITE_FONT_STRETCH { DWRITE_FONT_STRETCH_NORMAL = 5 };
enum DWRITE_TEXT_ALIGNMENT { DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_JUSTIFIED };
enum DWRITE_PARAGRAPH_ALIGNMENT { DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_PARAGRAPH_ALIGNMENT_FAR, DWRITE_PARAGRAPH_ALIGNMENT_CENTER };
enum DWRITE_WORD_WRAPPING { DWRITE_WORD_WRAPPING_WRAP, DWRITE_WORD_WRAPPING_NO_WRAP };
enum DWRITE_TRIMMING_GRANULARITY { DWRITE_TRIMMING_GRANULARITY_NONE, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_TRIMMING_GRANULARITY_WORD };
enum DWRITE_LINE_SPACING_METHOD { DWRITE_LINE_SPACING_METHOD_DEFAULT, DWRITE_LINE_SPACING_METHOD_UNIFORM };
enum DWRITE_FACTORY_TYPE { DWRITE_FACTORY_TYPE_SHARED };
struct DWRITE_TRIMMING { DWRITE_TRIMMING_GRANULARITY granularity; UINT32 delimiter, delimiterCount; };
struct DWRITE_TEXT_METRICS { float left, top, width, widthIncludingTrailingWhitespace, height, layoutWidth, layoutHeight; UINT32 maxBidiReorderingDepth, lineCount; };
struct DWRITE_UNICODE_RANGE { UINT32 first, last; };
struct DWRITE_FONT_METRICS { uint16_t designUnitsPerEm, ascent, descent; int16_t lineGap; uint16_t capHeight, xHeight; };

struct BouchaudRef {
    int refs = 1;
    virtual ~BouchaudRef() = default;
    ULONG AddRef() { return ++refs; }
    ULONG Release() { int r = --refs; if (!r) delete this; return r; }
    // Aucune interface etendue : l'appelant retombe sur son chemin sans elle.
    HRESULT QueryInterface(int, void** out) { *out = nullptr; return E_FAIL; }
};

struct IDWriteFontCollection;
struct IDWriteFontFallback : BouchaudRef {};
struct IDWriteFontFallbackBuilder : BouchaudRef {
    template <class... A> HRESULT AddMapping(A...) { return E_FAIL; }
    HRESULT AddMappings(IDWriteFontFallback*) { return E_FAIL; }
    HRESULT CreateFontFallback(IDWriteFontFallback** o) { *o = nullptr; return E_FAIL; }
};
struct IDWriteFont : BouchaudRef { void GetMetrics(DWRITE_FONT_METRICS* m) { *m = {}; } };
struct IDWriteFontFamily : BouchaudRef {
    HRESULT GetFirstMatchingFont(DWRITE_FONT_WEIGHT, DWRITE_FONT_STRETCH, DWRITE_FONT_STYLE, IDWriteFont** o) { *o = nullptr; return E_FAIL; }
};
struct IDWriteFontCollection : BouchaudRef {
    HRESULT FindFamilyName(LPCWSTR, UINT32*, BOOL* e) { *e = FALSE; return S_OK; }
    HRESULT GetFontFamily(UINT32, IDWriteFontFamily** o) { *o = nullptr; return E_FAIL; }
};
struct IDWriteInlineObject : BouchaudRef {};

struct IDWriteTextFormat : BouchaudRef {
    float size = 12;
    DWRITE_FONT_WEIGHT weight = DWRITE_FONT_WEIGHT_NORMAL;
    DWRITE_TEXT_ALIGNMENT align = DWRITE_TEXT_ALIGNMENT_LEADING;
    DWRITE_PARAGRAPH_ALIGNMENT paragraph = DWRITE_PARAGRAPH_ALIGNMENT_NEAR;
    DWRITE_WORD_WRAPPING wrapping = DWRITE_WORD_WRAPPING_WRAP;
    bool ellipsis = false;
    HRESULT SetTextAlignment(DWRITE_TEXT_ALIGNMENT a) { align = a; return S_OK; }
    HRESULT SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT p) { paragraph = p; return S_OK; }
    HRESULT SetWordWrapping(DWRITE_WORD_WRAPPING w) { wrapping = w; return S_OK; }
    HRESULT SetTrimming(const DWRITE_TRIMMING* t, IDWriteInlineObject*) { ellipsis = t && t->granularity != DWRITE_TRIMMING_GRANULARITY_NONE; return S_OK; }
    HRESULT SetLineSpacing(DWRITE_LINE_SPACING_METHOD, float, float) { return S_OK; }
    HRESULT GetFontCollection(IDWriteFontCollection** o) { *o = nullptr; return E_FAIL; }
    float GetFontSize() { return size; }
};
struct IDWriteTextFormat1 : IDWriteTextFormat { HRESULT SetFontFallback(IDWriteFontFallback*) { return S_OK; } };

struct IDWriteTextLayout : IDWriteTextFormat {
    std::wstring text;
    float maxWidth = 0, maxHeight = 0;
    HRESULT GetMetrics(DWRITE_TEXT_METRICS* m);  // d2d.cpp
};

struct IDWriteFactory : BouchaudRef {
    // Vide : aucune famille « installee », leur code garde son repli.
    HRESULT GetSystemFontCollection(IDWriteFontCollection** o) { *o = new IDWriteFontCollection; return S_OK; }
    HRESULT CreateTextFormat(LPCWSTR, IDWriteFontCollection*, DWRITE_FONT_WEIGHT w, DWRITE_FONT_STYLE, DWRITE_FONT_STRETCH, float size, LPCWSTR, IDWriteTextFormat** o) {
        *o = new IDWriteTextFormat; (*o)->weight = w; (*o)->size = size; return S_OK;
    }
    HRESULT CreateTextLayout(LPCWSTR s, UINT32 n, IDWriteTextFormat* f, float w, float h, IDWriteTextLayout** o) {
        auto* l = new IDWriteTextLayout; static_cast<IDWriteTextFormat&>(*l) = *f; l->refs = 1;
        l->text.assign(s, n); l->maxWidth = w; l->maxHeight = h; *o = l; return S_OK;
    }
    HRESULT CreateEllipsisTrimmingSign(IDWriteTextFormat*, IDWriteInlineObject** o) { *o = new IDWriteInlineObject; return S_OK; }
};
struct IDWriteFactory2 : IDWriteFactory {
    HRESULT CreateFontFallbackBuilder(IDWriteFontFallbackBuilder** o) { *o = nullptr; return E_FAIL; }
    HRESULT GetSystemFontFallback(IDWriteFontFallback** o) { *o = nullptr; return E_FAIL; }
};
