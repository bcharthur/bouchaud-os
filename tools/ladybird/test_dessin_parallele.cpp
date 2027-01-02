// BOUCHAUD_FLUIDITE_V1 -- dessin par bandes contre dessin d'un seul fil.
// EXIGE: skia
//
// Page simulee de 1918x830 : fonds, images agrandies, calques transparents,
// ombres floues, coins ronds. 200 images de contenu different, avec des degats
// partiels.
//
// Skia arrondit selon la decoupe : UN SEUL fil qui redessine la page en deux
// moities ne rend deja pas les memes pixels qu'en une fois. Ce temoin est mesure
// ici, et le dessin par bandes doit faire mieux que lui, avec en absolu : moins
// d'un pixel sur 100 000 au-dela de 2 niveaux, aucun au-dela de 16.
#include "chrome/DessinParallele.h"
#include <chrono>
#include <core/SkBBHFactory.h>
#include <core/SkBitmap.h>
#include <core/SkBlurTypes.h>
#include <core/SkImage.h>
#include <core/SkMaskFilter.h>
#include <core/SkPaint.h>
#include <core/SkPictureRecorder.h>
#include <core/SkRRect.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <effects/SkImageFilters.h>

static sk_sp<SkImage> image(int l, int h)
{
    SkBitmap b;
    b.allocN32Pixels(l, h);
    for (int y = 0; y < h; ++y)
        for (int x = 0; x < l; ++x)
            *b.getAddr32(x, y) = 0xff000000u | (x * 7 ^ y * 13) % 256 << 16 | (x + y) % 256 << 8 | (x * y) % 256;
    b.setImmutable();
    return b.asImage();
}

static void page(SkCanvas& c, SkImage const& video, int graine)
{
    std::srand(graine);
    auto h = [](int n) { return std::rand() % n; };
    SkPaint p;
    p.setColor(SK_ColorWHITE);
    c.drawPaint(p);
    c.drawImageRect(&video, SkRect::MakeXYWH(17.5f, 60 - h(300), 1269, 714), SkSamplingOptions { SkFilterMode::kLinear }, nullptr);
    for (int i = 0; i < 60; ++i) {
        auto r = SkRect::MakeXYWH(h(1900), h(800), 20 + h(400), 10 + h(120));
        SkPaint q;
        q.setAntiAlias(true);
        q.setColor(SkColorSetARGB(60 + h(196), h(256), h(256), h(256)));
        switch (i % 6) {
        case 0:
            c.drawRRect(SkRRect::MakeRectXY(r, 12.3f, 12.3f), q);
            break;
        case 1:
            q.setMaskFilter(SkMaskFilter::MakeBlur(kNormal_SkBlurStyle, 1 + h(12)));
            c.drawRRect(SkRRect::MakeRectXY(r, 8, 8), q);
            break;
        case 2: {
            SkPaint calque;
            calque.setAlphaf(0.6f);
            c.saveLayer(&r, &calque);
            c.drawRect(r.makeInset(3.5f, 2.5f), q);
            c.drawImageRect(&video, r.makeInset(9, 9), SkSamplingOptions { SkFilterMode::kLinear }, nullptr);
            c.restore();
            break;
        }
        case 3: {
            SkPaint ombre;
            ombre.setImageFilter(SkImageFilters::Blur(2, 2, nullptr));
            c.saveLayer(&r, &ombre);
            c.drawOval(r.makeInset(6, 6), q);
            c.restore();
            break;
        }
        case 4:
            c.save();
            c.clipRRect(SkRRect::MakeRectXY(r, 9, 9), true);
            c.drawImageRect(&video, r, SkSamplingOptions { SkFilterMode::kLinear }, nullptr);
            c.restore();
            break;
        default:
            c.drawRect(r, q);
        }
    }
}

// Conserver la comparaison brute, y compris pour les scenes refusees.
struct OracleBandes {
    static bool brut(DessinParallele& moteur, SkSurface& cible, SkPicture const& page, SkIRect zone)
    {
        return moteur.bandes(cible, page, zone, SK_ColorTRANSPARENT);
    }
};

int main()
{
    auto video = image(1280, 720);
    SkSurfaceProps props;
    auto info = SkImageInfo::MakeN32Premul(1918, 830);
    auto seul = SkSurfaces::Raster(info, &props), bandes = SkSurfaces::Raster(info, &props);
    DessinParallele moteur;
    double t_seul = 0, t_bandes = 0, t_note = 0;
    int refus = 0;
    long pixels = 0;
    struct Ecart {
        long faux = 0, visibles = 0;
        int pire = 0;
        void compare(SkSurface& x, SkSurface& y)
        {
            SkPixmap a, b;
            x.peekPixels(&a), y.peekPixels(&b);
            for (int j = 0; j < a.height(); ++j)
                for (int i = 0; i < a.width(); ++i) {
                    auto p = *a.addr32(i, j), q = *b.addr32(i, j);
                    if (p == q)
                        continue;
                    int e = 0;
                    for (int d : { 0, 8, 16, 24 })
                        e = std::max(e, std::abs(int(p >> d & 255) - int(q >> d & 255)));
                    ++faux, visibles += e > 2, pire = std::max(pire, e);
                }
        }
    } bande, temoin, enregistrement, decoupe, concurrence;
    // Un canevas de taille reelle, sans le tampon ni les fils du moteur.
    auto entier = SkSurfaces::Raster(info, &props);
    auto serie = SkSurfaces::Raster(info, &props);
    auto reference = SkSurfaces::Raster(info, &props);
    auto sortie = SkSurfaces::Raster(info, &props);
    Ecart finalise;
    int directs = 0;
    int premiere = -1;
    auto moities = SkSurfaces::Raster(info, &props);
    for (int n = 0; n < 200; ++n) {
        auto zone = n % 4 ? SkIRect::MakeWH(1918, 830) : SkIRect::MakeXYWH(17 + n, 40 + n, 1200, 500);
        auto t0 = std::chrono::steady_clock::now();
        auto* c = seul->getCanvas();
        c->save();
        c->clipIRect(zone);
        c->clear(SK_ColorTRANSPARENT);
        page(*c, *video, n);
        c->restore();
        auto t1 = std::chrono::steady_clock::now();
        SkPictureRecorder note;
        SkRTreeFactory arbre;
        page(*note.beginRecording(SkRect::Make(zone), &arbre), *video, n);
        auto image = note.finishRecordingAsPicture();
        auto t2 = std::chrono::steady_clock::now();
        refus += !OracleBandes::brut(moteur, *bandes, *image, zone);
        auto t3 = std::chrono::steady_clock::now();
        auto ms = [](auto d) { return std::chrono::duration<double, std::milli>(d).count(); };
        t_seul += ms(t1 - t0), t_note += ms(t2 - t1), t_bandes += ms(t3 - t2);
        bande.compare(*seul, *bandes);
        if (!moteur.dessine(*sortie, *image, zone, SK_ColorTRANSPARENT)) {
            ++directs;
            auto* direct = sortie->getCanvas();
            direct->save();
            direct->clipIRect(zone);
            direct->clear(SK_ColorTRANSPARENT);
            page(*direct, *video, n);
            direct->restore();
        }
        finalise.compare(*seul, *sortie);
        // Separer l'enregistrement, le changement de decoupe et les fils.
        auto rejoue = [&](SkSurface& destination, SkIRect clip) {
            auto* toile = destination.getCanvas();
            toile->save();
            toile->clipIRect(clip);
            toile->clear(SK_ColorTRANSPARENT);
            image->playback(toile);
            toile->restore();
        };
        rejoue(*entier, zone);
        enregistrement.compare(*seul, *entier);
        int nombre = std::clamp(static_cast<int>(sysconf(_SC_NPROCESSORS_ONLN)) / 2, 1, DessinParallele::FILS_MAX + 1);
        for (int i = 0; i < nombre; ++i) {
            int haut = zone.top() + zone.height() * i / nombre;
            int bas = zone.top() + zone.height() * (i + 1) / nombre;
            rejoue(*serie, SkIRect::MakeLTRB(zone.left(), std::max(zone.top(), haut - DessinParallele::MARGE),
                               zone.right(), std::min(zone.bottom(), bas + DessinParallele::MARGE)));
            SkPixmap source, cible;
            if (!serie->peekPixels(&source) || !reference->peekPixels(&cible))
                return 1;
            for (int y = haut; y < bas; ++y)
                std::copy_n(source.addr32(zone.left(), y), zone.width(), cible.writable_addr32(zone.left(), y));
        }
        decoupe.compare(*entier, *reference);
        concurrence.compare(*reference, *bandes);
        if (premiere < 0 && bande.faux)
            premiere = n;
        pixels += 1918 * 830;
        for (int m = 0; m < 2; ++m) {
            auto* d = moities->getCanvas();
            d->save();
            d->clipIRect(SkIRect::MakeLTRB(zone.left(), m ? (zone.top() + zone.bottom()) / 2 : zone.top(), zone.right(), m ? zone.bottom() : (zone.top() + zone.bottom()) / 2));
            d->clear(SK_ColorTRANSPARENT);
            page(*d, *video, n);
            d->restore();
        }
        temoin.compare(*seul, *moities);
    }
    // Une video sans contour arrondi doit encore emprunter les bandes.
    for (int n = 0; n < 24; ++n) {
        auto zone = SkIRect::MakeWH(1918, 830);
        auto film = [&](SkCanvas& c) {
            c.drawImageRect(video.get(), SkRect::MakeXYWH(17.5f, 60 - n * 9, 1269, 714),
                SkSamplingOptions { SkFilterMode::kLinear }, nullptr);
        };
        seul->getCanvas()->clear(SK_ColorTRANSPARENT);
        film(*seul->getCanvas());
        SkPictureRecorder capture;
        film(*capture.beginRecording(SkRect::Make(zone)));
        auto image = capture.finishRecordingAsPicture();
        refus += !moteur.dessine(*sortie, *image, zone, SK_ColorTRANSPARENT);
        finalise.compare(*seul, *sortie);
    }
    std::printf("SORTIE directs=%d video=24 pixels_differents=%ld\n", directs, finalise.faux);
    // Reveils : 200 000 trames minuscules, la moindre perte bloque le banc.
    SkPictureRecorder note;
    note.beginRecording(SkRect::MakeWH(64, 32))->clear(SK_ColorRED);
    auto petite = note.finishRecordingAsPicture();
    for (int n = 0; n < 200000; ++n)
        refus += !moteur.dessine(*bandes, *petite, SkIRect::MakeWH(64, 32), SK_ColorBLUE);
    std::printf("ORACLE premiere_graine=%d enregistrement=%ld decoupe=%ld concurrence=%ld\n",
        premiere, enregistrement.faux, decoupe.faux, concurrence.faux);
    bool ok = finalise.faux == 0 && concurrence.faux == 0 && !refus && bande.pire <= 16 && bande.visibles * 100000 < pixels && bande.visibles <= temoin.visibles && bande.pire <= temoin.pire;
    std::printf("%s images=200 refus=%d un_fil_ms=%.2f note_ms=%.2f bandes_ms=%.2f\n", ok ? "OK" : "ECHEC", refus, t_seul / 200, t_note / 200, t_bandes / 200);
    std::printf("   bandes : differents=%ld visibles=%ld pire=%d / temoin un fil, deux moities : differents=%ld visibles=%ld pire=%d (sur %ld)\n",
        bande.faux, bande.visibles, bande.pire, temoin.faux, temoin.visibles, temoin.pire, pixels);
    return !ok;
}
