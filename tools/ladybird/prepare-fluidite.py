#!/usr/bin/env python3
"""BOUCHAUD_FLUIDITE_V1 -- une video ne repeint que la video, un flou coute peu.

Releve sur le Trigkey le 2026-12-22, YouTube, fenetre agrandie, ecran a 100 Hz :
30 images/s presentees, chacune repeignant 1918x830, 16 ms de Compositor par
image dont la moitie dans `GaussianPass::blurSegment` (le `backdrop-filter` de la
barre YouTube, refait a chaque image de la video).

1. Cadence : la frequence de l'ecran part au Compositor des la creation de la
   page (en amont, seule une reconnexion ou le frontend Qt l'envoyait).
2. Degat : une nouvelle image de video repeint le rectangle de la video, et non
   la page. Si un flou d'arriere-plan lit ces pixels, toute la zone qu'il lit est
   repeinte aussi : le resultat reste celui d'un repeint complet.
3. Flou : a partir d'un ecart-type de 8, calcul en taille reduite puis
   agrandissement (`to_skia_image_filter`).
4. Console : `[LB:CADENCE]` (Compositor) et `[LB:PAGE]` (WebContent), une ligne
   par seconde d'activite : images, cause, surface repeinte, cout moyen et pire.

Ancres strictes, fail-closed, idempotent.

    prepare-fluidite.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-fluidite.py <ladybird-worktree>")

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_FLUIDITE_V1"

MODIFICATIONS = {
    "Libraries/LibWebView/ViewImplementation.cpp": [
        ("    Application::the().update_compositor_viewport(compositor_context_id, viewport_size().to_type<int>());\n"
         "    client().async_set_document_cookie_version_buffer(",
         "    Application::the().update_compositor_viewport(compositor_context_id, viewport_size().to_type<int>());\n"
         "    // " + MARQUE + "\n"
         "    Application::the().update_compositor_display_metadata(compositor_context_id, m_display_id, m_maximum_frames_per_second);\n"
         "    client().async_set_document_cookie_version_buffer("),
    ],
    "Libraries/LibGfx/SkiaUtils.cpp": [
        ("            return SkImageFilters::Blur(op.radius_x, op.radius_y, input);\n",
         "            // " + MARQUE + " : un flou large n'a plus de detail fin a perdre. En taille\n"
         "            // reduite, son cout baisse du carre de l'echelle.\n"
         "            auto const ecart_type = min(op.radius_x, op.radius_y);\n"
         "            auto const echelle = ecart_type >= 32 ? 8.f : ecart_type >= 16 ? 4.f : ecart_type >= 8 ? 2.f : 1.f;\n"
         "            if (echelle > 1.f) {\n"
         "                SkSamplingOptions const reduit { SkFilterMode::kLinear, SkMipmapMode::kNearest };\n"
         "                auto petit = SkImageFilters::MatrixTransform(SkMatrix::Scale(1 / echelle, 1 / echelle), reduit, input);\n"
         "                auto flou = SkImageFilters::Blur(op.radius_x / echelle, op.radius_y / echelle, move(petit));\n"
         "                return SkImageFilters::MatrixTransform(SkMatrix::Scale(echelle, echelle), SkSamplingOptions { SkFilterMode::kLinear }, move(flou));\n"
         "            }\n"
         "            return SkImageFilters::Blur(op.radius_x, op.radius_y, input);\n"),
        ("#include <core/SkImageFilter.h>\n", "#include <core/SkImageFilter.h>\n#include <core/SkMatrix.h>\n#include <core/SkSamplingOptions.h>\n"),
    ],
    "Libraries/LibWeb/Painting/DisplayListPlayerSkia.h": [
        ("    void flush(Gfx::PaintingSurface&) override;\n",
         "    // " + MARQUE + " : flous d'arriere-plan joues depuis la creation du lecteur.\n"
         "    struct MesureFlou {\n"
         "        u64 nombre { 0 };\n"
         "        i64 duree_us { 0 };\n"
         "    };\n"
         "    MesureFlou const& mesure_flou() const { return m_mesure_flou; }\n\n"
         "    void flush(Gfx::PaintingSurface&) override;\n"),
        ("    CompositedContextResolver const* m_composited_context_resolver { nullptr };\n",
         "    CompositedContextResolver const* m_composited_context_resolver { nullptr };\n"
         "    MesureFlou m_mesure_flou;\n"),
    ],
    "Libraries/LibWeb/Painting/DisplayListPlayerSkia.cpp": [
        ("        canvas.saveLayer(SkCanvas::SaveLayerRec(nullptr, nullptr, image_filter.get(), 0));\n        canvas.restore();\n",
         "        auto const debut = MonotonicTime::now(); // " + MARQUE + "\n"
         "        canvas.saveLayer(SkCanvas::SaveLayerRec(nullptr, nullptr, image_filter.get(), 0));\n        canvas.restore();\n"
         "        ++m_mesure_flou.nombre;\n"
         "        m_mesure_flou.duree_us += (MonotonicTime::now() - debut).to_microseconds();\n"),
        ("#include <core/SkBlurTypes.h>\n", "#include <AK/Time.h>\n#include <core/SkBlurTypes.h>\n"),
    ],
    "Services/Compositor/ContextState.h": [
        ("    Optional<Gfx::IntRect> video_present_rect() const;\n",
         "    Optional<Gfx::IntRect> video_present_rect() const;\n"
         "    // " + MARQUE + " : ce qu'une nouvelle image de cette video change a l'ecran.\n"
         "    Gfx::IntRect video_damage_rect(Media::VideoSinkHandle, Gfx::IntRect viewport_rect) const;\n"),
    ],
    "Services/Compositor/ContextState.cpp": [
        ("Optional<ContextState::PreparedFrame> ContextState::prepare_frame(",
         """// BOUCHAUD_FLUIDITE_V1
//
// La page entiere des qu'un doute existe : video introuvable dans la liste de
// premier niveau, transformation non finie, ou filtre applique a la video.
Gfx::IntRect ContextState::video_damage_rect(Media::VideoSinkHandle handle, Gfx::IntRect viewport_rect) const
{
    using namespace Web::Painting;
    Gfx::IntRect const page { {}, viewport_rect.size() };
    if (!m_display_list || !presents_to_client())
        return page;

    auto const& arbre = visual_context_tree_for_compositing();
    auto vers_ecran = [&](DisplayListCommandHeader const& entete) -> Optional<Gfx::IntRect> {
        auto rect = arbre.transform_rect_to_viewport(entete.context_index, entete.bounding_rect.to_type<float>(), m_scroll_state_snapshot);
        if (!isfinite(rect.x()) || !isfinite(rect.y()) || !isfinite(rect.width()) || !isfinite(rect.height()))
            return {};
        rect.intersect(page.to_type<float>().inflated(4096, 4096));
        return Gfx::enclosing_int_rect(rect).inflated(2, 2);
    };
    auto est_filtree = [&](VisualContextIndex index) {
        for (;; index = arbre.node_at(index).parent_index) {
            auto const* effets = arbre.node_at(index).data.get_pointer<EffectsData>();
            if (effets && effets->gfx_filter.has_value())
                return true;
            if (index == VISUAL_VIEWPORT_NODE_INDEX)
                return false;
        }
    };

    Optional<Gfx::IntRect> degat;
    bool incertain = false;
    // Zones lues par les flous d'arriere-plan.
    Vector<Gfx::IntRect, 8> lectures;
    m_display_list->for_each_command_header([&](DisplayListCommandHeader const& entete, ReadonlyBytes charge) {
        if (incertain)
            return;
        if (entete.type == DisplayListCommandType::DrawVideoFrame) {
            auto commande = read_display_list_object<DrawVideoFrame>(charge);
            if (video_sink_handles().get(commande.video_sink_id.value()) != handle)
                return;
            auto rect = vers_ecran(entete);
            if (!rect.has_value() || est_filtree(entete.context_index)) {
                incertain = true;
                return;
            }
            degat = degat.has_value() ? degat->united(*rect) : *rect;
        } else if (entete.type == DisplayListCommandType::ApplyBackdropFilter) {
            auto commande = read_display_list_object<ApplyBackdropFilter>(charge);
            if (!commande.has_backdrop_filter)
                return;
            auto rect = vers_ecran(entete);
            if (!rect.has_value()) {
                incertain = true;
                return;
            }
            auto filtre = Gfx::deserialize_filter(
                charge.slice(commande.backdrop_filter_data.offset, commande.backdrop_filter_data.size),
                [&](u64 image_id) { return m_display_list_resource_storage.image_frame(ImageFrameResourceId { image_id }); });
            auto lu = Gfx::to_skia_image_filter(filtre)->filterBounds(
                SkIRect::MakeXYWH(rect->x(), rect->y(), rect->width(), rect->height()),
                SkMatrix::I(), SkImageFilter::kReverse_MapDirection);
            lectures.append(rect->united({ lu.x(), lu.y(), lu.width(), lu.height() }));
        }
    });
    if (incertain || !degat.has_value())
        return page;

    // Un flou touche par le degat est refait en entier ; il peut a son tour en
    // toucher un autre.
    for (bool change = true; change;) {
        change = false;
        for (auto const& lecture : lectures) {
            if (degat->intersects(lecture) && !degat->contains(lecture)) {
                degat->unite(lecture);
                change = true;
            }
        }
    }
    degat->intersect(page);
    return *degat;
}

Optional<ContextState::PreparedFrame> ContextState::prepare_frame("""),
        ("#include <core/SkImage.h>\n", "#include <core/SkImage.h>\n#include <core/SkImageFilter.h>\n"),
        ("#include <AK/Math.h>\n", "#include <AK/Math.h>\n#include <LibGfx/Filter.h>\n#include <LibWeb/Painting/DisplayListCommand.h>\n"),
    ],
    "Services/Compositor/CompositorState.h": [
        ("    struct VideoSinkState {\n",
         """    // BOUCHAUD_FLUIDITE_V1 : bilan d'une seconde d'activite, une ligne de console.
    struct Cadence {
        MonotonicTime depuis { MonotonicTime::now() };
        u64 images { 0 };
        u64 videos { 0 };
        u64 defilements { 0 };
        u64 refusees { 0 };
        u64 pixels { 0 };
        u64 pixels_page { 0 };
        i64 peinture_us { 0 };
        i64 peinture_pire_us { 0 };
        i64 ecart_pire_us { 0 };
        Optional<MonotonicTime> derniere;
        u64 flous { 0 };
        i64 flou_us { 0 };
    };
    Cadence m_cadence;
    void note_image(ContextState const&, ContextState::PendingFrame const&, MonotonicTime debut);

    struct VideoSinkState {
"""),
    ],
    "Services/Compositor/CompositorState.cpp": [
        ("                if (auto rect = context.video_present_rect(); rect.has_value())\n"
         "                    schedule_present_frame(context_entry.key, context, *rect);\n",
         "                if (auto rect = context.video_present_rect(); rect.has_value()) {\n"
         "                    // " + MARQUE + "\n"
         "                    ++m_cadence.videos;\n"
         "                    schedule_present_frame(context_entry.key, context,\n"
         "                        ContextState::PendingFrame { *rect, context.video_damage_rect(handle, *rect) });\n"
         "                }\n"),
        ("    auto composited_context_resolver = resolver_for(context_id);\n"
         "    auto prepared_frame = context.prepare_frame(*m_display_list_player, pending_frame, &composited_context_resolver);\n"
         "    if (!prepared_frame.has_value())\n        return;\n",
         "    auto composited_context_resolver = resolver_for(context_id);\n"
         "    auto const debut_peinture = MonotonicTime::now();\n"
         "    auto prepared_frame = context.prepare_frame(*m_display_list_player, pending_frame, &composited_context_resolver);\n"
         "    if (!prepared_frame.has_value()) {\n        ++m_cadence.refusees;\n        return;\n    }\n"
         "    note_image(context, pending_frame, debut_peinture);\n"),
        ("        if (auto animation_frame = context.advance_smooth_scroll_animations(now); animation_frame.has_value())\n"
         "            context.queue_present_frame({\n"
         "                .viewport_rect = *animation_frame,\n"
         "                .damage_rect = { {}, animation_frame->size() },\n"
         "            });\n",
         "        if (auto animation_frame = context.advance_smooth_scroll_animations(now); animation_frame.has_value()) {\n"
         "            ++m_cadence.defilements;\n"
         "            context.queue_present_frame({\n"
         "                .viewport_rect = *animation_frame,\n"
         "                .damage_rect = { {}, animation_frame->size() },\n"
         "            });\n"
         "        }\n"),
        ("void CompositorState::schedule_present_frame(Web::Compositor::CompositorContextId context_id, ContextState& context, ContextState::PendingFrame pending_frame)\n{\n",
         """// BOUCHAUD_FLUIDITE_V1
//
//   images      trames peintes            video/defil  demandes de ces deux causes
//   surface     part de la page repeinte  peinture_us  moyenne et pire d'une trame
//   flou        flous d'arriere-plan et leur part du temps
//   ecart_pire  plus long delai entre deux trames : au-dela de deux periodes
//               d'ecran pendant une video ou un defilement, l'oeil le voit
//   refusees    trames remises a plus tard, faute de tampon rendu
void CompositorState::note_image(ContextState const& context, ContextState::PendingFrame const& trame, MonotonicTime debut)
{
    auto const fin = MonotonicTime::now();
    auto& c = m_cadence;
    auto const duree = (fin - debut).to_microseconds();
    ++c.images;
    c.pixels += static_cast<u64>(trame.damage_rect.width()) * trame.damage_rect.height();
    c.pixels_page += static_cast<u64>(trame.viewport_rect.width()) * trame.viewport_rect.height();
    c.peinture_us += duree;
    c.peinture_pire_us = max(c.peinture_pire_us, duree);
    if (c.derniere.has_value())
        c.ecart_pire_us = max(c.ecart_pire_us, (debut - *c.derniere).to_microseconds());
    c.derniere = debut;
    auto const ecoule_ms = (fin - c.depuis).to_milliseconds();
    if (ecoule_ms < 1000)
        return;
    auto const& flou = m_display_list_player->mesure_flou();
    warnln("[LB:CADENCE] ecran_hz={:.1f} duree_ms={} images={} video={} defil={} refusees={} surface_pct={} peinture_us={}/{} ecart_pire_us={} flous={} flou_us={}",
        context.display_refresh_rate(), ecoule_ms, c.images, c.videos, c.defilements, c.refusees,
        c.pixels * 100 / max<u64>(1, c.pixels_page), c.peinture_us / static_cast<i64>(c.images), c.peinture_pire_us,
        c.ecart_pire_us, flou.nombre - c.flous, flou.duree_us - c.flou_us);
    Cadence suivante;
    suivante.derniere = c.derniere;
    suivante.flous = flou.nombre;
    suivante.flou_us = flou.duree_us;
    c = suivante;
}

void CompositorState::schedule_present_frame(Web::Compositor::CompositorContextId context_id, ContextState& context, ContextState::PendingFrame pending_frame)
{
"""),
    ],
    "Libraries/LibWeb/HTML/EventLoop/EventLoop.cpp": [
        ("    m_running_rendering_task = true;\n    ScopeGuard const guard = [this] {\n        m_running_rendering_task = false;\n    };\n",
         "    m_running_rendering_task = true;\n"
         "    // " + MARQUE + " : temps du fil principal de la page par rendu.\n"
         "    auto const debut_rendu = MonotonicTime::now();\n"
         "    ScopeGuard const guard = [this, debut_rendu] {\n        m_running_rendering_task = false;\n"
         "        static MonotonicTime depuis = debut_rendu;\n"
         "        static i64 rendus = 0, total_us = 0, pire_us = 0;\n"
         "        auto const fin = MonotonicTime::now();\n"
         "        auto const duree = (fin - debut_rendu).to_microseconds();\n"
         "        ++rendus;\n        total_us += duree;\n        pire_us = max(pire_us, duree);\n"
         "        if (auto const ecoule_ms = (fin - depuis).to_milliseconds(); ecoule_ms >= 1000) {\n"
         "            warnln(\"[LB:PAGE] duree_ms={} rendus={} rendu_us={}/{} occupe_pct={}\", ecoule_ms, rendus, total_us / rendus, pire_us, total_us / 10 / ecoule_ms);\n"
         "            depuis = fin;\n            rendus = total_us = pire_us = 0;\n        }\n    };\n"),
        ("#include <LibCore/EventLoop.h>\n", "#include <AK/Time.h>\n#include <LibCore/EventLoop.h>\n"),
    ],
}

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        if texte.count(ancien) != 1:
            raise SystemExit(f"fluidite : ancre absente ou multiple dans {nom} : {ancien.strip()[:90]!r}")
        texte = texte.replace(ancien, nouveau)
    if MARQUE not in texte:
        raise SystemExit(f"fluidite : marque absente de {nom}")
    fichier.write_text(texte, encoding="utf-8")

print("Ladybird : cadence de l'ecran, degat video, flou reduit, console de fluidite")
