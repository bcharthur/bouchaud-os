//! BOUCHAUD_VISUELS_CENTRE_V2 : le centre de controle est celui de BouchaudVisuels,
//! execute par `/bin/visuels-centre` (anneau 3, leurs blocs C++ intacts).
//!
//! Lance a l'ouverture avec l'etat du systeme dans l'environnement, tue a la
//! fermeture. Le bureau lui transmet le pointeur ; il renvoie les reglages par
//! des titres « visuels:cle=valeur ». Absent, le centre d'Atelier reste.

use alloc::{format, string::String, vec::Vec};

use crate::gui::framebuffer as fb;
use crate::gui::client::Client;
use crate::gui::windowing::Rect;
use crate::kernel::sync::{SleepMutex, SpinLock};

const CHEMIN: &str = "/bin/visuels-centre";
/// La surface de `userland/apps/visuels/centre_app.cpp`.
const LARGEUR: usize = 308;
const HAUTEUR: usize = 560;
use crate::drivers::{hda, hda_choix::Genre};
use crate::gui::atelier::{animations::Mode, matiere, reglages};

const BAS: i32 = 560;
const LIGNE: i32 = 50;
const DEBUT: i32 = 98;
const PAGE: usize = 7;
/// Ou se lit, et se touche, la vitesse de l'ecran.
const HZ: (core::ops::Range<i32>, core::ops::Range<i32>) = (200..300, 312..344);

fn nom(g: Genre) -> &'static str {
    match g {
        Genre::Casque => "Casque",
        Genre::Ligne => "Jack analogique",
        Genre::HautParleur => "Haut-parleurs",
        Genre::Numerique => "Audio numérique",
        Genre::Aucune => "Indisponible",
    }
}

fn maintenant() -> u64 { crate::kernel::timer::monotonic_ns() / 1_000_000 }

struct Panneau {
    client: Client,
    image: Vec<u32>,
    titre: String,
    sorties: hda::Sorties,
    modal: bool,
    appui: bool,
    sale: bool,
    erreur: bool,
    page: usize,
    debut: u64,
    releve: u64,
    essai: Option<u64>,
}

static PANNEAU: SleepMutex<Option<Panneau>> = SleepMutex::new(None);

/// Ce que le panneau demande au systeme.
pub enum Reglage {
    Volume(u8),
    Muet(bool),
    /// Le noeud de la prise ; aucun : celle qui convient le mieux.
    Sortie(Option<u8>),
    Luminosite(u8),
    Sombre(bool),
    /// Une action de `radio_pilotage` : allumer ou chercher, rien d'autre.
    Radio(u8),
}

fn origine() -> (i32, i32) {
    ((fb::width() as i32 - LARGEUR as i32 - 8).max(0), crate::gui::window::BAR_H as i32 + 4)
}

pub fn rect() -> Rect {
    let (x, y) = origine();
    Rect::new(x, y, LARGEUR as u32, HAUTEUR as u32)
}

pub fn dans_panneau(mx: i32, my: i32) -> bool {
    let (x, y) = origine();
    mx >= x && mx < x + LARGEUR as i32 && my >= y && my < y + BAS
}

pub fn actif() -> bool {
    PANNEAU.lock().is_some()
}

/// Lance le panneau. Faux s'il est absent : l'appelant garde celui d'Atelier.
pub fn ouvre(cwd: usize) -> bool {
    use crate::drivers::ac97;
    use crate::gui::atelier::{reglages, theme::Apparence};
    let son = ac97::pret() || ac97::init();
    let wifi = crate::drivers::e1000::wifi_porte_le_trafic();
    // La luminosite du bureau va de 20 a 100 ; le curseur de BouchaudVisuels de 0 a 100.
    let luminosite = (reglages::luminosite().saturating_sub(20) as u32) * 100 / 80;
    let env = [
        format!("VISUELS_SOMBRE={}", (reglages::apparence() == Apparence::Sombre) as u8),
        format!("VISUELS_WIFI={}", crate::drivers::radio_pilotage::wifi_allume() as u8),
        format!("VISUELS_BLUETOOTH={}", crate::drivers::radio_pilotage::bluetooth_allume() as u8),
        format!("VISUELS_CONNECTE={}", wifi as u8),
        format!("VISUELS_VOLUME={}", if son { ac97::volume() } else { 0 }),
        format!("VISUELS_MUET={}", (son && ac97::muet()) as u8),
        format!("VISUELS_LUMINOSITE={}", luminosite),
    ];
    match Client::lance_avec(CHEMIN, "Centre de controle", cwd, (LARGEUR, HAUTEUR), (LARGEUR, HAUTEUR), &env) {
        Ok(mut client) => {
            crate::serial_println!("BOUCHAUD_VISUELS_CENTRE_LANCE pid={}", client.pid);
            client.envoie_configuration(false);
            *PANNEAU.lock() = Some(Panneau { client, image: Vec::new(), titre: String::new(),
                sorties: hda::sorties(), modal: false, appui: false, sale: false,
                erreur: false, page: 0, debut: 0, releve: 0, essai: None });
            true
        }
        Err(e) => {
            crate::serial_println!("BOUCHAUD_VISUELS_CENTRE_ABSENT {}", e);
            false
        }
    }
}

pub fn ferme() {
    // Le `Drop` du client termine le processus.
    let ancien = PANNEAU.lock().take();
    drop(ancien);
}

/// Transmet le pointeur, en coordonnees du panneau.
pub fn pointeur(mx: i32, my: i32, boutons: u32) {
    let (x, y) = origine();
    if let Some(p) = PANNEAU.lock().as_mut() {
        let (u,v) = (mx-x,my-y);
        let clic = boutons & 1 != 0 && !p.appui;
        p.appui = boutons & 1 != 0;
        if p.modal {
            if !clic { return; }
            if reglages::animations() == Mode::Normal && maintenant().saturating_sub(p.debut)<180 { return; }
            p.sale = true;
            if !(14..294).contains(&u) || !(40..518).contains(&v) || v < DEBUT {
                p.modal = false;
            } else {
                let rang = ((v-DEBUT)/LIGNE) as usize;
                if rang > PAGE {
                    if p.sorties.actives.len() > PAGE {
                        p.page = (p.page+1) % p.sorties.actives.len().div_ceil(PAGE);
                    }
                    return;
                }
                let choix = if rang == 0 { None } else {
                    let Some(&(nid,_)) = p.sorties.actives.get(p.page*PAGE+rang-1) else { return };
                    Some(nid)
                };
                p.erreur = !hda::selection(choix);
                p.sorties = hda::sorties();
                p.modal = p.erreur;
            }
            return;
        }
        if clic && (8..300).contains(&u) && (498..550).contains(&v) && p.sorties.courante != 0 {
            p.modal = true;
            p.page = 0;
            p.erreur = false;
            p.debut = maintenant();
            p.sale = true;
            return;
        }
        // La vitesse de l'ecran : un appui l'essaie, un second la garde ; sans
        // second appui, l'ecran revient seul a la precedente.
        if clic && HZ.0.contains(&u) && HZ.1.contains(&v) && crate::drivers::dcn_mode::alterne() {
            p.sale = true;
            return;
        }
        p.client.envoie_pointeur(u, v, boutons);
    }
}

/// Releve le panneau : (son image a change, le reglage demande).
pub fn pompe() -> (bool, Option<Reglage>) {
    let mut garde = PANNEAU.lock();
    let Some(p) = garde.as_mut() else { return (false, None) };
    let trame = p.client.pompe();
    if trame {
        let premiere = p.image.is_empty();
        p.image.resize(LARGEUR * HAUTEUR, 0);
        for (y, ligne) in p.image.chunks_mut(LARGEUR).enumerate() {
            crate::gui::widgets::copie_face_client(&p.client, y, 0, 0, ligne);
        }
        crate::gui::visuels_widgets::redresse(&mut p.image);
        if premiere {
            crate::serial_println!("BOUCHAUD_VISUELS_CENTRE_AFFICHE");
        }
    }
    let mut reglage = None;
    if p.client.titre != p.titre {
        p.titre = p.client.titre.clone();
        reglage = lit_reglage(&p.titre);
    }
    let t = maintenant();
    if t.saturating_sub(p.releve) >= 250 {
        p.releve = t;
        let sorties = hda::sorties();
        if sorties != p.sorties {
            p.sorties = sorties;
            p.page = 0;
            p.sale = true;
        }
        // Le decompte, et le retour qui le suit.
        let essai = crate::drivers::dcn_mode::a_confirmer();
        p.sale |= essai != p.essai;
        p.essai = essai;
    }
    let anime = p.modal && t.saturating_sub(p.debut) < 180 && reglages::animations() == Mode::Normal;
    let sale = core::mem::replace(&mut p.sale, anime);
    (trame || sale, reglage)
}

/// Les reglages demandes au clavier (`apparence`, `luminosite`) : le bureau les
/// applique, comme ceux du panneau.
static DEMANDES: SpinLock<Vec<Reglage>> = SpinLock::new(Vec::new());

pub fn demande_reglage(r: Reglage) {
    DEMANDES.lock().push(r);
    crate::kernel::sync::reveil::INTERFACE.signale(crate::kernel::sync::reveil::Source::Explicite);
}

pub fn prends_reglages() -> Vec<Reglage> { core::mem::take(&mut *DEMANDES.lock()) }

/// « visuels:cle=valeur », envoye par le panneau ou par les Reglages dans un
/// message de titre. La valeur va de 0 a 100.
pub fn lit_reglage(titre: &str) -> Option<Reglage> {
    let (cle, valeur) = titre.strip_prefix("visuels:")?.split_once('=')?;
    let v = valeur.parse::<u8>().unwrap_or(0).min(100);
    match cle {
        "volume" => Some(Reglage::Volume(v)),
        "luminosite" => Some(Reglage::Luminosite(20 + (v as u32 * 80 / 100) as u8)),
        "sombre" => Some(Reglage::Sombre(v != 0)),
        "muet" => Some(Reglage::Muet(v != 0)),
        // Jamais ramene a cent : ce serait une autre prise.
        "sortie" => valeur.parse::<u8>().ok().map(|n| Reglage::Sortie((n != 0).then_some(n))),
        "wifi" => Some(Reglage::Radio(if v != 0 { 15 } else { 16 })),
        "bluetooth" => Some(Reglage::Radio(if v != 0 { 6 } else { 17 })),
        "radio" if matches!(v, 1 | 3 | 6 | 7) => Some(Reglage::Radio(v)),
        _ => None,
    }
}

pub fn dessine() {
    let garde = PANNEAU.lock();
    let Some(p) = garde.as_ref() else { return };
    if p.image.is_empty() {
        return;
    }
    let (x, y) = origine();
    let palette = reglages::palette();
    matiere::plaque_dock(rect(), 28);
    matiere::pave(rect(), 28, palette.verre, 105);
    crate::gui::visuels_widgets::pose_argb(x as usize, y as usize, LARGEUR, &p.image);
    let texte = |u:i32,v:i32,s:&str,taille:f32,gras:bool| {
        fb::draw_text_prop((x+u) as usize,(y+v) as usize,s,palette.encre,taille,gras);
    };
    if let Some(mhz) = crate::drivers::dcn_cadence::frequence_mhz_mesuree() {
        let hz = (mhz + 500) / 1000;
        match crate::drivers::dcn_mode::a_confirmer() {
            Some(s) => {
                matiere::pave(Rect::new(x + 196, y + 314, 100, 28), 14, palette.accent, 235);
                texte(204, 320, &format!("Garder ? {} s", s), 13.0, true);
            }
            None => texte(213, 321, &format!("{} Hz", hz), 13.0, true),
        }
    }
    let courant = p.sorties.actives.iter().find(|r| r.0 == p.sorties.courante);
    let label = courant.map(|r| nom(r.1)).unwrap_or("Aucune prise détectée");
    matiere::pave(Rect::new(x+8,y+498,292,52),22,palette.carte,200);
    texte(24,503,"Sortie audio",16.0,true);
    texte(24,525,label,15.0,false);
    if p.sorties.courante != 0 { texte(270,508,"›",24.0,true); }
    if !p.modal { return; }
    let reste = if reglages::animations() == Mode::Normal {
        180u64.saturating_sub(maintenant().saturating_sub(p.debut)) as i32
    } else { 0 };
    let dy = 18*reste*reste/(180*180);
    matiere::pave(rect(),28,0,85);
    let carte = Rect::new(x+14,y+40+dy,280,478);
    matiere::pave(carte,24,palette.carte,252);
    matiere::lisere_visuels(carte,24);
    texte(32,57+dy,"Sortie audio",20.0,true);
    texte(253,54+dy,"×",24.0,true);
    let ligne = |i:i32,s:&str,actif:bool| {
        let v = DEBUT + dy + i*LIGNE;
        matiere::pave(Rect::new(x+24,y+v,260,46),16,
            if actif {palette.accent} else {palette.encre},if actif {64} else {14});
        texte(36,v+12,s,16.0,actif);
        if actif { texte(254,v+12,"✓",17.0,true); }
    };
    ligne(0,"Automatique",!p.sorties.manuelle);
    for (i,&(nid,g)) in p.sorties.actives.iter().skip(p.page*PAGE).take(PAGE).enumerate() {
        let titre = if p.sorties.actives.iter().filter(|r| r.1==g).count()>1 {
            format!("{} · {}",nom(g),nid)
        } else { String::from(nom(g)) };
        ligne(i as i32+1,&titre,p.sorties.manuelle && nid==p.sorties.courante);
    }
    if p.erreur { texte(32,465+dy,"Changement impossible",15.0,true); }
    else if p.sorties.actives.len()>PAGE { texte(32,496+dy,"Autres sorties ›",15.0,true); }
    else { texte(32,465+dy,label,15.0,false); }
}
