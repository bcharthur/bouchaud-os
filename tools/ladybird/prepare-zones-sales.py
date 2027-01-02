#!/usr/bin/env python3
"""Ne redessiner que ce qui a change, meme en deux endroits eloignes.

BOUCHAUD_ZONES_SALES_V1

`compute_display_list_damage` rendait UN rectangle, et le Compositor y ajoutait celui de la
video. Un panneau anime a droite de la video faisait donc redessiner toute la page a chaque
image : 11,2 ms au lieu de 4,2 (`[LB:COUTS]`, Trigkey, 2026-12-31).

Le degat devient jusqu'a quatre rectangles disjoints (`chrome/ZonesSales.h`), du fil de la
page a la peinture. Chaque zone est dessinee comme l'etait l'unique : meme liste, meme
decoupe. S'il y en a plusieurs, celle qui touche un flou d'arriere-plan le prend en entier.
La fenetre recoit toujours le rectangle qui les englobe.

S'applique apres prepare-fluidite.py et prepare-video-tenue.py.
Ancres strictes, fail-closed, idempotent.
"""
import sys
from pathlib import Path

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_ZONES_SALES_V1"
INCLUSION = "#include <LibGfx/ZonesSales.h> // " + MARQUE + "\n"
IPC_AVANT = "Gfx::IntRect viewport_rect, Gfx::IntRect damage_rect)"
IPC_APRES = "Gfx::IntRect viewport_rect, Vector<Gfx::IntRect> const& zones)"
CTX = "Web::Compositor::CompositorContextId"

PEINTURE = ("    paint_current_display_list(display_list_player, back_store, composited_context_resolver, render_target->damage_rect);\n",
            "    for (auto const& zone : zones_a_peindre(render_target->damage_rect).zones()) // " + MARQUE + "\n"
            "        paint_current_display_list(display_list_player, back_store, composited_context_resolver, zone);\n")

# fichier -> [(avant, apres, nombre)]
MODIFICATIONS = {
    "Libraries/LibWeb/Painting/DisplayListDamage.h": [
        ("#include <LibGfx/Rect.h>\n", "#include <LibGfx/Rect.h>\n" + INCLUSION, 1),
        ("    Gfx::IntRect viewport_rect);\n", "    Gfx::IntRect viewport_rect,\n    Gfx::ZonesSales* zones = nullptr);\n", 1),
    ],
    "Libraries/LibWeb/Painting/DisplayListDamage.cpp": [
        ("    ScrollStateSnapshot const& new_scroll_state,\n    Gfx::IntRect viewport_rect)\n{\n",
         "    ScrollStateSnapshot const& new_scroll_state,\n    Gfx::IntRect viewport_rect,\n    Gfx::ZonesSales* zones) // " + MARQUE + "\n{\n", 1),
        ("        auto command_damage = Gfx::enclosing_int_rect(transformed_rect);\n",
         "        auto command_damage = Gfx::enclosing_int_rect(transformed_rect);\n        if (zones)\n            zones->unite(command_damage);\n", 1),
        ("    damage_rect->inflate(1, 1, 1, 1);\n    damage_rect->intersect(viewport_rect);\n",
         "    damage_rect->inflate(1, 1, 1, 1);\n    damage_rect->intersect(viewport_rect);\n    if (zones)\n        zones->borde(viewport_rect, 1);\n", 1),
    ],
    "Libraries/LibWeb/HTML/LocalNavigable.h": [
        ("bool record_display_list_and_scroll_state(PaintConfig, Gfx::IntRect* damage_rect = nullptr);",
         "bool record_display_list_and_scroll_state(PaintConfig, Gfx::ZonesSales* damage = nullptr); // " + MARQUE, 1),
        ("#include <LibWeb/", INCLUSION + "#include <LibWeb/", 0),
    ],
    "Libraries/LibWeb/HTML/LocalNavigable.cpp": [
        ("record_display_list_and_scroll_state(PaintConfig paint_config, Gfx::IntRect* damage_rect)",
         "record_display_list_and_scroll_state(PaintConfig paint_config, Gfx::ZonesSales* damage) // " + MARQUE, 1),
        ("    if (damage_rect)\n        *damage_rect = surface_rect;\n", "    if (damage)\n        *damage = surface_rect;\n", 1),
        ("        if (damage_rect\n", "        if (damage\n", 1),
        ("            auto computed_damage = Painting::compute_display_list_damage(\n",
         "            Gfx::ZonesSales zones;\n            auto computed_damage = Painting::compute_display_list_damage(\n", 1),
        ("                surface_rect);\n            if (computed_damage.has_value())\n                *damage_rect = *computed_damage;\n",
         "                surface_rect,\n                &zones);\n            if (computed_damage.has_value())\n                *damage = zones;\n", 1),
        ("    Gfx::IntRect damage_rect;\n    if (!record_display_list_and_scroll_state(paint_config, &damage_rect))\n",
         "    Gfx::ZonesSales damage;\n    if (!record_display_list_and_scroll_state(paint_config, &damage))\n", 1),
        ("    compositor_context().present_frame(viewport_rect, damage_rect);\n",
         "    Vector<Gfx::IntRect> zones;\n    for (auto const& zone : damage.zones())\n        zones.append(zone);\n"
         "    compositor_context().present_frame(viewport_rect, zones);\n", 1),
    ],
    "Libraries/LibWeb/Compositor/CompositorHost.h": [
        ("    void present_frame(" + IPC_AVANT, "    // " + MARQUE + "\n    void present_frame(" + IPC_APRES, 1),
        ("present_frame(CompositorContextId, " + IPC_AVANT, "present_frame(CompositorContextId, " + IPC_APRES, 1),
    ],
    "Libraries/LibWeb/Compositor/CompositorHost.cpp": [
        ("::present_frame(" + IPC_AVANT, "::present_frame(" + IPC_APRES + " // " + MARQUE, 1),
        ("present_frame(m_context_id, viewport_rect, damage_rect);", "present_frame(m_context_id, viewport_rect, zones);", 1),
    ],
    "Libraries/LibWebView/CompositorHostBase.h": [
        ("    virtual void present_frame(" + CTX + ", " + IPC_AVANT, "    // " + MARQUE + "\n    virtual void present_frame(" + CTX + ", " + IPC_APRES, 1),
    ],
    "Libraries/LibWebView/CompositorHostBase.cpp": [
        ("::present_frame(" + CTX + " context_id, " + IPC_AVANT, "::present_frame(" + CTX + " context_id, " + IPC_APRES + " // " + MARQUE, 1),
        ("connection->present_frame(context_id, viewport_rect, damage_rect);", "connection->present_frame(context_id, viewport_rect, zones);", 1),
    ],
    "Libraries/LibWebView/CompositorConnection.h": [
        ("    void present_frame(" + CTX + ", " + IPC_AVANT, "    // " + MARQUE + "\n    void present_frame(" + CTX + ", " + IPC_APRES, 1),
    ],
    "Libraries/LibWebView/CompositorConnection.cpp": [
        ("::present_frame(" + CTX + " context_id, " + IPC_AVANT, "::present_frame(" + CTX + " context_id, " + IPC_APRES + " // " + MARQUE, 1),
        ("async_present_frame(context_id, viewport_rect, damage_rect);", "async_present_frame(context_id, viewport_rect, zones);", 1),
    ],
    "Services/Compositor/CompositorWebContentServer.ipc": [
        ("    present_frame(" + CTX + " context_id, Gfx::IntRect viewport_rect, Gfx::IntRect damage_rect) =|",
         "    // " + MARQUE + "\n    present_frame(" + CTX + " context_id, Gfx::IntRect viewport_rect, Vector<Gfx::IntRect> zones) =|", 1),
    ],
    "Services/Compositor/ConnectionFromWebContent.h": [
        ("    virtual void present_frame(" + CTX + ", Gfx::IntRect viewport_rect, Gfx::IntRect damage_rect) override;",
         "    // " + MARQUE + "\n    virtual void present_frame(" + CTX + ", Gfx::IntRect viewport_rect, Vector<Gfx::IntRect> zones) override;", 1),
    ],
    "Services/Compositor/ConnectionFromWebContent.cpp": [
        ("::present_frame(" + CTX + " context_id, " + IPC_AVANT, "::present_frame(" + CTX + " context_id, Gfx::IntRect viewport_rect, Vector<Gfx::IntRect> zones) // " + MARQUE, 1),
        ("m_compositor_state->present_frame(context_id, viewport_rect, damage_rect);", "m_compositor_state->present_frame(context_id, viewport_rect, zones);", 1),
    ],
    "Services/Compositor/CompositorState.h": [
        ("    void present_frame(" + CTX + ", " + IPC_AVANT, "    // " + MARQUE + "\n    void present_frame(" + CTX + ", " + IPC_APRES, 1),
    ],
    "Services/Compositor/CompositorState.cpp": [
        ("::present_frame(" + CTX + " context_id, " + IPC_AVANT, "::present_frame(" + CTX + " context_id, " + IPC_APRES + " // " + MARQUE, 1),
        ("    damage_rect.intersect({ {}, viewport_rect.size() });\n    schedule_present_frame(context_id, *context, ContextState::PendingFrame { viewport_rect, damage_rect });\n",
         "    // La page n'est pas de confiance : au-dela de ce qu'elle doit envoyer, tout est a refaire.\n"
         "    Gfx::IntRect const page { {}, viewport_rect.size() };\n"
         "    Gfx::ZonesSales damage;\n"
         "    if (zones.size() > Gfx::ZonesSales::MAXIMUM)\n        damage.unite(page);\n"
         "    else\n        for (auto zone : zones) {\n            zone.intersect(page);\n            damage.unite(zone);\n        }\n"
         "    schedule_present_frame(context_id, *context, ContextState::PendingFrame { viewport_rect, damage });\n", 1),
        ("pending_frame.viewport_rect, pending_frame.damage_rect, prepared_frame->bitmap_id", "pending_frame.viewport_rect, pending_frame.damage_rect.englobe(), prepared_frame->bitmap_id", 1),
        ("static_cast<u64>(trame.damage_rect.width()) * trame.damage_rect.height()", "trame.damage_rect.aire()", 1),
    ],
    "Services/Compositor/BackingStoreManager.h": [
        ("#include <LibGfx/Size.h>\n", "#include <LibGfx/Size.h>\n" + INCLUSION, 1),
        ("        Gfx::IntRect damage_rect;\n", "        Gfx::ZonesSales damage_rect;\n", 1),
        ("        Gfx::IntRect accumulated_damage;\n", "        Gfx::ZonesSales accumulated_damage;\n", 1),
        ("acquire_render_target(Gfx::IntRect frame_damage);", "acquire_render_target(Gfx::ZonesSales const& frame_damage);", 1),
    ],
    "Services/Compositor/BackingStoreManager.cpp": [
        ("acquire_render_target(Gfx::IntRect frame_damage)\n", "acquire_render_target(Gfx::ZonesSales const& frame_damage) // " + MARQUE + "\n", 1),
    ],
    "Services/Compositor/ContextState.h": [
        ("        Gfx::IntRect damage_rect;\n", "        Gfx::ZonesSales damage_rect; // " + MARQUE + "\n", 1),
        ("    Gfx::IntRect video_damage_rect(Media::VideoSinkHandle, Gfx::IntRect viewport_rect) const;\n",
         "    Gfx::IntRect video_damage_rect(Media::VideoSinkHandle, Gfx::IntRect viewport_rect) const;\n"
         "    Optional<Vector<Gfx::IntRect, 8>> lectures_des_flous() const;\n"
         "    Gfx::ZonesSales zones_a_peindre(Gfx::ZonesSales const&) const;\n", 1),
    ],
    "Services/Compositor/ContextState.cpp": [
        PEINTURE + (2,),
        ("Optional<ContextState::PreparedFrame> ContextState::prepare_frame(",
         "// " + MARQUE + " : ce que lisent les flous d'arriere-plan, en points de l'ecran. Rien : inconnu.\n"
         "Optional<Vector<Gfx::IntRect, 8>> ContextState::lectures_des_flous() const\n{\n"
         "    using namespace Web::Painting;\n"
         "    auto const& arbre = visual_context_tree_for_compositing();\n"
         "    Vector<Gfx::IntRect, 8> lectures;\n"
         "    bool inconnu = false;\n"
         "    m_display_list->for_each_command_header([&](DisplayListCommandHeader const& entete, ReadonlyBytes charge) {\n"
         "        if (inconnu || entete.type != DisplayListCommandType::ApplyBackdropFilter)\n            return;\n"
         "        auto const commande = read_display_list_object<ApplyBackdropFilter>(charge);\n"
         "        if (!commande.has_backdrop_filter)\n            return;\n"
         "        auto rect = arbre.transform_rect_to_viewport(entete.context_index, entete.bounding_rect.to_type<float>(), m_scroll_state_snapshot);\n"
         "        if (!isfinite(rect.x()) || !isfinite(rect.y()) || !isfinite(rect.width()) || !isfinite(rect.height())) {\n"
         "            inconnu = true;\n            return;\n        }\n"
         "        rect.intersect(Gfx::FloatRect { -16384, -16384, 49152, 49152 });\n"
         "        auto const ecran = Gfx::enclosing_int_rect(rect).inflated(2, 2);\n"
         "        auto const filtre = Gfx::to_skia_image_filter(Gfx::deserialize_filter(\n"
         "            charge.slice(commande.backdrop_filter_data.offset, commande.backdrop_filter_data.size),\n"
         "            [&](u64 image_id) { return m_display_list_resource_storage.image_frame(ImageFrameResourceId { image_id }); }));\n"
         "        if (!filtre) {\n            inconnu = true;\n            return;\n        }\n"
         "        auto const lu = filtre->filterBounds(SkIRect::MakeXYWH(ecran.x(), ecran.y(), ecran.width(), ecran.height()),\n"
         "            SkMatrix::I(), SkImageFilter::kReverse_MapDirection);\n"
         "        // Le flou reduit lit par blocs entiers.\n"
         "        lectures.append(ecran.united(Gfx::IntRect { lu.x(), lu.y(), lu.width(), lu.height() }.inflated(32, 32)));\n"
         "    });\n"
         "    if (inconnu)\n        return {};\n    return lectures;\n}\n\n"
         "// Une zone seule se dessine telle quelle. A plusieurs, un flou lirait ce que les autres\n"
         "// n'ont pas encore redessine : celle qui le touche le prend en entier.\n"
         "Gfx::ZonesSales ContextState::zones_a_peindre(Gfx::ZonesSales const& degat) const\n{\n"
         "    if (degat.nombre() < 2)\n        return degat;\n"
         "    auto const lectures = lectures_des_flous();\n"
         "    if (!lectures.has_value())\n        return degat.englobe();\n"
         "    auto zones = degat;\n"
         "    zones.prend_en_entier(*lectures, { {}, m_viewport_size.is_empty() ? degat.englobe().size() : m_viewport_size });\n"
         "    return zones;\n}\n\n"
         "Optional<ContextState::PreparedFrame> ContextState::prepare_frame(", 1),
    ],
}

entete = racine / "Libraries/LibGfx/ZonesSales.h"
entete.write_text((Path(__file__).parent / "chrome/ZonesSales.h").read_text(encoding="utf-8"), encoding="utf-8")

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for avant, apres, nombre in remplacements:
        # Zero : une inclusion, posee devant la premiere de sa famille.
        trouve = texte.count(avant)
        if (trouve == 0) if nombre == 0 else (trouve != nombre):
            raise SystemExit(f"zones sales : ancre {trouve} fois au lieu de {nombre} dans {nom} : {avant.strip()[:90]!r}")
        texte = texte.replace(avant, apres, 1 if nombre == 0 else nombre)
    if MARQUE not in texte:
        texte = "// " + MARQUE + "\n" + texte
    fichier.write_text(texte, encoding="utf-8")
