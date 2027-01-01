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
3. Flou d'arriere-plan : a partir d'un ecart-type de 10, calcul en taille
   reduite (`chrome/FlouReduit.h`, fidelite prouvee par `test_flou_reduit.cpp`).
4. Calques : une ombre de texte ou une opacite n'efface et ne recopie plus que
   la surface qu'elle occupe.
5. Dessin : la page est enregistree une fois puis dessinee par bandes sur
   plusieurs coeurs (`chrome/DessinParallele.h`, `test_dessin_parallele.cpp`).
   Un flou d'arriere-plan relit l'ecran et ne s'enregistre pas : la liste se
   coupe juste avant lui. Le calque plein ecran qui entoure la page disparait
   quand un fond opaque le rend inutile. `bandes=` compte ces images.
6. Molette : un cran se repartit sur les battements du Compositor. Un ecouteur
   ajoute par la page ne suspend plus le defilement jusqu'a son prochain rendu.
7. Plantage LibJS « instruction invalide » : la console dit d'ou vient le code.
8. Console : `[LB:CADENCE]` (Compositor) et `[LB:PAGE]` (WebContent), une ligne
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
    "Services/Compositor/CMakeLists.txt": [
        ("    ContextState.cpp\n", "    ContextState.cpp\n    InspectionDessin.cpp\n"),
        ("set(SOURCES\n", "# " + MARQUE + " : SkNoDrawCanvas est fourni sans RTTI.\n"
         "set_property(SOURCE InspectionDessin.cpp APPEND PROPERTY COMPILE_OPTIONS -fno-rtti)\n"
         "set(SOURCES\n"),
    ],
    "Libraries/LibWebView/ViewImplementation.cpp": [
        ("    Application::the().update_compositor_viewport(compositor_context_id, viewport_size().to_type<int>());\n"
         "    client().async_set_document_cookie_version_buffer(",
         "    Application::the().update_compositor_viewport(compositor_context_id, viewport_size().to_type<int>());\n"
         "    // " + MARQUE + "\n"
         "    Application::the().update_compositor_display_metadata(compositor_context_id, m_display_id, m_maximum_frames_per_second);\n"
         "    client().async_set_document_cookie_version_buffer("),
    ],
    "Libraries/LibWeb/Painting/DisplayListPlayerSkia.h": [
        ("    void flush(Gfx::PaintingSurface&) override;\n",
         "    // " + MARQUE + " : flous d'arriere-plan joues depuis la creation du lecteur.\n"
         "    struct MesureFlou {\n"
         "        u64 nombre { 0 };\n"
         "        u64 exacts { 0 };\n"
         "        u64 bandes { 0 }; // images dessinees sur plusieurs coeurs\n"
         "        u64 pixels_sous_video { 0 };\n"
         "        i64 duree_us { 0 };\n"
         "    };\n"
         "    MesureFlou const& mesure_flou() const { return m_mesure_flou; }\n"
         "    void compte_bandes() { ++m_mesure_flou.bandes; }\n"
         "    // Calques d'effet ouverts depuis le dernier releve, par forme.\n"
         "    struct CalquesPareils {\n"
         "        Gfx::IntSize taille;\n"
         "        int opacite { 0 };\n"
         "        bool filtre { false };\n"
         "        bool borne { false };\n"
         "        u32 nombre { 0 };\n"
         "    };\n"
         "    Vector<CalquesPareils> prend_calques() { return exchange(m_calques, {}); }\n"
         "    // Le prochain SaveLayer, celui qui entoure la page, ne sera qu'un Save.\n"
         "    void sans_calque_de_page(bool oui) { m_sans_calque_de_page = oui; }\n\n"
         "    void flush(Gfx::PaintingSurface&) override;\n"
         "    Optional<Gfx::FloatRect> zone_du_filtre(Gfx::Filter const&, Gfx::FloatMatrix4x4 const&, Gfx::FloatRect const&) const override;\n"
         "    bool video_prete(DrawVideoFrame const& video, Gfx::FloatMatrix4x4 const& matrice) override;\n"
         "    void decoupe_autour(Gfx::IntRect) override;\n"),
        ("    CompositedContextResolver const* m_composited_context_resolver { nullptr };\n",
         "    CompositedContextResolver const* m_composited_context_resolver { nullptr };\n"
         "    MesureFlou m_mesure_flou;\n    Vector<CalquesPareils> m_calques;\n    bool m_sans_calque_de_page { false };\n"),
    ],
    "Libraries/LibWeb/Painting/DisplayList.h": [
        ("    virtual void flush(Gfx::PaintingSurface&) = 0;\n",
         "    // " + MARQUE + " : le prochain execute() ne joue que ces commandes, un morceau de sa liste.\n"
         "    void joue_seulement(ReadonlyBytes partie) { m_partie = partie; }\n"
         "    // Duree de chaque genre de dessin ; le contexte (calques, decoupes) a part.\n"
         "    struct Couts {\n"
         "        struct Genre {\n            u32 nombre { 0 };\n            i64 dessin_ns { 0 };\n            i64 contexte_ns { 0 };\n        };\n"
         "        Array<Genre, 256> genres {};\n"
         "        struct Gros {\n            i64 ns { 0 };\n            u8 genre { 0 };\n            Gfx::IntRect ou;\n        };\n"
         "        Vector<Gros> gros;\n"
         "        i64 fin_ns { 0 };\n"
         "    };\n"
         "    void mesure_les_couts(Couts* couts) { m_couts = couts; }\n"
         "    virtual void flush(Gfx::PaintingSurface&) = 0;\n"
         "    // Ce qu'un filtre dessine a partir de `rect`, en pixels de la surface. Vide : inconnu.\n"
         "    // L'image de cette video existe et cache tout ce qui est dessous.\n"
         "    virtual bool video_prete(DrawVideoFrame const&, Gfx::FloatMatrix4x4 const&) { return false; }\n"
         "    // Une sauvegarde de la toile, sans `zone` (pixels de la surface).\n"
         "    virtual void decoupe_autour(Gfx::IntRect) { }\n"
         "    virtual Optional<Gfx::FloatRect> zone_du_filtre(Gfx::Filter const&, Gfx::FloatMatrix4x4 const&, Gfx::FloatRect const&) const { return {}; }\n"),
        ("    ReadonlyBytes m_current_command_payload;\n",
         "    ReadonlyBytes m_current_command_payload;\n    Optional<ReadonlyBytes> m_partie;\n    Couts* m_couts { nullptr };\n"),
        ("    struct ReplayPaletteStorage {\n",
         "    // " + MARQUE + " : ce que contient le calque d'effet qui va s'ouvrir, en pixels\n"
         "    // de la surface. Vide : inconnu, le calque couvre toute la zone affichee.\n"
         "protected:\n    Optional<Gfx::FloatRect> m_limite_calque;\n\nprivate:\n"
         "    struct ReplayPaletteStorage {\n"),
    ],
    "Libraries/LibWeb/Painting/DisplayList.cpp": [
        ("    m_canvas_surface_registry = canvas_surface_registry;\n    execute_impl(display_list, scroll_state_snapshot);\n",
         "    m_canvas_surface_registry = canvas_surface_registry;\n"
         "    auto const partie = exchange(m_partie, {}); // " + MARQUE + "\n"
         "    execute_impl(display_list, scroll_state_snapshot, partie.value_or(display_list.command_bytes()));\n"),
        ("    // The palette entry the canvas matrix currently equals, if known; every Restore resets the\n",
         """    // BOUCHAUD_FLUIDITE_V1
    //
    // Un calque d'opacite ou de filtre sans limite efface puis recopie toute la
    // zone affichee, meme pour un bouton. Sa limite est l'union de ce qui s'y
    // dessine ; une seule commande sans rectangle connu, et il reste entier.
    struct LimiteCalque {
        Gfx::FloatRect rect;
        bool sous_effet { false };
        bool inconnue { false };
        bool dessine_sans_contenu { false };
    };
    Vector<LimiteCalque> limites;
    bool a_des_effets = false;
    for (auto const& node : nodes)
        a_des_effets |= node.data.has<EffectsData>();
    if (a_des_effets) {
        limites.resize(nodes.size());
        for (size_t i = 0; i < nodes.size(); ++i)
            limites[i].sous_effet = nodes[i].data.has<EffectsData>() || (i != 0 && limites[nodes[i].parent_index.value()].sous_effet);
        DisplayList::for_each_command_header(commands, [&](DisplayListCommandHeader const& header, ReadonlyBytes) {
            auto& limite = limites[header.context_index.value()];
            if (!limite.sous_effet || limite.inconnue || display_list_command_is_compositor_metadata(header.type) || header.is_clip
                || first_is_one_of(header.type, DisplayListCommandType::Save, DisplayListCommandType::SaveLayer, DisplayListCommandType::Restore))
                return;
            if (!header.has_bounding_rect) {
                limite.inconnue = true;
                return;
            }
            if (header.bounding_rect.is_empty())
                return;
            // Les lettres depassent un peu de leur ligne : une demi-hauteur de marge.
            bool const lettres = first_is_one_of(header.type, DisplayListCommandType::DrawGlyphRun, DisplayListCommandType::PaintTextShadow);
            auto const marge = 32 + (lettres ? header.bounding_rect.height() : 0);
            auto const r = header.bounding_rect.inflated(marge, marge).to_type<float>();
            auto const& m = transform_palette[header.context_index.value()];
            float x0 = NumericLimits<float>::max(), y0 = x0, x1 = -x0, y1 = -x0;
            for (auto coin : { r.top_left(), r.top_right(), r.bottom_left(), r.bottom_right() }) {
                auto const p = m * Vector4<float>(coin.x(), coin.y(), 0, 1);
                if (!(p.w() > 0.001f)) {
                    limite.inconnue = true;
                    return;
                }
                x0 = min(x0, p.x() / p.w()), x1 = max(x1, p.x() / p.w());
                y0 = min(y0, p.y() / p.w()), y1 = max(y1, p.y() / p.w());
            }
            if (!isfinite(x0) || !isfinite(y0) || !isfinite(x1) || !isfinite(y1)) {
                limite.inconnue = true;
                return;
            }
            Gfx::FloatRect const ecran { x0, y0, x1 - x0, y1 - y0 };
            limite.rect = limite.rect.is_empty() ? ecran : limite.rect.united(ecran);
        });
        // Un parent precede toujours ses enfants.
        for (size_t i = nodes.size(); i-- > 1;) {
            auto const& limite = limites[i];
            auto& parent = limites[nodes[i].parent_index.value()];
            parent.inconnue |= limite.inconnue;
            auto rect = limite.rect;
            if (auto const* effets = nodes[i].data.get_pointer<EffectsData>(); effets && !limite.inconnue) {
                // Un filtre deborde de son contenu : Skia dit de combien.
                if (effets->gfx_filter.has_value()) {
                    if (auto zone = zone_du_filtre(*effets->gfx_filter, transform_palette[i], rect); zone.has_value())
                        rect = *zone;
                    else
                        parent.inconnue = limites[i].dessine_sans_contenu = true;
                }
            }
            if (!rect.is_empty())
                parent.rect = parent.rect.is_empty() ? rect : parent.rect.united(rect);
        }
    }

    // The palette entry the canvas matrix currently equals, if known; every Restore resets the
"""),
        ("                ensure_ctm_space(frame_node_index);\n                play_command(ApplyEffects {\n                                 .opacity = effects->opacity,\n",
         "                ensure_ctm_space(frame_node_index);\n"
         "                auto const& limite = limites[frame_node_index.value()];\n"
         "                bool const bornee = !limite.inconnue && effects->blend_mode == Gfx::CompositingAndBlendingOperator::Normal;\n"
         "                if (bornee && limite.rect.is_empty() && !limite.dessine_sans_contenu) {\n"
         "                    // Rien ne s'y dessine : la toile suffit.\n"
         "                    play_command(Save {});\n"
         "                    applied_frames.append(frame_node_index);\n"
         "                    continue;\n"
         "                }\n"
         "                if (bornee && !limite.rect.is_empty())\n"
         "                    m_limite_calque = limite.rect;\n"
         "                play_command(ApplyEffects {\n                                 .opacity = effects->opacity,\n"),
        ("    DisplayList::for_each_command_header(commands, [&](DisplayListCommandHeader const& header, ReadonlyBytes payload) {\n"
         "        if (display_list_command_is_compositor_metadata(header.type))\n            return;\n\n"
         "        if (backface_culled[header.context_index.value()])\n            return;\n",
         """    // BOUCHAUD_FLUIDITE_V1
    //
    // Rien de ce qui se peint SOUS une video ne se voit : le fond de la page, celui
    // du lecteur, ses ombres. Sur une video agrandie, c'etait presque tout l'ecran,
    // plusieurs fois par image. La derniere video est cherchee d'abord ; ce qui la
    // precede et tient dessous est saute, ce qui en deborde se peint autour.
    Gfx::IntRect zone_cachee;
    u8 const* fin_cachee = nullptr;
    auto a_l_ecran = [&](Gfx::FloatRect const& r, VisualContextIndex index) -> Optional<Gfx::FloatRect> {
        auto const& m = transform_palette[index.value()];
        auto const a = m * Vector4<float>(r.x(), r.y(), 0, 1);
        auto const b = m * Vector4<float>(r.right(), r.bottom(), 0, 1);
        auto const c = m * Vector4<float>(r.right(), r.y(), 0, 1);
        // Droite, sans perspective : deux coins suffisent.
        if (a.w() != 1 || b.w() != 1 || c.w() != 1 || c.y() != a.y() || c.x() != b.x() || !(b.x() >= a.x()) || !(b.y() >= a.y())
            || !isfinite(a.x()) || !isfinite(a.y()) || !isfinite(b.x()) || !isfinite(b.y()))
            return {};
        return Gfx::FloatRect { a.x(), a.y(), b.x() - a.x(), b.y() - a.y() };
    };
    {
        // Les decoupes ouvertes dans la liste (le lecteur en pose une autour de l'image),
        // a l'ecran ; vide : elle n'est pas un rectangle droit.
        Vector<Optional<Gfx::FloatRect>, 16> decoupes;
        Vector<size_t, 16> sauvegardes;
        DisplayList::for_each_command_header(commands, [&](DisplayListCommandHeader const& header, ReadonlyBytes payload) {
            if (first_is_one_of(header.type, DisplayListCommandType::Save, DisplayListCommandType::SaveLayer)) {
                sauvegardes.append(decoupes.size());
            } else if (header.type == DisplayListCommandType::Restore) {
                if (!sauvegardes.is_empty())
                    decoupes.shrink(sauvegardes.take_last());
            } else if (header.type == DisplayListCommandType::AddClipRect) {
                decoupes.append(a_l_ecran(read_display_list_command_payload<AddClipRect>(payload).rect, header.context_index));
            } else if (header.is_clip) {
                decoupes.append({});
            }
            if (header.type != DisplayListCommandType::DrawVideoFrame || header.context_geometry_only || backface_culled[header.context_index.value()])
                return;
            auto const video = read_display_list_command_payload<DrawVideoFrame>(payload);
            auto visible = a_l_ecran(video.dst_rect.to_type<float>(), header.context_index);
            for (auto const& decoupe : decoupes) {
                if (!decoupe.has_value())
                    return;
                if (visible.has_value())
                    visible->intersect(*decoupe);
            }
            for (auto index = nearest_frame_node[header.context_index.value()]; visible.has_value() && index != VISUAL_VIEWPORT_NODE_INDEX;
                index = nearest_frame_node[visual_context_tree.node_at(index).parent_index.value()]) {
                auto const* clip = visual_context_tree.node_at(index).data.get_pointer<ClipData>();
                auto bord = clip ? a_l_ecran(clip->rect.to_type<int>().to_type<float>(), index) : Optional<Gfx::FloatRect> {};
                if (!bord.has_value()) {
                    visible = {};
                    break;
                }
                // Un rectangle rentre de 0,3 rayon tient dans l'arrondi, rayon mesure a l'ecran :
                // la page a pu agrandir le lecteur.
                if (clip->corner_radii.has_any_radius()) {
                    auto const& r = clip->corner_radii;
                    float rayon = 0;
                    for (auto const& coin : { r.top_left, r.top_right, r.bottom_right, r.bottom_left })
                        rayon = max(rayon, static_cast<float>(max(coin.horizontal_radius, coin.vertical_radius)));
                    auto const nu = clip->rect.to_type<int>().to_type<float>();
                    if (nu.is_empty()) {
                        visible = {};
                        break;
                    }
                    bord->shrink(0.6f * rayon * bord->width() / nu.width(), 0.6f * rayon * bord->height() / nu.height());
                }
                visible->intersect(*bord);
            }
            if (!visible.has_value() || visible->width() < 64 || visible->height() < 64 || !video_prete(video, transform_palette[header.context_index.value()]))
                return;
            // Deux pixels de moins : les bords de l'image sont lisses.
            Gfx::IntPoint const debut { static_cast<int>(ceilf(visible->x())) + 2, static_cast<int>(ceilf(visible->y())) + 2 };
            Gfx::IntPoint const fin { static_cast<int>(floorf(visible->right())) - 2, static_cast<int>(floorf(visible->bottom())) - 2 };
            zone_cachee = { debut, { fin.x() - debut.x(), fin.y() - debut.y() } };
            fin_cachee = payload.data();
        });
    }
    // Un filtre ou un masque peut porter ailleurs ce qu'il contient.
    auto isole = [&](VisualContextIndex index) {
        for (index = nearest_frame_node[index.value()]; index != VISUAL_VIEWPORT_NODE_INDEX; index = nearest_frame_node[visual_context_tree.node_at(index).parent_index.value()]) {
            auto const& etat = visual_context_tree.node_at(index).data;
            if (etat.has<EffectsData>() || etat.has<MaskData>())
                return true;
        }
        return false;
    };

    DisplayList::for_each_command_header(commands, [&](DisplayListCommandHeader const& header, ReadonlyBytes payload) {
        if (display_list_command_is_compositor_metadata(header.type))
            return;

        if (backface_culled[header.context_index.value()])
            return;

        auto const depart = m_couts ? MonotonicTime::now().nanoseconds() : 0;
        i64 dessin = depart;
        ScopeGuard const compte = [&] {
            if (!m_couts)
                return;
            auto const fin = MonotonicTime::now().nanoseconds();
            auto& genre = m_couts->genres[to_underlying(header.type)];
            ++genre.nombre;
            genre.contexte_ns += dessin - depart;
            genre.dessin_ns += fin - dessin;
            m_couts->gros.append({ fin - depart, to_underlying(header.type), a_l_ecran(header.bounding_rect.to_type<float>(), header.context_index).value_or({}).to_type<int>() });
        };

        bool peint_autour = false;
        if (payload.data() < fin_cachee && header.has_bounding_rect && !header.is_clip && header.type != DisplayListCommandType::ApplyBackdropFilter && !isole(header.context_index)) {
            bool const lettres = first_is_one_of(header.type, DisplayListCommandType::DrawGlyphRun, DisplayListCommandType::PaintTextShadow);
            auto const marge = 32 + (lettres ? header.bounding_rect.height() : 0);
            if (auto const ecran = a_l_ecran(header.bounding_rect.inflated(marge, marge).to_type<float>(), header.context_index); ecran.has_value()) {
                if (zone_cachee.to_type<float>().contains(*ecran))
                    return;
                peint_autour = zone_cachee.to_type<float>().intersects(*ecran);
            }
        }
"""),
        ("        TemporaryChange current_command_payload_change { m_current_command_payload, payload };\n",
         "        if (peint_autour)\n            decoupe_autour(zone_cachee);\n        if (m_couts)\n            dessin = MonotonicTime::now().nanoseconds();\n"
         "        ScopeGuard const fin_autour = [&] {\n            if (peint_autour)\n                play_command(Restore {});\n        };\n"
         "        TemporaryChange current_command_payload_change { m_current_command_payload, payload };\n"),
        ("#include <LibWeb/Painting/DisplayList.h>\n", "#include <AK/Math.h>\n#include <AK/NumericLimits.h>\n#include <AK/ScopeGuard.h>\n#include <AK/Time.h>\n#include <LibGfx/Vector4.h>\n#include <LibWeb/Painting/DisplayList.h>\n"),
        ("    restore_to_length(0);\n",
         "    auto const refermeture = m_couts ? MonotonicTime::now().nanoseconds() : 0; // " + MARQUE + "\n"
         "    restore_to_length(0);\n"
         "    if (m_couts)\n        m_couts->fin_ns += MonotonicTime::now().nanoseconds() - refermeture;\n"),
    ],
    "Libraries/LibWeb/Painting/DisplayListPlayerSkia.cpp": [
        ("    canvas.saveLayer(nullptr, nullptr);\n",
         "    if (exchange(m_sans_calque_de_page, false)) // " + MARQUE + "\n        canvas.save();\n    else\n        canvas.saveLayer(nullptr, nullptr);\n"),
        ("    canvas.saveLayer(nullptr, &paint);\n}\n",
         "    // " + MARQUE + "\n"
         "    auto const limite = exchange(m_limite_calque, {});\n"
         "    SkRect locale;\n"
         "    SkMatrix inverse;\n"
         "    bool const bornee = limite.has_value() && canvas.getTotalMatrix().invert(&inverse) && !inverse.hasPerspective();\n"
         "    if (bornee)\n"
         "        locale = inverse.mapRect(to_skia_rect(*limite));\n"
         "    auto etendue = canvas.getDeviceClipBounds();\n"
         "    if (bornee && !etendue.intersect(to_skia_rect(*limite).roundOut()))\n"
         "        etendue = SkIRect::MakeEmpty();\n"
         "    CalquesPareils const calque { { etendue.width(), etendue.height() }, static_cast<int>(command.opacity * 100), filter != nullptr, bornee, 1 };\n"
         "    if (auto memes = m_calques.find_if([&](auto const& c) { return c.taille == calque.taille && c.opacite == calque.opacite && c.filtre == calque.filtre && c.borne == calque.borne; }); !memes.is_end())\n"
         "        ++memes->nombre;\n"
         "    else if (m_calques.size() < 256)\n"
         "        m_calques.append(calque);\n"
         "    canvas.saveLayer(bornee ? &locale : nullptr, &paint);\n}\n\n"
         "bool DisplayListPlayerSkia::video_prete(DrawVideoFrame const& video, Gfx::FloatMatrix4x4 const& matrice)\n{\n"
         "    // Une image YUV n'a pas de transparence : presente, elle cache tout.\n"
         "    return image_de_la_video(resource_storage(), m_skia_backend_context, video, to_skia_matrix4x4(matrice).asM33()) != nullptr;\n}\n\n"
         "void DisplayListPlayerSkia::decoupe_autour(Gfx::IntRect zone)\n{\n"
         "    auto& canvas = surface().canvas();\n"
         "    auto const matrice = canvas.getLocalToDevice();\n"
         "    canvas.save();\n"
         "    canvas.setMatrix(SkM44());\n"
         "    canvas.clipIRect(SkIRect::MakeXYWH(zone.x(), zone.y(), zone.width(), zone.height()), SkClipOp::kDifference);\n"
         "    canvas.setMatrix(matrice);\n"
         "    m_mesure_flou.pixels_sous_video += zone.size().area();\n}\n\n"
         "Optional<Gfx::FloatRect> DisplayListPlayerSkia::zone_du_filtre(Gfx::Filter const& filter, Gfx::FloatMatrix4x4 const& matrice, Gfx::FloatRect const& rect) const\n{\n"
         "    auto const filtre = to_skia_image_filter(filter);\n"
         "    auto const m = to_skia_matrix4x4(matrice).asM33();\n"
         "    if (!filtre || !filtre->canComputeFastBounds() || m.hasPerspective())\n        return {};\n"
         "    if (rect.is_empty())\n        return rect;\n"
         "    auto const zone = SkRect::Make(filtre->filterBounds(to_skia_rect(rect).roundOut(), m, SkImageFilter::kForward_MapDirection));\n"
         "    return Gfx::FloatRect { zone.x(), zone.y(), zone.width(), zone.height() };\n}\n"),
        ("    canvas.saveLayer(SkCanvas::SaveLayerRec(nullptr, &blur_paint, nullptr, 0));\n",
         "    // " + MARQUE + " : sans limite, quelques lettres floutaient toute la zone affichee.\n"
         "    auto const ombre = command.bounding_rect();\n"
         "    auto const lettres = to_skia_rect(ombre.inflated(ombre.height() + 32, ombre.height() + 32));\n"
         """    // BOUCHAUD_OMBRE_TEXTE_V1 : la meme ombre que tout a l'heure n'est pas refloutee.
    if (!m_skia_backend_context) {
        // Jamais detruites : le lecteur vit aussi longtemps que son fil.
        static thread_local auto& ombres = *new OmbresDeTexte;
        auto const& police = resource_storage().font(command.font_id);
        auto const octets = inline_data(command.glyphs);
        // La hauteur de ligne entre dans la place des lettres (voir DrawGlyphRun).
        auto const ou = command.draw_location + command.text_rect.location().to_type<float>();
        OmbresDeTexte::Forme const forme { lettres.roundOut(), { ou.x(), ou.y() }, command.scale, static_cast<float>(command.blur_radius / 2), to_skia_color(command.color), police.pixel_metrics().ascent };
        bool const posee = ombres.pose(canvas, police.skia_font(command.scale), { reinterpret_cast<std::byte const*>(octets.data()), octets.size() }, forme, [&](SkCanvas& toile) {
            SkPaint flou;
            flou.setImageFilter(blur_image_filter);
            auto* const avant = surface().detourne_vers(&toile);
            toile.saveLayer(SkCanvas::SaveLayerRec(&lettres, &flou, nullptr, 0));
            play_command(DrawGlyphRun { .font_id = command.font_id,
                .glyphs = command.glyphs,
                .rect = command.text_rect,
                .glyph_bounding_rect = command.shadow_bounding_rect,
                .translation = ou,
                .scale = command.scale,
                .color = command.color.with_alpha(255) });
            toile.restore();
            surface().detourne_vers(avant);
        });
        if (posee)
            return;
    }
"""
         "    canvas.saveLayer(SkCanvas::SaveLayerRec(&lettres, &blur_paint, nullptr, 0));\n"),
        ("        canvas.saveLayer(SkCanvas::SaveLayerRec(nullptr, nullptr, image_filter.get(), 0));\n        canvas.restore();\n",
         "        auto const debut = MonotonicTime::now(); // " + MARQUE + "\n"
         "        if (!pose_flou_reduit(canvas, filter)) {\n"
         "            canvas.saveLayer(SkCanvas::SaveLayerRec(nullptr, nullptr, image_filter.get(), 0));\n            canvas.restore();\n"
         "            ++m_mesure_flou.exacts;\n"
         "        }\n"
         "        ++m_mesure_flou.nombre;\n"
         "        m_mesure_flou.duree_us += (MonotonicTime::now() - debut).to_microseconds();\n"),
        ("void DisplayListPlayerSkia::play_command(ApplyBackdropFilter const& command)\n{\n",
         """// BOUCHAUD_FLUIDITE_V1
//
// Faux des que le cas n'est pas celui que le banc compare au flou exact : autre
// filtre, flou fin, page tournee ou agrandie, surface sans pixels accessibles.
static bool pose_flou_reduit(SkCanvas& canvas, Gfx::Filter const& filtre)
{
    auto const* flou = filtre.impl().operation.get_pointer<Gfx::FilterImpl::Blur>();
    if (!flou || flou->input.has_value() || flou->radius_x != flou->radius_y || flou->radius_x < 10)
        return false;
    if (!canvas.getTotalMatrix().isTranslate())
        return false;
    SkImageInfo info;
    size_t pas = 0;
    SkIPoint origine {};
    auto const* pixels = static_cast<u32 const*>(canvas.accessTopLayerPixels(&info, &pas, &origine));
    if (!pixels || info.bytesPerPixel() != 4 || info.alphaType() == kUnpremul_SkAlphaType
        || (info.colorType() != kBGRA_8888_SkColorType && info.colorType() != kRGBA_8888_SkColorType))
        return false;
    auto zone = canvas.getDeviceClipBounds().makeOffset(-origine.x(), -origine.y());
    if (!zone.intersect(SkIRect::MakeWH(info.width(), info.height())))
        return true;
    auto const petit = FlouReduit::calcule(pixels, pas / 4, info.width(), info.height(),
        zone.x(), zone.y(), zone.width(), zone.height(), flou->radius_x);
    auto const grand = FlouReduit::agrandit(petit, zone.x(), zone.y(), zone.width(), zone.height());
    auto image = SkImages::RasterFromPixmapCopy({ info.makeWH(zone.width(), zone.height()), grand.data(), static_cast<size_t>(zone.width()) * 4 });
    canvas.save();
    canvas.resetMatrix();
    canvas.drawImage(image, zone.x() + origine.x(), zone.y() + origine.y());
    canvas.restore();
    return true;
}

void DisplayListPlayerSkia::play_command(ApplyBackdropFilter const& command)
{
"""),
        ("#include <core/SkBlurTypes.h>\n", "#include <AK/Time.h>\n#include <LibGfx/FilterImpl.h>\n#include <LibGfx/FlouReduit.h>\n#include <LibWeb/Painting/OmbreTexte.h>\n#include <core/SkBlurTypes.h>\n#include <core/SkPixmap.h>\n"),
    ],
    "Libraries/LibJS/Interpreter/SlowPaths.cpp": [
        ("i64 asm_fallback_handler(VM*, u32, u8 const*)\n{\n    VERIFY_NOT_REACHED();\n",
         """// BOUCHAUD_FLUIDITE_V1 : vu une fois sur YouTube le 2026-12-22, sans aucun moyen
// de savoir si le code etait abime (pages nulles, cache sur disque) ou le
// compteur faux. L'arret reste le meme ; la console dit desormais lequel.
i64 asm_fallback_handler(VM* vm, u32 pc, u8 const* instruction)
{
    auto const& code = vm->current_executable().bytecode;
    size_t nuls = 0;
    for (auto octet : code.span())
        nuls += octet == 0;
    warnln("[LB:JS] instruction_invalide pc={} taille={} nuls={} source={} dans_le_flux={} fonction={}", pc, code.size(), nuls,
        code.external_memory_size() == 0 ? "cache-disque"sv : "memoire"sv,
        instruction == code.data() + pc, vm->current_executable().name);
    if (pc < code.size())
        warnln("[LB:JS] octets={:hex-dump}", code.span().slice(pc, min<size_t>(32, code.size() - pc)));
    VERIFY_NOT_REACHED();
"""),
    ],
    "Libraries/LibGfx/PaintingSurface.h": [
        ("    SkCanvas& canvas() const;\n",
         "    SkCanvas& canvas() const;\n"
         "    // " + MARQUE + " : les commandes vont a cette toile (un enregistreur), nul = la surface. Rend la precedente.\n"
         "    SkCanvas* detourne_vers(SkCanvas* toile) { return exchange(m_toile_detournee, toile); }\n"),
        ("    NonnullOwnPtr<Impl> m_impl;\n", "    NonnullOwnPtr<Impl> m_impl;\n    SkCanvas* m_toile_detournee { nullptr };\n"),
    ],
    "Libraries/LibGfx/PaintingSurface.cpp": [
        ("SkCanvas& PaintingSurface::canvas() const\n{\n",
         "SkCanvas& PaintingSurface::canvas() const\n{\n    if (m_toile_detournee) // " + MARQUE + "\n        return *m_toile_detournee;\n"),
    ],
    "Services/Compositor/ContextState.h": [
        ("    Optional<Gfx::IntRect> video_present_rect() const;\n",
         "    Optional<Gfx::IntRect> video_present_rect() const;\n"
         "    // " + MARQUE + " : ce qu'une nouvelle image de cette video change a l'ecran.\n"
         "    Gfx::IntRect video_damage_rect(Media::VideoSinkHandle, Gfx::IntRect viewport_rect) const;\n"),
        ("    void paint_current_display_list(",
         "    // " + MARQUE + " : ou couper la liste avant le premier flou visible, et la suite a jouer apres.\n"
         "    struct Coupe {\n        size_t position { 0 };\n        ByteBuffer suite;\n    };\n"
         "    Optional<Coupe> coupe_avant_flou(Gfx::IntRect zone, bool sans_calque_de_page) const;\n"
         "    bool calque_de_page_inutile(Gfx::IntRect zone) const;\n"
         "    void releve_les_couts(Web::Painting::DisplayListPlayerSkia&, Gfx::PaintingSurface const&, Gfx::IntRect zone, CompositedContextResolver const*) const;\n"
         "    bool dessine_en_bandes(Web::Painting::DisplayListPlayerSkia&, Gfx::PaintingSurface&, Gfx::IntRect zone, Optional<u32> fond, Function<void(Gfx::PaintingSurface&)> const& page) const;\n"
         "    void paint_current_display_list("),
        ("    void invalidate_wheel_event_listener_state(u64 generation);\n",
         "    void invalidate_wheel_event_listener_state(u64 generation);\n"
         "    // " + MARQUE + " : pourquoi un pas de molette n'a rien deplace.\n"
         "    struct Molette {\n"
         "        u64 page { 0 };    // la page entiere traite la molette, ou n'a rien a defiler\n"
         "        u64 zone { 0 };    // la zone sous le pointeur la traite\n"
         "        u64 butee { 0 };   // plus rien a parcourir dans ce sens\n"
         "        u64 attente { 0 }; // servi sur la derniere liste connue, un ecouteur attendant d'etre enregistre\n"
         "    };\n"
         "    Molette prend_molette() { return exchange(m_molette, {}); }\n"),
        ("    bool m_has_blocking_wheel_event_listeners { false };\n",
         "    bool m_has_blocking_wheel_event_listeners { false };\n"
         "    Molette m_molette;\n"
         "    bool m_ecouteur_en_attente { false };\n"),
    ],
    "Services/Compositor/ContextState.cpp": [
        # Un ecouteur ajoute par la page rendait toute la page inerte jusqu'a sa
        # prochaine liste d'affichage : pendant un script de deux secondes (les
        # commentaires de YouTube), la molette n'avait plus aucun effet. La
        # derniere liste connue fait foi, comme dans les autres navigateurs : le
        # nouvel ecouteur recoit l'evenement, et bloque des le rendu suivant.
        ("    if (wheel_event_listener_state_generation < m_wheel_event_listener_state_generation)\n"
         "        wheel_routing_admission = Web::Compositor::WheelRoutingAdmission::StaleWheelEventListeners;\n"
         "    else\n"
         "        m_wheel_event_listener_state_generation = wheel_event_listener_state_generation;\n",
         "    // " + MARQUE + "\n"
         "    m_ecouteur_en_attente = wheel_event_listener_state_generation < m_wheel_event_listener_state_generation;\n"
         "    if (!m_ecouteur_en_attente)\n"
         "        m_wheel_event_listener_state_generation = wheel_event_listener_state_generation;\n"),
        ("    m_wheel_routing_admission = Web::Compositor::WheelRoutingAdmission::StaleWheelEventListeners;\n"
         "    m_can_accept_async_wheel_events = false;\n"
         "    m_has_blocking_wheel_event_listeners = true;\n",
         "    m_ecouteur_en_attente = true; // " + MARQUE + "\n"
         "    m_has_blocking_wheel_event_listeners = true;\n"),
        ("    if (!m_can_accept_async_wheel_events)\n        return {};\n\n"
         "    auto initial_scroll_target = m_async_scroll_tree.hit_test_scroll_node_for_wheel(position, delta);\n"
         "    if (initial_scroll_target.blocked_by_main_thread_region || initial_scroll_target.blocked_by_wheel_event_region)\n"
         "        return {};\n",
         "    if (!m_can_accept_async_wheel_events) {\n        ++m_molette.page; // " + MARQUE + "\n        return {};\n    }\n\n"
         "    auto initial_scroll_target = m_async_scroll_tree.hit_test_scroll_node_for_wheel(position, delta);\n"
         "    if (initial_scroll_target.blocked_by_main_thread_region || initial_scroll_target.blocked_by_wheel_event_region) {\n"
         "        ++m_molette.zone;\n        return {};\n    }\n"
         "    if (m_ecouteur_en_attente)\n        ++m_molette.attente;\n"),
        ("    if (scroll_target.blocked_by_main_thread_region || scroll_target.blocked_by_wheel_event_region || !scroll_target.node_id.has_value()) {\n"
         "        if (frame_to_present.has_value())\n",
         "    if (scroll_target.blocked_by_main_thread_region || scroll_target.blocked_by_wheel_event_region || !scroll_target.node_id.has_value()) {\n"
         "        ++m_molette.butee; // " + MARQUE + " : en bout de page, aucune zone ne defile dans ce sens\n"
         "        if (frame_to_present.has_value())\n"),
        ("    auto async_scroll_viewport_rect = m_async_scrolling_viewport_rect;\n"
         "    auto scroll_offsets = m_async_scroll_tree.apply_scroll_delta(*scroll_target.node_id, async_scroll_delta, m_scroll_state_snapshot);\n",
         "    auto async_scroll_viewport_rect = m_async_scrolling_viewport_rect;\n"
         "    auto scroll_offsets = m_async_scroll_tree.apply_scroll_delta(*scroll_target.node_id, async_scroll_delta, m_scroll_state_snapshot);\n"
         "    if (scroll_offsets.is_empty())\n        ++m_molette.butee; // " + MARQUE + "\n"),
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
            // Le flou reduit lit par blocs entiers : deux blocs de plus par bord.
            lectures.append(rect->united(Gfx::IntRect { lu.x(), lu.y(), lu.width(), lu.height() }.inflated(32, 32)));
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
        ("#include <core/SkImage.h>\n", "#include <core/SkImage.h>\n#include <core/SkImageFilter.h>\n#include <core/SkBBHFactory.h>\n#include <core/SkPictureRecorder.h>\n#include <Compositor/DessinParallele.h>\n#include <Compositor/Repartition.h>\n"),
        ("void ContextState::paint_current_display_list(",
         """// BOUCHAUD_FLUIDITE_V1
//
// Toute la page est dessinee dans un calque de la taille de l'ecran, efface puis
// recopie a chaque image (`ViewportPaintable::paint_all_phases`). Si sa premiere
// commande couvre toute la zone d'une couleur opaque, rien de ce qui etait
// dessous ne se voit ni ne se melange : dessiner sans calque donne les memes
// points.
bool ContextState::calque_de_page_inutile(Gfx::IntRect zone) const
{
    using namespace Web::Painting;
    auto const& arbre = visual_context_tree_for_compositing();
    enum class Etape : u8 {
        Avant,
        Dedans,
        Fini,
    };
    auto etape = Etape::Avant;
    bool inutile = false;
    DisplayList::for_each_command_header(m_display_list->command_bytes(), [&](DisplayListCommandHeader const& entete, ReadonlyBytes charge) {
        if (etape == Etape::Fini || display_list_command_is_compositor_metadata(entete.type))
            return;
        if (etape == Etape::Avant) {
            // Avant lui, le seul fond du navigateur.
            if (entete.type == DisplayListCommandType::SaveLayer)
                etape = Etape::Dedans;
            else if (entete.type != DisplayListCommandType::FillRect)
                etape = Etape::Fini;
            return;
        }
        etape = Etape::Fini;
        if (entete.type != DisplayListCommandType::FillRect || read_display_list_object<FillRect>(charge).color.alpha() != 255)
            return;
        // Defilement et decoupes droites seulement : le rectangle a l'ecran est
        // alors exact, et non l'enveloppe d'une forme tournee.
        auto const voulu = zone.to_type<float>();
        for (auto index = entete.context_index; index != VISUAL_VIEWPORT_NODE_INDEX; index = arbre.node_at(index).parent_index) {
            auto const& etat = arbre.node_at(index).data;
            if (auto const* decoupe = etat.get_pointer<ClipData>()) {
                if (decoupe->corner_radii.has_any_radius()
                    || !arbre.transform_rect_to_viewport(arbre.node_at(index).parent_index, decoupe->rect.to_type<int>().to_type<float>(), m_scroll_state_snapshot).contains(voulu))
                    return;
            } else if (!etat.has<ScrollData>()) {
                return;
            }
        }
        inutile = arbre.transform_rect_to_viewport(entete.context_index, entete.bounding_rect.to_type<float>(), m_scroll_state_snapshot).contains(voulu);
    });
    return inutile;
}

// Un flou d'arriere-plan relit l'ecran : il ne s'enregistre pas. La liste se
// coupe donc juste avant lui. La suite commence par les Save et les decoupes
// encore ouverts a cet endroit : ils ne dessinent rien, et remettent la toile
// dans le meme etat. Un calque ouvert ne se rouvre pas : pas de coupe, sauf
// celui de la page quand il est inutile.
// L'en-tete floute de YouTube faisait sinon dessiner toute la page par un coeur.
Optional<ContextState::Coupe> ContextState::coupe_avant_flou(Gfx::IntRect zone, bool sans_calque_de_page) const
{
    using namespace Web::Painting;
    auto const& arbre = visual_context_tree_for_compositing();
    auto const octets = m_display_list->command_bytes();
    struct Ouverte {
        ReadonlyBytes commande;
        DisplayListCommandType type;
        VisualContextIndex contexte;
    };
    Vector<Ouverte, 16> ouvertes;
    int profondeur = 0;
    bool trouve = false;
    bool impossible = false;
    size_t position = octets.size();
    auto sous_un_calque = [&](VisualContextIndex index) {
        for (; index != VISUAL_VIEWPORT_NODE_INDEX; index = arbre.node_at(index).parent_index) {
            auto const& etat = arbre.node_at(index).data;
            if (etat.has<EffectsData>() || etat.has<MaskData>() || etat.has<BackfaceVisibilityData>())
                return true;
        }
        return false;
    };
    DisplayList::for_each_command_header(octets, [&](DisplayListCommandHeader const& entete, ReadonlyBytes charge) {
        if (trouve || display_list_command_is_compositor_metadata(entete.type))
            return;
        auto const debut = static_cast<size_t>(charge.data() - octets.data()) - sizeof(DisplayListCommandHeader);
        auto const commande = octets.slice(debut, sizeof(DisplayListCommandHeader) + charge.size());
        if (first_is_one_of(entete.type, DisplayListCommandType::Save, DisplayListCommandType::SaveLayer)) {
            ++profondeur;
            ouvertes.append({ commande, entete.type, entete.context_index });
        } else if (entete.type == DisplayListCommandType::Restore) {
            // Un Restore sans Save : liste inattendue.
            if (profondeur-- == 0) {
                trouve = impossible = true;
                return;
            }
            while (!first_is_one_of(ouvertes.take_last().type, DisplayListCommandType::Save, DisplayListCommandType::SaveLayer)) { }
        } else if (entete.is_clip) {
            // Hors d'un Save, une decoupe dure autant que son contexte.
            if (profondeur == 0)
                impossible = true;
            else
                ouvertes.append({ commande, entete.type, entete.context_index });
        }
        if (entete.type != DisplayListCommandType::ApplyBackdropFilter || !read_display_list_object<ApplyBackdropFilter>(charge).has_backdrop_filter)
            return;
        auto const rect = arbre.transform_rect_to_viewport(entete.context_index, entete.bounding_rect.to_type<float>(), m_scroll_state_snapshot);
        // Ecrit ainsi, un rectangle non fini compte comme visible.
        if (rect.is_empty() || rect.right() < zone.x() - 2 || rect.x() > zone.right() + 2 || rect.bottom() < zone.y() - 2 || rect.y() > zone.bottom() + 2)
            return;
        trouve = true;
        position = debut;
        impossible |= sous_un_calque(entete.context_index);
        for (size_t i = 0; i < ouvertes.size(); ++i) {
            bool const de_page = i == 0 && sans_calque_de_page;
            impossible |= (ouvertes[i].type == DisplayListCommandType::SaveLayer && !de_page) || sous_un_calque(ouvertes[i].contexte);
        }
    });
    if (!trouve)
        return Coupe { position, {} };
    if (impossible)
        return {};
    ByteBuffer suite;
    for (auto const& ouverte : ouvertes) {
        if (suite.try_append(ouverte.commande).is_error())
            return {};
    }
    if (suite.try_append(octets.slice(position)).is_error())
        return {};
    return Coupe { position, move(suite) };
}

// Une image sur cent vingt, la meme zone est redessinee a part, par un seul coeur, commande
// par commande : la console dit ce que chaque genre de dessin coute, et les plus chers.
void ContextState::releve_les_couts(Web::Painting::DisplayListPlayerSkia& lecteur, Gfx::PaintingSurface const& surface, Gfx::IntRect zone, CompositedContextResolver const* resolveur) const
{
    using namespace Web::Painting;
    static u32 images = 0;
    if (++images % 120 != 0)
        return;
    auto brouillon = Gfx::PaintingSurface::create_with_size(surface.size(), Gfx::BitmapFormat::BGRA8888, Gfx::AlphaType::Premultiplied);
    brouillon->canvas().clipIRect(SkIRect::MakeXYWH(zone.x(), zone.y(), zone.width(), zone.height()));
    DisplayListPlayer::Couts couts;
    lecteur.mesure_les_couts(&couts);
    auto const debut = MonotonicTime::now();
    lecteur.execute(*m_display_list, visual_context_tree_for_compositing(), m_display_list_resource_storage, m_scroll_state_snapshot, brouillon, &m_canvas_surface_registry, resolveur);
    auto const total = (MonotonicTime::now() - debut).to_microseconds();
    lecteur.mesure_les_couts(nullptr);
    auto nom = [](size_t genre) {
        switch (static_cast<DisplayListCommandType>(genre)) {
#define NOM_DE_COMMANDE(commande, methode)  \\
    case DisplayListCommandType::commande: \\
        return #commande##sv;
            ENUMERATE_DISPLAY_LIST_COMMANDS(NOM_DE_COMMANDE)
#undef NOM_DE_COMMANDE
        }
        return "?"sv;
    };
    StringBuilder genres;
    for (size_t i = 0; i < couts.genres.size(); ++i) {
        auto const& g = couts.genres[i];
        if (g.dessin_ns + g.contexte_ns >= 50'000)
            genres.appendff(" {}={}:{}+{}", nom(i), g.nombre, g.dessin_ns / 1000, g.contexte_ns / 1000);
    }
    quick_sort(couts.gros, [](auto const& a, auto const& b) { return a.ns > b.ns; });
    StringBuilder gros;
    for (size_t i = 0; i < min<size_t>(12, couts.gros.size()); ++i)
        gros.appendff(" {}@{},{}+{}x{}={}", nom(couts.gros[i].genre), couts.gros[i].ou.x(), couts.gros[i].ou.y(), couts.gros[i].ou.width(), couts.gros[i].ou.height(), couts.gros[i].ns / 1000);
    warnln("[LB:COUTS] total_us={} zone={}x{} fin_us={}{}", total, zone.width(), zone.height(), couts.fin_ns / 1000, genres.string_view());
    warnln("[LB:COUTS-GROS]{}", gros.string_view());
}

// Enregistre la page puis la dessine sur plusieurs coeurs. Faux : a dessiner
// comme avant (petite zone, GPU, ou une commande qui relit l'ecran).
bool ContextState::dessine_en_bandes(Web::Painting::DisplayListPlayerSkia& lecteur, Gfx::PaintingSurface& surface, Gfx::IntRect zone, Optional<u32> fond, Function<void(Gfx::PaintingSurface&)> const& page) const
{
    static DessinParallele moteur;
    static Repartition repartition;
    zone.intersect(surface.rect());
    if (surface.skia_backend_context() || static_cast<i64>(zone.width()) * zone.height() < DessinParallele::PIXELS_MIN)
        return false;
    if (!repartition.a_plusieurs()) {
        auto const depart = MonotonicTime::now();
        auto& toile = surface.canvas();
        auto const etat = toile.save();
        toile.clipIRect(SkIRect::MakeXYWH(zone.x(), zone.y(), zone.width(), zone.height()));
        if (fond.has_value())
            toile.clear(*fond);
        page(surface);
        toile.restoreToCount(etat);
        repartition.note((MonotonicTime::now() - depart).to_microseconds());
        return true;
    }
    auto const relectures = lecteur.mesure_flou().nombre;
    SkPictureRecorder enregistreur;
    SkRTreeFactory arbre;
    surface.detourne_vers(enregistreur.beginRecording(SkRect::MakeXYWH(zone.x(), zone.y(), zone.width(), zone.height()), &arbre));
    page(surface);
    surface.detourne_vers(nullptr);
    auto const image = enregistreur.finishRecordingAsPicture();
    if (lecteur.mesure_flou().nombre != relectures)
        return false;
    if (!moteur.dessine(surface.sk_surface(), *image, SkIRect::MakeXYWH(zone.x(), zone.y(), zone.width(), zone.height()), fond.has_value() ? std::optional<SkColor> { *fond } : std::nullopt))
        return false;
    lecteur.compte_bandes();
    return true;
}

void ContextState::paint_current_display_list("""),
        ("    auto& canvas = surface.canvas();\n    auto save_count = canvas.save();\n    if (damage_rect.has_value()) {\n",
         "    // " + MARQUE + "\n"
         """    bool const sans_calque = damage_rect.has_value() && calque_de_page_inutile(*damage_rect);
    display_list_player.sans_calque_de_page(sans_calque);
    ScopeGuard const calque_de_retour = [&] { display_list_player.sans_calque_de_page(false); };
    if (auto const coupe = damage_rect.has_value() && !surface.skia_backend_context() ? coupe_avant_flou(*damage_rect, sans_calque) : Optional<Coupe> {}; coupe.has_value()) {
        auto const octets = m_display_list->command_bytes();
        bool const entiere = coupe->position == octets.size();
        auto joue = [&](Gfx::PaintingSurface& toile, ReadonlyBytes partie) {
            display_list_player.joue_seulement(partie);
            display_list_player.sans_calque_de_page(sans_calque);
            display_list_player.execute(*m_display_list, visual_context_tree_for_compositing(), m_display_list_resource_storage,
                m_scroll_state_snapshot, toile, &m_canvas_surface_registry, composited_context_resolver);
        };
        // Sans calque : la page commence par couvrir la zone d'une couleur opaque.
        if (dessine_en_bandes(display_list_player, surface, *damage_rect, sans_calque ? Optional<u32> {} : surface_clear_color, [&](Gfx::PaintingSurface& toile) {
                if (entiere)
                    paint_display_list(toile);
                else
                    joue(toile, octets.slice(0, coupe->position));
            })) {
            releve_les_couts(display_list_player, surface, *damage_rect, composited_context_resolver);
            if (!entiere) {
                auto& toile = surface.canvas();
                auto const etat = toile.save();
                toile.clipIRect(SkIRect::MakeXYWH(damage_rect->x(), damage_rect->y(), damage_rect->width(), damage_rect->height()));
                joue(surface, coupe->suite);
                m_viewport_scrollbar_controller.paint(surface, display_list_player, m_scroll_state_snapshot);
                toile.restoreToCount(etat);
            }
            return;
        }
        display_list_player.sans_calque_de_page(sans_calque);
    }

"""
         "    auto& canvas = surface.canvas();\n    auto save_count = canvas.save();\n    if (damage_rect.has_value()) {\n"),
        ("#include <AK/Math.h>\n", "#include <AK/Math.h>\n#include <AK/QuickSort.h>\n#include <AK/StringBuilder.h>\n#include <AK/Time.h>\n#include <LibGfx/Filter.h>\n#include <LibWeb/Painting/DisplayListCommand.h>\n"),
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
        u64 battements { 0 };
        u64 bloques { 0 };
        ContextState::Molette molette;
        u64 pixels { 0 };
        u64 pixels_page { 0 };
        i64 peinture_us { 0 };
        i64 peinture_pire_us { 0 };
        i64 ecart_pire_us { 0 };
        Optional<MonotonicTime> derniere;
        u64 flous { 0 };
        u64 flous_exacts { 0 };
        u64 bandes { 0 };
        u64 pixels_sous_video { 0 };
        i64 flou_us { 0 };
    };
    Cadence m_cadence;

    // Ce qu'il reste a parcourir des derniers crans de molette.
    struct DefilementDoux {
        Gfx::FloatPoint position;
        Gfx::FloatPoint reste;
        MonotonicTime dernier;
    };
    HashMap<Web::Compositor::CompositorContextId, DefilementDoux> m_defilements_doux;
    bool avance_defilement_doux(Web::Compositor::CompositorContextId, ContextState&);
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
         "                    // Video hors de l'ecran : rien a peindre, le battement continue seul.\n"
         "                    if (auto degat = context.video_damage_rect(handle, *rect); !degat.is_empty())\n"
         "                        schedule_present_frame(context_entry.key, context, ContextState::PendingFrame { *rect, degat });\n"
         "                }\n"),
        ("    auto composited_context_resolver = resolver_for(context_id);\n"
         "    auto prepared_frame = context.prepare_frame(*m_display_list_player, pending_frame, &composited_context_resolver);\n"
         "    if (!prepared_frame.has_value())\n        return;\n",
         "    auto composited_context_resolver = resolver_for(context_id);\n"
         "    auto const debut_peinture = MonotonicTime::now();\n"
         "    auto prepared_frame = context.prepare_frame(*m_display_list_player, pending_frame, &composited_context_resolver);\n"
         "    if (!prepared_frame.has_value()) {\n        ++m_cadence.refusees;\n        return;\n    }\n"
         "    note_image(context, pending_frame, debut_peinture);\n"),
        ("    m_contexts.remove(context_id);\n", "    m_contexts.remove(context_id);\n    m_defilements_doux.remove(context_id);\n"),
        ("    return apply_context_update_result(context_id, *context, context->async_scroll_by(position, delta));\n}\n",
         """    // BOUCHAUD_FLUIDITE_V1
    auto const periode = AK::Duration::from_microseconds(static_cast<i64>(1'000'000.0 / display_refresh_rate_for_context(*context)));
    auto& d = m_defilements_doux.ensure(context_id, [&] { return DefilementDoux { position, {}, MonotonicTime::now() - periode }; });
    // Sens inverse : l'elan precedent s'arrete.
    if (d.reste.y() * delta.y() < 0 || d.reste.x() * delta.x() < 0)
        d.reste = {};
    d.position = position;
    d.reste.translate_by(delta);
    return avance_defilement_doux(context_id, *context);
}

// Un cran deplace la page de 54 pixels. Applique d'un coup, il ne donne qu'une
// position par cran, quelle que soit la frequence de l'ecran. Chaque battement
// prend ici une part du reste : depart immediat, arret progressif, 95 % du
// chemin en 120 ms, et la somme des parts est exactement le chemin demande.
// Faux : la page veut traiter la molette elle-meme ; rien n'a bouge.
bool CompositorState::avance_defilement_doux(Web::Compositor::CompositorContextId context_id, ContextState& context)
{
    auto entree = m_defilements_doux.find(context_id);
    if (entree == m_defilements_doux.end())
        return false;
    auto& d = entree->value;
    auto const maintenant = MonotonicTime::now();
    auto const ecoule_ms = static_cast<double>((maintenant - d.dernier).to_microseconds()) / 1000.0;
    d.dernier = maintenant;
    auto const part = static_cast<float>(1.0 - AK::exp(-ecoule_ms / 40.0));
    auto prend = [&](float reste) {
        auto pas = AK::round(reste * part);
        return pas != 0 || reste == 0 ? pas : (AK::fabs(reste) <= 1 ? reste : (reste > 0 ? 1.f : -1.f));
    };
    Gfx::FloatPoint const pas { prend(d.reste.x()), prend(d.reste.y()) };
    auto const resultat = context.async_scroll_by(d.position, pas);
    auto const m = context.prend_molette();
    m_cadence.molette.page += m.page;
    m_cadence.molette.zone += m.zone;
    m_cadence.molette.butee += m.butee;
    m_cadence.molette.attente += m.attente;
    d.reste.translate_by(-pas.x(), -pas.y());
    // Refuse, ou bout de page : il n'y a plus rien a parcourir.
    if (!resultat.accepted || !resultat.frame_to_present.has_value() || d.reste.is_zero())
        m_defilements_doux.remove(context_id);
    if (resultat.frame_to_present.has_value())
        ++m_cadence.defilements;
    return apply_context_update_result(context_id, context, resultat);
}
"""),
        ("        auto has_active_smooth_scroll_animation_on_display = context.has_active_smooth_scroll_animations() && display_id_for_context(context) == display_id;\n        if (!context.has_pending",
         "        if (display_id_for_context(context) == display_id && m_defilements_doux.contains(context_id)) // " + MARQUE + "\n"
         "            avance_defilement_doux(context_id, context);\n"
         "        auto has_active_smooth_scroll_animation_on_display = context.has_active_smooth_scroll_animations() && display_id_for_context(context) == display_id;\n        if (!context.has_pending"),
        ("    update_video_sinks_for_display(display_id);\n\n    auto now = MonotonicTime::now();\n",
         "    update_video_sinks_for_display(display_id);\n    ++m_cadence.battements; // " + MARQUE + "\n\n    auto now = MonotonicTime::now();\n"),
        ("        if (!pending_present_frame.has_value()) {\n",
         "        if (!pending_present_frame.has_value()) {\n            ++m_cadence.bloques; // " + MARQUE + "\n"),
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
//   flou        flous d'arriere-plan, ceux restes en taille reelle, leur temps
//   ecart_pire  plus long delai entre deux trames : au-dela de deux periodes
//               d'ecran pendant une video ou un defilement, l'oeil le voit
//   refusees    trames remises a plus tard, faute de tampon rendu
//   molette_page, zone, butee, attente : voir ContextState::Molette
//   battements  creneaux de l'ecran servis ; bloques : ceux ou une trame attendait
//               encore un tampon. battements < ecran_hz : le fil a manque l'heure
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
    warnln("[LB:CADENCE] ecran_hz={:.1f} duree_ms={} images={} video={} defil={} refusees={} battements={} bloques={} surface_pct={} peinture_us={}/{} ecart_pire_us={} flous={} exacts={} flou_us={} bandes={} sous_video_kpx={} molette_page={} zone={} butee={} attente={}",
        context.display_refresh_rate(), ecoule_ms, c.images, c.videos, c.defilements, c.refusees, c.battements, c.bloques,
        c.pixels * 100 / max<u64>(1, c.pixels_page), c.peinture_us / static_cast<i64>(c.images), c.peinture_pire_us,
        c.ecart_pire_us, flou.nombre - c.flous, flou.exacts - c.flous_exacts, flou.duree_us - c.flou_us, flou.bandes - c.bandes,
        (flou.pixels_sous_video - c.pixels_sous_video) / c.images / 1000,
        c.molette.page, c.molette.zone, c.molette.butee, c.molette.attente);
    // Les calques d'effet qui coutent le plus, en pixels par image.
    if (auto calques = m_display_list_player->prend_calques(); !calques.is_empty()) {
        auto pixels = [](auto const& calque) { return static_cast<u64>(calque.taille.area()) * calque.nombre; };
        quick_sort(calques, [&](auto const& a, auto const& b) { return pixels(a) > pixels(b); });
        u64 nombre = 0, total = 0;
        for (auto const& calque : calques)
            nombre += calque.nombre, total += pixels(calque);
        StringBuilder grands;
        for (auto const& calque : calques.span().trim(6))
            grands.appendff(" {}x{}/{}%{}{}x{}", calque.taille.width(), calque.taille.height(), calque.opacite, calque.filtre ? "f"sv : ""sv, calque.borne ? ""sv : "!"sv, calque.nombre);
        warnln("[LB:CALQUES] par_image={} kpx={}{}", nombre / c.images, total / c.images / 1000, grands.string_view());
    }
    Cadence suivante;
    suivante.derniere = c.derniere;
    suivante.flous = flou.nombre;
    suivante.flous_exacts = flou.exacts;
    suivante.bandes = flou.bandes;
    suivante.pixels_sous_video = flou.pixels_sous_video;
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

for nom, cible in (("FlouReduit.h", "Libraries/LibGfx"), ("DessinParallele.h", "Services/Compositor"), ("InspectionDessin.cpp", "Services/Compositor"), ("OmbreTexte.h", "Libraries/LibWeb/Painting"), ("Repartition.h", "Services/Compositor")):
    (racine / cible / nom).write_text((Path(__file__).parent / "chrome" / nom).read_text(encoding="utf-8"), encoding="utf-8")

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
