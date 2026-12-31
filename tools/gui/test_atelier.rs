//! Contrats purs du design system Atelier (BOUCHAUD_ATELIER_JETONS_V1,
//! BOUCHAUD_ATELIER_MOUVEMENT_V1, BOUCHAUD_ATELIER_DOCK_V1,
//! BOUCHAUD_ATELIER_CENTRE_V1, BOUCHAUD_ATELIER_ANIMATIONS_V1).
//!
//! Inclut les modules TELS QUELS : ce sont les memes octets que le noyau
//! compile.

#![allow(dead_code)]

extern crate alloc;

#[path = "../../src/gui/atelier/jetons.rs"]
mod jetons;
#[path = "../../src/gui/atelier/mouvement.rs"]
mod mouvement;
#[path = "../../src/gui/atelier/dock.rs"]
mod dock;
#[path = "../../userland/apps/commande/src/console.rs"]
mod console;
#[path = "../../src/gui/atelier/centre.rs"]
mod centre;
#[path = "../../src/gui/atelier/lanceur.rs"]
mod lanceur;
#[path = "../../src/gui/atelier/saisie.rs"]
mod saisie;
#[path = "../../src/gui/atelier/recherche.rs"]
mod recherche;
#[path = "../../src/gui/atelier/menu_fenetre.rs"]
mod menu_fenetre;
#[path = "../../src/gui/atelier/ilots.rs"]
mod ilots;
#[path = "../../src/gui/atelier/ressort.rs"]
mod ressort;
#[path = "../../src/gui/atelier/ombre.rs"]
mod ombre;
#[path = "../../src/gui/atelier/loupe.rs"]
mod loupe;
#[path = "../../src/gui/atelier/theme.rs"]
mod theme;
#[path = "../../src/gui/atelier/personnalisation.rs"]
mod personnalisation;
#[path = "../../src/gui/atelier/animations.rs"]
mod animations;
#[path = "../../src/fs/noms.rs"]
mod noms;
#[path = "../../src/gui/genre_fichier.rs"]
mod genre_fichier;
#[path = "../../userland/apps/fichiers/src/modele.rs"]
mod fichiers;
#[path = "../../src/gui/atelier/echelle.rs"]
mod echelle;
#[path = "../../src/gui/atelier/flou.rs"]
mod flou;
#[path = "../../src/gui/atelier/version.rs"]
mod version;
#[path = "../../src/gui/protocole.rs"]
mod protocole;
#[path = "../../src/gui/disposition.rs"]
mod disposition;

use mouvement::{applique, melange_couleur, Courbe, Interpolation, PLEIN};

const COURBES: [Courbe; 3] = [Courbe::Lineaire, Courbe::SortieCubique, Courbe::EntreeSortieCubique];

// ─── Mouvement ────────────────────────────────────────────────────────────

#[test]
fn chaque_courbe_part_de_zero_et_arrive_a_plein() {
    for c in COURBES {
        assert_eq!(applique(c, 0), 0, "{c:?}");
        assert_eq!(applique(c, PLEIN), PLEIN, "{c:?}");
        assert_eq!(applique(c, PLEIN + 500), PLEIN, "{c:?} bornee au-dela");
    }
}

#[test]
fn chaque_courbe_est_monotone() {
    for c in COURBES {
        let mut avant = 0;
        for p in 0..=PLEIN {
            let v = applique(c, p);
            assert!(v >= avant, "{c:?} recule a p={p}: {v} < {avant}");
            assert!(v <= PLEIN);
            avant = v;
        }
    }
}

#[test]
fn la_sortie_cubique_part_vite() {
    // Au quart du temps, une transition d'interface a deja fait plus de la
    // moitie du chemin : c'est ce qui la rend vive sans etre brusque.
    assert!(applique(Courbe::SortieCubique, 250) > 500);
    assert!(applique(Courbe::SortieCubique, 500) > applique(Courbe::Lineaire, 500));
}

#[test]
fn une_interpolation_finie_vaut_exactement_l_arrivee() {
    for c in COURBES {
        let i = Interpolation::nouvelle(-37, 211, 1_000, jetons::DUREE_STANDARD_MS, c);
        assert_eq!(i.valeur(0), -37, "avant le debut");
        assert_eq!(i.valeur(1_000), -37, "au debut");
        assert!(!i.finie(1_199));
        assert!(i.finie(1_200));
        assert_eq!(i.valeur(1_200), 211);
        assert_eq!(i.valeur(u64::MAX / 2), 211);
        // Entre les deux, jamais hors de l'intervalle.
        for t in 1_000..=1_200 {
            let v = i.valeur(t);
            assert!((-37..=211).contains(&v), "{c:?} t={t} v={v}");
        }
    }
}

#[test]
fn une_duree_nulle_est_finie_tout_de_suite() {
    let i = Interpolation::nouvelle(0, 10, 50, 0, Courbe::SortieCubique);
    assert!(i.finie(0));
    assert_eq!(i.valeur(0), 10);
}

#[test]
fn aucune_duree_ne_depasse_le_plafond() {
    for d in [jetons::DUREE_RAPIDE_MS, jetons::DUREE_STANDARD_MS, jetons::DUREE_ENTREE_MS] {
        assert!(d <= jetons::DUREE_MAX_MS);
    }
}

#[test]
fn le_melange_de_couleurs_tient_ses_extremites() {
    let (a, b) = (0x112233, 0xddeeff);
    assert_eq!(melange_couleur(a, b, 0), a);
    assert_eq!(melange_couleur(a, b, PLEIN), b);
    let m = melange_couleur(0x000000, 0xffffff, 500);
    for d in [0, 8, 16] {
        let canal = (m >> d) & 0xff;
        assert!((127..=128).contains(&canal), "canal {d}: {canal:#x}");
    }
}

// ─── Dock ─────────────────────────────────────────────────────────────────

const ECRANS: [(u32, u32); 6] = [(640, 480), (800, 600), (1280, 720), (1366, 768),
    (1920, 1080), (3840, 2160)];

#[test]
fn la_zone_du_dock_est_celle_de_la_disposition() {
    assert_eq!(dock::HAUTEUR_ZONE, disposition::HAUTEUR_ZONE_DOCK);
    assert_eq!(dock::OMBRE, ombre::PEINTE);
    assert_eq!(centre::OMBRE, ombre::DEBORD);
    assert_eq!(disposition::DEBORD_VERRE as i32, ombre::DEBORD);
}

fn contenus() -> Vec<dock::Contenu> {
    let mut v = Vec::new();
    for epingles in [0usize, 3, 8] {
        for autres in 0..6 {
            v.push(dock::Contenu { epingles, autres });
        }
    }
    v
}

fn pointeurs(l: u32, h: u32, a: &dock::Agencement) -> Vec<Option<(i32, i32)>> {
    let y = h as i32 - 30;
    vec![None, Some((l as i32 / 2, y)), Some((a.cadre.x + 1, y)),
        Some((a.cadre.x + a.cadre.w - 2, y)), Some((5, 5))]
}

#[test]
fn le_dock_et_son_ombre_tiennent_dans_la_bande_du_bas() {
    for (l, h) in ECRANS {
        let bande = disposition::barre_taches(l, h);
        for c in contenus() {
            let repos = dock::agence(l, h, 0, c, None, 256);
            for p in pointeurs(l, h, &repos) {
                let a = dock::agence(l, h, 0, c, p, 256);
                assert!(a.cadre.y - dock::OMBRE >= bande.y, "{l}x{h} {c:?}: ombre hors bande");
                assert_eq!(a.cadre.y + a.cadre.h + dock::MARGE_BAS, h as i32, "{l}x{h}: pose a MARGE_BAS");
                assert!(a.cadre.x >= 0 && a.cadre.x + a.cadre.w <= l as i32, "{l}x{h} {c:?} {p:?}: hors ecran");
                let e = a.empreinte(h);
                assert!(e.y >= bande.y && e.y + e.h <= h as i32);
                for r in 0..a.n {
                    // Meme en plein rebond, l'icone reste dans la bande.
                    let ic = a.icone(r, dock::REBOND_MAX, h);
                    assert!(ic.y >= h as i32 - dock::HAUTEUR_ZONE as i32, "{l}x{h} r={r}");
                }
            }
        }
    }
}

#[test]
fn le_dock_au_repos_est_centre() {
    for (l, h) in ECRANS {
        for c in contenus() {
            // Avec les ilots a sa gauche, c'est l'ensemble qui est centre.
            for pris in [0, 200] {
                let a = dock::agence(l, h, pris, c, None, 256);
                let gauche = a.cadre.x - pris;
                let droite = l as i32 - (a.cadre.x + a.cadre.w);
                assert!((gauche - droite).abs() <= 1, "{l}x{h} {c:?}: {gauche} vs {droite}");
            }
        }
    }
}

#[test]
fn les_cellules_sont_dans_le_dock_et_ne_se_chevauchent_pas() {
    for (l, h) in ECRANS {
        for c in contenus() {
            let repos = dock::agence(l, h, 0, c, None, 256);
            for p in pointeurs(l, h, &repos) {
                let a = dock::agence(l, h, 0, c, p, 256);
                let mut precedente: Option<dock::Boite> = None;
                for r in 0..a.n {
                    let cel = a.cellule(r);
                    assert!(cel.x >= a.cadre.x && cel.x + cel.w <= a.cadre.x + a.cadre.w,
                        "{l}x{h} {c:?} r={r}");
                    if let Some(pr) = precedente {
                        assert!(cel.x >= pr.x + pr.w, "{l}x{h} {c:?} r={r} chevauche");
                    }
                    precedente = Some(cel);
                }
                if let Some(sep) = a.separateur {
                    let avant = a.cellule(a.contenu.epingles);
                    let apres = a.cellule(1 + a.contenu.epingles);
                    assert!(sep >= avant.x + avant.w && sep < apres.x);
                }
            }
        }
    }
}

#[test]
fn applications_est_toujours_la_et_les_autres_cedent_la_place_les_premieres() {
    let l = 640;
    let cap = dock::capacite(l);
    assert!(cap >= 2);
    let v = dock::visible(l, dock::Contenu { epingles: 8, autres: 10 });
    assert!(1 + v.epingles + v.autres <= cap);
    let v2 = dock::visible(l, dock::Contenu { epingles: 8, autres: 0 });
    assert_eq!(v2.epingles, 8.min(cap - 1));
    assert_eq!(dock::visible(10, dock::Contenu { epingles: 3, autres: 2 }),
        dock::Contenu { epingles: 0, autres: 0 });
}

#[test]
fn le_survol_agrandit_l_icone_sous_le_pointeur() {
    let (l, h) = (1280u32, 720u32);
    let c = dock::Contenu { epingles: 8, autres: 1 };
    let repos = dock::agence(l, h, 0, c, None, 256);
    let cel = repos.cellule(3);
    let p = (cel.x + cel.w / 2, h as i32 - 20);
    let a = dock::agence(l, h, 0, c, Some(p), 256);
    assert!(a.cote(3) > dock::ICONE && a.cote(3) <= dock::ICONE_MAX);
    assert!(a.cote(3) >= a.cote(2) && a.cote(3) >= a.cote(4));
    assert_eq!(a.cadre, repos.cadre, "la plaque ne bouge pas");
    for r in 0..a.n {
        let (x, y) = (a.cellule(r), repos.cellule(r));
        assert_eq!((x.x, x.w), (y.x, y.w), "les cases non plus");
    }
    // Hors de la bande du bas : rien ne grandit.
    let loin = dock::agence(l, h, 0, c, Some((p.0, 10)), 256);
    assert_eq!(loin.cadre, repos.cadre);
}

#[test]
fn le_centre_au_repos_reste_sous_le_pointeur_agrandi() {
    let (l, h) = (1280u32, 720u32);
    for autres in 0..4 {
        let c = dock::Contenu { epingles: 8, autres };
        let repos = dock::agence(l, h, 0, c, None, 256);
        let cel = repos.cellule(0);
        let p = (cel.x + cel.w / 2, cel.y + cel.h - 2);
        let a = dock::agence(l, h, 0, c, Some(p), 256);
        assert_eq!(a.cible_sous(p.0, p.1), Some(dock::Cible::Applications), "autres={autres}");
    }
}

// ─── Centre de controle ───────────────────────────────────────────────────

const ECRANS_CENTRE: [(u32, u32); 3] = [(1280, 720), (1920, 1080), (2560, 1600)];

fn dans(petite: dock::Boite, grande: dock::Boite) -> bool {
    petite.x >= grande.x && petite.y >= grande.y
        && petite.x + petite.w <= grande.x + grande.w
        && petite.y + petite.h <= grande.y + grande.h
}

#[test]
fn le_centre_tient_entre_la_barre_et_le_dock() {
    for (l, h) in ECRANS_CENTRE {
        let c = centre::cadre(l, disposition::HAUTEUR_BARRE);
        assert!(c.x >= 0 && c.x + c.w <= l as i32, "{l}x{h}");
        assert!(c.y > disposition::HAUTEUR_BARRE as i32);
        assert!(c.y + c.h + centre::OMBRE < h as i32 - disposition::HAUTEUR_ZONE_DOCK as i32,
            "{l}x{h} : le centre deborde sur le dock");
    }
}

#[test]
fn l_empreinte_contient_le_panneau_et_son_ombre() {
    for (l, _) in ECRANS_CENTRE {
        let c = centre::cadre(l, 30);
        let e = centre::empreinte(l, 30);
        assert!(dans(c, e));
        assert_eq!(e.x, c.x - centre::OMBRE);
        assert_eq!(e.y, c.y - centre::OMBRE);
        assert_eq!(e.w, c.w + 2 * centre::OMBRE);
        assert_eq!(e.h, c.h + 2 * centre::OMBRE);
    }
}

#[test]
fn chaque_action_est_dans_le_panneau_et_aucune_ne_se_chevauche() {
    for (l, _) in ECRANS_CENTRE {
        let c = centre::cadre(l, 30);
        let boites: Vec<dock::Boite> =
            centre::ACTIONS.iter().map(|a| centre::boite_action(l, 30, *a)).collect();
        for (i, b) in boites.iter().enumerate() {
            assert!(b.w > 0 && b.h > 0, "{:?} vide", centre::ACTIONS[i]);
            assert!(dans(*b, c), "{:?} hors du panneau", centre::ACTIONS[i]);
            for (k, o) in boites.iter().enumerate().skip(i + 1) {
                let chevauche = b.x < o.x + o.w && o.x < b.x + b.w
                    && b.y < o.y + o.h && o.y < b.y + b.h;
                assert!(!chevauche, "{:?} et {:?}", centre::ACTIONS[i], centre::ACTIONS[k]);
            }
        }
    }
}

#[test]
fn le_survol_et_le_clic_designent_la_boite_peinte() {
    // Chaque pixel de chaque boite designe SON action, et aucun pixel hors
    // des boites ne designe quoi que ce soit.
    let l = 1280;
    let c = centre::cadre(l, 30);
    for y in c.y - 2..c.y + c.h + 2 {
        for x in c.x - 2..c.x + c.w + 2 {
            let attendu = centre::ACTIONS.iter().copied()
                .find(|a| centre::boite_action(l, 30, *a).contient(x, y));
            assert_eq!(centre::action_sous(l, 30, x, y), attendu, "({x},{y})");
            if attendu.is_some() {
                assert!(centre::dans_panneau(l, 30, x, y));
            }
        }
    }
}

#[test]
fn les_tuiles_tiennent_dans_le_panneau_sans_se_chevaucher() {
    let c = centre::cadre(1280, 30);
    let mut boites: Vec<_> = (0..4).map(|r| centre::tuile(1280, 30, r)).collect();
    boites.extend([centre::Action::LuminositePiste, centre::Action::VolumePiste].iter()
        .chain(centre::PETITES.iter()).map(|a| centre::boite_action(1280, 30, *a)));
    boites.push(centre::pied(1280, 30));
    let mut bas = c.y;
    for (i, b) in boites.iter().enumerate() {
        assert!(b.w > 0 && b.h > 0 && dans(*b, c), "{i}");
        for (k, o) in boites.iter().enumerate().skip(i + 1) {
            let chevauche = b.x < o.x + o.w && o.x < b.x + b.w
                && b.y < o.y + o.h && o.y < b.y + b.h;
            assert!(!chevauche, "{i} et {k}");
        }
        bas = bas.max(b.y + b.h);
    }
    assert_eq!(bas + centre::MARGE_PIED, c.y + c.h, "le pied ferme le panneau");
}

#[test]
fn les_boutons_du_pied_sont_dans_le_pied_et_a_droite() {
    for (l, _) in ECRANS_CENTRE {
        let p = centre::pied(l, 30);
        for a in centre::PIED {
            assert!(dans(centre::boite_action(l, 30, a), p), "{a:?}");
        }
        let dernier = centre::boite_action(l, 30, centre::PIED[centre::PIED.len() - 1]);
        assert_eq!(dernier.x + dernier.w, p.x + p.w);
    }
}

// ─── Animations ───────────────────────────────────────────────────────────

use animations::{Animation, Mode, Nature, Registre, CAPACITE};

fn anim(cle: u64, nature: Nature, debut: u64, duree: u32) -> Animation {
    Animation { cle, nature, debut_ms: debut, duree_ms: duree, depart: 255,
        bornes: dock::Boite { x: 10, y: 20, w: 100, h: 80 } }
}

/// Simule la boucle du bureau a 16 ms : rend le nombre de tours ou une trame
/// aurait ete demandee par le registre.
fn trames_demandees(r: &mut Registre, de: u64, a: u64) -> u32 {
    let mut n = 0;
    let mut t = de;
    while t < a {
        let mut finies = 0;
        r.termine(t, |_| finies += 1);
        if r.actif() || finies > 0 {
            n += 1;
        }
        t += 16;
    }
    n
}

#[test]
fn un_bureau_immobile_ne_demande_aucune_trame() {
    let mut r = Registre::neuf();
    assert!(!r.actif());
    assert_eq!(trames_demandees(&mut r, 0, 60_000), 0, "une minute sans geste : zero trame");
}

#[test]
fn une_animation_demande_des_trames_le_temps_de_sa_duree_puis_plus_aucune() {
    let mut r = Registre::neuf();
    r.lance(anim(1, Nature::Ouverture, 1000, 200));
    let pendant = trames_demandees(&mut r, 1000, 1240);
    assert!(pendant >= 200 / 16 && pendant <= 200 / 16 + 2, "{pendant}");
    assert!(!r.actif());
    assert_eq!(trames_demandees(&mut r, 1240, 61_240), 0, "plus rien apres la fin");
}

#[test]
fn une_animation_finie_est_rendue_une_seule_fois_avec_sa_zone() {
    let mut r = Registre::neuf();
    r.lance(anim(7, Nature::Fermeture, 0, 150));
    let mut rendues = Vec::new();
    r.termine(149, |a| rendues.push(a));
    assert!(rendues.is_empty());
    r.termine(150, |a| rendues.push(a));
    r.termine(500, |a| rendues.push(a));
    assert_eq!(rendues.len(), 1);
    assert_eq!(rendues[0].bornes, dock::Boite { x: 10, y: 20, w: 100, h: 80 });
}

#[test]
fn le_registre_plein_evince_la_plus_ancienne_et_la_rend() {
    let mut r = Registre::neuf();
    for i in 0..CAPACITE as u64 {
        assert!(r.lance(anim(i, Nature::Ouverture, 100 + i, 200)).is_none());
    }
    let evincee = r.lance(anim(99, Nature::Ouverture, 500, 200)).expect("evincee");
    assert_eq!(evincee.cle, 0, "la plus ancienne");
    assert_eq!(r.nombre(), CAPACITE, "jamais plus que la capacite");
    for i in 0..1000u64 {
        let _ = r.lance(anim(1000 + i, Nature::Fermeture, 600 + i, 150));
        assert!(r.nombre() <= CAPACITE);
    }
}

#[test]
fn relancer_la_meme_cle_ne_double_pas_et_garde_l_ancienne_zone() {
    let mut r = Registre::neuf();
    r.lance(anim(3, Nature::Ouverture, 0, 200));
    let mut b = anim(3, Nature::Ouverture, 50, 200);
    b.bornes = dock::Boite { x: 300, y: 300, w: 10, h: 10 };
    assert!(r.lance(b).is_none());
    assert_eq!(r.nombre(), 1);
    let z = r.cherche(3, Nature::Ouverture).unwrap().bornes;
    assert!(z.contient(10, 20) && z.contient(309, 309), "union des deux zones");
}

#[test]
fn recouvrir_rend_l_ancienne_et_la_nouvelle_zone() {
    let mut r = Registre::neuf();
    r.lance(anim(4, Nature::Ouverture, 0, 200));
    let nouvelle = dock::Boite { x: 500, y: 400, w: 50, h: 50 };
    let total = r.recouvre(4, Nature::Ouverture, nouvelle).unwrap();
    assert!(total.contient(10, 20), "l'ancienne position est recomposee");
    assert!(total.contient(549, 449), "la nouvelle aussi");
    assert_eq!(r.cherche(4, Nature::Ouverture).unwrap().bornes, nouvelle);
    assert!(r.recouvre(5, Nature::Ouverture, nouvelle).is_none());
}

#[test]
fn annuler_une_ouverture_interrompue_la_retire() {
    let mut r = Registre::neuf();
    r.lance(anim(8, Nature::Ouverture, 0, 200));
    let a = r.annule(8, Nature::Ouverture).expect("annulee");
    assert_eq!(a.cle, 8);
    assert!(!r.actif());
    assert!(r.annule(8, Nature::Ouverture).is_none());
}

#[test]
fn les_courbes_d_animation_partent_et_arrivent_exactement() {
    let a = anim(1, Nature::Ouverture, 1000, 200);
    assert_eq!(a.progression(1000), 0);
    assert_eq!(a.progression(1200), PLEIN);
    assert_eq!(a.progression(5000), PLEIN);
    let mut avant = 0;
    for t in 1000..=1200 {
        let p = a.progression(t);
        assert!(p >= avant && p <= PLEIN);
        avant = p;
    }
    assert_eq!(animations::opacite(Nature::Ouverture, 0, 0), 0);
    assert_eq!(animations::opacite(Nature::Ouverture, 0, PLEIN), 255);
    assert_eq!(animations::opacite(Nature::Fermeture, 200, 0), 200);
    assert_eq!(animations::opacite(Nature::Fermeture, 200, PLEIN), 0);
    assert_eq!(animations::decalage(Mode::Normal, 0), animations::DECALAGE_OUVERTURE);
    assert_eq!(animations::decalage(Mode::Normal, PLEIN), 0);
    assert_eq!(animations::echelle(Mode::Normal, 0), PLEIN);
    assert_eq!(animations::echelle(Mode::Normal, PLEIN), PLEIN - animations::REDUCTION_FERMETURE);
}

/// Quand le ressort de `n` a fait neuf dixiemes du chemin.
fn arrivee_ms(n: Nature) -> u64 {
    let r = animations::ressort_de(n).expect("portee par un ressort");
    (0..2000).find(|ms| r.avance(*ms) >= 900).unwrap()
}

#[test]
fn chaque_ressort_est_pose_quand_sa_duree_s_acheve() {
    for n in [Nature::Ouverture, Nature::Deploie, Nature::Replie, Nature::Survol, Nature::Loupe, Nature::Emerge,
        Nature::Plonge] {
        let fin = animations::duree_ms(Mode::Normal, n) as u64;
        let ecart = (animations::ressort_de(n).unwrap().avance(fin) as i32 - PLEIN as i32).abs();
        assert!(ecart <= 60, "{n:?} : saut de {ecart} milliemes a la fin");
    }
}

#[test]
fn le_mode_reduit_ne_deplace_rien_et_le_mode_aucun_ne_lance_rien() {
    for p in [0, 300, 700, PLEIN] {
        assert_eq!(animations::decalage(Mode::Reduit, p), 0);
        assert_eq!(animations::echelle(Mode::Reduit, p), PLEIN);
        assert_eq!(animations::decalage(Mode::Aucun, p), 0);
    }
    for n in [Nature::Ouverture, Nature::Fermeture] {
        assert_eq!(animations::duree_ms(Mode::Aucun, n), 0);
        assert!(animations::duree_ms(Mode::Reduit, n) < animations::duree_ms(Mode::Normal, n));
        // Les durees de la mission : ouverture 160-220 ms, fermeture 120-180 ms.
    }
    // Portee par un ressort, l'ouverture est ARRIVEE (neuf dixiemes du chemin)
    // dans ces bornes ; sa duree va jusqu'au repos.
    assert!((120..=220).contains(&arrivee_ms(Nature::Ouverture)));
    assert!(animations::duree_ms(Mode::Normal, Nature::Ouverture) <= 400);
    assert!((120..=180).contains(&animations::duree_ms(Mode::Normal, Nature::Fermeture)));
}

#[test]
fn une_animation_de_duree_nulle_est_finie_tout_de_suite() {
    let a = anim(1, Nature::Ouverture, 1000, 0);
    assert_eq!(a.progression(1000), PLEIN);
    let mut r = Registre::neuf();
    r.lance(a);
    let mut n = 0;
    r.termine(1000, |_| n += 1);
    assert_eq!(n, 1);
}

#[test]
fn chaque_action_a_une_seule_place_et_toutes_sont_declarees() {
    for a in centre::PETITES.iter().chain(centre::PIED.iter()) {
        assert_eq!(centre::ACTIONS.iter().filter(|x| *x == a).count(), 1, "{a:?}");
    }
    assert_eq!(centre::ACTIONS.len(), 8 + centre::PETITES.len() + centre::PIED.len());
}

#[test]
fn une_animation_commence_a_sa_premiere_trame_et_non_a_son_lancement() {
    let mut r = Registre::neuf();
    r.lance(anim(5, Nature::Ouverture, animations::EN_ATTENTE, 200));
    // Une trame lente : 300 ms passent avant la premiere composition.
    let mut finies = 0;
    r.termine(300, |_| finies += 1);
    assert_eq!(finies, 0, "une animation jamais montree n'est pas finie");
    assert_eq!(r.cherche(5, Nature::Ouverture).unwrap().progression(300), 0);
    r.demarre(300);
    let a = r.cherche(5, Nature::Ouverture).unwrap();
    assert_eq!(a.debut_ms, 300);
    assert_eq!(a.progression(300), 0);
    assert_eq!(a.progression(500), PLEIN);
    r.demarre(400);
    assert_eq!(r.cherche(5, Nature::Ouverture).unwrap().debut_ms, 300, "datee une seule fois");
    r.termine(500, |_| finies += 1);
    assert_eq!(finies, 1);
}

// ─── Survol du dock ───────────────────────────────────────────────────────

#[test]
fn le_survol_du_dock_designe_au_pixel_pres_la_cellule_du_clic() {
    for (l, h) in [(1280u32, 720u32), (1920, 1080), (640, 480)] {
        let c = dock::Contenu { epingles: 8, autres: 2 };
        let repos = dock::agence(l, h, 0, c, None, 256);
        let milieu = (l as i32 / 2, h as i32 - 20);
        for p in [None, Some(milieu)] {
            let a = dock::agence(l, h, 0, c, p, 256);
            for y in a.cadre.y - 3..a.cadre.y + a.cadre.h + 3 {
                for x in repos.cadre.x - 3..repos.cadre.x + repos.cadre.w + 3 {
                    let attendu = (0..a.n).find(|&r| a.cellule(r).contient(x, y))
                        .map(|r| dock::cible_de_rang(a.contenu, r));
                    assert_eq!(a.cible_sous(x, y), attendu, "{l}x{h} ({x},{y})");
                }
            }
        }
    }
}

#[test]
fn hors_du_dock_rien_n_est_survole() {
    let (l, h) = (1280u32, 720u32);
    for autres in 0..4 {
        let a = dock::agence(l, h, 0, dock::Contenu { epingles: 8, autres }, None, 256);
        assert_eq!(a.cible_sous(5, 5), None);
        assert_eq!(a.cible_sous(l as i32 / 2, h as i32 / 2), None);
    }
}

#[test]
fn rang_et_cible_sont_reciproques() {
    let c = dock::Contenu { epingles: 5, autres: 3 };
    for r in 0..9 {
        assert_eq!(dock::rang(c, dock::cible_de_rang(c, r)), Some(r));
    }
    assert_eq!(dock::rang(c, dock::Cible::Epingle(5)), None);
    assert_eq!(dock::rang(c, dock::Cible::Fenetre(3)), None);
}

#[test]
fn l_infobulle_est_au_dessus_du_dock_et_dans_l_ecran() {
    for (l, h) in ECRANS_CENTRE {
        let a = dock::agence(l, h, 0, dock::Contenu { epingles: 8, autres: 3 }, None, 256);
        for r in 0..a.n {
            for texte in [10, 120, 400] {
                let b = dock::infobulle(&a, l, h, r, texte);
                assert!(b.x >= 4 && b.x + b.w <= l as i32 - 4 || b.w > l as i32 - 8);
                assert!(b.y + b.h + dock::INFOBULLE_ECART <= h as i32 - dock::HAUTEUR_ZONE as i32 + 0);
                assert!(b.y >= 0);
                assert_eq!(b.w, texte + 2 * dock::INFOBULLE_REMBOURRAGE);
            }
        }
    }
}

#[test]
fn le_survol_a_une_duree_et_rien_en_mode_aucun() {
    assert_eq!(animations::duree_ms(Mode::Aucun, Nature::Survol), 0);
    assert!((80..=160).contains(&arrivee_ms(Nature::Survol)));
    assert!(animations::duree_ms(Mode::Normal, Nature::Survol) <= 260);
    assert_eq!(animations::opacite(Nature::Survol, 0, PLEIN), 255);
}

#[test]
fn le_budget_des_instantanes_borne_la_memoire_retenue() {
    let plein_ecran = 1920 * 1080 * 4;
    assert!(animations::admet_instantane(0, plein_ecran));
    // Huit fermetures plein ecran rapprochees : au plus le budget est retenu.
    let mut retenus = 0usize;
    let mut admis = 0;
    for _ in 0..8 {
        if animations::admet_instantane(retenus, plein_ecran) {
            retenus += plein_ecran;
            admis += 1;
        }
    }
    assert!(retenus <= animations::BUDGET_INSTANTANES_OCTETS);
    assert!(admis >= 1 && admis < 8, "{admis} admis");
    assert!(!animations::admet_instantane(0, animations::BUDGET_INSTANTANES_OCTETS + 1));
    assert!(!animations::admet_instantane(usize::MAX, 1), "pas de depassement arithmetique");
}

// ─── Fichiers Atelier ─────────────────────────────────────────────────────

use fichiers::{Cible as CibleF, Entree, Genre, Geometrie, Vue};

const FENETRES_FICHIERS: [(i32, i32); 4] = [(574, 358), (760, 520), (1274, 680), (420, 300)];

#[test]
fn les_zones_de_fichiers_pavent_la_fenetre_sans_se_chevaucher() {
    for (l, h) in FENETRES_FICHIERS {
        let g = Geometrie::new(l, h);
        let (b, lat, c, e) = (g.barre(), g.laterale(), g.contenu(), g.etat());
        assert_eq!(b.h + c.h + e.h, h, "{l}x{h}");
        assert_eq!(lat.w + c.w, l);
        assert_eq!(c.y, b.y + b.h);
        assert_eq!(e.y, c.y + c.h);
        assert_eq!(lat.h, c.h);
        if l < fichiers::LARGEUR_MIN_LATERALE {
            assert_eq!(lat.w, 0, "barre laterale repliee sur fenetre etroite");
        }
    }
}

#[test]
fn les_boutons_et_le_fil_d_ariane_ne_se_chevauchent_pas() {
    for (l, h) in FENETRES_FICHIERS {
        let g = Geometrie::new(l, h);
        let mut boites: Vec<dock::Boite> = [CibleF::Retour, CibleF::Avance, CibleF::Parent,
            CibleF::VueGrille, CibleF::VueListe].iter().map(|c| g.bouton(*c)).collect();
        boites.push(g.zone_ariane());
        for (i, a) in boites.iter().enumerate() {
            assert!(dans(*a, g.barre()), "{l}x{h} #{i}");
            for b in boites.iter().skip(i + 1) {
                let chevauche = a.w > 0 && b.w > 0 && a.x < b.x + b.w && b.x < a.x + a.w
                    && a.y < b.y + b.h && b.y < a.y + a.h;
                assert!(!chevauche, "{l}x{h}");
            }
        }
    }
}

#[test]
fn chaque_pixel_designe_la_cible_que_le_peintre_dessine() {
    // Le contrat du survol : element_sous(x, y) == i  <=>  element(i) contient (x, y).
    for vue in [Vue::Grille, Vue::Liste] {
        for (l, h) in FENETRES_FICHIERS {
            let g = Geometrie::new(l, h);
            for n in [0usize, 1, 7, 40] {
                for defil in [0usize, 1, 3] {
                    for y in (0..h).step_by(3) {
                        for x in (0..l).step_by(3) {
                            let attendu = (0..n).find(|&i| g.element(i, vue, defil).contient(x, y));
                            assert_eq!(g.element_sous(x, y, n, vue, defil), attendu,
                                "{vue:?} {l}x{h} n={n} defil={defil} ({x},{y})");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn les_elements_visibles_sont_dans_le_contenu_et_disjoints() {
    for vue in [Vue::Grille, Vue::Liste] {
        let g = Geometrie::new(760, 520);
        let visibles: Vec<dock::Boite> = (0..60).map(|i| g.element(i, vue, 2))
            .filter(|b| b.w > 0).collect();
        assert!(!visibles.is_empty());
        for (i, a) in visibles.iter().enumerate() {
            assert!(dans(*a, g.contenu()), "{vue:?}");
            for b in visibles.iter().skip(i + 1) {
                let chevauche = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                assert!(!chevauche, "{vue:?}");
            }
        }
    }
}

#[test]
fn le_defilement_est_borne_et_garde_la_selection_visible() {
    let g = Geometrie::new(760, 520);
    for vue in [Vue::Grille, Vue::Liste] {
        assert_eq!(g.defilement_max(0, vue), 0);
        assert_eq!(g.defilement_max(3, vue), 0, "peu d'elements : pas de defilement");
        let n = 200;
        let max = g.defilement_max(n, vue);
        assert!(max > 0);
        // Au defilement max, le dernier element est visible.
        assert!(g.element(n - 1, vue, max).w > 0, "{vue:?}");
        for sel in [0usize, 57, n - 1] {
            for defil in [0usize, 5, max] {
                let d = fichiers::defilement_pour(sel, defil, &g, vue);
                assert!(g.element(sel, vue, d).w > 0, "{vue:?} sel={sel} defil={defil}");
            }
        }
    }
}

#[test]
fn la_cible_suit_l_ordre_boutons_ariane_raccourcis_elements_fond() {
    let g = Geometrie::new(760, 520);
    let r = g.bouton(CibleF::Parent);
    assert_eq!(g.cible(r.x + 1, r.y + 1, 5, Vue::Grille, 0, &[]), CibleF::Parent);
    let a = g.zone_ariane();
    let seg = [(0usize, dock::Boite { x: a.x, y: a.y, w: 30, h: a.h })];
    assert_eq!(g.cible(a.x + 5, a.y + 5, 5, Vue::Grille, 0, &seg), CibleF::Segment(0));
    let rc = g.raccourci(4);
    assert_eq!(g.cible(rc.x + 3, rc.y + 3, 5, Vue::Grille, 0, &[]), CibleF::Raccourci(4));
    let e = g.element(2, Vue::Grille, 0);
    assert_eq!(g.cible(e.x + 5, e.y + 5, 5, Vue::Grille, 0, &[]), CibleF::Element(2));
    let c = g.contenu();
    assert_eq!(g.cible(c.x + c.w - 3, c.y + c.h - 3, 5, Vue::Grille, 0, &[]), CibleF::Fond);
    assert_eq!(g.cible(-5, -5, 5, Vue::Grille, 0, &[]), CibleF::Rien);
}

#[test]
fn les_raccourcis_sont_dans_la_barre_laterale_et_disjoints() {
    let g = Geometrie::new(760, 520);
    let mut prec: Option<dock::Boite> = None;
    for i in 0..fichiers::RACCOURCIS.len() {
        let b = g.raccourci(i);
        assert!(dans(b, g.laterale()), "{i}");
        // La fenetre telle que le bureau l'ouvre.
        let ouverte = Geometrie::new(774, 440);
        assert!(dans(ouverte.raccourci(i), ouverte.laterale()), "{i}");
        if let Some(p) = prec {
            assert!(b.y >= p.y + p.h, "{i}");
        }
        prec = Some(b);
    }
    assert!(g.titre_section(1) > g.raccourci(3).y, "section Emplacements sous Favoris");
    assert_eq!(Geometrie::new(400, 300).raccourci(0).w, 0, "repliee : aucun raccourci touchable");
}

#[test]
fn le_fil_d_ariane_tient_et_s_abrege_par_le_milieu() {
    let zone = dock::Boite { x: 100, y: 8, w: 300, h: 28 };
    let (tout, ell) = fichiers::segments(zone, &[40, 60, 50]);
    assert!(ell.is_none());
    assert_eq!(tout.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![0, 1, 2]);
    let (abrege, ell) = fichiers::segments(zone, &[40, 120, 120, 120, 90]);
    let idx: Vec<usize> = abrege.iter().map(|(i, _)| *i).collect();
    assert_eq!(idx[0], 0, "la racine reste");
    assert_eq!(*idx.last().unwrap(), 4, "le dossier courant reste");
    assert!(ell.is_some(), "une ellipse marque ce qui manque");
    for (_, b) in &abrege {
        assert!(b.x >= zone.x && b.x + b.w <= zone.x + zone.w);
    }
    let (seul, _) = fichiers::segments(zone, &[40, 900]);
    assert_eq!(seul.last().unwrap().0, 1, "dossier trop long : il reste, rogne");
}

#[test]
fn le_genre_vient_de_l_extension_et_un_dossier_reste_un_dossier() {
    assert_eq!(fichiers::genre("notes.TXT", false), Genre::Texte);
    assert_eq!(fichiers::genre("photo.jpeg", false), Genre::Image);
    assert_eq!(fichiers::genre("main.rs", false), Genre::Code);
    assert_eq!(fichiers::genre("a.tar", false), Genre::Archive);
    assert_eq!(fichiers::genre("init.elf", false), Genre::Executable);
    assert_eq!(fichiers::genre("Jeu.AppImage", false), Genre::Executable);
    assert_eq!(fichiers::genre("README", false), Genre::Fichier);
    assert_eq!(fichiers::genre(".profile", false), Genre::Fichier, "point initial : pas d'extension");
    assert_eq!(fichiers::genre("fin.", false), Genre::Fichier);
    assert_eq!(fichiers::genre("img.png", true), Genre::Dossier);
}

#[test]
fn le_tri_met_les_dossiers_d_abord_puis_l_ordre_alphabetique() {
    let e = |nom: &str, dossier: bool| Entree { nom: nom.into(), dossier, octets: 0 };
    let mut v = vec![e("zeta.txt", false), e("Beta", true), e("alpha", true),
        e("Alpha.txt", false), e("beta.txt", false)];
    fichiers::trie(&mut v);
    let noms: Vec<&str> = v.iter().map(|x| x.nom.as_str()).collect();
    assert_eq!(noms, vec!["alpha", "Beta", "Alpha.txt", "beta.txt", "zeta.txt"]);
}

#[test]
fn la_taille_se_lit_en_unites_francaises() {
    assert_eq!(fichiers::taille_lisible(0), "0 o");
    assert_eq!(fichiers::taille_lisible(1023), "1023 o");
    assert_eq!(fichiers::taille_lisible(1024), "1 Ko");
    assert_eq!(fichiers::taille_lisible(256 * 1024), "256 Ko");
    assert_eq!(fichiers::taille_lisible(3 * 1024 * 1024 + 512 * 1024), "3,5 Mo");
}

#[test]
fn la_selection_au_clavier_reste_bornee() {
    assert_eq!(fichiers::deplace_selection(None, 0, 1, 4), None);
    assert_eq!(fichiers::deplace_selection(None, 5, 1, 4), Some(0));
    assert_eq!(fichiers::deplace_selection(Some(4), 5, 1, 1), Some(4));
    assert_eq!(fichiers::deplace_selection(Some(0), 5, -1, 1), Some(0));
    assert_eq!(fichiers::deplace_selection(Some(1), 10, 1, 4), Some(5), "une rangee plus bas");
    assert_eq!(fichiers::deplace_selection(Some(9), 3, 0, 4), Some(2), "selection perimee ramenee");
}

/// « Copier le chemin du dossier » sortait du cadre (Trigkey, eea883bd2f70) :
/// 183 points pour 27 lettres, d'ou 7 par lettre.
#[test]
fn chaque_libelle_tient_dans_le_menu() {
    let place = fichiers::MENU_L - 2 * fichiers::MENU_REMBOURRAGE - 34;
    for (corbeille, element, dossier, texte) in (0..16).map(|b| (b & 1 != 0, b & 2 != 0, b & 4 != 0, b & 8 != 0)) {
        for action in fichiers::actions_dans(element, dossier, texte, corbeille) {
            let libelle = fichiers::libelle_action(*action, element);
            assert!(libelle.chars().count() as i32 * 7 <= place, "{libelle}");
        }
    }
}

#[test]
fn le_menu_contextuel_reste_dans_la_fenetre_et_designe_son_entree() {
    for (l, h) in FENETRES_FICHIERS {
        let g = Geometrie::new(l, h);
        for (x, y) in [(0, 0), (l - 1, h - 1), (l / 2, h / 2), (l + 50, -20)] {
            for n in 1..=3usize {
                let m = g.menu(x, y, n);
                assert!(m.x >= 0 && m.y >= 0 && m.x + m.w <= l && m.y + m.h <= h, "{l}x{h} ({x},{y})");
                for yy in m.y..m.y + m.h {
                    for xx in m.x..m.x + m.w {
                        let attendu = (0..n).find(|&i| Geometrie::entree_menu(m, i).contient(xx, yy));
                        assert_eq!(Geometrie::entree_sous(m, n, xx, yy), attendu);
                    }
                }
            }
        }
    }
    assert_eq!(fichiers::actions(true, true, false)[0], fichiers::Action::Ouvrir, "un dossier s'ouvre");
    assert_eq!(fichiers::actions(true, false, true)[0], fichiers::Action::OuvrirNotes,
        "un fichier texte s'ouvre dans Notes");
    assert!(!fichiers::actions(true, false, false).iter()
        .any(|a| matches!(a, fichiers::Action::Ouvrir | fichiers::Action::OuvrirNotes)),
        "un fichier qu'aucune application n'ouvre n'a pas d'entree Ouvrir");
    assert!(fichiers::editable_dans_notes(Genre::Texte, 10));
    assert!(!fichiers::editable_dans_notes(Genre::Image, 10));
    assert!(!fichiers::editable_dans_notes(Genre::Texte, fichiers::NOTES_MAX_OCTETS + 1));
}

#[test]
fn l_historique_recule_avance_et_saute_les_dossiers_disparus() {
    let mut h = fichiers::Historique::new();
    assert!(!h.peut_reculer() && !h.peut_avancer());
    h.visit(1, 2);
    h.visit(2, 3);
    h.visit(3, 3); // meme dossier : rien
    assert_eq!(h.back(3, |_| true), Some(2));
    assert!(h.peut_avancer());
    assert_eq!(h.forward(2, |_| true), Some(3));
    // Un dossier disparu (2) est saute au retour.
    assert_eq!(h.back(3, |n| *n != 2), Some(1));
    // Une nouvelle visite efface l'avenir.
    h.visit(1, 9);
    assert!(!h.peut_avancer());
}

#[test]
fn l_historique_reste_borne() {
    let mut h = fichiers::Historique::new();
    for i in 0..1000 {
        h.visit(i, i + 1);
    }
    let mut n = 0;
    let mut cur = 1000;
    while let Some(p) = h.back(cur, |_| true) {
        cur = p;
        n += 1;
    }
    assert_eq!(n, 32, "32 retours au plus");
}

#[test]
fn le_centre_porte_un_reglage_d_apparence_reel() {
    for (l, h) in ECRANS_CENTRE {
        let b = 30;
        for a in [centre::Action::Apparence, centre::Action::Animations] {
            let t = centre::boite_action(l, b, a);
            assert!(dans(t, centre::cadre(l, b)), "{l}x{h}: {a:?} dans le panneau");
            assert_eq!(centre::action_sous(l, b, t.x + 2, t.y + 2), Some(a));
        }
        assert!(dans(Boite8(centre::cadre(l, b)).0, centre::empreinte(l, b)));
    }
}

struct Boite8(dock::Boite);

#[test]
fn les_curseurs_du_centre_convertissent_la_position_en_valeur_et_inversement() {
    for (l, h) in ECRANS_CENTRE {
        let b = 30;
        for action in [centre::Action::VolumePiste, centre::Action::LuminositePiste] {
            let piste = centre::boite_action(l, b, action);
            assert!(piste.w > 100 && dans(piste, centre::cadre(l, b)), "{l}x{h}");
            assert_eq!(centre::valeur_piste(piste, piste.x - 50), 0, "borne basse");
            assert_eq!(centre::valeur_piste(piste, piste.x + piste.w + 50), 100, "borne haute");
            for v in 0..=100u8 {
                let x = centre::x_poignee(piste, v);
                let relu = centre::valeur_piste(piste, x);
                assert!((relu as i32 - v as i32).abs() <= 1, "{v} -> {x} -> {relu}");
                assert!(x >= piste.x && x <= piste.x + piste.w);
            }
            // Monotone.
            let mut prec = 0;
            for x in piste.x..piste.x + piste.w {
                let v = centre::valeur_piste(piste, x);
                assert!(v >= prec);
                prec = v;
            }
        }
        let muet = centre::boite_action(l, b, centre::Action::VolumeMuet);
        let piste = centre::boite_action(l, b, centre::Action::VolumePiste);
        assert!(muet.x + muet.w <= piste.x || muet.y >= piste.y + piste.h, "la sourdine ne recouvre pas la piste");
    }
}

// ─── Version et mise a jour (BOUCHAUD_ATELIER_VERSION_V1) ──────────────────

const VERSION_IMAGE: &str = "version=lab-7d75c210a297-s1796217976\ncommit=7d75c210a297fcb8e230782780a6588bd52650b8\nsequence=1796217976\ncanal=lab\nmateriel=x86_64-uefi\n";
/// 2026-12-02T14:00:00Z, apres la verification ci-dessous.
const MAINTENANT: u64 = 1_796_220_000;

fn sources<'a>(etat: &'a str, hist: &'a str) -> version::Sources<'a> {
    version::Sources {
        version: VERSION_IMAGE, ota_etat: etat, ota_historique: hist,
        slot: Some('B'), raison: "candidat_essai_consomme", sante: true, maintenant_s: MAINTENANT,
        commit_noyau: "",
    }
}

#[test]
fn version_jamais_verte_sans_verification() {
    let r = version::interprete(&sources("", ""));
    assert_eq!(r.etat, version::Etat::Inconnu);
    assert_eq!(r.commit, "7d75c210a297fcb8e230782780a6588bd52650b8");
    assert_eq!(r.ligne_courte(), "? BO \u{b7} 7d75c210");
    assert_eq!(r.installee, None, "une image flashee n'a pas de date d'installation");
    assert_eq!(r.compilee.as_deref(), Some("2026-12-02 13:26"));
}

#[test]
fn version_a_jour_exige_la_sequence_demarree_recente_et_saine() {
    let ok = "derniere_verification=2026-12-02T13:50:00Z source=http://m/lab resultat=a_jour sequence=1796217976\n";
    assert_eq!(version::interprete(&sources(ok, "")).etat, version::Etat::AJour);
    // Une autre sequence « a jour » ne prouve rien pour celle qui tourne.
    let autre = "derniere_verification=2026-12-02T13:50:00Z source=x resultat=a_jour sequence=1796000000\n";
    assert_ne!(version::interprete(&sources(autre, "")).etat, version::Etat::AJour);
    // Verification trop ancienne.
    let vieille = "derniere_verification=2026-11-20T13:50:00Z source=x resultat=a_jour sequence=1796217976\n";
    assert_eq!(version::interprete(&sources(vieille, "")).etat, version::Etat::Inconnu);
    // Horloge inconnue : pas de vert.
    let mut s = sources(ok, ""); s.maintenant_s = 0;
    assert_eq!(version::interprete(&s).etat, version::Etat::Inconnu);
    // Sante non confirmee : orange, meme verifiee.
    let mut s = sources(ok, ""); s.sante = false;
    assert_eq!(version::interprete(&s).etat, version::Etat::Degrade);
}

#[test]
fn version_injoignable_disponible_en_cours_rollback() {
    let refus = "derniere_verification=2026-12-02T13:50:00Z source=x resultat=refuse raison=transport\n";
    assert_eq!(version::interprete(&sources(refus, "")).etat, version::Etat::Inconnu);
    let dispo = "derniere_verification=2026-12-02T13:50:00Z source=x resultat=disponible sequence=1796227128\n";
    let r = version::interprete(&sources(dispo, ""));
    assert_eq!((r.etat, r.sequence_disponible), (version::Etat::Disponible, Some(1796227128)));
    // Une « disponible » plus ancienne que celle qui tourne n'en est pas une.
    let ancienne = "derniere_verification=2026-12-02T13:50:00Z source=x resultat=disponible sequence=1796000000\n";
    assert_ne!(version::interprete(&sources(ancienne, "")).etat, version::Etat::Disponible);
    let dl = format!("{}telechargement_en_cours=sequence=1796227128 debut=2026-12-02T13:55:00Z\n", dispo);
    assert_eq!(version::interprete(&sources(&dl, "")).etat, version::Etat::EnCours);
    let prete = "prochaine_installation=prete sequence=1796227128 version=v redemarrage=en_attente\n";
    assert_eq!(version::interprete(&sources(prete, "")).etat, version::Etat::EnCours);
    let mut s = sources(dispo, ""); s.raison = "rollback_candidat_epuise";
    assert_eq!(version::interprete(&s).etat, version::Etat::Degrade);
    let echec = "release_en_echec=1796227128\n";
    assert_eq!(version::interprete(&sources(echec, "")).etat, version::Etat::Degrade);
}

#[test]
fn version_date_d_installation_de_la_sequence_demarree() {
    let hist = "2026-12-01T10:00:00Z candidat_pret sequence=1796100000 version=a\n\
                2026-12-02T13:31:02Z candidat_pret sequence=1796217976 version=b\n\
                2026-12-02T13:40:00Z rollback raison=x slot=A\n";
    let r = version::interprete(&sources("", hist));
    assert_eq!(r.installee.as_deref(), Some("2026-12-02 13:31"));
    assert_eq!(r.ligne_date(), "install\u{e9}e 2026-12-02 13:31");
    assert_eq!(version::secondes_iso("pas une date"), None);
    assert_eq!(version::secondes_iso("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(version::date_courte(1_796_217_976), "2026-12-02 13:26");
}

#[test]
fn version_chaque_etat_a_un_glyphe_et_un_mot_distincts() {
    use version::Etat::*;
    let tous = [AJour, Disponible, EnCours, Degrade, Inconnu];
    for (i, a) in tous.iter().enumerate() {
        for b in &tous[i + 1..] {
            assert_ne!(a.glyphe(), b.glyphe());
            assert_ne!(a.libelle(), b.libelle());
            assert_ne!(a.couleur(), b.couleur());
        }
    }
}

#[test]
fn version_sans_a_b_est_grise_et_nomme_le_noyau() {
    let s = version::Sources { version: "", ota_etat: "", ota_historique: "", slot: None,
        raison: "", sante: false, maintenant_s: MAINTENANT, commit_noyau: "2136ac1a6d82" };
    let r = version::interprete(&s);
    assert_eq!(r.etat, version::Etat::Inconnu, "pas d'orange sans mecanisme A/B");
    assert_eq!(r.ligne_courte(), "? BO \u{b7} 2136ac1a");
}

#[test]
fn version_mise_en_service_prime_et_libelles_humains() {
    let hist = "2026-12-02T13:31:02Z candidat_pret sequence=1796217976 version=b\n\
                2026-12-02T13:35:40Z mise_en_service sequence=1796217976 version=b slot=B demarrage=candidat_essai_consomme\n";
    let r = version::interprete(&sources("", hist));
    assert_eq!(r.installee.as_deref(), Some("2026-12-02 13:35"));
    assert_eq!(version::raison_humaine("candidat_essai_consomme"), "premier d\u{e9}marrage de la nouvelle version");
    assert_eq!(version::raison_humaine("rollback_candidat_epuise"), "retour automatique sur la version saine");
    assert_eq!(version::resultat_humain("a_jour sequence=1"), "aucune version plus r\u{e9}cente");
    assert_eq!(version::resultat_humain("refuse raison=transport_tcp"), "v\u{e9}rification impossible (transport tcp)");
    assert_eq!(version::canal_humain("lab"), "laboratoire");
}

#[test]
fn le_badge_distingue_deux_builds() {
    let (v, d) = version::interprete(&sources("", "")).lignes_badge("0.35.0", "LAB");
    assert_eq!(v, "Bouchaud OS 0.35.0 \u{b7} 7d75c210");
    assert_eq!(d, "LAB \u{b7} slot B \u{b7} canal lab");
    let sans = version::Sources { version: "", ota_etat: "", ota_historique: "", slot: None,
        raison: "", sante: false, maintenant_s: MAINTENANT, commit_noyau: "b5e3e49e0000" };
    let (v, d) = version::interprete(&sans).lignes_badge("0.35.0", "production");
    assert!(v.ends_with("b5e3e49e"));
    assert_eq!(d, "production \u{b7} sans A/B \u{b7} canal inconnu");
}

/// BOUCHAUD_ILOTS_V1 : l'ilot des applications est une pilule, l'icone agrandie
/// tient dans sa case, et la loupe suit `cos²`.
#[test]
fn le_dock_est_une_pilule_et_sa_loupe_suit_cos_carre() {
    assert_eq!(dock::RAYON as i32 * 2, dock::HAUTEUR);
    assert!(dock::ICONE < dock::ICONE_MAX && dock::ICONE_MAX <= dock::CELLULE);
    let a = dock::agence(1280, 720, 0, dock::Contenu { epingles: 8, autres: 1 }, None, 256);
    for r in 0..a.n {
        for l in [dock::POINT, dock::TRAIT_ACTIF] {
            let t = a.indicateur(r, l);
            assert!(dans(t, a.cadre) && t.x >= a.cellule(r).x && t.x + t.w <= a.cellule(r).x + a.cellule(r).w);
            assert!(t.y >= a.ligne_icones(), "le trait est sous l'icone");
        }
    }
    for pas in 0..=20 {
        let d = dock::RAYON_INFLUENCE * pas / 20;
        let k = (d as f32 / dock::RAYON_INFLUENCE as f32 * std::f32::consts::FRAC_PI_2).cos();
        assert!((dock::influence(d) as f32 - k * k * 256.0).abs() <= 1.5, "d={d}");
    }
}

#[test]
fn le_lanceur_range_ses_applications_sans_chevauchement_et_le_clic_les_designe() {
    for (l, h) in [(1280, 720), (1920, 1080), (2560, 1440)] {
        let bas = h - dock::HAUTEUR_ZONE as i32;
        let n = 24;
        let zone = lanceur::carte(l, bas, l * 3 / 4, n);
        assert!(dans(zone, dock::Boite { x: 0, y: 0, w: l, h: bas }), "{l}x{h} : la carte sort de l'ecran");
        assert!(dans(lanceur::champ(zone), zone));
        let bouton = lanceur::bouton(zone, 0);
        for i in 0..lanceur::BOUTONS.len() {
            let b = lanceur::bouton(zone, i);
            assert!(dans(b, zone));
            assert_eq!(lanceur::bouton_sous(zone, b.x + 2, b.y + 2), Some(i));
        }
        for i in 0..n {
            let c = lanceur::cellule(zone, i);
            assert!(dans(c, zone), "{l}x{h} : case {i} hors de la zone");
            assert!(c.y >= lanceur::champ(zone).y + lanceur::CHAMP_H && c.y + c.h <= bouton.y, "{l}x{h} : case {i}");
            assert_eq!(lanceur::case_sous(zone, n, c.x + c.w / 2, c.y + c.h / 2), Some(i));
            for k in i + 1..n {
                let o = lanceur::cellule(zone, k);
                assert!(c.x + c.w <= o.x || o.x + o.w <= c.x || c.y + c.h <= o.y || o.y + o.h <= c.y,
                    "{l}x{h} : cases {i} et {k}");
            }
        }
        assert_eq!(lanceur::case_sous(zone, n, zone.x + 2, zone.y + 2), None);
    }
}

#[test]
fn la_recherche_ignore_accents_et_majuscules_et_classe_les_debuts_de_nom() {
    let noms = ["Terminal", "Notes", "Téléchargements", "mes notes.txt", "Insights", "annotes"];
    assert_eq!(recherche::meilleurs("tele", noms.iter().map(|n| (*n, ""))), vec![2]);
    // Debut du nom, puis debut d'un mot, puis milieu.
    assert_eq!(recherche::meilleurs("NOTE", noms.iter().map(|n| (*n, ""))), vec![1, 3, 5]);
    assert!(recherche::meilleurs("", noms.iter().map(|n| (*n, ""))).is_empty());
    // Le nom passe devant le mot-cle, meme place apres ; le mot-cle trouve encore.
    let veille = [("Énergie", "batterie veille"), ("Mettre en veille", ""), ("Notes", "")];
    assert_eq!(recherche::meilleurs("veille", veille.iter().copied()), vec![1, 0]);
    assert_eq!(recherche::meilleurs("batterie", veille.iter().copied()), vec![0]);
    assert!(recherche::meilleurs("zzz", noms.iter().map(|n| (*n, ""))).is_empty());
    let beaucoup: Vec<String> = (0..30).map(|i| format!("note {i}")).collect();
    assert_eq!(recherche::meilleurs("note", beaucoup.iter().map(|s| (s.as_str(), ""))).len(),
        recherche::MAX_RESULTATS);
}

#[test]
fn les_resultats_tiennent_au_dessus_du_dock_et_le_clic_les_designe() {
    for (l, h) in [(1280, 720), (1920, 1080), (2560, 1440)] {
        let p = recherche::panneau(l, h, recherche::MAX_RESULTATS);
        assert!(p.y + p.h < h - dock::HAUTEUR_ZONE as i32, "{l}x{h}");
        for i in 0..recherche::MAX_RESULTATS {
            let c = recherche::ligne(l, h, i);
            assert!(dans(c, p));
            assert_eq!(recherche::ligne_sous(l, h, recherche::MAX_RESULTATS, c.x + 3, c.y + 3), Some(i));
        }
    }
}

#[test]
fn le_menu_fenetre_designe_chaque_commande_dans_son_panneau() {
    let p = menu_fenetre::panneau(120, 28);
    for (i, &action) in menu_fenetre::ACTIONS.iter().enumerate() {
        let c = menu_fenetre::ligne(120, 28, i);
        assert!(dans(c, p));
        assert_eq!(menu_fenetre::ligne_sous(120, 28, c.x + 2, c.y + 2), Some(i));
        assert!(!menu_fenetre::libelle(action, false).is_empty());
    }
    assert_eq!(menu_fenetre::ligne_sous(120, 28, p.x - 5, p.y + 10), None);
    assert_eq!(menu_fenetre::libelle(menu_fenetre::Action::Agrandir, true), "Restaurer");
}

#[test]
fn le_genie_part_de_la_fenetre_et_finit_dans_le_dock() {
    use animations::{genie, opacite_genie};
    use dock::Boite;
    let f = Boite { x: 200, y: 60, w: 800, h: 560 };
    let d = Boite { x: 900, y: 650, w: 48, h: 48 };
    // Au depart : exactement la fenetre.
    assert_eq!(genie(f, d, 0, 0), (60, 200, 1000));
    assert_eq!(genie(f, d, 0, 1000), (620, 200, 1000));
    // A l'arrivee : exactement la place.
    assert_eq!(genie(f, d, 1000, 0), (650, 900, 948));
    assert_eq!(genie(f, d, 1000, 1000), (698, 900, 948));
    // En route : le pied est plus etroit que le haut (l'entonnoir).
    let (_, hg, hd) = genie(f, d, 350, 0);
    let (_, bg, bd) = genie(f, d, 350, 1000);
    assert!(bd - bg < hd - hg);
    assert_eq!((opacite_genie(0), opacite_genie(1000)), (255, 0));
}

#[test]
fn les_lignes_du_genie_ne_se_croisent_jamais() {
    use animations::genie;
    use dock::Boite;
    let f = Boite { x: 0, y: 28, w: 1280, h: 620 };
    let d = Boite { x: 600, y: 660, w: 40, h: 40 };
    for p in (0..=1000).step_by(25) {
        let mut avant = i32::MIN;
        for v in (0..=1000).step_by(10) {
            let (y, g, dr) = genie(f, d, p, v);
            assert!(y >= avant, "p={p} v={v}");
            assert!(dr >= g);
            avant = y;
        }
    }
}

#[test]
fn le_zoom_glisse_puis_se_fond() {
    use animations::{zoom, ZOOM_DEPLACEMENT};
    use dock::Boite;
    let a = Boite { x: 100, y: 100, w: 400, h: 300 };
    let b = Boite { x: 0, y: 28, w: 1280, h: 620 };
    assert_eq!(zoom(a, b, 0), (a, 255));
    assert_eq!(zoom(a, b, ZOOM_DEPLACEMENT), (b, 255));
    assert_eq!(zoom(a, b, 1000), (b, 0));
}

#[test]
fn la_courbe_mac_va_de_zero_a_un_sans_reculer() {
    use mouvement::{applique, Courbe};
    assert_eq!(applique(Courbe::Mac, 0), 0);
    assert!(applique(Courbe::Mac, 1000) >= 997);
    let mut avant = 0;
    for p in 0..=1000 {
        let v = applique(Courbe::Mac, p);
        assert!(v >= avant, "p={p}");
        avant = v;
    }
    // Le milieu de cubic-bezier(0.25, 0.1, 0.25, 1) vaut environ 0,80.
    assert!((780..=830).contains(&applique(Courbe::Mac, 500)));
}

#[test]
fn un_nom_libre_ne_prend_jamais_un_nom_existant() {
    use fichiers::nom_libre;
    assert_eq!(nom_libre("Nouveau dossier", &[]), "Nouveau dossier");
    assert_eq!(nom_libre("Nouveau dossier", &["Nouveau dossier"]), "Nouveau dossier 2");
    assert_eq!(nom_libre("Nouveau dossier", &["Nouveau dossier", "Nouveau dossier 2"]), "Nouveau dossier 3");
    assert_eq!(nom_libre("Nouveau dossier", &["Nouveau dossier 2"]), "Nouveau dossier");
}

#[test]
fn le_menu_des_fichiers_propose_creer_dans_le_vide_et_supprimer_sur_un_element() {
    use fichiers::{actions, Action};
    let vide = actions(false, false, false);
    assert!(vide.contains(&Action::NouveauDossier) && vide.contains(&Action::NouveauFichier));
    assert!(!vide.contains(&Action::Supprimer));
    for (dossier, texte) in [(true, false), (false, true), (false, false)] {
        let a = actions(true, dossier, texte);
        assert!(a.contains(&Action::Supprimer), "{a:?}");
        assert!(!a.contains(&Action::NouveauDossier));
    }
}

#[test]
fn le_menu_des_fichiers_propose_presse_papiers_renommage_et_corbeille() {
    use fichiers::{actions, actions_dans, Action};
    for (dossier, texte) in [(true, false), (false, true), (false, false)] {
        let a = actions(true, dossier, texte);
        for voulue in [Action::Copier, Action::Couper, Action::Renommer, Action::Corbeille] {
            assert!(a.contains(&voulue), "{voulue:?} manque : {a:?}");
        }
        assert!(!a.contains(&Action::Coller), "Coller se fait dans le vide : {a:?}");
    }
    assert!(actions(false, false, false).contains(&Action::Coller));
    // Dans la corbeille : restaurer et vider, jamais renommer ni couper.
    let sur_element = actions_dans(true, false, false, true);
    assert!(sur_element.contains(&Action::Restaurer) && !sur_element.contains(&Action::Renommer));
    assert!(!sur_element.contains(&Action::Corbeille), "pas de corbeille de la corbeille");
    let vide = actions_dans(false, false, false, true);
    assert!(vide.contains(&Action::ViderCorbeille) && !vide.contains(&Action::NouveauFichier));
}

#[test]
fn une_copie_prend_un_nom_libre_sans_ecraser() {
    use fichiers::nom_copie;
    assert_eq!(nom_copie("a.txt", &["b"]), "a.txt", "pas de conflit : meme nom");
    assert_eq!(nom_copie("a.txt", &["a.txt"]), "a.txt (copie)");
    assert_eq!(nom_copie("a.txt", &["a.txt", "a.txt (copie)"]), "a.txt (copie 2)");
    assert_eq!(nom_copie("a.txt", &["a.txt", "a.txt (copie)", "a.txt (copie 2)"]), "a.txt (copie 3)");
}

#[test]
fn la_corbeille_retient_l_origine_de_chaque_element() {
    use fichiers::{dossier_et_nom, origine_de, origines_note, origines_oublie};
    let t = origines_note("", "rapport.txt", "/persist/home/arthur/Documents/rapport.txt");
    let t = origines_note(&t, "photo.png", "/persist/home/arthur/Images/photo.png");
    assert_eq!(origine_de(&t, "rapport.txt"), Some("/persist/home/arthur/Documents/rapport.txt"));
    assert_eq!(origine_de(&t, "inconnu"), None);
    // Une seconde suppression du meme nom remplace, ne duplique pas.
    let t = origines_note(&t, "rapport.txt", "/tmp/rapport.txt");
    assert_eq!(t.lines().filter(|l| l.starts_with("rapport.txt\t")).count(), 1);
    assert_eq!(origine_de(&t, "rapport.txt"), Some("/tmp/rapport.txt"));
    let t = origines_oublie(&t, "rapport.txt");
    assert_eq!(origine_de(&t, "rapport.txt"), None);
    assert_eq!(origine_de(&t, "photo.png"), Some("/persist/home/arthur/Images/photo.png"));
    assert_eq!(dossier_et_nom("/a/b/c.txt"), ("/a/b", "c.txt"));
    assert_eq!(dossier_et_nom("/c.txt"), ("/", "c.txt"));
}

#[test]
fn une_saisie_s_edite_au_milieu_accents_compris() {
    use saisie::{Geste::*, Saisie};
    let mut s = Saisie::neuve("montre l'été");
    for g in [Gauche, Gauche, Retour, Caractere('É')] {
        s.geste(g, false, 100);
    }
    assert_eq!((s.texte(), s.avant()), ("montre l'Été", "montre l'É"));
    s.geste(Gauche, true, 100);
    assert_eq!(s.avant(), "montre ");
    s.geste(Supprimer, true, 100);
    assert_eq!(s.texte(), "montre ");
    s.geste(Debut, false, 100);
    s.geste(Supprimer, false, 100);
    s.geste(Droite, false, 100);
    assert_eq!((s.texte(), s.avant()), ("ontre ", "o"));
    assert!(!s.geste(Caractere('c'), true, 100), "Ctrl+lettre n'ecrit rien");
    s.geste(Fin, false, 100);
    s.insere("a\nb\u{7}", 8);
    assert_eq!(s.texte(), "ontre a ", "un collage tient sur une ligne et dans la limite");
    let mut vide = Saisie::default();
    for g in [Retour, Supprimer, Gauche, Droite, Debut, Fin] {
        assert!(!vide.geste(g, true, 9) && !vide.geste(g, false, 9));
    }
}

#[test]
fn les_fleches_haut_et_bas_rejouent_les_commandes() {
    use saisie::{LigneCommande, Saisie};
    let mut l = LigneCommande::default();
    for c in ["ip", "arp", "arp"] {
        l.saisie = Saisie::neuve(c);
        assert_eq!(l.valide(), c);
    }
    l.saisie = Saisie::neuve("en cours");
    let mut vues = Vec::new();
    for haut in [true, true, true, false, false, false] {
        l.remonte(haut);
        vues.push(l.saisie.texte().to_string());
    }
    assert_eq!(vues, ["arp", "ip", "ip", "arp", "en cours", "en cours"]);
}

#[test]
fn la_selection_suit_le_fichier_quand_la_liste_change() {
    use fichiers::{par_nom, rang, trie, Entree};
    let e = |nom: &str| Entree { nom: nom.into(), dossier: false, octets: 0 };
    let mut liste = vec![e("banane"), e("cerise")];
    trie(&mut liste);
    let choisi = liste[0].nom.clone();
    liste.push(e("abricot"));
    trie(&mut liste);
    assert_eq!(liste[0].nom, "abricot", "le rang 0 designe maintenant un autre fichier");
    assert_eq!(rang(&liste, &choisi), Some(1));
    assert_eq!(par_nom(&liste, &choisi).unwrap().nom, "banane");
    liste.retain(|x| x.nom != choisi);
    assert_eq!(rang(&liste, &choisi), None, "un fichier disparu ne designe personne");
    assert!(par_nom(&liste, &choisi).is_none());
}

// --- Bouchaud Commande : la mise en page en cases ------------------------------

fn en_texte(i: &console::Image) -> Vec<String> {
    i.rangs.iter().map(|r| {
        let mut t: Vec<char> = Vec::new();
        for b in r {
            assert!(t.len() <= b.col, "deux morceaux se chevauchent : {r:?}");
            t.resize(b.col, ' ');
            t.extend(b.texte.chars());
        }
        t.into_iter().collect()
    }).collect()
}

fn vue<'a>(lignes: &'a [console::Ligne], texte: &'a str) -> console::Vue<'a> {
    console::Vue { lignes, partiel: None, occupe: None, question: None, avant: texte, texte, invite: "Demandez",
        palette: None, gauche: "~", droite: "local", defil: 0 }
}

fn affiche(i: &console::Image) { for l in en_texte(i) { println!("|{l}") } }

#[test]
fn console_accueil_et_sortie() {
    use console::*;
    let mut l: Vec<Ligne> = (0..BANNIERE).map(|n| Ligne::neuve(Genre::Banniere(n), "")).collect();
    l.push(Ligne::neuve(Genre::Moi, "c'est quoi mon ip"));
    l.push(Ligne { genre: Genre::Action(Etat::Reussi), texte: "ip".into(), detail: "Vos adresses réseau".into() });
    l.push(Ligne::neuve(Genre::Sortie, "eth0 192.168.1.95"));
    l.push(Ligne::neuve(Genre::Sortie, "lo 127.0.0.1"));
    let i = compose(&vue(&l, ""), 100, 34);
    affiche(&i);
    let t = en_texte(&i);
    assert!(t.len() <= 34 && t.iter().all(|r| r.chars().count() <= 100));
    assert!(t[0].contains("██████╗"));
    let sortie = t.iter().position(|r| r == "  ⎿  eth0 192.168.1.95").unwrap();
    assert_eq!(t[sortie + 1], "     lo 127.0.0.1", "une seule equerre par sortie");
    assert!(t[sortie - 1].starts_with("● ip  Vos adresses"));
    let (x, y) = i.curseur.unwrap();
    assert!(x == 4 && t[y].starts_with("│ ❯  Demandez"));
    // Trop etroit pour les grandes lettres : le nom en clair, une fois.
    let e = en_texte(&compose(&vue(&l, ""), 50, 34));
    assert_eq!(e.iter().filter(|r| r.contains("BOUCHAUD COMMANDE")).count(), 1);
    assert!(e.iter().all(|r| !r.contains('█')));
}

#[test]
fn console_banniere_alignee() {
    for mot in 0..2 {
        let l: Vec<usize> = (0..6).map(|h| console::banniere(mot * 6 + h, 100).unwrap().chars().count()).collect();
        assert!(l.iter().all(|x| *x == l[0]), "{l:?}");
    }
}

#[test]
fn console_question_et_palette() {
    use console::*;
    let titre = ["Arrêter ce programme : kill 42".to_string(), "Attention : effet immédiat.".to_string()];
    let options = [("Oui".to_string(), String::new()), ("Non".to_string(), "ne rien faire".to_string())];
    let mut v = vue(&[], "");
    v.question = Some(Liste { titre: &titre, options: &options, choix: 1 });
    let i = compose(&v, 60, 20);
    affiche(&i);
    let t = en_texte(&i);
    assert!(i.curseur.is_none() && i.cibles.len() == 2);
    assert!(t[i.cibles[1].0].contains("❯ Non") && t[i.cibles[0].0].contains("Oui"));
    let beaucoup: Vec<(String, String)> = (0..30).map(|n| (format!("/c{n}"), "fait ceci".into())).collect();
    let mut v = vue(&[], "/");
    v.palette = Some(Liste { titre: &[], options: &beaucoup, choix: 29 });
    let i = compose(&v, 60, 30);
    affiche(&i);
    let t = en_texte(&i);
    assert_eq!(i.cibles.len(), PALETTE);
    let (r, n) = *i.cibles.last().unwrap();
    assert!(n == 29 && t[r].contains("❯ /c29"));
}

#[test]
fn console_defile_coupe_et_tient_partout() {
    use console::*;
    let l: Vec<Ligne> = (0..200).map(|n| Ligne::neuve(Genre::Sortie, format!("ligne {n}"))).collect();
    let mut v = vue(&l, "");
    assert!(en_texte(&compose(&v, 60, 20)).iter().any(|r| r.ends_with("ligne 199")));
    v.defil = 100;
    let t = en_texte(&compose(&v, 60, 20));
    assert!(!t.iter().any(|r| r.ends_with("ligne 199")) && t.iter().any(|r| r.ends_with("ligne 99")));
    v.defil = 100_000;
    assert!(en_texte(&compose(&v, 60, 20))[0].ends_with("ligne 0"));
    assert_eq!(coupe("un deux trois", 7, true), ["un deux", "trois"]);
    assert_eq!(coupe("un deux trois", 6, true), ["un", "deux", "trois"]);
    assert_eq!(coupe("abcdefgh", 3, false), ["abc", "def", "gh"]);
    assert_eq!(coupe("abcdefgh ij", 3, true).concat().replace(' ', ""), "abcdefghij");
    // Aucune taille, aucun texte ne fait deborder ni paniquer.
    let options = [("Oui".to_string(), "précision ".repeat(9)), ("é".repeat(80), String::new())];
    let titre = ["é ".repeat(90)];
    for cols in [0, 1, 20, 21, 37, 80, 140] { for h in [0, 1, 4, 5, 9, 30] { for texte in ["", "abc", &"é".repeat(300)] {
        for mode in 0..3 {
            let mut v = vue(&l, texte);
            v.occupe = Some(("Réflexion…", 7));
            if mode == 1 { v.question = Some(Liste { titre: &titre, options: &options, choix: 1 }) }
            if mode == 2 { v.palette = Some(Liste { titre: &[], options: &options, choix: 0 }) }
            let i = compose(&v, cols, h);
            assert!(i.rangs.len() <= h.max(4));
            assert!(en_texte(&i).iter().all(|r| r.chars().count() <= cols.max(20)), "{cols} {h} {mode}");
            if let Some((x, y)) = i.curseur { assert!(x < cols.max(20) && y < i.rangs.len()) }
        }
    } } }
}

/// Le chemin vectoriel du fond floute rend les pixels du chemin simple.
#[test]
fn flou_du_lanceur_identique_au_simple() {
    use echelle::{agrandit_avx2, assombrit, mele_avx2, mix, place};
    if !std::is_x86_feature_detected!("avx2") { return; }
    let ql = 100usize;
    let rang: Vec<u32> = (0..ql as u32).map(|i| i.wrapping_mul(0x9e37_79b9) | 0xff00_0000).collect();
    for x0 in 0..9 {
        for l in [1usize, 5, 37, 380] {
            let debut = place(x0, ql).0;
            let a = &rang[debut..=place(x0 + l - 1, ql).1];
            let mut sortie = vec![0u32; l];
            let (de, fin) = unsafe { agrandit_avx2(a, x0, debut, &mut sortie) };
            for i in de..fin {
                let (g, d, f) = place(x0 + i, ql);
                assert_eq!(sortie[i], mix(rang[g], rang[d], f), "x0={x0} l={l} i={i}");
            }
            assert!(l < 12 || fin - de > l - 12);
            let mut sombre = sortie.clone();
            assombrit(&mut sombre, 141, true);
            assert!(sombre.iter().zip(&sortie).all(|(s, p)| *s == mix(0, *p, 141)));
        }
    }
    let autre: Vec<u32> = rang.iter().map(|p| p.rotate_left(9) & 0xff_ffff).collect();
    for t in [0, 32, 141, 256] {
        let mut m = rang.clone();
        let n = unsafe { mele_avx2(&mut m, &autre, t) };
        assert!(n == 96 && (0..n).all(|i| m[i] & 0xff_ffff == mix(autre[i], rang[i], t)));
    }
}

/// Le flou du dock et de la barre : AVX2 et boucle simple, au bit pres.
#[test]
fn flou_vectoriel_identique_au_simple() {
    use std::sync::atomic::Ordering::Relaxed;
    if !std::is_x86_feature_detected!("avx2") { return; }
    for (l, h) in [(1usize, 1usize), (7, 5), (8, 4), (9, 9), (33, 30), (690, 80), (691, 83), (1920, 30)] {
        let src: Vec<u32> = (0..l * h).map(|i| (i as u32).wrapping_mul(0x9e37_79b9) ^ (i as u32) << 7).collect();
        let (mut a, mut b) = (src.clone(), src);
        flou::floute_reduit(&mut a, l, h, 4, 4);
        echelle::AVX2.store(true, Relaxed);
        flou::floute_reduit(&mut b, l, h, 4, 4);
        echelle::AVX2.store(false, Relaxed);
        assert!(a == b, "{l}x{h}");
    }
}

/// Le noyau n'a pas de registres vectoriels a la compilation : un intrinseque y
/// devient du code scalaire. Le bureau n'ecrit son AVX2 qu'en `asm!`.
#[test]
fn aucun_intrinseque_vectoriel_dans_le_bureau() {
    for f in std::fs::read_dir("src/gui/atelier").expect("a lancer depuis la racine").flatten() {
        let texte = std::fs::read_to_string(f.path()).unwrap_or_default();
        assert!(!texte.lines().any(|l| !l.trim_start().starts_with("//") && l.contains("_mm256_")), "{:?}", f.path());
    }
}

// ─── Ombre du verre ───────────────────────────────────────────────────────

/// Alpha de l'ombre a `(x, y)` d'une plaque `w`×`h` de rayon `r`, telle que
/// `matiere::ombre_verre` la lit.
fn ombre_en(coin: &ombre::Coin, w: i32, h: i32, x: i32, y: i32) -> u8 {
    let l = coin.ligne(y, h);
    let d = x.min(w - 1 - x) + ombre::PEINTE;
    if l.is_empty() || d < 0 { 0 } else { l[(d as usize).min(l.len() - 1)] }
}

/// Chaque ligne demandee existe, y compris juste au-dela des bords : une plaque
/// aux coins peu arrondis lisait avant la table et arretait le noyau.
#[test]
fn l_ombre_repond_a_toute_ligne_pour_tout_rayon() {
    for r in 0..=ombre::RAYON_MAX {
        for force in [0, 50, 100] {
            let c = ombre::Coin::neuf(r, force);
            for h in [1, 2, 24, 40, 2 * r.max(1), 400] {
                for y in -200..h + 200 {
                    let l = c.ligne(y, h);
                    if force == 0 { assert!(l.iter().all(|a| *a == 0), "sans ombre r={r}"); }
                }
                assert!(c.ligne(h + ombre::DEBORD + 1, h).iter().all(|a| *a <= 2), "r={r} h={h}");
            }
        }
    }
}

#[test]
fn l_ombre_tombe_et_s_eteint_en_s_eloignant() {
    let (w, h) = (300, 120);
    let c = ombre::Coin::neuf(28, 100);
    let milieu = w / 2;
    for y in h..h + ombre::DEBORD - 1 {
        assert!(ombre_en(&c, w, h, milieu, y) >= ombre_en(&c, w, h, milieu, y + 1), "y={y}");
    }
    // Jusqu'au dernier pixel dehors : sous le verre, rien n'est peint.
    assert_eq!(ombre_en(&c, w, h, 0, h / 2), 0);
    for x in -ombre::PEINTE..-1 {
        assert!(ombre_en(&c, w, h, x, h / 2) <= ombre_en(&c, w, h, x + 1, h / 2), "x={x}");
    }
    // Plus marquee dessous que dessus : elle tombe.
    assert!(ombre_en(&c, w, h, milieu, h + 4) > ombre_en(&c, w, h, milieu, -5));
    let faible = ombre::Coin::neuf(28, 50);
    assert!(ombre_en(&faible, w, h, milieu, h + 2) < ombre_en(&c, w, h, milieu, h + 2));
}

// ─── Personnalisation ─────────────────────────────────────────────────────

#[test]
fn les_widgets_se_retirent_un_par_un() {
    let mut c = personnalisation::ORIGINE;
    assert!(c.regle("calendrier", "0"));
    assert_eq!(c.widgets, [true, false, true]);
    assert!(c.texte().contains("controle=1\ncalendrier=0\nmachine=1\n"));
    // Un choix garde par une version ou les trois n'en faisaient qu'un.
    assert!(c.regle("widgets", "0"));
    assert_eq!(c.widgets, [false; 3]);
    assert!(!c.regle("widgets", "2"));
    assert_eq!(c.widgets, [false; 3]);
}

#[test]
fn chaque_choix_ecrit_se_relit() {
    use personnalisation::{Choix, ORIGINE};
    let autre = Choix { accent: Some(0x00a0ff), verre: 30, flou: 2, ombres: 0, contour: 2, coins: 0, souple: false,
        vitesse: 2, loupe: 0, bond: false, processeur: false, memoire: false, date: false, widgets: [false, true, false], ..ORIGINE };
    let mut autre = autre;
    assert!(autre.regle("barre", ""), "une barre vide est un choix");
    assert!(autre.barre.kinds().is_empty());
    assert!(autre.regle("barre", "11,6") && autre.barre.kinds() == [11, 6], "dans l'ordre choisi");
    let mut relu = ORIGINE;
    for ligne in autre.texte().lines() {
        let (cle, valeur) = ligne.split_once('=').unwrap();
        assert!(relu.regle(cle, valeur), "{ligne}");
    }
    assert_eq!(relu, autre);
    for ligne in ORIGINE.texte().lines() {
        let (cle, valeur) = ligne.split_once('=').unwrap();
        assert!(relu.regle(cle, valeur), "{ligne}");
    }
    assert_eq!(relu, ORIGINE);
}

#[test]
fn un_choix_inconnu_ou_hors_bornes_ne_change_rien() {
    use personnalisation::ORIGINE;
    for (cle, valeur) in [("verre", "29"), ("verre", "96"), ("verre", "-1"), ("verre", ""), ("flou", "3"),
        ("ombres", "101"), ("coins", "300"), ("accent", "12345"), ("accent", "+12345"), ("accent", "bleu12"),
        ("souple", "oui"), ("vitesse", "9"), ("inconnu", "1"), ("", ""),
        ("barre", "1,1"), ("barre", "64"), ("barre", "1,"), ("barre", "a"), ("barre", "0,1,2,3,4,5,6,7,8,9,10,11,12")] {
        let mut c = ORIGINE;
        assert!(!c.regle(cle, valeur), "{cle}={valeur}");
        assert_eq!(c, ORIGINE, "{cle}={valeur}");
    }
}

// ─── Ressorts ─────────────────────────────────────────────────────────────

#[test]
fn chaque_ressort_part_de_zero_et_se_pose() {
    for (nom, r) in [("panneau", ressort::PANNEAU), ("retrait", ressort::RETRAIT), ("suivi", ressort::SUIVI),
        ("emerge", ressort::EMERGE), ("plonge", ressort::PLONGE)] {
        assert_eq!(r.avance(0), 0, "{nom}");
        let pose = r.pose_ms(0.004) as u64;
        assert!((100..=1500).contains(&pose), "{nom} : {pose} ms");
        for ms in pose..pose + 500 {
            assert!((r.avance(ms) as i32 - PLEIN as i32).abs() <= 5, "{nom} a {ms} ms");
        }
        // Le retrait ne depasse jamais : rien ne doit rebondir en partant.
        let pic = (0..pose).map(|ms| r.avance(ms)).max().unwrap();
        if r.zeta >= 1.0 { assert!(pic <= PLEIN as u32, "{nom}"); } else { assert!(pic > PLEIN as u32 && pic < 1200, "{nom} : {pic}"); }
    }
}

/// Rapport de contraste WCAG.
fn rapport(a: u32, b: u32) -> f64 {
    let l = |c: u32| {
        let k = |v: u32| { let v = (v & 0xff) as f64 / 255.0; if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
        0.2126 * k(c >> 16) + 0.7152 * k(c >> 8) + 0.0722 * k(c)
    };
    let (a, b) = (l(a), l(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn le_contraste_renforce_se_lit() {
    for (p, a) in [(theme::CLAIRE, theme::Apparence::Claire), (theme::SOMBRE, theme::Apparence::Sombre)] {
        let r = theme::renforcee(p, a);
        for texte in [r.encre, r.encre_douce, r.encre_tenue] {
            for fond in [r.verre, r.verre_bas, r.contenu, r.lateral, r.champ] {
                assert!(rapport(texte, fond) >= 7.0, "{texte:06x} sur {fond:06x} : {:.1}", rapport(texte, fond));
            }
        }
        assert!(rapport(r.infobulle_encre, r.infobulle) >= 7.0);
        assert!(rapport(r.sur_accent, r.accent) >= 4.5, "{:.1}", rapport(r.sur_accent, r.accent));
        // Un trait se voit : 3 pour 1.
        for trait_ in [r.bordure_fenetre, r.separateur] { assert!(rapport(trait_, r.contenu) >= 3.0); }
    }
}

#[test]
fn la_veille_ne_vient_seule_que_si_on_l_a_choisie_et_que_rien_ne_joue() {
    let mut c = personnalisation::ORIGINE;
    assert!(!c.doit_dormir(u64::MAX, false), "jamais par defaut");
    assert!(c.regle("veille", "1") && !c.regle("veille", "5"));
    assert!(!c.doit_dormir(299_999, false));
    assert!(c.doit_dormir(300_000, false));
    assert!(!c.doit_dormir(300_000, true), "un son ou un plein ecran la repousse");
    assert!(c.texte().contains("\nveille=1\n"));
}
