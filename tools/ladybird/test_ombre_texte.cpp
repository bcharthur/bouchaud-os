// BOUCHAUD_OMBRE_TEXTE_V1 -- l'ombre gardee contre l'ombre dessinee, octet pour octet.
// EXIGE: skia
//
// Des ombres tirees au sort sur un fond quelconque, sous une decoupe quelconque, posees
// deux fois (neuve, puis gardee), directement et a travers un enregistrement, comme le
// fait le Compositor. Et tout ce qui differe d'une ombre en fait une autre.
#include "chrome/OmbreTexte.h"
#include <core/SkBitmap.h>
#include <core/SkColorFilter.h>
#include <core/SkImageFilter.h>
#include <core/SkPath.h>
#include <core/SkPathBuilder.h>
#include <core/SkPicture.h>
#include <core/SkPictureRecorder.h>
#include <core/SkTextBlob.h>
#include <core/SkTypeface.h>
#include <cstdio>
#include <cstring>
#include <effects/SkImageFilters.h>
#include <random>
#include <utils/SkCustomTypeface.h>

static std::mt19937 hasard { 7 };
static int tire(int a, int b) { return a + static_cast<int>(hasard() % static_cast<unsigned>(b - a + 1)); }

static sk_sp<SkTypeface> police_de_formes()
{
    SkCustomTypefaceBuilder b;
    for (SkGlyphID g = 1; g < 6; ++g) {
        SkPathBuilder p;
        p.addOval(SkRect::MakeLTRB(0.05f, -0.1f * g - 0.2f, 0.5f, 0));
        p.addRect(SkRect::MakeLTRB(0.3f, -0.7f, 0.36f + 0.03f * g, 0));
        b.setGlyph(g, 0.6f, p.detach());
    }
    return b.detach();
}

struct Lettre {
    SkGlyphID glyphe;
    float x, y;
};

struct Texte {
    SkFont police;
    std::vector<Lettre> lettres;
    OmbresDeTexte::Forme forme;
};

// Ce que fait `DisplayListPlayerSkia::play_command(PaintTextShadow)`.
static void dessine(SkCanvas& toile, Texte const& t, bool teinte = true)
{
    SkPaint flou;
    flou.setImageFilter(SkImageFilters::Blur(t.forme.sigma, t.forme.sigma, nullptr));
    if (teinte)
        flou.setColorFilter(SkColorFilters::Blend(t.forme.couleur, SkBlendMode::kSrcIn));
    auto const limite = SkRect::Make(t.forme.zone);
    toile.saveLayer(SkCanvas::SaveLayerRec(&limite, &flou, nullptr, 0));
    SkTextBlobBuilder b;
    auto const& suite = b.allocRunPos(t.police, static_cast<int>(t.lettres.size()));
    for (size_t i = 0; i < t.lettres.size(); ++i) {
        suite.glyphs[i] = t.lettres[i].glyphe;
        suite.pos[i * 2] = t.lettres[i].x;
        suite.pos[i * 2 + 1] = t.lettres[i].y;
    }
    toile.drawTextBlob(b.make().get(), t.forme.ou.x(), t.forme.ou.y(), SkPaint { SkColor4f::FromColor(SkColorSetA(t.forme.couleur, 255)) });
    toile.restore();
}

static bool pose(OmbresDeTexte& ombres, SkCanvas& toile, Texte const& t)
{
    return ombres.pose(toile, t.police, std::as_bytes(std::span { t.lettres }), t.forme, [&](SkCanvas& c) { dessine(c, t, false); });
}

static Texte texte(sk_sp<SkTypeface> const& police)
{
    Texte t;
    float const taille = 8 + tire(0, 80) / 4.f;
    t.police = SkFont(police, taille);
    t.police.setSubpixel(tire(0, 1));
    t.police.setEdging(tire(0, 1) ? SkFont::Edging::kAntiAlias : SkFont::Edging::kSubpixelAntiAlias);
    float x = 0;
    for (int i = tire(1, 9); i-- > 0; x += taille * 0.6f)
        t.lettres.push_back({ static_cast<SkGlyphID>(tire(1, 5)), x, taille });
    t.forme.ou = { tire(0, 1200) / 4.f, tire(0, 600) / 4.f };
    auto const h = static_cast<int>(taille) + 2;
    t.forme.zone = SkIRect::MakeXYWH(static_cast<int>(t.forme.ou.x()), static_cast<int>(t.forme.ou.y()), static_cast<int>(x) + 1, h).makeOutset(h / 2 + 16, h / 2 + 16);
    t.forme.echelle = 1;
    t.forme.sigma = tire(0, 12) / 2.f;
    t.forme.couleur = SkColorSetARGB(tire(40, 255), tire(0, 255), tire(0, 255), tire(0, 255));
    return t;
}

template<typename F>
static SkBitmap image(int graine, SkIRect decoupe, SkIPoint pas, bool enregistre, F&& peint)
{
    SkBitmap b;
    b.allocN32Pixels(400, 240);
    SkCanvas c(b);
    c.clear(SkColorSetRGB(graine * 37 % 256, graine * 91 % 256, graine * 53 % 256));
    SkPaint p;
    p.setColor(SkColorSetRGB(graine * 11 % 256, 200, 90));
    c.drawRect(SkRect::MakeXYWH(graine % 200, graine % 90, 150, 70), p);
    c.clipIRect(decoupe);
    auto joue = [&](SkCanvas& toile) {
        toile.translate(pas.x(), pas.y());
        peint(toile);
    };
    if (enregistre) {
        SkPictureRecorder r;
        joue(*r.beginRecording(400, 240));
        r.finishRecordingAsPicture()->playback(&c);
    } else {
        joue(c);
    }
    return b;
}

int main()
{
    auto const police = police_de_formes();
    int faux = 0, pires = 0;
    OmbresDeTexte ombres;
    for (int tour = 0; tour < 3000; ++tour) {
        auto const t = texte(police);
        auto const x = tire(0, 200), y = tire(0, 100);
        auto const decoupe = SkIRect::MakeXYWH(x, y, tire(20, 400 - x), tire(20, 240 - y));
        SkIPoint const pas { tire(-30, 30), tire(-30, 30) };
        auto const directe = image(tour, decoupe, pas, false, [&](SkCanvas& c) { dessine(c, t); });
        for (int fois = 0; fois < 2; ++fois) {
            bool posee = false;
            auto const gardee = image(tour, decoupe, pas, tour & 1, [&](SkCanvas& c) { posee = pose(ombres, c, t); });
            if (!posee) {
                std::printf("tour %d : ombre refusee\n", tour);
                return 1;
            }
            if (std::memcmp(directe.getPixels(), gardee.getPixels(), directe.computeByteSize()) != 0) {
                ++faux;
                auto const *a = static_cast<uint8_t const*>(directe.getPixels()), *b = static_cast<uint8_t const*>(gardee.getPixels());
                for (size_t i = 0; i < directe.computeByteSize(); ++i)
                    pires = std::max(pires, std::abs(a[i] - b[i]));
            }
        }
    }
    std::printf("images=6000 differentes=%d pire_ecart=%d\n", faux, pires);

    // Une seule chose change : ce n'est plus la meme ombre.
    auto const base = texte(police);
    std::vector<Texte> autres(6, base);
    autres[0].forme.couleur ^= 0x00010000;
    autres[1].forme.sigma += 0.5f;
    autres[2].forme.ou.fX += 0.25f;
    autres[3].lettres[0].glyphe = base.lettres[0].glyphe == 1 ? 2 : 1;
    autres[4].police.setSize(base.police.getSize() + 0.5f);
    autres[5].lettres.push_back({ 1, 40, 10 });
    int confondues = 0;
    for (auto const& t : autres) {
        OmbresDeTexte neuves;
        int dessins = 0;
        SkBitmap b;
        b.allocN32Pixels(400, 240);
        SkCanvas c(b);
        for (auto const* quoi : { &base, &t, &base, &t })
            neuves.pose(c, quoi->police, std::as_bytes(std::span { quoi->lettres }), quoi->forme, [&](SkCanvas&) { ++dessins; });
        confondues += dessins != 2;
    }
    // Agrandie, ou a cheval sur les pixels : au dessin direct.
    SkBitmap b;
    b.allocN32Pixels(400, 240);
    SkCanvas c(b);
    c.scale(1.5f, 1.5f);
    bool const agrandie = pose(ombres, c, base);
    c.resetMatrix();
    c.translate(0.5f, 0);
    bool const decalee = pose(ombres, c, base);
    if (faux || confondues || agrandie || decalee) {
        std::printf("OMBRE_TEXTE_ECHEC confondues=%d agrandie=%d decalee=%d\n", confondues, agrandie, decalee);
        return 1;
    }
    std::puts("OMBRE_TEXTE_OK");
    return 0;
}
