#!/usr/bin/env python3
"""BOUCHAUD_MESURES_GARDEES_V1 -- les passes de mesure de la mise en page sont memorisees.

Un bloc flexible mesure ses enfants avant de les placer ; chacun mesure les siens,
et ainsi de suite : le cout croit exponentiellement avec la profondeur. Releve sur
une page de resultats de YouTube : jusqu'a 235 000 passes de mesure en deux
secondes, 75 a 95 % du temps du moteur de mise en page.

Upstream memorise deja les passes definitives (`fc_run_cache.rs`) : entree
complete de la passe, epoque du sous-arbre, taille de la fenetre. Les mesures
suivent ici la meme regle, dans un rangement a part, avec quelques entrees par
bloc : un meme bloc est mesure au plus etroit, au plus large, puis a sa taille.
La base de pourcentage du mode quirks n'est plus transmise hors de ce mode : elle
n'y servait a rien et rendait differentes des mesures identiques.

`LADYBIRD_FC_RUN_CACHE=shadow` recalcule tout et compare, mesures comprises ;
`LADYBIRD_FC_RUN_CACHE=0` coupe les deux.

Ancres strictes, fail-closed, idempotent.

    prepare-mesures-gardees.py <ladybird-worktree>
"""
from pathlib import Path
import sys

if len(sys.argv) != 2:
    raise SystemExit("usage: prepare-mesures-gardees.py <ladybird-worktree>")

racine = Path(sys.argv[1])
MARQUE = "BOUCHAUD_MESURES_GARDEES_V1"

MODIFICATIONS = {
    "Libraries/LibWeb/Rust/src/layout/sizing_context.rs": [
        ("        let quirks_block = if facts.is_viewport() {\n",
         "        // " + MARQUE + " : ses deux lecteurs exigent le mode quirks. Transmise ailleurs,\n"
         "        // elle ne changeait que les cles des caches : la meme mesure, refaite pour rien.\n"
         "        let quirks_block = if !facts.document_in_quirks_mode() {\n            None\n        } else if facts.is_viewport() {\n"),
    ],
    "Libraries/LibWeb/Rust/src/layout/layout_node_arena.rs": [
        # Cles internes de quelques entiers : SipHash, fait pour resister a des
        # cles hostiles, coutait 15 % d'une mise en page.
        ("use std::collections::HashMap;\n", ""),
        ("            raw_table_column_spans: HashMap::new(),\n", "            raw_table_column_spans: HashMap::default(),\n"),
        ("pub(crate) const SLOTS_PER_CHUNK: usize = 256;\n",
         "// " + MARQUE + " : hachage leger (multiplication et rotation) des caches de tailles.\n"
         "#[derive(Default)]\nstruct HacheurRapide(u64);\n\n"
         "impl HacheurRapide {\n    fn mele(&mut self, valeur: u64) {\n"
         "        self.0 = (self.0.rotate_left(26) ^ valeur).wrapping_mul(0x9e37_79b9_7f4a_7c15);\n    }\n}\n\n"
         "impl Hasher for HacheurRapide {\n    fn finish(&self) -> u64 {\n        self.0 ^ (self.0 >> 29)\n    }\n"
         "    fn write(&mut self, octets: &[u8]) {\n        for octet in octets {\n            self.mele(u64::from(*octet));\n        }\n    }\n"
         "    fn write_u8(&mut self, valeur: u8) {\n        self.mele(u64::from(valeur));\n    }\n"
         "    fn write_i32(&mut self, valeur: i32) {\n        self.mele(u64::from(valeur.cast_unsigned()));\n    }\n}\n\n"
         "type HashMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<HacheurRapide>>;\n\n"
         "pub(crate) const SLOTS_PER_CHUNK: usize = 256;\n"),
    ],
    "Libraries/LibWeb/Rust/src/layout/fc_run_cache.rs": [
        ("struct FcRunCacheKey {\n    fc_type: FfiFormattingContextType,\n",
         "struct FcRunCacheKey {\n    fc_type: FfiFormattingContextType,\n    layout_mode: LayoutMode,\n"),
        ("    entries: RefCell<Vec<Option<std::rc::Rc<FcRunCacheEntry>>>>,\n}\n",
         "    entries: RefCell<Vec<Option<std::rc::Rc<FcRunCacheEntry>>>>,\n"
         "    // " + MARQUE + " : resultats des passes de mesure, par emplacement.\n"
         "    mesures: RefCell<Vec<Vec<std::rc::Rc<FcRunCacheEntry>>>>,\n"
         "    /// Resultats ranges depuis le dernier balayage, et gardes par lui.\n"
         "    neuves: Cell<usize>,\n    vivantes: Cell<usize>,\n}\n\n"
         "/// Mesures gardees par bloc ; la plus ancienne cede la place.\n"
         "const MESURES_PAR_BLOC: usize = 32;\n"),
        ("            *entry = None;\n        }\n    }\n\n",
         "            *entry = None;\n        }\n"
         "        if let Some(mesures) = self.mesures.borrow_mut().get_mut(slot as usize) {\n            *mesures = Vec::new();\n        }\n    }\n\n"
         "    fn mesure_connue(&self, slot: u32, validity: FcRunCacheValidity, key: &FcRunCacheKey) -> Option<std::rc::Rc<FcRunCacheEntry>> {\n"
         "        let mut mesures = self.mesures.borrow_mut();\n"
         "        let connues = mesures.get_mut(slot as usize)?;\n"
         "        // Une entree perimee ne redeviendra jamais valable.\n"
         "        if connues.first()?.validity != validity {\n            connues.clear();\n            return None;\n        }\n"
         "        connues.iter().find(|entry| entry.validity == validity && entry.key == *key).cloned()\n    }\n\n"
         "    fn garde_mesure(&self, slot: u32, entry: std::rc::Rc<FcRunCacheEntry>) {\n"
         "        let mut mesures = self.mesures.borrow_mut();\n"
         "        if mesures.len() <= slot as usize {\n            mesures.resize_with(slot as usize + 1, Vec::new);\n        }\n"
         "        let connues = &mut mesures[slot as usize];\n"
         "        if connues.len() >= MESURES_PAR_BLOC {\n            connues.remove(0);\n        }\n"
         "        connues.push(entry);\n        self.neuves.set(self.neuves.get() + 1);\n    }\n\n"),
        ("        entries[slot as usize] = Some(entry);\n",
         "        entries[slot as usize] = Some(entry);\n        self.neuves.set(self.neuves.get() + 1);\n"),
        # Le balayage ne rend que de la memoire, une entree perimee n'etant jamais
        # relue, et coute autant que tout le cache : a chaque image d'une page de
        # YouTube, il prenait plus que la mise en page partielle qu'il suivait.
        ("    pub(crate) fn retain_entries(&self, mut keep: impl FnMut(u32, FcRunCacheValidity) -> bool) {\n",
         "    pub(crate) fn retain_entries(&self, mut keep: impl FnMut(u32, FcRunCacheValidity) -> bool) {\n"
         "        // Attendre qu'un quart du cache soit neuf : il ne depasse pas cette marge.\n"
         "        if self.neuves.get() < 512 + self.vivantes.get() / 4 {\n            return;\n        }\n"
         "        self.neuves.set(0);\n        let mut vivantes = 0;\n"),
        ("                *stored = None;\n            }\n        }\n    }\n}\n",
         "                *stored = None;\n            }\n            vivantes += usize::from(stored.is_some());\n        }\n"
         "        for (slot, connues) in self.mesures.borrow_mut().iter_mut().enumerate() {\n"
         "            if !connues.is_empty() {\n                connues.retain(|entry| keep(slot as u32, entry.validity));\n                vivantes += connues.len();\n            }\n        }\n"
         "        self.vivantes.set(vivantes);\n    }\n}\n"),
        ("        shadow_entry: Option<std::rc::Rc<FcRunCacheEntry>>,\n    },\n}\n",
         "        shadow_entry: Option<std::rc::Rc<FcRunCacheEntry>>,\n        mesure: bool,\n    },\n}\n"),
        ("            || layout_mode != LayoutMode::Normal\n            || purpose.is_measurement()\n",
         "            || (layout_mode != LayoutMode::Normal && !purpose.is_measurement())\n"),
        # Une mesure demarre toujours comme racine de sa propre passe : seule la
        # page entiere reste hors du cache.
        ("            || input.participation == ParticipationInParentFormattingContext::Root\n",
         "            || (input.participation == ParticipationInParentFormattingContext::Root && !purpose.is_measurement())\n"),
        ("            fc_type,\n            input: *input,\n",
         "            fc_type,\n            layout_mode,\n            input: *input,\n"),
        ("        match store.matching(box_.slot_index(), validity, &key) {\n",
         "        if purpose.is_measurement() {\n"
         "            // Le compteur d'upstream ne compte que les passes definitives : ses tests en dependent.\n"
         "            let connue = store.mesure_connue(box_.slot_index(), validity, &key);\n"
         "            return match connue {\n"
         "                Some(entry) if mode != FcRunCacheMode::Shadow => Err(entry),\n"
         "                shadow_entry => Ok(Self::Store { key, validity, shadow_entry, mesure: true }),\n"
         "            };\n        }\n"
         "        match store.matching(box_.slot_index(), validity, &key) {\n"),
        ("                    shadow_entry: Some(entry),\n", "                    shadow_entry: Some(entry),\n                    mesure: false,\n"),
        ("                shadow_entry: None,\n", "                shadow_entry: None,\n                mesure: false,\n"),
        ("            validity,\n            shadow_entry,\n        } = self\n",
         "            validity,\n            shadow_entry,\n            mesure,\n        } = self\n"),
        ("        let Some(root) = &outputs.root else {\n            return;\n        };\n",
         "        // Une mesure ne produit pas de fragments : seuls ses chiffres sont gardes.\n"
         "        if outputs.root.is_none() && !mesure {\n            return;\n        }\n"),
        ("        collect_fragment_tree_fonts(&root.scoped_descendants, &mut fonts);\n",
         "        if let Some(root) = &outputs.root {\n            collect_fragment_tree_fonts(&root.scoped_descendants, &mut fonts);\n        }\n"),
        ("        callbacks\n            .arena()\n            .fc_run_cache_store()\n            .store(box_.slot_index(), std::rc::Rc::new(entry));\n",
         "        let store = callbacks.arena().fc_run_cache_store();\n"
         "        if mesure {\n            store.garde_mesure(box_.slot_index(), std::rc::Rc::new(entry));\n"
         "        } else {\n            store.store(box_.slot_index(), std::rc::Rc::new(entry));\n        }\n"),
    ],
}

for nom, remplacements in MODIFICATIONS.items():
    fichier = racine / nom
    texte = fichier.read_text(encoding="utf-8")
    if MARQUE in texte:
        continue
    for ancien, nouveau in remplacements:
        if texte.count(ancien) != 1:
            raise SystemExit(f"mesures-gardees : ancre absente ou multiple ({texte.count(ancien)}) dans {nom} : {ancien.strip()[:90]!r}")
        texte = texte.replace(ancien, nouveau)
    fichier.write_text(texte, encoding="utf-8")
