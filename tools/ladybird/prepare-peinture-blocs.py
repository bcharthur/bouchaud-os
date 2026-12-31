#!/usr/bin/env python3
"""BOUCHAUD_PEINTURE_BLOCS_V1 -- un sous-arbre inchange est repris d'un bloc.

Releve sur le Trigkey le 2026-12-22, page YouTube au repos : 45 ms de fil
principal par rendu, 95 % d'occupation, pour une seule petite image animee. Le
cache de peinture de LibWeb est par element : rien n'est redessine, mais la page
entiere est reparcourue quatre a six fois par rendu pour le constater.

Chaque element garde donc, par phase de peinture, la plage de commandes de TOUS
ses descendants. Tant qu'aucun n'a ete invalide, la plage est recopiee d'un bloc.

Ce qui invalide un bloc :
  - un descendant invalide (`invalidate_paint_cache` remonte jusqu'a la racine) ;
  - un ordre de peinture reconstruit (mise en page, z-index, position) ;
  - un arbre de contextes visuels de forme differente, ou renumerote ;
  - toute demande de repeinture qui ne designe pas un element precis ;
  - un masque ou un fond fixe dans le sous-arbre : jamais repris d'un bloc.

Defaut d'origine corrige au passage, trouve par l'oracle : le fond de la racine
couvrait la zone visible au moment du dessin et restait en cache apres un
defilement. Il couvre maintenant toute la page, sans cache.

Une mise en page PARTIELLE ne reconstruit que ce qu'elle touche. Relevee sur le
Trigkey le 2026-12-31, video YouTube agrandie, commandes visibles : une petite
mise en page par image refaisait l'ordre de peinture de tout le document, donc
tous les blocs, soit 19 ms par image et 97 % du fil de la page. Seul est refait
le contexte d'empilement qui entoure la racine de cette mise en page ; les blocs
qui contiennent cette racine sont perimes, les autres restent vrais.

Un bloc recopie laisse les caches de ses elements dates d'un ancien rendu. Le
bloc retient ou ses elements ont ete enregistres (`interieur`) : quand il faut y
redescendre, leurs plages se retrouvent par simple decalage.

`LADYBIRD_VERIFY_DISPLAY_LIST_CACHE` (oracle d'origine) compare aussi les blocs a
un enregistrement neuf.

Ancres strictes, fail-closed, idempotent.

    prepare-peinture-blocs.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-peinture-blocs.py <ladybird-worktree>")

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_PEINTURE_BLOCS_V1"
P = "Libraries/LibWeb/Painting/"

MODIFICATIONS = {
    P + "DisplayListRecordingContext.h": [
        ("namespace Web {\n\nclass WEB_API DisplayListRecordingContext {\n",
         """namespace Web::Painting {

// BOUCHAUD_PEINTURE_BLOCS_V1 : ou se trouvent, dans la liste source, les plages
// que les elements d'un bloc ont enregistrees dans une liste plus ancienne.
struct DecalageBloc {
    struct Voie {
        u64 ancienne_liste { 0 };
        u32 debut { 0 };
        u32 taille { 0 };
        u32 debut_source { 0 };

        // Rend faux si la plage n'a pas ete enregistree dans ce bloc.
        bool traduit(u64 liste, u32& position, u32 longueur) const
        {
            if (!ancienne_liste || liste != ancienne_liste || position < debut
                || static_cast<u64>(position) + longueur > static_cast<u64>(debut) + taille)
                return false;
            position = position - debut + debut_source;
            return true;
        }
    };
    Voie commandes;
    Voie zones;
};

}

namespace Web {

class WEB_API DisplayListRecordingContext {
"""),
        ("    Painting::HitTestDisplayList const* hit_test_item_cache_source() const { return m_hit_test_item_cache_source; }\n",
         """    Painting::HitTestDisplayList const* hit_test_item_cache_source() const { return m_hit_test_item_cache_source; }

    // BOUCHAUD_PEINTURE_BLOCS_V1 : zero, les blocs ne servent pas a cet enregistrement.
    u64 epoque_blocs() const { return m_epoque_blocs; }
    void set_epoque_blocs(u64 epoque) { m_epoque_blocs = epoque; }
    Painting::DecalageBloc m_decalage_bloc;
    bool m_bloc_refuse { false };
"""),
        ("    Painting::PaintCommandCacheMode m_paint_command_cache_mode { Painting::PaintCommandCacheMode::ReadOnly };\n",
         "    u64 m_epoque_blocs { 0 };\n"
         "    Painting::PaintCommandCacheMode m_paint_command_cache_mode { Painting::PaintCommandCacheMode::ReadOnly };\n"),
    ],
    P + "Paintable.h": [
        ("    void invalidate_paint_cache() const;\n",
         """    void invalidate_paint_cache() const;

    // BOUCHAUD_PEINTURE_BLOCS_V1 : les commandes de tous les descendants, pour une phase.
    struct BlocPeinture {
        // Ou est le bloc aujourd'hui.
        u64 liste { 0 };
        u64 liste_zones { 0 };
        DisplayListCommandRange commandes;
        u32 zones_debut { 0 };
        u32 zones_nombre { 0 };
        // Ou etait-il quand ses elements ont ete enregistres un par un.
        u64 interieur_liste { 0 };
        u64 interieur_liste_zones { 0 };
        u32 interieur_commandes { 0 };
        u32 interieur_zones { 0 };
        u64 epoque { 0 };
        bool perime { true };
    };
    static constexpr size_t phases_de_bloc = 4;
    BlocPeinture& bloc_peinture(size_t phase) const;
    void perime_blocs() const;

    // Un bloc garde les numeros de contexte de ses elements : ils ne doivent pas bouger.
    struct NumerosDeContexte {
        VisualContextIndex soi, descendants, defilement;
        bool operator==(NumerosDeContexte const&) const = default;
    };
    NumerosDeContexte numeros_de_contexte() const { return { m_accumulated_visual_context_index, m_accumulated_visual_context_for_descendants_index, m_own_scroll_node_index }; }
    // Rend vrai s'ils etaient deja poses.
    bool pose_contextes()
    {
        bool const avant = m_contextes_poses;
        m_contextes_poses = true;
        return avant;
    }
"""),
        ("    bool m_inline : 1 { false };\n", "    bool m_inline : 1 { false };\n    bool m_contextes_poses : 1 { false }; // " + MARQUE + "\n"),
        ("    Optional<CachedCommandRange> valid_cached_commands(PaintPhase, u64 source_display_list_id, bool phase_has_empty_effective_clip) const;\n",
         "    Optional<CachedCommandRange> valid_cached_commands(PaintPhase, u64 source_display_list_id, bool phase_has_empty_effective_clip, DecalageBloc const&) const;\n"),
        ("    Optional<HitTestItemRange> valid_cached_hit_test_items(PaintPhase, u64 source_hit_test_display_list_id) const;\n",
         "    Optional<HitTestItemRange> valid_cached_hit_test_items(PaintPhase, u64 source_hit_test_display_list_id, DecalageBloc const&) const;\n"),
        ("    mutable OwnPtr<CachedPaintData> m_cached_paint_data;\n",
         "    mutable OwnPtr<CachedPaintData> m_cached_paint_data;\n"
         "    mutable OwnPtr<Array<BlocPeinture, phases_de_bloc>> m_blocs_peinture; // " + MARQUE + "\n"),
        ("namespace Web::Painting {\n", "namespace Web::Painting {\n\nstruct DecalageBloc; // " + MARQUE + "\n"),
    ],
    P + "Paintable.cpp": [
        ("    m_fixed_background_visual_context = {};\n\n", "    m_fixed_background_visual_context = {};\n    m_contextes_poses = false;\n\n"),
        ("            canvas_rect.unite(overflow_rect.value());\n        resolved_background.background_rect",
         "            canvas_rect.unite(overflow_rect.value());\n"
         "        // Le compositeur defile sans nous : couvrir des maintenant toute la page.\n"
         "        if (auto page = document().paintable()) {\n"
         "            if (auto overflow_rect = page->scrollable_overflow_rect(); overflow_rect.has_value())\n"
         "                canvas_rect.unite(overflow_rect.value());\n"
         "        }\n"
         "        resolved_background.background_rect"),
        ("Optional<Paintable::CachedCommandRange> Paintable::valid_cached_commands(PaintPhase phase, u64 source_display_list_id, bool phase_has_empty_effective_clip) const\n",
         "Optional<Paintable::CachedCommandRange> Paintable::valid_cached_commands(PaintPhase phase, u64 source_display_list_id, bool phase_has_empty_effective_clip, DecalageBloc const& decalage) const\n"),
        ("    if (entry.source_display_list_id != source_display_list_id\n"
         "        || entry.captured_under_empty_effective_clip != phase_has_empty_effective_clip)\n        return {};\n"
         "    return CachedCommandRange { entry.range, entry.recorded_context_index };\n",
         "    if (entry.captured_under_empty_effective_clip != phase_has_empty_effective_clip)\n        return {};\n"
         "    auto range = entry.range; // " + MARQUE + "\n"
         "    if (entry.source_display_list_id != source_display_list_id\n"
         "        && !decalage.commandes.traduit(entry.source_display_list_id, range.offset, range.size))\n        return {};\n"
         "    return CachedCommandRange { range, entry.recorded_context_index };\n"),
        ("void Paintable::invalidate_paint_cache() const\n{\n    m_cached_paint_data = nullptr;\n}\n",
         """void Paintable::invalidate_paint_cache() const
{
    m_cached_paint_data = nullptr;
    // BOUCHAUD_PEINTURE_BLOCS_V1 : tout bloc qui contient cet element est a refaire.
    for (auto const* ancetre = this; ancetre; ancetre = ancetre->parent())
        ancetre->perime_blocs();
}

Paintable::BlocPeinture& Paintable::bloc_peinture(size_t phase) const
{
    if (!m_blocs_peinture)
        m_blocs_peinture = make<Array<BlocPeinture, phases_de_bloc>>();
    return (*m_blocs_peinture)[phase];
}

// Le bloc reste localisable : ses elements s'en servent pour retrouver leurs plages.
void Paintable::perime_blocs() const
{
    if (!m_blocs_peinture)
        return;
    for (auto& bloc : *m_blocs_peinture)
        bloc.perime = true;
}
"""),
        ("Optional<Paintable::HitTestItemRange> Paintable::valid_cached_hit_test_items(PaintPhase phase, u64 source_hit_test_display_list_id) const\n",
         "Optional<Paintable::HitTestItemRange> Paintable::valid_cached_hit_test_items(PaintPhase phase, u64 source_hit_test_display_list_id, DecalageBloc const& decalage) const\n"),
        ("    if (entry.source_hit_test_display_list_id != source_hit_test_display_list_id\n"
         "        || entry.recorded_context_index != accumulated_visual_context_index()\n",
         "    if (entry.recorded_context_index != accumulated_visual_context_index()\n"),
        ("accumulated_visual_context_for_descendants_index())\n        return {};\n    return entry.range;\n",
         "accumulated_visual_context_for_descendants_index())\n        return {};\n"
         "    auto range = entry.range; // " + MARQUE + "\n"
         "    if (entry.source_hit_test_display_list_id != source_hit_test_display_list_id\n"
         "        && !decalage.zones.traduit(entry.source_hit_test_display_list_id, range.start, range.count))\n        return {};\n"
         "    return range;\n"),
        ("    document().set_needs_repaint(Badge<Painting::Paintable> {}, should_invalidate_display_list);\n}\n",
         "    document().repeint_un_element(Badge<Painting::Paintable> {}, should_invalidate_display_list); // " + MARQUE + "\n}\n"),
    ],
    P + "ViewportPaintable.h": [
        ("    void invalidate_all_cached_paint();\n",
         "    void invalidate_all_cached_paint();\n"
         "    // " + MARQUE + " : change quand un arbre visuel n'a plus la meme forme, ou les memes numeros.\n"
         "    u64 constructions_arbre_visuel() const { return m_arbres_visuels_differents; }\n"
         "    void contexte_a_refaire(Paintable& boite) { m_contextes_a_refaire.append(boite); }\n"
         "    void contextes_renumerotes() { m_contextes_renumerotes = true; }\n"),
        ("    void build_stacking_context_tree();\n",
         "    void build_stacking_context_tree(bool perime = true);\n"
         "    bool refait_contexte(Paintable&);\n"
         "    void range_les_descendants(Paintable&, bool perime);\n"
         "    Vector<WeakPtr<Paintable>> m_contextes_a_refaire;\n"
         "    u64 m_arbres_visuels_differents { 0 };\n"
         "    bool m_contextes_renumerotes { false };\n"),
    ],
    P + "ViewportPaintable.cpp": [
        ("    if (stacking_context())\n        return;\n    build_stacking_context_tree();\n}\n\n"
         "void ViewportPaintable::build_stacking_context_tree()\n{\n"
         "    set_stacking_context(StackingContext::create(*this, nullptr, 0));\n\n"
         "    Vector<PaintableWithLines*> blocks_with_inline_box_pieces;\n    size_t index_in_tree_order = 1;\n"
         "    for_each_in_subtree_of_type<Paintable>([&](auto& paintable_box) {\n"
         "        paintable_box.invalidate_stacking_context();\n",
         """    // BOUCHAUD_PEINTURE_BLOCS_V1
    auto a_refaire = move(m_contextes_a_refaire);
    m_contextes_a_refaire.clear();
    if (!stacking_context()) {
        build_stacking_context_tree();
        return;
    }
    for (auto const& faible : a_refaire) {
        auto boite = faible.strong_ref();
        if (!boite || !refait_contexte(*boite)) {
            build_stacking_context_tree();
            return;
        }
    }
    if (!a_refaire.is_empty() && Core::Environment::has("LADYBIRD_VERIFY_DISPLAY_LIST_CACHE"sv)) [[unlikely]] {
        StringBuilder partiel, entier;
        stacking_context()->dump(partiel);
        build_stacking_context_tree(false);
        stacking_context()->dump(entier);
        VERIFY(partiel.string_view() == entier.string_view());
    }
}

// Refait ce seul contexte, a sa place dans son parent. Faux : tout est a refaire.
bool ViewportPaintable::refait_contexte(Paintable& boite)
{
    auto const ancien = boite.stacking_context();
    auto parent = ancien ? ancien->parent() : RefPtr<StackingContext> {};
    if (!parent)
        return false;
    auto const place = parent->m_children.find_first_index_if([&](auto const& enfant) { return enfant.ptr() == ancien.ptr(); });
    if (!place.has_value())
        return false;
    auto neuf = adopt_ref(*new StackingContext(boite, parent, ancien->m_index_in_tree_order));
    parent->m_children[*place] = neuf;
    boite.set_stacking_context(neuf);
    range_les_descendants(boite, false);
    neuf->sort();
    if (auto* lignes = as_if<PaintableWithLines>(boite); lignes && !lignes->inline_box_pieces().is_empty())
        lignes->assign_fragment_ownership();
    return true;
}

void ViewportPaintable::build_stacking_context_tree(bool perime)
{
    set_stacking_context(StackingContext::create(*this, nullptr, 0));
    if (perime)
        perime_blocs(); // l'ordre de peinture change
    range_les_descendants(*this, perime);
    stacking_context()->sort();
}

// Donne a chaque descendant de `racine` son contexte, et le range dans celui qui l'entoure.
void ViewportPaintable::range_les_descendants(Paintable& racine, bool perime)
{
    Vector<PaintableWithLines*> blocks_with_inline_box_pieces;
    size_t index_in_tree_order = 1;
    racine.for_each_in_subtree_of_type<Paintable>([&](auto& paintable_box) {
        paintable_box.invalidate_stacking_context();
        if (perime)
            paintable_box.perime_blocs();
"""),
        ("    stacking_context()->sort();\n\n    for (auto* block : blocks_with_inline_box_pieces)\n        block->assign_fragment_ownership();\n}\n",
         "    for (auto* block : blocks_with_inline_box_pieces)\n        block->assign_fragment_ownership();\n}\n"),
        ("    auto visual_context_tree = build_accumulated_visual_context_tree(*this);\n",
         "    m_contextes_renumerotes = false; // " + MARQUE + "\n"
         "    auto visual_context_tree = build_accumulated_visual_context_tree(*this);\n"),
        ("    if (is_compatible) {\n        visual_context_tree.reuse_version_from(",
         "    if (!is_compatible || m_contextes_renumerotes)\n        ++m_arbres_visuels_differents;\n"
         "    if (is_compatible) {\n        visual_context_tree.reuse_version_from("),
        ("#include <LibWeb/DOM/Document.h>\n", "#include <LibCore/Environment.h>\n#include <LibWeb/DOM/Document.h>\n"),
    ],
    P + "AccumulatedVisualContext.cpp": [
        ("        auto& layout_node = paintable_box.layout_node();\n\n        paintable_box.set_enclosing_scroll_node_index({});\n",
         "        auto& layout_node = paintable_box.layout_node();\n"
         "        auto const numeros = paintable_box.numeros_de_contexte(); // " + MARQUE + "\n\n"
         "        paintable_box.set_enclosing_scroll_node_index({});\n"),
        ("        paintable_box.set_visual_context_node_range(first_visual_context_node_index, visual_context_tree.nodes().size());\n"
         "        auto absolute_position_nearest_scroll_nodes",
         "        paintable_box.set_visual_context_node_range(first_visual_context_node_index, visual_context_tree.nodes().size());\n"
         "        // Une boite que la mise en page vient de refaire n'etait dans aucun bloc.\n"
         "        if (paintable_box.pose_contextes() && paintable_box.numeros_de_contexte() != numeros)\n"
         "            viewport_paintable.contextes_renumerotes();\n"
         "        auto absolute_position_nearest_scroll_nodes"),
    ],
    "Libraries/LibWeb/Layout/LayoutRustBridge.cpp": [
        ("    root.document().invalidate_stacking_context_tree();\n",
         "    root.document().perime_autour(root); // " + MARQUE + "\n"),
        ("    box.document().invalidate_stacking_context_tree();\n",
         "    box.document().perime_autour(box);\n"),
    ],
    P + "HitTestDisplayList.cpp": [
        ("        // SVG subtrees are recorded outside per-paintable captures, so path-bearing items are never spliced.\n"
         "        VERIFY(!spliced_item.path.has_value());\n",
         "        // " + MARQUE + " : un bloc reprend aussi les sous-arbres SVG, traces compris.\n"),
    ],
    P + "StackingContext.h": [
        ("    static void paint_descendants(DisplayListRecordingContext&, Paintable const&, StackingContextPaintPhase);\n",
         "    static void paint_descendants(DisplayListRecordingContext&, Paintable const&, StackingContextPaintPhase);\n"
         "    static void parcourt_descendants(DisplayListRecordingContext&, Paintable const&, StackingContextPaintPhase); // " + MARQUE + "\n"),
    ],
    P + "StackingContext.cpp": [
        ("            ? paintable.valid_cached_hit_test_items(phase, item_cache_source->id())\n",
         "            ? paintable.valid_cached_hit_test_items(phase, item_cache_source->id(), context.m_decalage_bloc) // " + MARQUE + "\n"),
        ("        ? paintable.valid_cached_commands(phase, cache_source_display_list->id(), phase_has_empty_effective_clip)\n",
         "        ? paintable.valid_cached_commands(phase, cache_source_display_list->id(), phase_has_empty_effective_clip, context.m_decalage_bloc)\n"),
        ("    bool const skip_cache = paintable.fixed_background_visual_context().has_value();\n",
         "    // Le fond de la racine depend de la zone visible et de toute la page : jamais en cache.\n"
         "    bool const skip_cache = paintable.fixed_background_visual_context().has_value()\n"
         "        || (phase == PaintPhase::Background && paintable.layout_node().is_root_element());\n"
         "    if (skip_cache)\n        context.m_bloc_refuse = true;\n"),
        ("void StackingContext::paint_descendants(DisplayListRecordingContext& context, Paintable const& paintable, StackingContextPaintPhase phase)\n{\n",
         """static void verifie_bloc(DisplayListRecordingContext& context, Paintable const& paintable, StackingContext::StackingContextPaintPhase phase, DisplayListCommandRange commandes, Paintable::HitTestItemRange zones)
{
    auto& recorder = context.display_list_recorder();
    auto const& arbre = recorder.visual_context_tree();
    auto liste = DisplayList::create(arbre);
    auto liste_zones = HitTestDisplayList::create(arbre.version());
    DisplayListRecorder neuf(liste, arbre, recorder.resource_storage());
    auto contexte = context.clone(neuf, liste_zones.ptr());
    StackingContext::parcourt_descendants(contexte, paintable, phase);

    auto repris = recorder.display_list().command_bytes().slice(commandes.offset, commandes.size);
    auto refait = liste->command_bytes();
    auto& ressources = recorder.resource_storage();
    // Les listes imbriquees recoivent un numero neuf a chaque enregistrement.
    if (ressources.collect_referenced_resources(repris).display_lists.is_empty()
        && ressources.collect_referenced_resources(refait).display_lists.is_empty()
        && dump_commands_for_cache_verification(repris) != dump_commands_for_cache_verification(refait)) {
        dbgln("[LB:BLOC] ECART commandes {} phase={}", paintable.layout_node().debug_description(), to_underlying(phase));
        VERIFY_NOT_REACHED();
    }
    context.hit_test_display_list()->verify_cached_items_match_fresh_recording(zones, *liste_zones, paintable, PaintPhase::Foreground);
}

// BOUCHAUD_PEINTURE_BLOCS_V1
void StackingContext::paint_descendants(DisplayListRecordingContext& context, Paintable const& paintable, StackingContextPaintPhase phase)
{
    if (!paintable.first_child())
        return;
    auto* zones = context.hit_test_display_list();
    if (!context.epoque_blocs() || !zones) {
        parcourt_descendants(context, paintable, phase);
        return;
    }

    auto& recorder = context.display_list_recorder();
    auto const* source = context.paint_command_cache_source_display_list();
    if (source && source->compatible_visual_context_tree_version() != recorder.visual_context_tree().version())
        source = nullptr;
    auto const* source_zones = context.hit_test_item_cache_source();
    auto& bloc = paintable.bloc_peinture(to_underlying(phase));

    // Ou est ce bloc dans les listes du rendu precedent ?
    auto position = bloc.commandes;
    auto position_zones = bloc.zones_debut;
    bool const trouve = source && source_zones && bloc.liste
        && (bloc.liste == source->id() || context.m_decalage_bloc.commandes.traduit(bloc.liste, position.offset, position.size))
        && (bloc.liste_zones == source_zones->id() || context.m_decalage_bloc.zones.traduit(bloc.liste_zones, position_zones, bloc.zones_nombre));

    if (trouve && !bloc.perime && bloc.epoque == context.epoque_blocs()) {
        auto const index = recorder.accumulated_visual_context();
        // Meme index de part et d'autre : les entetes, de contextes varies, sont gardes tels quels.
        bloc.commandes = recorder.append_cached_command_range(*source, position, index);
        bloc.liste = recorder.display_list().id();
        bloc.zones_debut = zones->append_cached_items(*source_zones, { position_zones, bloc.zones_nombre }).start;
        bloc.liste_zones = zones->id();
        if (verify_display_list_cache_enabled()) [[unlikely]]
            verifie_bloc(context, paintable, phase, bloc.commandes, { bloc.zones_debut, bloc.zones_nombre });
        return;
    }

    DecalageBloc decalage;
    if (trouve) {
        decalage.commandes = { bloc.interieur_liste, bloc.interieur_commandes, position.size, position.offset };
        decalage.zones = { bloc.interieur_liste_zones, bloc.interieur_zones, bloc.zones_nombre, position_zones };
    }

    auto const debut = recorder.display_list().command_byte_size();
    auto const debut_zones = zones->item_count();
    auto const masques = recorder.display_list().mask_display_lists().size();
    auto const refuse_avant = exchange(context.m_bloc_refuse, false);
    {
        TemporaryChange change { context.m_decalage_bloc, decalage };
        parcourt_descendants(context, paintable, phase);
    }
    // Un masque s'enregistre a cote des commandes : le recopier d'un bloc le perdrait.
    bool const refuse = context.m_bloc_refuse || recorder.display_list().mask_display_lists().size() != masques;
    context.m_bloc_refuse = refuse_avant || refuse;

    auto const fin = recorder.display_list().command_byte_size();
    auto const fin_zones = zones->item_count();
    VERIFY(fin <= NumericLimits<u32>::max() && fin_zones <= NumericLimits<u32>::max());
    bloc = {
        .liste = recorder.display_list().id(),
        .liste_zones = zones->id(),
        .commandes = { static_cast<u32>(debut), static_cast<u32>(fin - debut) },
        .zones_debut = static_cast<u32>(debut_zones),
        .zones_nombre = static_cast<u32>(fin_zones - debut_zones),
        .interieur_liste = recorder.display_list().id(),
        .interieur_liste_zones = zones->id(),
        .interieur_commandes = static_cast<u32>(debut),
        .interieur_zones = static_cast<u32>(debut_zones),
        .epoque = context.epoque_blocs(),
        .perime = refuse,
    };
}

void StackingContext::parcourt_descendants(DisplayListRecordingContext& context, Paintable const& paintable, StackingContextPaintPhase phase)
{
"""),
    ],
    "Libraries/LibWeb/DOM/Document.h": [
        ("    void set_needs_to_record_display_list();\n",
         "    void set_needs_to_record_display_list();\n"
         "    void repeint_un_element(Badge<Painting::Paintable>, InvalidateDisplayList); // " + MARQUE + "\n"
         "    void perime_autour(Layout::Box const& racine);\n"),
        ("    void set_needs_repaint(InvalidateDisplayList = InvalidateDisplayList::Yes);\n",
         "    void set_needs_repaint(InvalidateDisplayList = InvalidateDisplayList::Yes);\n"
         "    u64 m_repeintures_sans_element { 1 };\n"),
    ],
    "Libraries/LibWeb/DOM/Document.cpp": [
        ("void Document::set_needs_to_record_display_list()\n{\n",
         """// BOUCHAUD_PEINTURE_BLOCS_V1 : l'element a deja perime les blocs qui le contiennent.
// Toute autre demande ne dit pas ce qui change : aucun bloc n'y survit.
void Document::repeint_un_element(Badge<Painting::Paintable>, InvalidateDisplayList invalidation)
{
    auto const avant = m_repeintures_sans_element;
    set_needs_repaint(invalidation);
    m_repeintures_sans_element = avant;
}

// Une mise en page partielle va refaire `racine`. L'ordre de peinture n'est a
// refaire que dans le contexte qui l'entoure, et seuls ses ancetres la contiennent.
void Document::perime_autour(Layout::Box const& racine)
{
    auto vue = unsafe_paintable();
    if (!vue || !vue->stacking_context())
        return; // tout est deja a refaire
    auto boite = racine.paintable();
    Painting::Paintable* contexte = nullptr;
    for (Painting::Paintable* p = boite ? const_cast<Painting::Paintable*>(boite.ptr()) : nullptr; p; p = p->parent_ptr()) {
        p->perime_blocs();
        // Une boite en ligne se dessine aussi par le bloc qui porte ses lignes.
        if (!contexte && p != boite.ptr() && p->stacking_context() && !p->is_inline())
            contexte = p;
    }
    if (!contexte || contexte->is_viewport_paintable())
        invalidate_stacking_context_tree();
    else
        vue->contexte_a_refaire(*contexte);
}

void Document::set_needs_to_record_display_list()
{
    ++m_repeintures_sans_element;
"""),
        ("    m_layout_root->invalidate_text_blocks_cache();\n\n    invalidate_stacking_context_tree();\n",
         "    m_layout_root->invalidate_text_blocks_cache();\n\n"
         "    // " + MARQUE + " : `perime_autour` a deja dit ce qu'une mise en page partielle change.\n"
         "    auto const repeintures = m_repeintures_sans_element;\n"
         "    if (layout_tree_changed == LayoutTreeChanged::Yes)\n        invalidate_stacking_context_tree();\n"),
        ("    m_document->set_needs_repaint();\n}\n\nstatic void propagate_scrollbar_width_to_viewport(",
         "    m_document->set_needs_repaint();\n"
         "    if (layout_tree_changed == LayoutTreeChanged::No)\n        m_repeintures_sans_element = repeintures;\n"
         "}\n\nstatic void propagate_scrollbar_width_to_viewport("),
        # Les boites collantes se cherchaient dans tout l'arbre de mise en page, a
        # chaque reconstruction : l'arbre peint le sait sans lire aucun style.
        ("static void rebuild_sticky_insets(Layout::Node const& root)\n{\n    root.for_each_in_inclusive_subtree([&](auto& layout_node) {\n"
         "        auto const* node_with_style = as_if<Layout::NodeWithStyle>(layout_node);\n"
         "        if (!node_with_style || !node_with_style->is_sticky_position())\n            return TraversalDecision::Continue;\n\n"
         "        auto paintable = const_cast<Layout::Node&>(layout_node).paintable();\n        auto* box_paintable = paintable.ptr();\n"
         "        if (!box_paintable)\n            return TraversalDecision::Continue;\n",
         "static void rebuild_sticky_insets(Painting::ViewportPaintable& root)\n{\n    root.for_each_in_inclusive_subtree([&](auto& paintable) {\n"
         "        if (!paintable.is_sticky_position())\n            return TraversalDecision::Continue;\n"
         "        auto* box_paintable = &paintable;\n        auto const* node_with_style = &paintable.layout_node();\n"),
        ("            if (m_layout_root)\n                rebuild_sticky_insets(*m_layout_root);\n",
         "            rebuild_sticky_insets(*paintable);\n"),
        ("    context.set_paint_command_cache_mode(cache_mode);\n",
         "    context.set_paint_command_cache_mode(cache_mode);\n"
         "    if (cache_mode == Painting::PaintCommandCacheMode::ReadWrite) // " + MARQUE + "\n"
         "        context.set_epoque_blocs(m_repeintures_sans_element + (viewport_paintable.constructions_arbre_visuel() << 32));\n"),
    ],
}

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        if texte.count(ancien) != 1:
            raise SystemExit(f"peinture-blocs : ancre absente ou multiple ({texte.count(ancien)}) dans {nom} : {ancien.strip()[:90]!r}")
        texte = texte.replace(ancien, nouveau)
    if MARQUE not in texte:
        raise SystemExit(f"peinture-blocs : marque absente de {nom}")
    fichier.write_text(texte, encoding="utf-8")

print("Ladybird : sous-arbres inchanges repris d'un bloc")
