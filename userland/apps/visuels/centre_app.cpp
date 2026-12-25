// BOUCHAUD_VISUELS_CENTRE_V2 : /bin/visuels-centre, le centre de controle de BouchaudVisuels.
//
// `central_extrait.inc` (extrait_central.sh) porte SES blocs : etat, grille,
// dessin. Ce fichier fournit ce que Windows leur donnait.
//
//   sous le bureau : lance a l'ouverture du panneau, l'etat du systeme dans
//     l'environnement ; il recoit le pointeur et renvoie les reglages par des
//     titres « visuels:cle=valeur » (src/gui/visuels_centre.rs).
//   sur un PC      : visuels-centre --image sortie.png
#include "central_extrait.inc"
#include "compat/polices.h"
#include <poll.h>
#include <sys/mman.h>
#include <unistd.h>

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

namespace {
const int LARGEUR = 308, HAUTEUR = 560;  // partage avec visuels_centre.rs

int env(const char* nom, int defaut) { const char* v = getenv(nom); return v ? atoi(v) : defaut; }

// Leur dessin, sur les plaques de verre qu'il a demandees.
void compose(plutovg_surface_t* ecran) {
    PaintTahoe();  // la fonction de BouchaudVisuels
    plutovg_color_t vide = { 0, 0, 0, 0 };
    plutovg_surface_clear(ecran, &vide);
    plutovg_canvas_t* c = plutovg_canvas_create(ecran);
    for (auto& v : g_verres) {
        // Plus dense que chez eux : le flou du bureau est plus leger.
        plutovg_canvas_set_rgba(c, v.teinte.r * 0.55f, v.teinte.g * 0.55f, v.teinte.b * 0.62f, g_sombre ? 0.58f : 0.46f);
        plutovg_canvas_new_path(c);
        plutovg_canvas_round_rect(c, v.r.left, v.r.top, v.r.right - v.r.left, v.r.bottom - v.r.top, v.rayon, v.rayon);
        plutovg_canvas_fill(c);
    }
    plutovg_canvas_set_texture(c, g_toile, PLUTOVG_TEXTURE_TYPE_PLAIN, 1, nullptr);
    plutovg_canvas_new_path(c);
    plutovg_canvas_rect(c, 0, 0, plutovg_surface_get_width(g_toile), plutovg_surface_get_height(g_toile));
    plutovg_canvas_fill(c);
    plutovg_canvas_destroy(c);
}

void envoie(int fd, uint16_t genre, const void* charge, uint32_t n) {
    static uint32_t serie = 1;
    uint8_t d[16 + 64];
    uint32_t magie = 0x55474F42u, s = serie++;
    uint16_t version = 1;
    if (n > 64) n = 64;
    memcpy(d, &magie, 4); memcpy(d + 4, &version, 2); memcpy(d + 6, &genre, 2);
    memcpy(d + 8, &n, 4); memcpy(d + 12, &s, 4);
    memcpy(d + 16, charge, n);
    (void)!write(fd, d, 16 + n);
}
void regle(int fd, const char* cle, int valeur) {
    char t[48];
    int n = snprintf(t, sizeof t, "visuels:%s=%d", cle, valeur);
    envoie(fd, 3, t, n);
}

// Un appui ou un glissement en (x, y). Rend vrai s'il faut redessiner.
bool pointeur(int fd, float x, float y, bool appuye) {
    static bool avant = false;
    static D2D1_RECT_F piste{};
    bool appui = appuye && !avant;
    avant = appuye;
    bool change = g_ccHover.x != x || g_ccHover.y != y;
    g_ccHover = { x, y };
    if (!appuye) {
        if (g_drag >= 0) { g_drag = -1; return true; }
        return change;
    }
    if (appui) {
        for (auto h = g_hits.rbegin(); h != g_hits.rend(); ++h) {
            bool glissiere = h->id == H_VOLUME || h->id == H_BRIGHT;
            float marge = glissiere ? 10.f : 0.f;
            if (x < h->r.left || x > h->r.right || y < h->r.top - marge || y > h->r.bottom + marge) continue;
            if (glissiere) { g_drag = h->id; piste = h->r; }
            else if (h->id == H_DARK) { g_sombre = !g_sombre; regle(fd, "sombre", g_sombre); return true; }
            else if (h->id == H_WIFI || h->id == H_WIFI_BTN || h->id == H_BT || h->id == H_BT_BTN) {
                int k = h->id == H_BT || h->id == H_BT_BTN;
                g_st.radio[k] = !g_st.radio[k];
                if (!k) g_st.ssid = L"";
                regle(fd, k ? "bluetooth" : "wifi", g_st.radio[k]);
                return true;
            }
            else return change;  // les autres commandes ne sont pas encore branchees
            break;
        }
    }
    if (g_drag < 0) return change;
    float v = std::clamp((x - piste.left) / std::max(1.f, piste.right - piste.left), 0.f, 1.f);
    if (g_drag == H_VOLUME) { g_st.volume = v; g_st.mute = false; regle(fd, "volume", (int)std::lround(v * 100)); }
    else { g_st.bright = v; regle(fd, "luminosite", (int)std::lround(v * 100)); }
    return true;
}
}  // namespace

int main(int argc, char** argv) {
    if (!polices::charge()) { fprintf(stderr, "VISUELS_CENTRE polices illisibles\n"); return 1; }
    idioma::SetCode(L"fr");
    // Les SF Symbols d'origine ; absents, les icones Material prennent le relais.
    const char* icones = getenv("VISUELS_ICONES");
    std::string dossier = std::string(icones ? icones : "/usr/share/visuels/icones") + "/simbolos";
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
    g_sombre = env("VISUELS_SOMBRE", 1) != 0;
    g_st.radio[0] = env("VISUELS_WIFI", 0);
    if (env("VISUELS_CONNECTE", 0)) g_st.ssid = L"Connecté";
    g_st.radio[1] = env("VISUELS_BLUETOOTH", 0);
    g_st.volume = env("VISUELS_VOLUME", 50) / 100.f;
    g_st.mute = env("VISUELS_MUET", 0) != 0;
    g_st.bright = env("VISUELS_LUMINOSITE", 100) / 100.f;
    g_open = true;
    g_openAt = anim::Now() - 5000;  // sans animation d'ouverture pour l'instant
    plutovg_surface_t* ecran = plutovg_surface_create(LARGEUR, HAUTEUR);

    if (argc == 3 && !strcmp(argv[1], "--image")) {
        compose(ecran);
        for (auto& v : g_verres)
            printf("VERRE %d %d %d %d %d\n", (int)v.r.left, (int)v.r.top, (int)(v.r.right - v.r.left), (int)(v.r.bottom - v.r.top), (int)v.rayon);
        printf("HAUTEUR %d\n", (int)PanelH());
        return plutovg_surface_write_to_png(ecran, argv[2]) ? 0 : 1;
    }
    int canal = env("BO_GUI_FD", 0), sfd = env("BO_SURFACE_FD", 0);
    int aw = env("BO_SURFACE_WIDTH", 0), ah = env("BO_SURFACE_HEIGHT", 0), pas = env("BO_SURFACE_STRIDE", 0);
    if (!canal || aw < LARGEUR || ah < HAUTEUR || pas < aw * 4) { fprintf(stderr, "VISUELS_CENTRE environnement absent\n"); return 1; }
    void* m = mmap(nullptr, (size_t)pas * ah, PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0);
    if (m == MAP_FAILED) { perror("VISUELS_CENTRE mmap"); return 1; }
    auto presente = [&] {
        compose(ecran);
        const unsigned char* src = plutovg_surface_get_data(ecran);
        for (int y = 0; y < HAUTEUR; y++)
            memcpy((char*)m + (size_t)y * pas, src + y * plutovg_surface_get_stride(ecran), LARGEUR * 4);
        uint32_t t[6] = { 1, 0, 0, 0, LARGEUR, HAUTEUR };
        envoie(canal, 6, t, 24);
    };
    uint32_t bonjour[2] = { 1, (uint32_t)getpid() };
    envoie(canal, 1, bonjour, 8);
    presente();
    fprintf(stderr, "VISUELS_CENTRE_PRET pid=%d\n", (int)getpid());
    std::vector<uint8_t> recu;
    for (;;) {
        pollfd f = { canal, POLLIN, 0 };
        if (poll(&f, 1, -1) <= 0) continue;
        uint8_t tampon[1024];
        ssize_t n = read(canal, tampon, sizeof tampon);
        if (n <= 0) { usleep(20000); continue; }
        recu.insert(recu.end(), tampon, tampon + n);
        bool redessine = false;
        while (recu.size() >= 16) {
            uint16_t genre; uint32_t taille;
            memcpy(&genre, &recu[6], 2); memcpy(&taille, &recu[8], 4);
            if (taille > 65536) { recu.clear(); break; }
            if (recu.size() < 16 + taille) break;
            if (genre == 0x104 && taille >= 16) {
                int32_t x, y; uint32_t boutons;
                memcpy(&x, &recu[20], 4); memcpy(&y, &recu[24], 4); memcpy(&boutons, &recu[28], 4);
                redessine |= pointeur(canal, (float)x, (float)y, (boutons & 1) != 0);
            } else if (genre == 0x106) {
                return 0;
            }
            recu.erase(recu.begin(), recu.begin() + 16 + taille);
        }
        if (redessine) presente();
    }
}
