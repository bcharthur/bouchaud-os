#!/usr/bin/env python3
"""Une image de video a l'echelle quasi 1:1 se copie, elle ne se filtre pas.

BOUCHAUD_VIDEO_RAPIDE_V1

Mesure sur le Trigkey (YouTube 720p60, VP9, fenetre agrandie) : le flux est a
60 images/s, le navigateur en presente 30. Le Compositor tient un coeur a 70 %
pour 30 images, soit ~23 ms par image : plus que les 16,7 ms d'une periode a
60 Hz, donc le rythme retombe sur une image sur deux. Le profil montre 60 % du
temps dans l'echantillonnage de l'image (`bilerp_clamp_8888`, `gather_8888`
flottant) : un filtre bilineaire a quatre lectures par pixel, pour une video
dessinee a 99 % de sa taille.

Correction, locale a `DrawVideoFrame` : si l'echelle est dans 5 % de l'unite
sur les deux axes, echantillonnage au plus proche voisin (une lecture) et sans
anticrenelage de bord (le rectangle est aligne sur les pixels). Hors de cette
plage -- reduction nette, agrandissement -- le filtre reste celui de la page.

BOUCHAUD_ECHELLE_VIDEO_V1 (2026-12-23) : en plein ecran, l'agrandissement par ce
filtre coutait 33 ms par image sur trois coeurs. `chrome/EchelleVideo.h` le fait
une fois par image, en une milliseconde environ, puis l'image se recopie au pixel
pres. Une image deja mise a l'echelle ressert (commandes du lecteur par-dessus).
Meme a taille egale : l'image sort opaque et dans l'ordre des couleurs de l'ecran,
donc sans melange. Hors echelle et deplacement purs, ou reduction de plus de
moitie : Skia.

Ancre stricte, fail-closed, idempotent.
"""
import sys
from pathlib import Path

MARQUEUR = "BOUCHAUD_VIDEO_RAPIDE_V1"

ANCIEN = """    auto dst_rect = to_skia_rect(command.dst_rect);
    SkRect src_rect = SkRect::MakeIWH(image->width(), image->height());
    auto& canvas = surface().canvas();
    SkPaint paint;
    paint.setAntiAlias(true);
    canvas.drawImageRect(image.get(), src_rect, dst_rect, to_skia_sampling_options(command.scaling_mode), &paint, SkCanvas::kStrict_SrcRectConstraint);
}

void DisplayListPlayerSkia::play_command(DrawScaledDecodedImageFrame const& command)"""

FONCTION_AVANT = "void DisplayListPlayerSkia::play_command(DrawVideoFrame const& command)\n{\n"
FONCTION = """// BOUCHAUD_ECHELLE_VIDEO_V1 : voir tools/ladybird/prepare-video-rapide.py
static bool dessine_video_a_l_echelle(SkCanvas& canvas, SkImage const& image, SkRect const& dst_rect)
{
    struct Etat {
        EchelleVideo moteur;
        sk_sp<SkData> tampons[3];
        sk_sp<SkImage> derniere;
        Vector<sk_sp<SkImage>> morceaux;
        Vector<SkIPoint> coins;
        u32 source { 0 };
        SkColorType couleurs { kUnknown_SkColorType };
    };
    // Jamais detruit : vit autant que le fil de peinture.
    static thread_local Etat* etat = nullptr;

    auto matrice = canvas.getTotalMatrix();
    SkPixmap pixels;
    if (canvas.recordingContext() || !matrice.isScaleTranslate() || matrice.getScaleX() <= 0 || matrice.getScaleY() <= 0 || !image.peekPixels(&pixels))
        return false;
    auto ecran = matrice.mapRect(dst_rect);
    if (!ecran.isFinite() || AK::abs(ecran.x()) > 100'000 || AK::abs(ecran.y()) > 100'000 || ecran.width() > 4096 || ecran.height() > 4096)
        return false;
    auto place = ecran.round();
    auto quatre_octets = [](SkColorType type) { return type == kRGBA_8888_SkColorType || type == kBGRA_8888_SkColorType; };
    // Une page enregistree n'a pas de couleurs a elle : prendre celles de l'ecran.
    auto couleurs = quatre_octets(canvas.imageInfo().colorType()) ? canvas.imageInfo().colorType() : kN32_SkColorType;
    if (place.width() < 1 || place.height() < 1 || !quatre_octets(pixels.colorType()))
        return false;

    if (!etat)
        etat = new Etat;
    if (!etat->derniere || etat->source != image.uniqueID() || etat->couleurs != couleurs
        || etat->derniere->width() != place.width() || etat->derniere->height() != place.height()) {
        etat->derniere = nullptr;
        etat->morceaux.clear_with_capacity();
        etat->coins.clear_with_capacity();
        // `YUVData::to_bitmap` rend un bitmap dit transparent, dont l'alpha vaut
        // toujours 255 : le dire opaque evite un melange pixel par pixel.
        auto infos = pixels.info().makeWH(place.width(), place.height()).makeColorType(couleurs).makeAlphaType(kOpaque_SkAlphaType);
        // Un tampon que plus aucune page enregistree ne lit ressert.
        sk_sp<SkData>* libre = nullptr;
        for (auto& tampon : etat->tampons) {
            if (!tampon || tampon->unique()) {
                libre = &tampon;
                break;
            }
        }
        if (!libre)
            return false;
        if (!*libre || (*libre)->size() != infos.computeMinByteSize())
            *libre = SkData::MakeUninitialized(infos.computeMinByteSize());
        if (!etat->moteur.dessine(pixels.addr(), pixels.rowBytes(), pixels.width(), pixels.height(),
                (*libre)->writable_data(), infos.minRowBytes(), place.width(), place.height(), couleurs != pixels.colorType()))
            return false;
        etat->derniere = SkImages::RasterFromData(infos, *libre, infos.minRowBytes());
        etat->source = image.uniqueID();
        etat->couleurs = couleurs;
        if (!etat->derniere)
            return false;
        // Des coins arrondis, ou un bord entre deux points, privent toute l'image de la
        // copie directe de Skia. Les bords, a part, sont seuls a la perdre : 0,24 ms
        // au lieu de 1,6 pour 732 sur 412. Et chaque coeur dessine sa bande : une image
        // qui en sort perd aussi la copie directe. Le milieu va donc par lames, et seules
        // celles a cheval sur deux bandes la perdent : 1,0 ms au lieu de 6,3 pour 1342
        // sur 755 et huit bandes.
        auto const l = place.width();
        auto const h = place.height();
        auto const haut = AK::min(16, h / 3);
        auto const cote = AK::min(2, l / 3);
        auto pose = [&](SkIRect const& zone) {
            if (zone.isEmpty())
                return;
            auto const* debut = static_cast<u8 const*>((*libre)->data()) + infos.minRowBytes() * zone.y() + 4 * static_cast<size_t>(zone.x());
            SkPixmap morceau(infos.makeWH(zone.width(), zone.height()), debut, infos.minRowBytes());
            etat->coins.append(zone.topLeft());
            etat->morceaux.append(SkImages::RasterFromPixmap(morceau, [](void const*, void* tenu) { delete static_cast<sk_sp<SkData>*>(tenu); }, new sk_sp<SkData>(*libre)));
        };
        pose(SkIRect::MakeXYWH(0, 0, l, haut));
        pose(SkIRect::MakeXYWH(0, h - haut, l, haut));
        pose(SkIRect::MakeXYWH(0, haut, cote, h - 2 * haut));
        pose(SkIRect::MakeXYWH(l - cote, haut, cote, h - 2 * haut));
        for (int y = haut; y < h - haut; y += 16)
            pose(SkIRect::MakeXYWH(cote, y, l - 2 * cote, AK::min(16, h - haut - y)));
    }
    canvas.save();
    canvas.resetMatrix();
    for (size_t i = 0; i < etat->morceaux.size(); ++i) {
        if (etat->morceaux[i])
            canvas.drawImage(etat->morceaux[i].get(), place.x() + etat->coins[i].x(), place.y() + etat->coins[i].y(), SkSamplingOptions(SkFilterMode::kNearest));
    }
    canvas.restore();
    return true;
}

"""

NOUVEAU = """    auto dst_rect = to_skia_rect(command.dst_rect);
    SkRect src_rect = SkRect::MakeIWH(image->width(), image->height());
    auto& canvas = surface().canvas();
    SkPaint paint;
    paint.setAntiAlias(true);
    // BOUCHAUD_VIDEO_RAPIDE_V1
    auto sampling = to_skia_sampling_options(command.scaling_mode);
    auto const echelle_x = dst_rect.width() / src_rect.width();
    auto const echelle_y = dst_rect.height() / src_rect.height();
    if (echelle_x > 0.95f && echelle_x < 1.05f && echelle_y > 0.95f && echelle_y < 1.05f) {
        sampling = SkSamplingOptions(SkFilterMode::kNearest);
        paint.setAntiAlias(false);
    }
    if (dessine_video_a_l_echelle(canvas, *image, dst_rect))
        return;
    canvas.drawImageRect(image.get(), src_rect, dst_rect, sampling, &paint, SkCanvas::kStrict_SrcRectConstraint);
}

void DisplayListPlayerSkia::play_command(DrawScaledDecodedImageFrame const& command)"""


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: prepare-video-rapide.py <arbre-ladybird>", file=sys.stderr)
        return 2
    cible = Path(sys.argv[1]).resolve() / "Libraries/LibWeb/Painting/DisplayListPlayerSkia.cpp"
    texte = cible.read_text(encoding="utf-8")
    if MARQUEUR in texte:
        return 0
    if texte.count(ANCIEN) != 1:
        raise SystemExit(f"video rapide : ancre introuvable ou ambigue dans {cible}")
    inclusion = "#include <LibWeb/Painting/DisplayListPlayerSkia.h>\n"
    for ancre in (FONCTION_AVANT, inclusion):
        if texte.count(ancre) != 1:
            raise SystemExit(f"video rapide : ancre introuvable ou ambigue dans {cible} : {ancre.strip()[:80]!r}")
    texte = texte.replace(ANCIEN, NOUVEAU, 1).replace(FONCTION_AVANT, FONCTION + FONCTION_AVANT, 1)
    texte = texte.replace(inclusion, inclusion + "#include <LibWeb/Painting/EchelleVideo.h>\n", 1)
    if "#include <core/SkData.h>" not in texte:
        texte = texte.replace("#include <core/SkCanvas.h>\n", "#include <core/SkCanvas.h>\n#include <core/SkData.h>\n", 1)
    (cible.parent / "EchelleVideo.h").write_text((Path(__file__).parent / "chrome/EchelleVideo.h").read_text(encoding="utf-8"), encoding="utf-8")
    cible.write_text(texte, encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
