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
    cible.write_text(texte.replace(ANCIEN, NOUVEAU, 1), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
