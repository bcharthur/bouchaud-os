// SPDX-License-Identifier: BSD-2-Clause
// Seule cette unite derive de SkNoDrawCanvas, fourni sans RTTI par Skia.
#include "DessinParallele.h"
#include <utils/SkNoDrawCanvas.h>

bool DessinParallele::exige_dessin_direct(SkPicture const& page, int largeur, int hauteur)
{
    struct Inspection final : SkNoDrawCanvas {
        using SkNoDrawCanvas::SkNoDrawCanvas;
        bool direct = false;
        void onDrawRRect(SkRRect const&, SkPaint const&) override { direct = true; }
        void onDrawDRRect(SkRRect const&, SkRRect const&, SkPaint const&) override { direct = true; }
        void onDrawOval(SkRect const&, SkPaint const&) override { direct = true; }
        void onClipRRect(SkRRect const&, SkClipOp, ClipEdgeStyle) override { direct = true; }
        void onClipPath(SkPath const&, SkClipOp, ClipEdgeStyle) override { direct = true; }
        void onDrawPicture(SkPicture const*, SkMatrix const*, SkPaint const*) override { direct = true; }
    };
    Inspection inspection(largeur, hauteur);
    page.playback(&inspection);
    return inspection.direct;
}
