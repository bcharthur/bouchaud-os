// SPDX-License-Identifier: MIT OR Apache-2.0
// La table des appels de `/bin/bureau`. Inclus par les deux cotes : le noyau y lit ce
// qu'il execute (a droite), le programme ce qu'il peut demander (a gauche). Rien
// d'autre n'existe pour lui.

appels! {
    // --- L'ecran -------------------------------------------------------------------
    ecran() -> Result<(u64, u32, u32), String> = ecran::projette();
    ecran_present() -> () = crate::drivers::gfx::present();
    ecran_present_rect(x: usize, y: usize, l: usize, h: usize) -> () = crate::drivers::gfx::present_rect(x, y, l, h);
    ecran_debut_trame() -> () = crate::drivers::gfx::debut_trame();
    ecran_fin_trame() -> () = crate::drivers::gfx::fin_trame();
    ecran_fin_trame_gpu(couches: Vec<Couche>) -> bool = ecran::fin_trame_gpu(&couches);
    ecran_etat() -> (bool, bool, bool, bool) = (crate::drivers::gfx::trame_possible(), crate::drivers::gfx::composition_directe(),
        crate::drivers::gfx::userland_owns_display(), crate::drivers::gfx::compteurs_tampon().1);
    ecran_mesures() -> ((u64, u64, u64, u64, u64, u64, u64, u64), (usize, usize, usize, usize), u64, u64, (u64, u64)) =
        (crate::drivers::gfx::trace_present(), crate::drivers::gfx::dernier_present_rect(), crate::drivers::gfx::lfb_present_generation(),
         crate::drivers::gfx::debit_framebuffer_mio_s(), crate::drivers::gfx::temps_sorties_ns());
    curseur_pose(x: usize, y: usize) -> bool = crate::drivers::virtio_gpu::curseur_materiel_pose(x, y) || crate::drivers::dcn_curseur::pose(x, y);
    loupe_vise(x: usize, y: usize) -> () = crate::gui::atelier::loupe::vise(x, y);
    curseur_cache() -> () = crate::drivers::dcn_curseur::cache();
    composition_virgl() -> bool = crate::drivers::virtio_gpu::composition_gpu_disponible();
    composition_compteurs() -> (u64, u64, u64, u64, u64, u64, bool) = crate::drivers::virtio_gpu::compteurs_composition_gpu();
    surface_oubliee(noeud: usize) -> () = crate::drivers::virtio_gpu::oublie_surface(noeud);
    sdma_en_service() -> bool = crate::drivers::amd::sdma::en_service();
    amd_ouvert() -> bool = crate::drivers::amd::clients::ouvert();
    couleur_applique(pourcent: u8) -> bool = crate::drivers::dcn_couleur::applique(pourcent);

    // --- Le fond, peint par la carte graphique -------------------------------------
    fond_etat() -> (bool, bool, R, [R; crate::drivers::amd::bureau::ZONES_MAX], usize) = ecran::fond_etat();
    fond_pret(epoque: u64) -> bool = crate::drivers::amd::bureau::pret(epoque);
    fond_suspend() -> () = crate::drivers::amd::bureau::suspend();
    fond_depose(epoque: u64, image: Vec<u32>, floutee: Vec<u32>) -> () = crate::drivers::amd::bureau::depose(epoque, [image, floutee]);
    fond_prepare(zones: Vec<R>, champ: Option<(u32, Vec<i32>)>) -> () = crate::drivers::amd::bureau::prepare(&zones, champ.map(|(n, t)| (n, t.into_iter())));
    fond_calque(ou: R, lignes: Vec<Option<(usize, Vec<u32>, [(i32, i32); 3])>>) -> () =
        crate::drivers::amd::bureau::depose_calque(ou, |y| lignes.get(y)?.as_ref().map(|(x, c, f)| (*x, c.as_slice(), *f)));
    moteur_graphique_attendu() -> bool = crate::kernel::native::graphismes::moteur_attendu();

    // --- La cadence de l'ecran ------------------------------------------------------
    cadence_amorce() -> () = crate::drivers::dcn_cadence::amorce();
    cadence_oublie() -> () = crate::drivers::dcn_cadence::oublie();
    cadence_compteur() -> Option<u32> = crate::drivers::dcn_cadence::compteur();
    cadence_front() -> u64 = crate::drivers::dcn_cadence::dernier_front_ns();
    cadence_front_recent(periode: u64) -> Option<u64> = crate::drivers::dcn_cadence::front_recent(periode);
    cadence_mhz() -> Option<u64> = crate::drivers::dcn_cadence::frequence_mhz_mesuree();
    cadence_mesure(maintenant: u64) -> Option<u64> = crate::drivers::dcn_cadence::mesure_si_prete(maintenant);
    mode_sert(maintenant: u64) -> bool = crate::drivers::dcn_mode::sert(maintenant);
    mode_echeance() -> Option<u64> = crate::drivers::dcn_mode::echeance_ns();
    mode_alterne() -> () = { let _ = crate::drivers::dcn_mode::alterne(); };
    mode_a_confirmer() -> Option<u64> = crate::drivers::dcn_mode::a_confirmer().map(|v| v as u64);
    mode_max_mhz() -> u32 = crate::drivers::dcn_edid::max_1080_mhz();

    // --- Les entrees ----------------------------------------------------------------
    souris() -> (usize, usize, u8, u64, u64, u64, u64) = (crate::drivers::mouse::pos().0, crate::drivers::mouse::pos().1, crate::drivers::mouse::buttons(),
        crate::drivers::mouse::appuis_gauche(), crate::drivers::mouse::appuis_droit(), crate::drivers::mouse::mouvements(), crate::drivers::mouse::dernier_bouton_ns());
    souris_molette() -> i32 = crate::drivers::mouse::take_wheel();
    souris_mouvement() -> Option<u64> = crate::drivers::mouse::prend_mouvement();
    souris_source() -> usize = crate::drivers::mouse::reserve_source_souris();
    souris_injecte(source: usize, boutons: u8, dx: i32, dy: i32, molette: i32) -> () = gestes::injecte(source, boutons, dx, dy, molette);
    touche() -> Option<Touche> = gestes::touche();
    billet() -> (u64, u64) = crate::kernel::sync::reveil::INTERFACE.billet().brut();
    dort(billet: (u64, u64), echeance: u64) -> u8 = dort(billet, echeance);
    reveils() -> ((u64, u64, u64, u64), (u64, u64, u64, bool), Vec<u64>) = reveils();
    signale() -> () = crate::kernel::sync::signale_interface(crate::kernel::sync::SourceReveil::Explicite);
    usb_etat() -> (bool, bool, bool, usize, usize) = (crate::drivers::xhci_active::fil_hid_actif(), crate::drivers::xhci_active::hid_polling(),
        crate::drivers::xhci_active::surveille_branchements(), crate::drivers::xhci_active::hid_keyboards(), crate::drivers::xhci_active::hid_mice());

    // --- Les applications -----------------------------------------------------------
    client_lance(chemin: String, titre: String, zone: (usize, usize), place: (usize, usize), env: Vec<String>) -> Result<Fiche, String> =
        clients::lance(&chemin, &titre, zone, place, &env);
    client_etat(pid: u32) -> Option<EtatClient> = clients::etat(pid);
    client_pompe(pid: u32) -> Option<(bool, EtatClient)> = clients::pompe(pid);
    client_configure(pid: u32, foyer: bool) -> () = clients::avec(pid, |c| c.envoie_configuration(foyer));
    client_pointeur(pid: u32, x: i32, y: i32, boutons: u32) -> () = clients::avec(pid, |c| c.envoie_pointeur(x, y, boutons));
    client_molette(pid: u32, delta: i32, x: i32, y: i32) -> bool = clients::avec(pid, |c| c.envoie_molette(delta, x, y));
    client_touche(pid: u32, code: u32, unicode: u32, modificateurs: u32, appui: bool) -> () = clients::avec(pid, |c| c.envoie_touche(code, unicode, modificateurs, appui));
    client_ferme(pid: u32) -> () = clients::avec(pid, |c| c.demande_fermeture());
    client_termine(pid: u32) -> () = clients::termine(pid);
    client_oublie(pid: u32) -> () = clients::oublie(pid);
    client_adieu(pid: u32, titre: String) -> () = clients::avec(pid, |c| c.explique_sa_fin(&titre));
    client_retaille(pid: u32, l: usize, h: usize, foyer: bool) -> bool = clients::avec(pid, |c| c.redimensionne(l, h, foyer));
    client_presse_papiers(pid: u32, foyer: bool) -> () = clients::avec(pid, |c| c.synchronise_presse_papiers(foyer));
    client_onglet(pid: u32, adresse: String) -> bool = clients::avec(pid, |c| c.ouvre_onglet(&adresse));
    client_silence(pid: u32) -> bool = clients::avec(pid, |c| c.verifie_silence());
    client_attentes(pid: u32) -> () = clients::avec(pid, |c| { c.recoit_partages(); c.recoit_gestes(); });
    client_bureau(pid: u32, etat: String) -> bool = clients::avec(pid, |c| c.envoie_etat_bureau(&etat));
    client_lu(pid: u32, pixels: Vec<u32>) -> () = clients::avec(pid, |c| c.note_lecture(&pixels));
    clients_ouverts() -> (Vec<Gardee>, String) = clients::ouverts();
    client_ide(pid: u32, etat: [u32; 3]) -> () = clients::ide(pid, etat);
    ide_demande() -> () = { let _ = ide::demande(); };
    ide_ouverture() -> bool = ide::ouverture();
    ide_etat(ouvert: bool) -> [u32; 3] = ide::etat(ouvert);
    lance_seul(chemin: String, env: Vec<String>) -> Result<u32, String> = clients::lance_seul(&chemin, &env);
    ouverture_native(chemin: String) -> Ouverture = crate::gui::installation::ouverture(&chemin);
    ouverture_ratee(chemin: String, raison: String) -> () = crate::gui::installation::ouverture_ratee(&chemin, &raison);
    fenetres(texte: String, places: Vec<(u32, Place)>) -> () = { crate::gui::fenetres_publiees::recoit(texte); clients::places(places); };
    demandes() -> Demandes = demandes();
    partage_renonce(chemin: String) -> () = crate::kernel::native::partage::renonce(&chemin);
    bureau_pret(ouvert: bool) -> () = bureau_pret(ouvert);

    // --- Le navigateur --------------------------------------------------------------
    navigateur_racine() -> u32 = crate::gui::services::racine();
    navigateur_enregistre(pid: u32) -> () = crate::gui::services::enregistre(pid);
    navigateur_echec() -> () = crate::gui::services::echec();
    navigateur_arrete() -> () = crate::gui::services::arrete();
    navigateur_demande(action: u8) -> () = crate::gui::services::demande(action);
    navigateur_commande() -> u8 = crate::gui::services::prend_commande();
    navigateur_mort_visible(visible: bool) -> () = crate::gui::services::mort_visible(visible);
    navigateur_revient() -> bool = crate::gui::services::prend_revient_visible();
    navigateur_adresse_en_attente() -> bool = crate::gui::services::url_en_attente();
    navigateur_enfant_a_relancer(maintenant: u64) -> bool = crate::gui::services::relance_enfant_si_necessaire(maintenant);

    // --- Ce que la personne confirme : le noyau le dessine et le juge ------------------
    question_vue() -> (bool, Cadre) = (crate::gui::question::visible(), crate::gui::question::zone().into());
    question_avance(t: u64) -> (bool, Option<u64>) = crate::gui::question::avance(t);
    question_clic(t: u64) -> bool = gestes::appui().is_some_and(|(x, y)| crate::gui::question::clic(x, y, t));
    question_souris(x: i32, y: i32, crans: i32) -> (bool, bool) = crate::gui::question::souris(x, y, crans);
    question_touche(e: Touche, t: u64) -> Option<bool> = if gestes::est_la_derniere(&e) { crate::gui::question::touche(&e.vers(), t) } else { None };
    question_dessine(clip: Clip) -> () = ecran::avec_clip(clip, || crate::gui::question::dessine());
    bulles_vue(x: i32, y: i32) -> (bool, Cadre, bool) = (crate::gui::notifications::visible(), crate::gui::notifications::zone().into(), crate::gui::notifications::sous(x, y));
    bulles_avance(t: u64) -> (bool, Option<u64>) = crate::gui::notifications::avance(t);
    bulles_clic(x: i32, y: i32, t: u64) -> Option<Cible> = crate::gui::notifications::clic(x, y, t);
    bulles_dessine(clip: Clip, t: u64) -> () = ecran::avec_clip(clip, || crate::gui::notifications::dessine(t));
    bulle_pose(icone: Icone, titre: String, detail: String, cible: Cible) -> () = crate::gui::notifications::pose(icone, &titre, &detail, cible);
    choisit_actif(pid: u32) -> () = crate::gui::choix::regle_actif(pid);

    // --- Le verrou, la veille, l'arret ------------------------------------------------
    verrou_du(delaisse_ms: u64) -> bool = crate::gui::verrou::rattrape() || crate::users::verrou::doit_verrouiller(delaisse_ms, crate::users::identifiants::inactivite_s() as u64 * 1000);
    verrouille(inactivite: bool, clients: Vec<u32>) -> bool = {
        crate::gui::veille::retient(clients);
        crate::gui::verrou::verrouille(if inactivite { crate::gui::verrou::Raison::Inactivite } else { crate::gui::verrou::Raison::Verrouillage })
    };
    protege(d: Demande) -> () = crate::gui::verrou::protege::montre(d);
    veille_demande() -> () = crate::gui::veille::demande();
    veille_demandee() -> bool = crate::gui::veille::demandee();
    veille_dort(clients: Vec<u32>) -> () = crate::gui::veille::dort(clients);
    arret_ecran() -> bool = crate::gui::power_screen::ecran_demande();
    arret_cede() -> () = crate::gui::power_screen::cede();
    arret_commence() -> () = crate::gui::power_screen::begin();
    arret_bureau_peint(oui: bool) -> () = crate::gui::power_screen::bureau_peint(oui);
    eteint() -> () = crate::kernel::power::shutdown_avec_raison(crate::kernel::power::EXIT_OK, "bureau");
    redemarre() -> () = crate::kernel::power::reboot();

    // --- Ce que la barre et le centre de controle montrent ------------------------------
    son() -> (bool, u8, bool, bool) = (crate::drivers::ac97::pret(), crate::drivers::ac97::volume(), crate::drivers::ac97::muet(), crate::drivers::ac97::vide());
    son_volume(v: u8) -> () = crate::drivers::ac97::regle_volume(v);
    son_muet(m: bool) -> () = crate::drivers::ac97::regle_muet(m);
    son_sorties() -> (Vec<(u8, u8)>, u8, bool) = { let s = crate::drivers::hda::sorties(); (s.actives.iter().map(|(n, g)| (*n, *g as u8)).collect(), s.courante, s.manuelle) };
    son_sortie(prise: Option<u8>) -> bool = crate::drivers::hda::selection(prise);
    son_essai() -> () = crate::drivers::son_test::clic();
    son_essai_pompe() -> bool = crate::drivers::son_test::pompe();
    radio_etat() -> (bool, bool, String, u8, Option<String>) = (crate::drivers::radio_pilotage::wifi_allume(), crate::drivers::radio_pilotage::bluetooth_allume(),
        String::from(crate::drivers::bluetooth::pilote::etat_court()),
        crate::drivers::radio_pilotage::en_cours(), crate::drivers::radio_pilotage::reseau());
    radio_lance(n: u8) -> bool = crate::drivers::radio_pilotage::lance(n);
    reseau() -> Reseau = reseau();
    batterie() -> Option<(u8, bool, bool, Option<u32>)> = crate::kernel::portable::batterie().map(|b| (b.pourcent as u8, b.charge, b.secteur, b.minutes.map(|m| m as u32)));
    portable_demarre() -> () = crate::kernel::portable::demarre();
    horloge() -> (u16, u8, u8, u8, u8, u8) = { let d = crate::arch::x86_64::rtc::maintenant_lisse(); (d.year, d.month, d.day, d.hour, d.minute, d.second) };
    mesures() -> Mesures = mesures();
    machine() -> (usize, u64, bool, bool, usize, bool) = machine();
    mise_a_jour() -> (String, String, bool, bool, Option<(bool, String)>) = (crate::kernel::update::ota::etat_texte(), crate::kernel::update::ota::historique_texte(),
        crate::kernel::update::en_recovery(), crate::kernel::update::sante_confirmee(),
        crate::kernel::update::passage().map(|p| (p.slot == bouchaud_update_core::Slot::A, String::from(p.raison.texte()))));
    mise_a_jour_verifie() -> () = crate::kernel::update::ota::verifier_maintenant();
    disque_etat() -> (u8, bool, bool, bool) = disque_etat();
    disque_monte() -> bool = crate::platform::pc::installation::lance_le_montage_differe();
    disque_attend(ms: u64) -> bool = crate::fs::atelier::attend(ms);

    trame_mesuree(ns: u64, manques: u64) -> () = crate::gui::mesures_sortie::reference::note(ns, manques);
    trames_mesurees(n: u64, periode: u64, p95: u64, pertes: u64) -> () = crate::gui::mesures_sortie::journal(n, periode, p95, pertes);
    ressenti(mots: [u64; 4]) -> () = crate::gui::ressenti::garde(mots);
    bureau_vu(v: Vu) -> () = crate::gui::vu_du_bureau::pose(v);
    bureau_revenu(cause: String, fenetres: bool) -> () = crate::kernel::incidents::bureau(&cause, crate::kernel::timer::monotonic_ms(), fenetres);

    // --- L'historique et les reglages --------------------------------------------------
    historique_note(quoi: String, pourquoi: String, cle: String, retour: String) -> () = crate::kernel::historique::note(&quoi, &pourquoi, &cle, &retour);
    historique_rends(cle: String) -> () = crate::kernel::historique::rends(&cle);
    historique_annule(n: u32) -> Result<String, String> = crate::kernel::historique::annule(n).map_err(String::from);
    reglages_miroir(texte: String, accent: u32, luminosite: u8) -> () = crate::gui::atelier::reglages::suit(&texte, accent, luminosite);
    reglages_lus() -> Option<String> = crate::gui::reglages_disque::lus();
    reglages_ecrits(texte: String) -> bool = crate::gui::reglages_disque::ecrits(&texte);
    environnement() -> Vec<String> = crate::kernel::exec::shell_environment();
    bibliotheque() -> Vec<Installee> = bibliotheque();
    programme(exec: String) -> Option<String> = crate::gui::bibliotheque::programme(&exec).map(String::from);
    dossiers() -> (String, String, Vec<String>, String) = dossiers();
    resout(chemin: String) -> Option<u8> = fichiers::nature(&chemin);
    enfants(chemin: String) -> Vec<(String, u8)> = fichiers::enfants(&chemin);
    contenu(chemin: String, debut: usize, taille: usize) -> Option<Vec<u8>> = fichiers::contenu(&chemin, debut, taille);
    hasard() -> [u8; 32] = crate::net::security::tls::rng::random32();

    // --- Le direct du laboratoire --------------------------------------------------------
    direct_actif() -> bool = crate::net::diag_distant::VUE.active();
    direct_trame(debut: bool) -> () = if debut { crate::net::diag_distant::VUE.debut_trame() } else { crate::net::diag_distant::VUE.fin_trame() };
    direct_presente(x: usize, y: usize, l: usize, h: usize) -> () = crate::net::diag_distant::VUE.presente(x, y, l, h);
    direct_observation() -> bool = crate::net::diag_distant::observation::demandee();
    direct_observe() -> () = crate::net::diag_distant::observation::pompe();
    point(nom: String) -> () = crate::platform::pc::ecran_faute::point(&nom);
    point_silencieux(nom: String) -> () = crate::platform::pc::ecran_faute::point_silencieux(&nom);
    amorcage_clos() -> () = crate::platform::pc::ecran_faute::amorcage_clos();
    jauge_affichee() -> u32 = crate::platform::pc::ecran_faute::jauge_affichee();
    ecrit_journal(texte: String) -> () = journal(&texte);
}
