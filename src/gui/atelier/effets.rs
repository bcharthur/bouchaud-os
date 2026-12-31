//! Effets Atelier : ouverture et fermeture de fenetre composees
//! (BOUCHAUD_ATELIER_EFFETS_V1).
//!
//! # Comment une fenetre s'ouvre sans surface independante
//!
//! Le compositeur peint chaque calque DIRECTEMENT dans le tampon arriere, sous
//! une decoupe. Une fenetre n'a donc pas d'image a elle qu'on pourrait fondre.
//! Plutot que de faire semblant, on en fabrique une, le temps d'une decoupe :
//!
//!   1. on garde ce qui est sous la fenetre (les calques inferieurs, deja
//!      peints dans cette decoupe) ;
//!   2. on peint la fenetre, normalement ;
//!   3. on recopie ce qu'elle a peint, et on remet le dessous ;
//!   4. on melange la copie, DECALEE de `dy` et a l'opacite de l'instant, sur
//!      le dessous.
//!
//! Les pixels touches restent dans la zone que la trame recompose (l'union de
//! la position finale et de la position decalee), et tout ce qui est hors de
//! la decoupe est remis a l'identique avant la presentation : rien de ce qui
//! est presente n'est un etat intermediaire.
//!
//! # Comment une fenetre se ferme sans surface liberee
//!
//! A la fermeture, AVANT que la fenetre ne quitte la liste (et avant que son
//! client ne soit termine), elle est peinte une derniere fois dans le tampon,
//! copiee dans un INSTANTANE qui nous appartient, puis le tampon est remis a
//! l'identique. L'animation ne lit plus que cette copie : aucune surface,
//! aucun client, rien qui puisse etre libere sous elle. L'instantane est
//! libere quand l'animation finit, quand elle est evincee, ou a la fermeture
//! du bureau.
//!
//! # Reduire et agrandir
//!
//! La reduction (effet genie), le retour depuis le dock et le zoom
//! d'agrandissement suivent la meme regle que la fermeture : ils n'animent
//! qu'un instantane. La fenetre reelle, elle, est deja dans son etat final ;
//! `masquee` dit quand ne pas encore la peindre.
//!
//! # Ce qui ne s'anime pas
//!
//! * en mode `Aucun` : rien n'est lance, la boucle du bureau est celle d'avant ;
//! * en composition directe dans la memoire du scanout virtio (`gpu-tampon
//!   direct`) : peindre hors trame y serait un acces pendant transfert. La
//!   fermeture y est instantanee ;
//! * un client mort : sa disparition n'est pas un geste de l'utilisateur.

use alloc::vec::Vec;
use super::animations::{self as an, Animation, Nature, Registre};
use super::dock::Boite;
use crate::gui::framebuffer as fb;

/// Plus grand instantane accepte, en pixels (une fenetre plein ecran 1920x1080).
const INSTANTANE_MAX_PIXELS: usize = 1920 * 1080;
/// Cle des instantanes : bit de poids fort, jamais un `WindowId`.
const CLE_INSTANTANE: u64 = 1 << 63;

struct Instantane {
    cle: u64,
    cadre: Boite,
    rayon: u32,
    pixels: Vec<u32>,
    /// La fenetre dont c'est l'image (0 pour une fermeture : elle n'est plus).
    fenetre: u64,
    /// La place dans le dock, le cadre d'arrivee d'un zoom, l'ilot d'un panneau.
    autre: Boite,
    /// Panneau : position (0 dans l'ilot, 1 deploye) et vitesse au depart.
    elan: (f32, f32),
}

/// Les panneaux qui sortent d'un ilot : le centre, et le menu quel qu'il soit.
pub const CLE_CENTRE: u64 = (1 << 60) | 1;
pub const CLE_MENU: u64 = (1 << 60) | 2;
/// La rangee d'ilots, et la loupe de son dock.
const CLE_BARRE: u64 = (1 << 60) | 3;
const CLE_LOUPE: u64 = (1 << 60) | 4;
/// Ce qu'un ressort peut depasser, en pixels, sur le plus grand panneau.
const DEPASSEMENT: i32 = 16;

static mut REGISTRE: Registre = Registre::neuf();
static mut INSTANTANES: Vec<Instantane> = Vec::new();
static mut A_RECOMPOSER: Vec<Boite> = Vec::new();
static mut DESSOUS: Vec<u32> = Vec::new();
static mut DESSUS: Vec<u32> = Vec::new();
static mut PROCHAINE_CLE: u64 = CLE_INSTANTANE;
static mut HORLOGE_TRAME: u64 = 0;
static mut NS_TRAME: u64 = 0;
static mut ANIME_CETTE_TRAME: bool = false;
static mut TRAMES_ANIMEES: u32 = 0;
static mut NS_ANIMES: u64 = 0;
static mut NS_PIRE: u64 = 0;
/// Le bureau a-t-il deja pose sa premiere trame ? Avant elle, rien ne
/// s'anime : les fenetres ouvertes au demarrage apparaissent avec le bureau,
/// et animer la plus lourde des trames ne ferait que la retarder.
static mut BUREAU_POSE: bool = false;
/// Octets retenus par les instantanes, et leur pic depuis le dernier releve.
static mut INSTANTANES_OCTETS: usize = 0;
static mut INSTANTANES_PIC: usize = 0;
/// Une fenetre vient de s'ouvrir : la prochaine trame mesure sa latence,
/// animation ou pas (mode `Aucun` compris), pour comparer les modes.
static mut MESURE_OUVERTURE: bool = false;

// LE FIL UNIQUE, VERIFIE ET NON SUPPOSE.
//
// Tout l'etat de ce module est `static mut` : il n'est sain que si un seul fil
// y touche. C'est le fil du bureau (`window_manager::boucle`), qui s'en declare
// proprietaire au demarrage. Un appel depuis un autre fil est REFUSE (et dit
// une fois) au lieu de courir le risque d'une course : l'animation cede, la
// memoire reste coherente.
static PROPRIETAIRE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(u32::MAX);
static ETRANGER_SIGNALE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn tid_courant() -> Option<u32> {
    crate::kernel::task::try_current().map(|t| t.tid)
}

/// Le fil du bureau se declare proprietaire de l'etat des effets.
pub fn adopte_fil() {
    if let Some(tid) = tid_courant() {
        PROPRIETAIRE.store(tid, core::sync::atomic::Ordering::Release);
    }
}

/// Le bureau repart apres une panique : la trame commencee ne finira pas.
pub fn reprend() {
    EN_TRAME.store(false, core::sync::atomic::Ordering::Release);
    oublie_tout();
}

/// Une trame du fil proprietaire est-elle en cours de composition ?
///
/// Les LECTEURS (plan de scene, peintres) ne sont appeles que pendant la
/// composition, entre `debut_trame` et `fin_trame`, que seul le proprietaire
/// verifie peut ouvrir. Ils testent ce drapeau plutot que d'interroger le
/// registre des taches a chaque calque : cet appel, des dizaines de fois par
/// trame, coutait ~400 ms a la premiere trame sous TCG.
static EN_TRAME: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn lecture_ok() -> bool {
    use core::sync::atomic::Ordering;
    PROPRIETAIRE.load(Ordering::Acquire) == u32::MAX || EN_TRAME.load(Ordering::Acquire)
}

/// L'appelant est-il le fil proprietaire ? Avant toute adoption (apercu de
/// demarrage), seul le registre vide est visible : rien a proteger.
fn fil_ok() -> bool {
    use core::sync::atomic::Ordering;
    let p = PROPRIETAIRE.load(Ordering::Acquire);
    if p == u32::MAX {
        return true;
    }
    if tid_courant() == Some(p) {
        return true;
    }
    if !ETRANGER_SIGNALE.swap(true, Ordering::Relaxed) {
        crate::serial_println!("BOUCHAUD_ATELIER_EFFETS_FIL_ETRANGER proprietaire={} appelant={:?}",
            p, tid_courant());
    }
    false
}

// SAFETY (tout le module) : fil unique du gestionnaire de fenetres.
fn registre() -> &'static mut Registre {
    unsafe { &mut *core::ptr::addr_of_mut!(REGISTRE) }
}
fn instantanes() -> &'static mut Vec<Instantane> {
    unsafe { &mut *core::ptr::addr_of_mut!(INSTANTANES) }
}
fn a_recomposer() -> &'static mut Vec<Boite> {
    unsafe { &mut *core::ptr::addr_of_mut!(A_RECOMPOSER) }
}

fn mode() -> an::Mode {
    super::reglages::animations()
}

fn composition_directe() -> bool {
    crate::drivers::gfx::compteurs_tampon().1
}

/// Une animation vient de sortir du registre (finie, evincee ou annulee) :
/// sa derniere zone sera recomposee, son instantane libere.
fn retire(a: Animation) {
    a_recomposer().push(a.bornes);
    if a.cle & CLE_INSTANTANE != 0 {
        let liberes: usize = instantanes().iter().filter(|i| i.cle == a.cle)
            .map(|i| i.pixels.capacity() * 4).sum();
        instantanes().retain(|i| i.cle != a.cle);
        unsafe { INSTANTANES_OCTETS = INSTANTANES_OCTETS.saturating_sub(liberes); }
    }
}

fn decale(b: Boite, dy: i32) -> Boite {
    Boite { y: b.y + dy, ..b }
}

/// Zone d'une ouverture a la progression courante : position finale et
/// position decalee.
fn zone_ouverture(peinte: Boite, dy: i32) -> Boite {
    an::union(peinte, decale(peinte, dy))
}

fn agrandit(b: Boite, n: i32) -> Boite {
    Boite { x: b.x - n, y: b.y - n, w: b.w + 2 * n, h: b.h + 2 * n }
}

/// Une fenetre apparait. `peinte` : ses bornes peintes (ombre comprise).
pub fn ouvre(cle: u64, peinte: Boite) {
    if !fil_ok() {
        return;
    }
    unsafe { MESURE_OUVERTURE = BUREAU_POSE; }
    let duree = an::duree_ms(mode(), Nature::Ouverture);
    if duree == 0 || !unsafe { BUREAU_POSE } {
        return;
    }
    let zone = zone_ouverture(peinte, an::decalage(mode(), 0));
    if let Some(e) = registre().lance(Animation {
        cle, nature: Nature::Ouverture, debut_ms: an::EN_ATTENTE, duree_ms: duree, depart: 0,
        bornes: zone,
    }) {
        retire(e);
    }
}

/// Une fenetre disparait. `cadre` : son rectangle exterieur ; `dessine` la
/// peint telle qu'elle est (appele une fois, ici, avant toute liberation).
pub fn ferme(cle_fenetre: u64, cadre: Boite, rayon: u32, dessine: impl FnOnce()) {
    if !fil_ok() {
        return;
    }
    // Une ouverture en cours s'arrete ici ; la fermeture part de son opacite.
    let mut depart = 255u8;
    if let Some(o) = registre().annule(cle_fenetre, Nature::Ouverture) {
        let p = o.progression(crate::kernel::timer::monotonic_ms());
        depart = an::opacite(Nature::Ouverture, 0, p).max(1);
        retire(o);
    }
    let duree = an::duree_ms(mode(), Nature::Fermeture);
    if duree == 0 || composition_directe() || !unsafe { BUREAU_POSE } {
        return;
    }
    photographie(cadre, rayon, Nature::Fermeture, duree, depart, 0, cadre, dessine);
}

/// La fenetre `fenetre` part vers le dock, en revient, ou change de taille.
/// `cadre` : le rectangle que `dessine` peint maintenant ; `autre` : la place
/// dans le dock (`Reduction`, `Retour`) ou le cadre d'arrivee (`Zoom`).
pub fn deplace(fenetre: u64, nature: Nature, cadre: Boite, autre: Boite, rayon: u32,
    dessine: impl FnOnce()) {
    if !fil_ok() {
        return;
    }
    // Un geste en remplace un autre : l'image precedente de cette fenetre s'en va.
    let anciennes: Vec<u64> = instantanes().iter().filter(|i| i.fenetre == fenetre)
        .map(|i| i.cle).collect();
    for cle in anciennes {
        for n in [Nature::Reduction, Nature::Retour, Nature::Zoom, Nature::Deploie, Nature::Replie] {
            if let Some(a) = registre().annule(cle, n) {
                retire(a);
            }
        }
    }
    if let Some(o) = registre().annule(fenetre, Nature::Ouverture) {
        retire(o);
    }
    let duree = an::duree_ms(mode(), nature);
    if duree == 0 || composition_directe() || !unsafe { BUREAU_POSE } {
        return;
    }
    photographie(cadre, rayon, nature, duree, 255, fenetre, autre, dessine);
}

/// Faut-il ne pas encore peindre la fenetre `fenetre` ? Oui tant que son
/// image est en route.
pub fn masquee(fenetre: u64) -> bool {
    if !lecture_ok() {
        return false;
    }
    instantanes().iter().filter(|i| i.fenetre == fenetre && fenetre != 0).any(|i| {
        registre().par_cle(i.cle).is_some_and(|a| match a.nature {
            Nature::Retour | Nature::Deploie => true,
            Nature::Zoom => a.avancement(unsafe { HORLOGE_TRAME }) < an::ZOOM_DEPLACEMENT,
            _ => false,
        })
    })
}

/// Prend l'instantane de ce que `dessine` peint dans `cadre`, et lance son
/// animation.
#[allow(clippy::too_many_arguments)]
fn photographie(cadre: Boite, rayon: u32, nature: Nature, duree: u32, depart: u8,
    fenetre: u64, autre: Boite, dessine: impl FnOnce()) {
    let (l, h) = (fb::width() as i32, fb::height() as i32);
    let x0 = cadre.x.max(0);
    let y0 = cadre.y.max(0);
    let x1 = (cadre.x + cadre.w).min(l);
    let y1 = (cadre.y + cadre.h).min(h);
    if x1 <= x0 || y1 <= y0 || ((x1 - x0) * (y1 - y0)) as usize > INSTANTANE_MAX_PIXELS {
        return;
    }
    let visible = Boite { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
    let n = (visible.w * visible.h) as usize;
    if !an::admet_instantane(unsafe { INSTANTANES_OCTETS }, n * 4) {
        crate::serial_println!("BOUCHAUD_ATELIER_INSTANTANE refuse octets={} retenus={} budget={}",
            n * 4, unsafe { INSTANTANES_OCTETS }, an::BUDGET_INSTANTANES_OCTETS);
        return;
    }
    let mut pixels = Vec::new();
    if pixels.try_reserve_exact(n).is_err() {
        return;
    }
    // Peindre, copier, remettre : le tampon ressort identique. Le dessous
    // passe par le tampon de travail partage, pas par une seconde allocation.
    let clip = fb::clip_rect();
    let dessous = unsafe { &mut *core::ptr::addr_of_mut!(DESSOUS) };
    if dessous.try_reserve(n.saturating_sub(dessous.capacity())).is_err() {
        return;
    }
    copie(visible, dessous);
    fb::set_clip(x0 as usize, y0 as usize, visible.w as usize, visible.h as usize);
    dessine();
    copie(visible, &mut pixels);
    pose(visible, dessous);
    fb::set_clip(clip.0, clip.1, clip.2.saturating_sub(clip.0), clip.3.saturating_sub(clip.1));

    let cle = unsafe {
        let c = PROCHAINE_CLE;
        PROCHAINE_CLE = PROCHAINE_CLE.wrapping_add(1) | CLE_INSTANTANE;
        c
    };
    unsafe {
        INSTANTANES_OCTETS += pixels.capacity() * 4;
        INSTANTANES_PIC = INSTANTANES_PIC.max(INSTANTANES_OCTETS);
    }
    let elan = (if nature == Nature::Replie { 1.0 } else { 0.0 }, 0.0);
    instantanes().push(Instantane { cle, cadre: visible, rayon, pixels, fenetre, autre, elan });
    let bornes = bornes_de(visible, autre);
    if let Some(e) = registre().lance(Animation {
        cle, nature, debut_ms: an::EN_ATTENTE,
        duree_ms: duree, depart, bornes,
    }) {
        retire(e);
    }
}

/// Ce qu'un instantane peut peindre entre ses deux places, ombre comprise.
fn bornes_de(cadre: Boite, autre: Boite) -> Boite {
    agrandit(an::union(cadre, autre), crate::gui::disposition::DEBORD_VERRE as i32 + DEPASSEMENT)
}

/// Le panneau `cle` sort de l'ilot `ilot` pour occuper `cadre`. Repris en plein
/// repli, il repart d'ou il est, a la vitesse qu'il avait.
pub fn deploie(cle: u64, cadre: Boite, ilot: Boite, rayon: u32, dessine: impl FnOnce()) {
    if !retourne(cle, cadre, Nature::Deploie) {
        deplace(cle, Nature::Deploie, cadre, ilot, rayon, dessine);
    }
}

/// Le panneau `cle` se replie dans `ilot`.
pub fn replie(cle: u64, cadre: Boite, ilot: Boite, rayon: u32, dessine: impl FnOnce()) {
    if !retourne(cle, cadre, Nature::Replie) {
        deplace(cle, Nature::Replie, cadre, ilot, rayon, dessine);
    }
}

/// On agit dans le panneau `cle` pendant qu'il se deploie : il prend sa place.
pub fn acheve(cle: u64) {
    if !fil_ok() { return; }
    let vises: Vec<u64> = instantanes().iter().filter(|i| i.fenetre == cle).map(|i| i.cle).collect();
    for c in vises {
        if let Some(a) = registre().annule(c, Nature::Deploie) { retire(a); }
    }
}

/// Le mouvement d'un panneau change de sens sans changer d'image.
fn retourne(cle: u64, cadre: Boite, nature: Nature) -> bool {
    if !fil_ok() { return false; }
    let Some(i) = instantanes().iter_mut().find(|i| i.fenetre == cle && i.cadre == cadre) else { return false };
    let Some(a) = registre().par_cle(i.cle).filter(|a| a.nature != nature) else { return false };
    let duree = an::duree_ms(mode(), nature);
    if duree == 0 { return false; }
    i.elan = position(i, &a, crate::kernel::timer::monotonic_ms());
    registre().annule(i.cle, a.nature);
    if let Some(e) = registre().lance(Animation { nature, debut_ms: an::EN_ATTENTE, duree_ms: duree, ..a }) {
        retire(e);
    }
    true
}

/// Position (0 ilot, 1 panneau) et vitesse d'un panneau en mouvement.
fn position(i: &Instantane, a: &Animation, maintenant: u64) -> (f32, f32) {
    let Some(r) = an::ressort_de(a.nature) else { return i.elan };
    let but = if a.nature == Nature::Deploie { 1.0 } else { 0.0 };
    r.echantillon(i.elan.0, i.elan.1, but, a.ecoule(maintenant) as f32 / 1000.0)
}

/// Lance une animation sans image : la loupe du dock, la rangee d'ilots.
fn lance_simple(cle: u64, nature: Nature, contraire: Nature, zone: Boite) {
    if !fil_ok() || !unsafe { BUREAU_POSE } { return; }
    if let Some(a) = registre().annule(cle, contraire) { retire(a); }
    let duree = an::duree_ms(mode(), nature);
    if duree == 0 { return; }
    if let Some(e) = registre().lance(Animation {
        cle, nature, debut_ms: an::EN_ATTENTE, duree_ms: duree, depart: 0, bornes: zone,
    }) {
        retire(e);
    }
}

/// Le pointeur entre au-dessus du dock : ses icones grandissent dans `zone`.
pub fn loupe_entre(zone: Boite) { lance_simple(CLE_LOUPE, Nature::Loupe, Nature::Loupe, zone); }

/// Force de la loupe, en 256es, a l'instant de la trame ; 256 : etablie.
pub fn loupe() -> i32 {
    if !lecture_ok() { return 256; }
    match registre().cherche(CLE_LOUPE, Nature::Loupe) {
        Some(a) => {
            unsafe { ANIME_CETTE_TRAME = true; }
            a.progression(unsafe { HORLOGE_TRAME }) as i32 * 256 / 1000
        }
        None => 256,
    }
}

/// La rangee d'ilots passe sous le bord de l'ecran, ou en revient.
pub fn barre_bouge(cachee: bool, zone: Boite) {
    let (n, contraire) = if cachee { (Nature::Plonge, Nature::Emerge) } else { (Nature::Emerge, Nature::Plonge) };
    lance_simple(CLE_BARRE, n, contraire, zone);
}

/// Descente de la rangee d'ilots a l'instant de la trame, si elle bouge.
/// `course` : ce qu'elle parcourt pour disparaitre.
pub fn barre(course: i32) -> Option<i32> {
    if !lecture_ok() { return None; }
    let a = registre().par_cle(CLE_BARRE)?;
    let p = a.progression(unsafe { HORLOGE_TRAME }) as i32;
    Some(if a.nature == Nature::Emerge { course * (1000 - p) / 1000 } else { course * p / 1000 })
}

/// Appele a chaque tour du bureau, avant la composition. Verse dans `ajoute`
/// chaque zone a recomposer, et rend `true` s'il faut une trame.
///
/// `peinte(cle)` rend les bornes peintes ACTUELLES de la fenetre `cle`, ou
/// `None` si elle n'est plus visible (fermee, reduite) : son ouverture
/// s'arrete alors, et sa derniere zone est recomposee.
pub fn tour(maintenant: u64, peinte: impl Fn(u64) -> Option<Boite>, mut ajoute_zone: impl FnMut(Boite)) -> bool {
    if !fil_ok() {
        return false;
    }
    let mut finies = 0u32;
    let mut zones = 0u32;
    let mut ajoute = |b: Boite| {
        zones += 1;
        ajoute_zone(b);
    };
    registre().termine(maintenant, |a| {
        retire(a);
        finies += 1;
    });
    // Les ouvertures suivent leur fenetre, qui peut bouger pendant l'animation.
    let mut perdues: [u64; an::CAPACITE] = [0; an::CAPACITE];
    let mut n = 0;
    let cles: Vec<(u64, Nature)> = registre().en_cours().map(|a| (a.cle, a.nature)).collect();
    for (cle, nature) in cles {
        match nature {
            Nature::Ouverture => match peinte(cle) {
                Some(p) => {
                    let a = registre().cherche(cle, nature).unwrap();
                    let dy = an::decalage(mode(), a.progression(maintenant));
                    if let Some(z) = registre().recouvre(cle, nature, zone_ouverture(p, dy)) {
                        ajoute(z);
                    }
                }
                None => {
                    perdues[n] = cle;
                    n += 1;
                }
            },
            _ => {
                if let Some(a) = registre().cherche(cle, nature) {
                    ajoute(a.bornes);
                }
            }
        }
    }
    for cle in &perdues[..n] {
        if let Some(a) = registre().annule(*cle, Nature::Ouverture) {
            retire(a);
        }
    }
    for b in a_recomposer().drain(..) {
        ajoute(b);
    }
    let actif = registre().actif();
    if !actif {
        if finies > 0 {
            mesure_et_oublie();
        }
        // Plus rien a animer : les tampons de travail rendent leur memoire.
        unsafe {
            let d = &mut *core::ptr::addr_of_mut!(DESSOUS);
            let s = &mut *core::ptr::addr_of_mut!(DESSUS);
            if d.capacity() != 0 || s.capacity() != 0 {
                *d = Vec::new();
                *s = Vec::new();
            }
        }
        // Registre vide : aucun instantane ne peut survivre a son animation.
        if !instantanes().is_empty() || unsafe { INSTANTANES_OCTETS } != 0 {
            crate::serial_println!("BOUCHAUD_ATELIER_INSTANTANE orphelins={} octets={}",
                instantanes().len(), unsafe { INSTANTANES_OCTETS });
            *instantanes() = Vec::new();
            unsafe { INSTANTANES_OCTETS = 0; }
        }
    }
    actif || zones > 0
}

/// Reste-t-il une animation a montrer ? (La boucle du bureau en fait une
/// echeance de trame.)
pub fn actif() -> bool {
    fil_ok() && registre().actif()
}

/// Debut d'une trame composee : fige l'instant de toutes les progressions.
pub fn debut_trame(maintenant: u64) {
    if !fil_ok() {
        return;
    }
    // Les animations lancees depuis la trame precedente commencent ICI : la
    // premiere image qu'on en voit est leur instant zero.
    registre().demarre(maintenant);
    EN_TRAME.store(true, core::sync::atomic::Ordering::Release);
    unsafe {
        HORLOGE_TRAME = maintenant;
        NS_TRAME = crate::kernel::timer::monotonic_ns();
        ANIME_CETTE_TRAME = false;
    }
}

/// Fin d'une trame composee : si elle a anime quelque chose, son cout compte.
pub fn fin_trame() {
    if !fil_ok() {
        return;
    }
    EN_TRAME.store(false, core::sync::atomic::Ordering::Release);
    unsafe {
        BUREAU_POSE = true;
        if MESURE_OUVERTURE {
            MESURE_OUVERTURE = false;
            let ns = crate::kernel::timer::monotonic_ns().saturating_sub(NS_TRAME);
            crate::serial_println!("BOUCHAUD_ATELIER_TRAME_OUVERTURE mode={:?} cout_us={}",
                mode(), ns / 1000);
        }
        if ANIME_CETTE_TRAME {
            let ns = crate::kernel::timer::monotonic_ns().saturating_sub(NS_TRAME);
            TRAMES_ANIMEES += 1;
            NS_ANIMES += ns;
            NS_PIRE = NS_PIRE.max(ns);
        }
    }
}

fn mesure_et_oublie() {
    unsafe {
        if TRAMES_ANIMEES > 0 {
            let (tas, _, _) = crate::kernel::heap::stats();
            crate::serial_println!(
                "BOUCHAUD_ATELIER_ANIMATION mode={:?} trames={} cout_moyen_us={} cout_max_us={} \
                 instantanes_pic_kio={} instantanes_kio={} tas_kio={} lots_aides={}",
                mode(), TRAMES_ANIMEES, NS_ANIMES / TRAMES_ANIMEES as u64 / 1000, NS_PIRE / 1000,
                INSTANTANES_PIC / 1024, INSTANTANES_OCTETS / 1024, tas / 1024,
                crate::gui::equipe::lots_aides(),
            );
        }
        INSTANTANES_PIC = INSTANTANES_OCTETS;
        TRAMES_ANIMEES = 0;
        NS_ANIMES = 0;
        NS_PIRE = 0;
    }
}

/// Cle du survol d'une cellule du dock : jamais un `WindowId` ni un
/// instantane.
pub fn cle_survol(cible: super::dock::Cible) -> u64 {
    (1 << 62) | match cible {
        super::dock::Cible::Applications => 0,
        super::dock::Cible::Epingle(i) => (1 << 20) | i as u64,
        super::dock::Cible::Fenetre(i) => i as u64 + 1,
    }
}

/// Cle du rebond d'une application epinglee : ni une fenetre, ni un survol.
fn cle_rebond(epingle: usize) -> u64 {
    (1 << 61) | epingle as u64
}

/// BOUCHAUD_ATELIER2_REBOND_V1 : l'application epinglee `epingle` vient
/// d'etre lancee depuis le dock ; son icone rebondit dans `zone` (la bande du
/// dock, que chaque trame du rebond recompose). Rien en mode reduit ou aucun.
pub fn rebondit(epingle: usize, zone: Boite) {
    if !fil_ok() {
        return;
    }
    let duree = an::duree_ms(mode(), Nature::Rebond);
    if duree == 0 || !super::reglages::choix().bond {
        return;
    }
    if let Some(e) = registre().lance(Animation {
        cle: cle_rebond(epingle), nature: Nature::Rebond, debut_ms: an::EN_ATTENTE,
        duree_ms: duree, depart: 0, bornes: zone,
    }) {
        retire(e);
    }
}

/// Levee de l'icone de `epingle` a l'instant de la trame (0 hors rebond).
pub fn levee_rebond(epingle: usize) -> i32 {
    if !lecture_ok() {
        return 0;
    }
    match registre().cherche(cle_rebond(epingle), Nature::Rebond) {
        Some(a) => {
            unsafe { ANIME_CETTE_TRAME = true; }
            an::hauteur_rebond(super::dock::REBOND_MAX, a.progression(unsafe { HORLOGE_TRAME }))
        }
        None => 0,
    }
}

/// Une cellule prend le survol : fondu de `zone` (cellule et infobulle).
/// En mode `Aucun`, rien n'est lance : le survol s'affiche plein d'emblee.
pub fn survole(cible: super::dock::Cible, zone: Boite) {
    if !fil_ok() {
        return;
    }
    let duree = an::duree_ms(mode(), Nature::Survol);
    if duree == 0 {
        return;
    }
    if let Some(e) = registre().lance(Animation {
        cle: cle_survol(cible), nature: Nature::Survol, debut_ms: an::EN_ATTENTE,
        duree_ms: duree, depart: 0, bornes: zone,
    }) {
        retire(e);
    }
}

/// Le survol quitte une cellule : son fondu, s'il courait, s'arrete.
pub fn quitte(cible: super::dock::Cible) {
    if !fil_ok() {
        return;
    }
    if let Some(a) = registre().annule(cle_survol(cible), Nature::Survol) {
        retire(a);
    }
}

/// Avancement du survol de `cible` a l'instant de la trame (PLEIN s'il n'y a
/// pas de fondu en cours : le survol est etabli).
pub fn survol(cible: super::dock::Cible) -> u32 {
    if !lecture_ok() {
        return super::mouvement::PLEIN;
    }
    match registre().cherche(cle_survol(cible), Nature::Survol) {
        Some(a) => {
            unsafe { ANIME_CETTE_TRAME = true; }
            a.progression(unsafe { HORLOGE_TRAME })
        }
        None => super::mouvement::PLEIN,
    }
}

/// Le mouvement autorise-t-il de deplacer quelque chose (levee, translation) ?
pub fn deplacement_permis() -> bool {
    mode() == an::Mode::Normal
}

/// L'ouverture en cours de la fenetre `cle`, a l'instant de la trame :
/// `(decalage vers le bas, opacite)`. `None` : la fenetre se peint normalement.
pub fn ouverture(cle: u64) -> Option<(i32, u8)> {
    if !lecture_ok() {
        return None;
    }
    let a = registre().cherche(cle, Nature::Ouverture)?;
    let t = unsafe { HORLOGE_TRAME };
    if t >= a.fin_ms() {
        return None;
    }
    let p = a.progression(t);
    Some((an::decalage(mode(), p), an::opacite(Nature::Ouverture, 0, p)))
}

/// Zone recouverte par l'ouverture de `cle` (bornes du calque pendant
/// l'animation, pour que la decoupe ne l'ecarte pas).
pub fn zone_ouverture_courante(peinte: Boite, dy: i32) -> Boite {
    zone_ouverture(peinte, dy)
}

/// Nombre d'instantanes en cours de fermeture.
pub fn nombre_instantanes() -> usize {
    if !lecture_ok() {
        return 0;
    }
    instantanes().len()
}

/// Bornes du calque de l'instantane `rang` (ombre comprise).
pub fn bornes_instantane(rang: usize) -> Option<Boite> {
    if !lecture_ok() {
        return None;
    }
    let i = instantanes().get(rang)?;
    Some(bornes_de(i.cadre, i.autre))
}

/// Libere tout (le bureau s'en va).
pub fn oublie_tout() {
    if !fil_ok() {
        return;
    }
    unsafe {
        INSTANTANES_OCTETS = 0;
        *core::ptr::addr_of_mut!(DESSOUS) = Vec::new();
        *core::ptr::addr_of_mut!(DESSUS) = Vec::new();
    }
    *registre() = Registre::neuf();
    *instantanes() = Vec::new();
    *a_recomposer() = Vec::new();
}

// ─── Peinture ──────────────────────────────────────────────────────────────

/// Copie la zone `z` du tampon dans `vers` (rangee par rangee).
fn copie(z: Boite, vers: &mut Vec<u32>) {
    vers.clear();
    for y in z.y..z.y + z.h {
        vers.extend_from_slice(fb::ligne_mut(z.x as usize, y as usize, z.w as usize));
    }
}

/// Repose `depuis` dans la zone `z` du tampon.
fn pose(z: Boite, depuis: &[u32]) {
    for (r, y) in (z.y..z.y + z.h).enumerate() {
        let ligne = fb::ligne_mut(z.x as usize, y as usize, z.w as usize);
        let n = ligne.len().min(z.w as usize);
        ligne[..n].copy_from_slice(&depuis[r * z.w as usize..r * z.w as usize + n]);
    }
}

#[inline]
fn melange(dessus: u32, dessous: u32, a: u32) -> u32 {
    if a >= 255 {
        return dessus & 0x00ff_ffff;
    }
    let inv = 255 - a;
    let r = (((dessus >> 16) & 0xff) * a + ((dessous >> 16) & 0xff) * inv) / 255;
    let g = (((dessus >> 8) & 0xff) * a + ((dessous >> 8) & 0xff) * inv) / 255;
    let b = ((dessus & 0xff) * a + (dessous & 0xff) * inv) / 255;
    (r << 16) | (g << 8) | b
}

fn decoupe() -> Boite {
    let (x0, y0, x1, y1) = fb::clip_rect();
    Boite { x: x0 as i32, y: y0 as i32, w: x1 as i32 - x0 as i32, h: y1 as i32 - y0 as i32 }
}

fn inter(a: Boite, b: Boite) -> Option<Boite> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    (x1 > x0 && y1 > y0).then_some(Boite { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
}

/// Compose une fenetre en cours d'ouverture dans la decoupe courante :
/// `peinte` ses bornes finales, `dy` son decalage, `alpha` son opacite.
pub fn compose_ouverture(peinte: Boite, dy: i32, alpha: u8, dessine: impl FnOnce()) {
    if !lecture_ok() {
        dessine();
        return;
    }
    // Opacite nulle : la fenetre n'est pas encore visible. La peindre puis la
    // melanger a zero ne changerait aucun pixel -- c'etait +11 ms sous TCG sur
    // la premiere trame, deja la plus chere d'une ouverture.
    if alpha == 0 {
        return;
    }
    let c = decoupe();
    let ecran = Boite { x: 0, y: 0, w: fb::width() as i32, h: fb::height() as i32 };
    // Pixels de destination : decoupe ∩ fenetre decalee. Pixels sources :
    // les memes, remontes de `dy` -- peut-etre au-dessus de la decoupe.
    let Some(dest) = inter(c, decale(peinte, dy)) else { return };
    let Some(source) = inter(decale(dest, -dy), ecran) else { return };
    unsafe { ANIME_CETTE_TRAME = true; }
    let dessous = unsafe { &mut *core::ptr::addr_of_mut!(DESSOUS) };
    let dessus = unsafe { &mut *core::ptr::addr_of_mut!(DESSUS) };
    copie(source, dessous);
    fb::set_clip(source.x as usize, source.y as usize, source.w as usize, source.h as usize);
    dessine();
    copie(source, dessus);
    pose(source, dessous);
    fb::set_clip(c.x as usize, c.y as usize, c.w as usize, c.h as usize);
    // La ou la fenetre n'a rien peint, dessus == dessous : on laisse le fond
    // (deja peint a sa place par les calques inferieurs) tel quel.
    let a = alpha as u32;
    let (dessus, dessous) = (&*dessus, &*dessous);
    par_lignes(dest.y, dest.y + dest.h, |y| {
        let mut touches = 0u64;
        let sy = y - dy;
        if sy < source.y || sy >= source.y + source.h {
            return 0;
        }
        let rangee = ((sy - source.y) * source.w) as usize;
        let ligne = fb::ligne_mut(dest.x as usize, y as usize, dest.w as usize);
        for (i, px) in ligne.iter_mut().enumerate() {
            let sx = dest.x + i as i32 - source.x;
            if sx < 0 || sx >= source.w {
                continue;
            }
            let k = rangee + sx as usize;
            let (s, d) = (dessus[k], dessous[k]);
            if s != d {
                *px = melange(s, *px, a);
                touches += 1;
            }
        }
        touches
    });
}

/// Le pixel `(x, y)` d'un rectangle `w x h` aux coins de rayon `r` est-il
/// dans la forme ?
fn dans_arrondi(x: i32, y: i32, w: i32, h: i32, r: i32) -> bool {
    let cx = if x < r { r - 1 - x } else if x >= w - r { x - (w - r) } else { return true };
    let cy = if y < r { r - 1 - y } else if y >= h - r { y - (h - r) } else { return true };
    cx * cx + cy * cy <= r * r
}

/// Peint l'instantane `rang` a l'instant de la trame, dans la decoupe.
pub fn dessine_instantane(rang: usize) {
    if !lecture_ok() {
        return;
    }
    let Some(i) = instantanes().get(rang) else { return };
    let Some(a) = registre().par_cle(i.cle) else { return };
    let t = unsafe { HORLOGE_TRAME };
    let p = a.progression(t);
    match a.nature {
        Nature::Reduction => return dessine_genie(i, p),
        Nature::Retour => return dessine_genie(i, 1000 - p.min(1000)),
        Nature::Deploie | Nature::Replie => return dessine_panneau(i, &a, t),
        _ => {}
    }
    let (cible, alpha) = if a.nature == Nature::Zoom {
        an::zoom(i.cadre, i.autre, p)
    } else {
        // Reduction autour du centre.
        let e = an::echelle(mode(), p).max(1);
        let w = (i.cadre.w as u32 * e / 1000) as i32;
        let h = (i.cadre.h as u32 * e / 1000) as i32;
        (Boite { x: i.cadre.x + (i.cadre.w - w) / 2, y: i.cadre.y + (i.cadre.h - h) / 2, w, h },
            an::opacite(Nature::Fermeture, a.depart, p))
    };
    if alpha == 0 {
        return;
    }
    unsafe { ANIME_CETTE_TRAME = true; }
    let ch = i.cadre.h;
    let (w, h) = (cible.w, cible.h);
    // L'ombre s'efface avec la fenetre, au lieu de disparaitre d'un coup.
    let ombre = (crate::gui::atelier::jetons::OMBRE_FENETRE_ACTIVE as u32 * alpha as u32 / 255) as u8;
    super::matiere::ombre_douce(
        crate::gui::windowing::Rect::new(cible.x, cible.y, w.max(0) as u32, h.max(0) as u32),
        i.rayon, crate::gui::disposition::DEBORD_OMBRE, ombre);
    let Some(dest) = inter(decoupe(), cible) else { return };
    par_lignes(dest.y, dest.y + dest.h, |y| {
        let ligne = fb::ligne_mut(dest.x as usize, y as usize, dest.w as usize);
        // Le centre du pixel d'ecran, ramene dans l'image (16.16).
        let sy = (((2 * (y - cible.y) + 1) as i64) << 15) * ch as i64 / h.max(1) as i64 - 32768;
        peint_ligne(i, ligne, dest.x - cible.x, w, sy, alpha as u32)
    });
}

/// Un panneau en route : une plaque de verre entre l'ilot et le panneau, et le
/// contenu, attache a son bord bas, qui s'y revele.
fn dessine_panneau(i: &Instantane, a: &Animation, t: u64) {
    unsafe { ANIME_CETTE_TRAME = true; }
    let x = position(i, a, t).0;
    let b = an::boite_entre(i.autre, i.cadre, x);
    let rayon = an::boite_entre(Boite { h: i.autre.h / 2, ..Boite::default() },
        Boite { h: i.rayon as i32, ..Boite::default() }, x).h.clamp(4, (b.w.min(b.h) / 2).max(4));
    super::matiere::plaque_verre(crate::gui::windowing::Rect::new(b.x, b.y, b.w as u32, b.h as u32),
        rayon as u32, super::reglages::palette().verre_panneau);
    let alpha = an::opacite_contenu(a.nature, a.ecoule(t));
    // Le contour de l'image reste dehors : la plaque porte le sien.
    let Some(dest) = inter(decoupe(), agrandit(b, -2)) else { return };
    if alpha == 0 { return; }
    let (cw, ch) = (i.cadre.w, i.cadre.h);
    let dx = i.cadre.x + (b.x + b.w / 2) - (i.cadre.x + cw / 2);
    let dy = i.cadre.y + (b.y + b.h) - (i.cadre.y + ch);
    let k = alpha + (alpha >> 7);
    par_lignes(dest.y, dest.y + dest.h, |y| {
        let sy = y - dy;
        if sy < 2 || sy >= ch - 2 { return 0; }
        // Le plus etroit des deux arrondis : celui de la plaque, celui de l'image.
        let ra = super::flou::retrait_coin(rayon, (y - b.y).min(b.y + b.h - 1 - y)) + 2;
        let ri = super::flou::retrait_coin(i.rayon as i32, sy.min(ch - 1 - sy)) + 2;
        let g = dest.x.max(b.x + ra).max(dx + ri);
        let d = (dest.x + dest.w).min(b.x + b.w - ra).min(dx + cw - ri);
        if d <= g { return 0; }
        let depuis = (sy * cw + g - dx) as usize;
        let Some(rang) = i.pixels.get(depuis..depuis + (d - g) as usize) else { return 0 };
        for (p, q) in fb::ligne_mut(g as usize, y as usize, (d - g) as usize).iter_mut().zip(rang) {
            *p = if k >= 256 { *q } else { entre(*p, *q, k) };
        }
        (d - g) as u64
    });
}

/// Peint les lignes `y0..y1` a plusieurs coeurs. Chaque ligne n'est confiee
/// qu'a un fil : `peint` ne doit toucher qu'elle. Elle rend
/// le nombre de pixels peints.
fn par_lignes(y0: i32, y1: i32, peint: impl Fn(i32) -> u64 + Sync) {
    const LOT: i32 = 16;
    let touches = core::sync::atomic::AtomicU64::new(0);
    let lots = (y1 - y0).max(0) as usize;
    crate::gui::equipe::par_lots(lots.div_ceil(LOT as usize), |l| {
        let debut = y0 + l as i32 * LOT;
        let n = (debut..(debut + LOT).min(y1)).map(&peint).sum();
        touches.fetch_add(n, core::sync::atomic::Ordering::Relaxed);
    });
    fb::note_pixels_dessines(touches.into_inner());
}

/// Melange de deux couleurs, `f` sur 256, deux canaux a la fois.
#[inline(always)]
fn entre(a: u32, b: u32, f: u32) -> u32 {
    let g = 256 - f;
    let rb = ((a & 0x00ff_00ff) * g + (b & 0x00ff_00ff) * f) >> 8;
    let v = ((a & 0x0000_ff00) * g + (b & 0x0000_ff00) * f) >> 8;
    (rb & 0x00ff_00ff) | (v & 0x0000_ff00)
}

/// BOUCHAUD_TRANSITIONS_LISSES_V1 : une ligne de l'image, etiree sur `large`
/// pixels, lue a la hauteur `sy` (16.16). `decalage` : rang, dans la ligne
/// etiree, du premier pixel de `ligne`. Filtre bilineaire : au plus proche
/// voisin, le texte d'une fenetre qui grandit scintille a chaque trame.
fn peint_ligne(i: &Instantane, ligne: &mut [u32], decalage: i32, large: i32, sy: i64, alpha: u32) -> u64 {
    let (cw, ch) = (i.cadre.w as i64, i.cadre.h as i64);
    if large < 1 || cw < 1 || ch < 1 {
        return 0;
    }
    let sy = sy.clamp(0, (ch - 1) << 16);
    let (l0, fy) = (sy >> 16, ((sy >> 8) & 0xff) as u32);
    let l1 = (l0 + 1).min(ch - 1);
    let (Some(haut), Some(bas)) = (i.pixels.get((l0 * cw) as usize..((l0 + 1) * cw) as usize),
        i.pixels.get((l1 * cw) as usize..((l1 + 1) * cw) as usize)) else { return 0 };
    // Hors des coins arrondis, l'image contient ce qu'il y avait derriere la
    // fenetre : le retrait de cette ligne vaut pour ses deux bouts.
    let mut retrait = 0;
    while retrait < i.rayon as i32 && !dans_arrondi(retrait, l0 as i32, cw as i32, ch as i32, i.rayon as i32) {
        retrait += 1;
    }
    let (min, max) = ((retrait as i64) << 16, (cw - retrait as i64) << 16);
    let pas = (cw << 16) / large as i64;
    let mut sx = pas * decalage as i64 + pas / 2;
    let a = alpha.min(255) + (alpha.min(255) >> 7);
    let mut touches = 0;
    for px in ligne.iter_mut() {
        if sx >= min && sx < max {
            let s = (sx - 32768).max(0);
            let (c0, fx) = ((s >> 16) as usize, ((s >> 8) & 0xff) as u32);
            let c1 = (c0 + 1).min(cw as usize - 1);
            let c = entre(entre(haut[c0], haut[c1], fx), entre(bas[c0], bas[c1], fx), fy);
            *px = if a >= 256 { c } else { entre(*px, c, a) };
            touches += 1;
        }
        sx += pas;
    }
    touches
}

/// L'image `i` ecoulee en entonnoir, a la progression `p` (0 = fenetre,
/// 1000 = dock) : des bandes horizontales, chacune a sa place et a sa largeur.
fn dessine_genie(i: &Instantane, p: u32) {
    const BANDES: u32 = 120;
    let alpha = an::opacite_genie(p) as u32;
    if alpha == 0 {
        return;
    }
    unsafe { ANIME_CETTE_TRAME = true; }
    let ch = i.cadre.h;
    let c = decoupe();
    // Les bandes se suivent sans se recouvrir : une bande par lot.
    par_lignes(0, BANDES as i32, |b| {
        let b = b as u32;
        let mut touches = 0u64;
        let (v0, v1) = (b * 1000 / BANDES, (b + 1) * 1000 / BANDES);
        let (ya, _, _) = an::genie(i.cadre, i.autre, p, v0);
        let (yb, _, _) = an::genie(i.cadre, i.autre, p, v1);
        for y in ya.max(c.y)..yb.min(c.y + c.h) {
            // La ligne de l'image et la largeur sont interpolees dans la
            // bande : le bord de l'entonnoir sort lisse, sans escalier.
            let v = v0 + ((y - ya) as u32 * (v1 - v0)) / (yb - ya) as u32;
            let (_, gauche, droite) = an::genie(i.cadre, i.autre, p, v);
            let large = droite - gauche;
            if large < 1 {
                continue;
            }
            let x0 = gauche.max(c.x);
            let x1 = droite.min(c.x + c.w);
            if x1 <= x0 {
                continue;
            }
            // La hauteur dans l'image suit la bande au 1/65536 pres, pas au
            // millieme de fenetre : sinon des lignes se repetent.
            let sy = ((((v0 as i64 * (yb - y) as i64 + v1 as i64 * (y - ya) as i64) << 16)
                / (yb - ya) as i64) * ch as i64) / 1000;
            let ligne = fb::ligne_mut(x0 as usize, y as usize, (x1 - x0) as usize);
            touches += peint_ligne(i, ligne, x0 - gauche, large, sy, alpha);
        }
        touches
    });
}
