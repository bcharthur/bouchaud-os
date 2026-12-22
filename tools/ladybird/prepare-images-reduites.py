#!/usr/bin/env python3
"""Une image de page n'est mise a l'echelle qu'une fois, pas a chaque trame.

BOUCHAUD_IMAGES_REDUITES_V1

Mesure sur le Trigkey (YouTube, plein ecran, defilement) : 13 a 16 ms de
peinture par trame des que de grandes vignettes sont visibles, donc 50 images/s
sur un ecran a 100 Hz. Un tiers du temps du Compositor est dans `gather_8888`,
`bilinear_*` et `mipmap_linear_finish` : Skia refait la reduction de chaque
vignette a chaque trame, alors qu'un defilement ne fait que la deplacer.

Le lecteur garde l'image reduite, faite avec le MEME filtre, le MEME rognage et
le MEME decalage sous-pixel, et la recopie au pixel pres. Seulement si la
transformation est une echelle et un deplacement, sur un canevas processeur, au
melange normal ; sinon le dessin d'origine. Une image n'est gardee qu'a sa
deuxieme apparition identique (un zoom ou une image animee ne remplit rien), et
le tout tient en 64 Mio, la moins recemment vue partant la premiere.
`LADYBIRD_IMAGES_REDUITES=0` rend le dessin d'origine, pour comparer.

Ancres strictes, fail-closed, idempotent.
"""
import sys
from pathlib import Path

MARQUEUR = "BOUCHAUD_IMAGES_REDUITES_V1"
DOSSIER = "Libraries/LibWeb/Painting/"

EDITIONS = [
    (DOSSIER + "DisplayListPlayerSkia.h", """#include <AK/NonnullRefPtr.h>
#include <AK/RefPtr.h>
#include <LibGfx/Forward.h>
""", """#include <AK/NonnullRefPtr.h>
#include <AK/OwnPtr.h>
#include <AK/RefPtr.h>
#include <LibGfx/Forward.h>
"""),
    (DOSSIER + "DisplayListPlayerSkia.h", """class SkPaint;

namespace""", """class SkImage;
class SkPaint;

namespace"""),
    (DOSSIER + "DisplayListPlayerSkia.h", """    MesureFlou m_mesure_flou;
""", """    MesureFlou m_mesure_flou;
    // BOUCHAUD_IMAGES_REDUITES_V1
    struct ImagesReduites;
    OwnPtr<ImagesReduites> m_images_reduites;
    bool dessine_image_reduite(SkImage const&, DrawScaledDecodedImageFrame const&);
"""),
    (DOSSIER + "DisplayListPlayerSkia.cpp", """namespace Web::Painting {

DisplayListPlayerSkia::DisplayListPlayerSkia()
""", """namespace Web::Painting {

// BOUCHAUD_IMAGES_REDUITES_V1 : voir tools/ladybird/prepare-images-reduites.py
struct DisplayListPlayerSkia::ImagesReduites {
    struct Entree {
        u32 image { 0 };
        SkRect source {};
        SkRect place {}; // coin haut gauche dans [0, 1[, taille a l'ecran
        Gfx::ScalingMode filtre {};
        sk_sp<SkImage> reduite;
        size_t octets { 0 };
        u64 vue { 0 };
    };
    Vector<Entree> entrees;
    size_t octets { 0 };
    u64 horloge { 0 };

    static constexpr size_t octets_max = 64 * MiB;
    static constexpr size_t entrees_max = 512;

    void fait_de_la_place()
    {
        while (octets > octets_max || entrees.size() > entrees_max) {
            size_t ancienne = 0;
            for (size_t i = 1; i < entrees.size(); ++i) {
                if (entrees[i].vue < entrees[ancienne].vue)
                    ancienne = i;
            }
            octets -= entrees[ancienne].octets;
            entrees.remove(ancienne);
        }
    }
};

bool DisplayListPlayerSkia::dessine_image_reduite(SkImage const& image, DrawScaledDecodedImageFrame const& command)
{
    static bool const permis = [] {
        auto const* valeur = getenv("LADYBIRD_IMAGES_REDUITES");
        return !valeur || *valeur != '0';
    }();
    auto& canvas = surface().canvas();
    auto matrice = canvas.getTotalMatrix();
    if (!permis || canvas.recordingContext() || image.isTextureBacked() || !matrice.isScaleTranslate()
        || matrice.getScaleX() <= 0 || matrice.getScaleY() <= 0)
        return false;
    if (command.scaling_mode != Gfx::ScalingMode::Bilinear && command.scaling_mode != Gfx::ScalingMode::BilinearMipmap)
        return false;

    auto dst_rect = to_skia_rect(command.dst_rect);
    auto ecran = matrice.mapRect(dst_rect);
    if (!ecran.isFinite() || ecran.width() < 1 || ecran.height() < 1 || ecran.width() * ecran.height() > 2048 * 2048
        || AK::abs(ecran.x()) > 1'000'000 || AK::abs(ecran.y()) > 1'000'000)
        return false;
    auto source = command.src_rect.has_value() ? to_skia_rect(command.src_rect.value()) : SkRect::Make(image.bounds());
    auto gauche = floorf(ecran.x());
    auto haut = floorf(ecran.y());
    auto place = ecran.makeOffset(-gauche, -haut);
    // Deja a la taille de l'ecran et sur ses pixels : rien a gagner.
    if (place.x() == 0 && place.y() == 0 && place.width() == source.width() && place.height() == source.height())
        return false;

    if (!m_images_reduites)
        m_images_reduites = make<ImagesReduites>();
    auto& cache = *m_images_reduites;
    auto proche = [](float a, float b) { return AK::abs(a - b) < 1.0f / 1024; };
    ImagesReduites::Entree* entree = nullptr;
    for (auto& e : cache.entrees) {
        if (e.image == image.uniqueID() && e.filtre == command.scaling_mode && e.source == source
            && proche(e.place.x(), place.x()) && proche(e.place.y(), place.y())
            && proche(e.place.width(), place.width()) && proche(e.place.height(), place.height())) {
            entree = &e;
            break;
        }
    }
    if (!entree) {
        cache.entrees.append({ .image = image.uniqueID(), .source = source, .place = place, .filtre = command.scaling_mode, .reduite = nullptr, .octets = 0, .vue = ++cache.horloge });
        cache.fait_de_la_place();
        return false;
    }
    entree->vue = ++cache.horloge;
    if (!entree->reduite) {
        auto const& infos = canvas.imageInfo();
        auto largeur = static_cast<int>(ceilf(place.right()));
        auto hauteur = static_cast<int>(ceilf(place.bottom()));
        auto pleine = image.isOpaque() && place == SkRect::MakeIWH(largeur, hauteur);
        auto brouillon = SkSurfaces::Raster(SkImageInfo::Make(largeur, hauteur, infos.colorType(), pleine ? kOpaque_SkAlphaType : kPremul_SkAlphaType, infos.refColorSpace()));
        if (!brouillon)
            return false;
        auto& toile = *brouillon->getCanvas();
        toile.clear(SK_ColorTRANSPARENT);
        matrice.postTranslate(-gauche, -haut);
        toile.setMatrix(matrice);
        toile.clipRect(dst_rect, true);
        SkPaint paint;
        paint.setAntiAlias(true);
        if (command.src_rect.has_value())
            toile.drawImageRect(&image, source, dst_rect, to_skia_sampling_options(command.scaling_mode), &paint, SkCanvas::kStrict_SrcRectConstraint);
        else
            toile.drawImageRect(&image, dst_rect, to_skia_sampling_options(command.scaling_mode), &paint);
        entree->reduite = brouillon->makeImageSnapshot();
        entree->octets = static_cast<size_t>(largeur) * static_cast<size_t>(hauteur) * 4;
        cache.octets += entree->octets;
    }
    auto reduite = entree->reduite;
    cache.fait_de_la_place();
    canvas.save();
    canvas.resetMatrix();
    canvas.drawImage(reduite.get(), gauche, haut, SkSamplingOptions());
    canvas.restore();
    return true;
}

DisplayListPlayerSkia::DisplayListPlayerSkia()
"""),
    (DOSSIER + "DisplayListPlayerSkia.cpp", """    auto image = resource_storage().skia_image_for_image_frame(command.frame_id, m_skia_backend_context);
    if (!image)
        return;

    auto dst_rect = to_skia_rect(command.dst_rect);
    auto& canvas = surface().canvas();
""", """    auto image = resource_storage().skia_image_for_image_frame(command.frame_id, m_skia_backend_context);
    if (!image)
        return;

    // BOUCHAUD_IMAGES_REDUITES_V1
    if (!command.isolated_backdrop_color.has_value()
        && command.compositing_and_blending_operator == Gfx::CompositingAndBlendingOperator::Normal
        && dessine_image_reduite(*image, command))
        return;

    auto dst_rect = to_skia_rect(command.dst_rect);
    auto& canvas = surface().canvas();
"""),
]


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: prepare-images-reduites.py <arbre-ladybird>", file=sys.stderr)
        return 2
    racine = Path(sys.argv[1]).resolve()
    textes = {c: (racine / c).read_text(encoding="utf-8") for c in dict.fromkeys(e[0] for e in EDITIONS)}
    if all(MARQUEUR in t for t in textes.values()):
        print("IMAGES_REDUITES deja appliquees")
        return 0
    for chemin, ancien, nouveau in EDITIONS:
        if textes[chemin].count(ancien) != 1:
            print(f"IMAGES_REDUITES ancre introuvable ou multiple : {chemin}", file=sys.stderr)
            return 1
        textes[chemin] = textes[chemin].replace(ancien, nouveau)
    for chemin, texte in textes.items():
        (racine / chemin).write_text(texte, encoding="utf-8")
    print("IMAGES_REDUITES appliquees")
    return 0


if __name__ == "__main__":
    sys.exit(main())
