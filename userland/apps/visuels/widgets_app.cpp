// BOUCHAUD_VISUELS_WIDGETS_V2 : /bin/visuels-widgets, les widgets du bureau.
//
// Le dessin est celui de BouchaudVisuels : ce fichier inclut leur `widgets.cpp` TEL QUEL
// et appelle leur `Paint`. Il ne fournit que ce que le reste du Shell Windows
// leur donnait (surface, reglages, theme) et le protocole GUI de Bouchaud.
//
//   sous le bureau : surface partagee (ARGB premultiplie), une trame/seconde
//   sur un PC      : visuels-widgets --image sortie.png
#include "../../../third_party/visuels/src/shell/widgets.cpp"
#include "compat/polices.h"
#include <poll.h>
#include <sys/mman.h>
#include <unistd.h>

namespace {
bool g_sombre = true;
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
    if (!e.first) { e.first = plutovg_surface_create(w, h); e.second = new ID2D1DeviceContext; }
    plutovg_color_t vide = { 0, 0, 0, 0 };
    plutovg_surface_clear(e.first, &vide);
    e.second->Attach(e.first, scale);
    return e.second;
}
void GpuEnd(GpuSurface&) {}
}

namespace {
// La disposition, partagee avec `src/gui/visuels_widgets.rs` (verre sous les cartes).
const int LARGEUR = 356, HAUTEUR = 356;

void compose(plutovg_surface_t* ecran, Widget* liste, int n) {
    static const int X[] = { 0, 186, 0 }, Y[] = { 0, 0, 186 };
    plutovg_color_t vide = { 0, 0, 0, 0 };
    plutovg_surface_clear(ecran, &vide);
    plutovg_canvas_t* c = plutovg_canvas_create(ecran);
    for (int i = 0; i < n; i++) {
        Widget& w = liste[i];
        Paint(w);  // la fonction de BouchaudVisuels
        // La teinte que leur `backdrop.cpp` posait sous le dessin.
        if (g_sombre || w.kind == K_CLOCK) {
            if (g_sombre) plutovg_canvas_set_rgba(c, 0.10f, 0.10f, 0.11f, 0.55f);
            else plutovg_canvas_set_rgba(c, 0.96f, 0.95f, 1.0f, 0.30f);
            plutovg_canvas_new_path(c);
            plutovg_canvas_round_rect(c, X[i], Y[i], w.w, w.h, WidgetRadius(), WidgetRadius());
            plutovg_canvas_fill(c);
        }
        plutovg_canvas_save(c);
        plutovg_canvas_translate(c, X[i], Y[i]);
        plutovg_canvas_set_texture(c, g_surfaces[&w.s].first, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
        plutovg_canvas_new_path(c);
        plutovg_canvas_rect(c, 0, 0, w.w, w.h);
        plutovg_canvas_fill(c);
        plutovg_canvas_restore(c);
    }
    plutovg_canvas_destroy(c);
}

void put32(uint8_t* p, uint32_t v) { memcpy(p, &v, 4); }
void envoie(int fd, uint16_t genre, const void* charge, uint32_t n) {
    static uint32_t serie = 1;
    uint8_t d[64];
    uint16_t version = 1;
    put32(d, 0x55474F42u); memcpy(d + 4, &version, 2); memcpy(d + 6, &genre, 2);
    put32(d + 8, n); put32(d + 12, serie++);
    memcpy(d + 16, charge, n);
    (void)!write(fd, d, 16 + n);
}
uint32_t env(const char* s) { const char* v = getenv(s); return v ? (uint32_t)strtoul(v, nullptr, 10) : 0; }
}  // namespace

int main(int argc, char** argv) {
    setenv("TZ", "CET-1CEST,M3.5.0,M10.5.0/3", 0);
    tzset();
    if (!polices::charge()) { fprintf(stderr, "VISUELS_WIDGETS polices illisibles\n"); return 1; }
    idioma::SetCode(L"fr");
    g_style.liquid = true;  // theme Tahoe
    const char* theme = getenv("VISUELS_SOMBRE");
    g_sombre = g_dark = !theme || theme[0] != '0';
    static Widget liste[] = { { K_CLOCK, L"relogio", L"Relógio", SMALL, SMALL },
                              { K_CALENDAR, L"calendario", L"Calendário", SMALL, SMALL },
                              { K_WORLD, L"mundial", L"Relógio Mundial", MEDIUM, SMALL } };
    for (auto& w : liste) w.wnd = reinterpret_cast<HWND>(1);
    plutovg_surface_t* ecran = plutovg_surface_create(LARGEUR, HAUTEUR);

    if (argc == 3 && !strcmp(argv[1], "--image")) {
        compose(ecran, liste, 3);
        return plutovg_surface_write_to_png(ecran, argv[2]) ? 0 : 1;
    }
    int canal = (int)env("BO_GUI_FD"), sfd = (int)env("BO_SURFACE_FD");
    uint32_t aw = env("BO_SURFACE_WIDTH"), ah = env("BO_SURFACE_HEIGHT"), pas = env("BO_SURFACE_STRIDE");
    if (!canal || aw < LARGEUR || ah < HAUTEUR || pas < aw * 4) { fprintf(stderr, "VISUELS_WIDGETS environnement absent\n"); return 1; }
    void* m = mmap(nullptr, (size_t)pas * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (m == MAP_FAILED) { perror("VISUELS_WIDGETS mmap"); return 1; }
    uint8_t bonjour[8]; put32(bonjour, 1); put32(bonjour + 4, (uint32_t)getpid());
    envoie(canal, 1, bonjour, 8);
    for (unsigned trame = 0;; trame++) {
        compose(ecran, liste, 3);
        const unsigned char* src = plutovg_surface_get_data(ecran);
        for (int y = 0; y < HAUTEUR; y++)
            memcpy((char*)m + (size_t)y * pas, src + y * plutovg_surface_get_stride(ecran), LARGEUR * 4);
        uint8_t t[24];
        put32(t, 1); put32(t + 4, 0); put32(t + 8, 0); put32(t + 12, 0); put32(t + 16, LARGEUR); put32(t + 20, HAUTEUR);
        envoie(canal, 6, t, 24);
        if (!trame) fprintf(stderr, "VISUELS_WIDGETS_PRETS pid=%d\n", (int)getpid());
        // La trame suivante au prochain changement de seconde ; les messages du
        // bureau sont lus et ignores (aucune interaction pour l'instant).
        SYSTEMTIME s; GetLocalTime(&s);
        pollfd f = { canal, POLLIN, 0 };
        int attente = 1000 - s.wMilliseconds + 5;
        DWORD fin = GetTickCount() + attente;
        while (attente > 0) {
            if (poll(&f, 1, attente) > 0) {
                char poubelle[512];
                if (read(canal, poubelle, sizeof poubelle) <= 0) usleep(20000);
            }
            attente = (int)(fin - GetTickCount());
        }
    }
}
