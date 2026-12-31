//! Fond d'ecran (BOUCHAUD_VISUELS_FOND_V1).
//!
//! « Soie » (`soie.rs`) : des plis d'etoffe calcules a partir d'une graine
//! tiree a l'allumage, donc jamais les memes. Sur une machine reelle ils
//! glissent, ondulent et suivent la souris ; ailleurs, le fond est la meme
//! soie, immobile. Quand la carte AMD sert les applications, `fond_frame`
//! prend la suite. Si la memoire manque, le fond calcule (`ondes`) prend le
//! relais. Des que la personne a choisi un fond, sa premiere image, gardee par
//! le lecteur, remplace la soie : c'est elle qu'on voit au demarrage.

extern crate alloc;

use alloc::vec::Vec;
use crate::gui::framebuffer as fb;
use super::fond_anime::{self, Champ, Canaux, Pixel};
use super::soie::Pile;
use super::theme::Apparence;
use crate::gui::windowing::Rect;
use crate::drivers::{amd::bureau, composition_gpu::R};

/// (largeur, hauteur, apparence, pixels) du fond pret a l'ecran.
enum Pixels { Compact(Vec<u32>), Separe(Vec<Canaux>) }
static mut CACHE: Option<(usize, usize, Apparence, Pixels)> = None;

/// BOUCHAUD_FOND_VERRE_V1 : le meme fond, floute une fois pour toutes, sous le
/// verre des widgets. Le deformer avec le champ du moment rend l'image que
/// donnait le flou du fond deforme (`tools/gui/test_fond_anime.rs`), sans
/// relire, reduire, flouter et agrandir a chaque trame.
static mut VERRE: Option<Vec<u32>> = None;

/// Le fond pret est la premiere image du fond choisi : ni plis ni vagues.
static mut GARDEE: bool = false;

/// Change a chaque fond prepare : le GPU en garde une copie.
static mut EPOQUE: u64 = 0;

/// Le champ de vagues ; absent, le fond est l'image telle quelle.
static mut CHAMP: Option<Champ> = None;

/// Les plis mobiles, a la taille de `CACHE` ; absents, l'image se deforme d'un
/// bloc.
static mut PILE: Option<Pile> = None;

/// Ce qui decide de la soie du jour : une par allumage. Le journal la donne, et
/// `BO_ATELIER_FOND_GRAINE=n` la redemande.
pub fn graine() -> u64 {
    static mut GRAINE: Option<u64> = None;
    // SAFETY : fil unique du gestionnaire de fenetres, comme `CACHE`.
    let g = unsafe { &mut *core::ptr::addr_of_mut!(GRAINE) };
    *g.get_or_insert_with(|| {
        crate::shell::exported().iter().find_map(|e| e.strip_prefix("BO_ATELIER_FOND_GRAINE=")?.parse().ok())
            .unwrap_or_else(|| {
                let a = crate::net::security::tls::rng::random32();
                u64::from_le_bytes(core::array::from_fn(|i| a[i])) >> 32
            })
    })
}

/// Le fond vit-il sur cette machine ? `BO_ATELIER_FOND_ANIME=0|1` tranche.
/// Sinon : oui sur du materiel reel, non sous hyperviseur, ou chaque trame
/// pleine est copiee par un processeur emule.
pub fn anime_voulu() -> bool {
    match crate::shell::exported().iter().find_map(|e| e.strip_prefix("BO_ATELIER_FOND_ANIME=")) {
        Some(v) => v == "1",
        // CPUID.1:ECX[31] : un hyperviseur est present.
        None => core::arch::x86_64::__cpuid(1).ecx >> 31 == 0,
    }
}

/// AVX2 annonce par le processeur ET registres YMM sauves par le noyau a
/// chaque changement de fil, fils noyau compris (`etat_vectoriel`).
/// `BO_ATELIER_FOND_AVX2=0` force le chemin scalaire, pour comparer.
pub fn avx2() -> bool {
    // Demande a chaque ligne de verre : la reponse est gardee.
    match AVX2.load(core::sync::atomic::Ordering::Relaxed) { 0 => regle_avx2(), v => v == 2 }
}

static AVX2: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Relit la reponse d'`avx2`, une fois par trame, et la donne aux boucles de pixels.
fn regle_avx2() -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    let oui = crate::arch::x86_64::usermode::avx_actif()
        && core::arch::x86_64::__cpuid_count(7, 0).ebx >> 5 & 1 == 1
        && !crate::shell::exported().iter().any(|e| e == "BO_ATELIER_FOND_AVX2=0");
    AVX2.store(1 + oui as u8, Relaxed);
    super::echelle::AVX2.store(oui, Relaxed);
    fb::regle_avx2(oui);
    oui
}

/// Avance le champ si sa trame est due ; vrai s'il faut repeindre le fond.
pub fn anime(maintenant_ns: u64, souris: (usize, usize), cout_ns: u64, grille: Option<u64>) -> bool {
    regle_avx2();
    let (l, h) = (fb::width(), fb::height());
    if let Some(neuve) = super::fond_frame::avance(maintenant_ns / 1_000_000, souris) {
        return neuve;
    }
    if image_gardee() { return false; }
    // SAFETY : fil unique du gestionnaire de fenetres, comme `CACHE`.
    let champ = unsafe { &mut *core::ptr::addr_of_mut!(CHAMP) };
    if !matches!(champ, Some(c) if c.est_pour(l, h)) {
        let mut c = Champ::neuf(l, h);
        c.avx2 = avx2();
        crate::serial_println!("BOUCHAUD_FOND_CHEMIN avx2={}", c.avx2 as u8);
        *champ = Some(c);
    }
    let Some(c) = champ.as_mut() else { return false };
    // SAFETY : comme `CHAMP`.
    let pile = unsafe { (*core::ptr::addr_of_mut!(PILE)).as_mut() }.filter(|p| p.est_pour(l, h));
    // Le programme du GPU deforme une image, pas une pile : quand il peint le
    // fond, le processeur en fait autant pour que leurs parts se raccordent.
    c.seule = pile.is_none() || bureau::image_voulue() || bureau::en_service();
    let du = c.avance_sur_grille(maintenant_ns, souris, cout_ns, grille);
    if let (true, false, Some(p)) = (du, c.seule, pile) { p.avance(c); }
    du
}

/// Un pas du fond hors de la boucle du bureau : l'arrivee, l'ecran verrouille.
pub fn tourne() {
    let t = crate::kernel::timer::monotonic_ns();
    if anime_voulu() {
        super::fond_frame::tour(t / 1_000_000, (fb::width(), fb::height()), true);
        anime(t, crate::gui::mouse::pos(), 0, None);
    }
}

/// Peint un morceau de la ligne `y`, `verre` : tel que vu a travers un widget.
fn peint(x0: usize, y: usize, sortie: &mut [u32], pixels: &Pixels, verre: Option<&[u32]>) {
    if !super::fond_frame::ligne(x0, y, sortie, verre.is_some(), |s| peint_soie(x0, y, s, pixels, verre)) {
        peint_soie(x0, y, sortie, pixels, verre);
    }
}

/// La soie du moment, l'ecran entier ; vide si la memoire manque.
pub fn soie_entiere() -> Vec<u32> {
    let (l, h) = (fb::width(), fb::height());
    let mut image = Vec::new();
    if let (Some(pixels), Ok(())) = (pret(), image.try_reserve_exact(l * h)) {
        image.resize(l * h, 0);
        for (y, ligne) in image.chunks_exact_mut(l).enumerate() { peint_soie(0, y, ligne, pixels, None); }
    }
    image
}

fn peint_soie(x0: usize, y: usize, sortie: &mut [u32], pixels: &Pixels, verre: Option<&[u32]>) {
    let champ = champ();
    // SAFETY : voir `anime`.
    let pile = unsafe { (*core::ptr::addr_of_mut!(PILE)).as_mut() };
    let debut = y * fb::width() + x0;
    let fin = debut + sortie.len();
    match (champ, pile, verre, pixels) {
        (Some(c), Some(p), _, _) if !c.seule && p.est_pour(fb::width(), fb::height()) => p.ligne(x0, y, sortie, verre.is_some(), c.avx2),
        (Some(c), _, Some(v), _) => c.ligne(v, x0, y, sortie),
        (Some(c), _, None, Pixels::Compact(p)) => c.ligne(p, x0, y, sortie),
        (Some(c), _, None, Pixels::Separe(p)) => c.ligne(p, x0, y, sortie),
        (None, _, Some(v), _) => sortie.copy_from_slice(&v[debut..fin]),
        (None, _, None, Pixels::Compact(p)) => sortie.copy_from_slice(&p[debut..fin]),
        (None, _, None, Pixels::Separe(p)) => Canaux::copie(&p[debut..fin], sortie),
    }
}

pub fn prochaine_anime_ns() -> u64 {
    // L'arrivee d'une image reveille le bureau ; sinon, un tour de garde.
    if super::fond_frame::active() || image_gardee() {
        if super::fond_frame::prete() { return 0; }
        let garde = crate::kernel::timer::monotonic_ns() + 100_000_000;
        return super::fond_frame::prochaine_demande_ms().map_or(garde, |d| garde.min(d * 1_000_000));
    }
    // SAFETY : voir `anime`.
    unsafe { (*core::ptr::addr_of!(CHAMP)).as_ref().map_or(0, |c| c.prochaine_ns()) }
}

/// Le fond pret a peindre, prepare au besoin.
fn pret() -> Option<&'static Pixels> {
    let (largeur, hauteur) = (fb::width(), fb::height());
    if largeur == 0 || hauteur == 0 {
        return None;
    }
    let apparence = super::reglages::apparence();
    // SAFETY : fil unique du gestionnaire de fenetres, comme `icones::CACHE`.
    unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(CACHE);
        let perime = !matches!(cache, Some((l, h, a, _))
            if *l == largeur && *h == hauteur && *a == apparence);
        if perime {
            // L'ancien d'abord : deux fonds 2560x1600 pesent 32 Mio.
            *cache = None;
            *core::ptr::addr_of_mut!(VERRE) = None;
            *core::ptr::addr_of_mut!(PILE) = None;
            let mut pixels = prepare(largeur, hauteur, apparence);
            if !image_gardee() { fond_anime::prepare(&mut pixels); }
            let pas = (pixels.len() / super::couleur::ECHANTILLONS).max(1);
            super::reglages::regle_accent(super::couleur::accent(pixels.iter().step_by(pas | 1).copied()));
            let mut verre = Vec::new();
            if verre.try_reserve_exact(pixels.len()).is_ok() {
                verre.extend_from_slice(&pixels);
                super::flou::floute_reduit(&mut verre, largeur, hauteur, 4, 4);
                *core::ptr::addr_of_mut!(VERRE) = Some(verre);
            }
            // 8 octets par pixel pour le fond anime sans AVX2, jusqu'au Full HD.
            // Le cache compact reste utilisable si la reservation echoue.
            let mut canaux = Vec::new();
            let pixels = if pixels.len() <= 1920 * 1080 && anime_voulu() && !avx2()
                && canaux.try_reserve_exact(pixels.len()).is_ok() {
                canaux.extend(pixels.into_iter().map(Canaux::de));
                Pixels::Separe(canaux)
            } else {
                Pixels::Compact(pixels)
            };
            *cache = Some((largeur, hauteur, apparence, pixels));
            *core::ptr::addr_of_mut!(EPOQUE) += 1;
        }
        cache.as_ref().map(|(_, _, _, p)| p)
    }
}

/// Le champ de vagues de la trame, s'il est a la taille de l'ecran.
fn champ() -> Option<&'static Champ> {
    // SAFETY : voir `anime`.
    unsafe { (*core::ptr::addr_of!(CHAMP)).as_ref().filter(|c| c.est_pour(fb::width(), fb::height())) }
}

/// BOUCHAUD_FOND_GPU_V1 -- la part du fond que le GPU peint a cette trame : la
/// bande mobile, moins tout ce que `caches` (les bornes des autres calques)
/// touche. Remplit `zones` et rend leur nombre ; zero : tout au processeur.
/// `avance` : le champ vient d'avancer. `widgets` : leurs bornes, s'ils
/// reposent sur le fond ; le GPU les pose alors avec leur verre.
pub fn confie_au_gpu(caches: impl Iterator<Item = R>, widgets: Option<R>, zones: &mut [R; bureau::ZONES_MAX], avance: bool) -> usize {
    use crate::drivers::composition_gpu::soustrait;
    // SAFETY : voir `anime`.
    let epoque = unsafe { *core::ptr::addr_of!(EPOQUE) };
    if super::fond_frame::active() {
        bureau::prepare(&[], None::<(u32, core::iter::Empty<i32>)>);
        return 0;
    }
    if bureau::image_voulue() {
        if let (Some(Pixels::Compact(p)), Some(v)) = (pret(), verre()) {
            bureau::depose(epoque, [p.clone(), v.clone()]);
        }
    }
    // Hors service, la premiere trame depose le champ avec le reste.
    static mut DEPOSE: bool = false;
    let depose = unsafe { &mut *core::ptr::addr_of_mut!(DEPOSE) };
    let (l, h) = (fb::width() as i32, fb::height() as i32);
    let bande = R::neuf(0, fond_anime::MARGE_HAUT as i32, l, h - (fond_anime::MARGE_HAUT + fond_anime::MARGE_BAS) as i32);
    let mut trous = [R::default(); 32];
    // Les widgets d'abord : le fond nu s'arrete a leurs bornes.
    trous[0] = widgets.unwrap_or_default();
    let mut t = 1;
    let mut trop = false;
    for c in caches.filter(|c| c.touche(&bande)) {
        if t == trous.len() { trop = true; break; }
        trous[t] = c;
        t += 1;
    }
    let Some(champ) = champ().filter(|_| !trop && fb::composition_directe() && bureau::pret(epoque)) else {
        *depose = false;
        // SAFETY : voir `anime`.
        unsafe { CALQUE = 0 };
        bureau::prepare(&[], None::<(u32, core::iter::Empty<i32>)>);
        return 0;
    };
    let mut n = soustrait(bande, &trous[..t], zones).unwrap_or(0);
    let vitre = trous[0];
    if n != 0 && !vitre.vide() && bande.inter(&vitre) == vitre && confie_les_widgets(vitre) {
        n += soustrait(vitre, &trous[1..t], &mut zones[n..]).unwrap_or(0);
    }
    let neuf = avance || !*depose;
    *depose = true;
    bureau::prepare(&zones[..n], neuf.then(|| (champ.colonnes() as u32, champ.table())));
    n
}

/// Le numero de l'image des widgets que le GPU detient ; zero : aucune.
static mut CALQUE: u64 = 0;

/// Donne au GPU l'image des widgets poses en `ou`, si elle a change.
fn confie_les_widgets(ou: R) -> bool {
    use crate::gui::visuels_widgets as widgets;
    if !widgets::prets() || (ou.l, ou.h) != (widgets::LARGEUR as i32, widgets::HAUTEUR as i32) {
        return false;
    }
    // SAFETY : voir `anime`.
    let detenu = unsafe { &mut *core::ptr::addr_of_mut!(CALQUE) };
    // Son contenu : la trotteuse avance chaque seconde, le reste ne bouge pas.
    // Tout redonner coutait 11 ms, plus qu'une trame.
    static mut DONNEE: Vec<u32> = Vec::new();
    let donnee = unsafe { &mut *core::ptr::addr_of_mut!(DONNEE) };
    let numero = widgets::numero();
    if *detenu != numero || bureau::vitre() != ou {
        let cartes = widgets::cartes(0, 0);
        widgets::avec_image(|image| {
            let tout = *detenu == 0 || bureau::vitre() != ou || donnee.len() != image.len();
            bureau::depose_calque(ou, |y| {
                let rang = y * widgets::LARGEUR..(y + 1) * widgets::LARGEUR;
                let (g, d) = if tout { (0, widgets::LARGEUR) } else {
                    let differe = |x: &usize| image[rang.start + x] != donnee[rang.start + x];
                    let g = (0..widgets::LARGEUR).find(differe)?;
                    (g, (g..widgets::LARGEUR).rfind(differe)? + 1)
                };
                let mut flous = [(0, 0); 3];
                flous.iter_mut().zip(segments(&cartes, widgets::RAYON as i32, y as i32)).for_each(|(f, s)| *f = s);
                Some((g, &image[rang][g..d], flous))
            });
            donnee.clear();
            donnee.extend_from_slice(image);
        });
        *detenu = numero;
    }
    bureau::vitre() == ou
}

/// Le fond floute, s'il a pu etre prepare.
fn verre() -> Option<&'static Vec<u32>> {
    // SAFETY : comme `CACHE`, que `pret` remplit avec lui.
    unsafe { (*core::ptr::addr_of!(VERRE)).as_ref() }
}

/// Ce que chaque carte arrondie couvre sur la ligne `y` : `(gauche, droite)`.
fn segments(cartes: &[Rect], rayon: i32, y: i32) -> impl Iterator<Item = (i32, i32)> + '_ {
    cartes.iter().filter_map(move |c| {
        let dans = y - c.y;
        if dans < 0 || dans >= c.height as i32 {
            return None;
        }
        let retrait = super::flou::retrait_coin(rayon, dans.min(c.height as i32 - 1 - dans));
        Some((c.x + retrait, c.right() - retrait))
    })
}

/// Repose dans l'image du bureau ce que le GPU y a laisse perime.
pub fn materialise() -> ([R; bureau::ZONES_MAX], usize) {
    let (zones, n) = bureau::zones();
    let ancienne = fb::clip_rect();
    for z in &zones[..n] {
        fb::set_clip(z.x as usize, z.y as usize, z.l as usize, z.h as usize);
        dessine();
        let v = bureau::vitre();
        if v.touche(z) {
            crate::gui::visuels_widgets::dessine(v.x as usize, v.y as usize);
        }
    }
    fb::set_clip(ancienne.0, ancienne.1, ancienne.2 - ancienne.0, ancienne.3 - ancienne.1);
    (zones, n)
}

/// Un ecran entier, juste sous `zones` : ce que le GPU devait y peindre.
pub fn releve(zones: &[R]) -> Option<Vec<u32>> {
    let (Some(c), Some(pixels)) = (champ(), pret()) else { return None };
    if zones.is_empty() { return None; }
    let l = fb::width();
    let mut image = alloc::vec![0u32; l * fb::height()];
    let vitre = bureau::vitre();
    for z in zones {
        let sous_verre = vitre.touche(z);
        for y in z.y as usize..z.bas() as usize {
            let sortie = &mut image[y * l + z.x as usize..y * l + z.droite() as usize];
            match pixels {
                Pixels::Compact(p) => c.ligne(p, z.x as usize, y, sortie),
                Pixels::Separe(p) => c.ligne(p, z.x as usize, y, sortie),
            }
            if !sous_verre { continue; }
            use crate::gui::visuels_widgets as widgets;
            for (g, d) in segments(&widgets::cartes(vitre.x, vitre.y), widgets::RAYON as i32, y as i32) {
                let (g, d) = (g.max(z.x), d.min(z.droite()));
                if g < d {
                    c.ligne(verre()?, g as usize, y, &mut sortie[(g - z.x) as usize..(d - z.x) as usize]);
                }
            }
            let debut = (y - vitre.y as usize) * widgets::LARGEUR + (z.x - vitre.x) as usize;
            widgets::avec_image(|i| for (p, a) in sortie.iter_mut().zip(&i[debut..]) {
                if a >> 24 != 0 {
                    *p = crate::drivers::gfx::pixels::melange(*p, a & 0xff_ffff, a >> 24);
                }
            });
        }
    }
    Some(image)
}

/// Peint le fond sous la decoupe courante.
pub fn dessine() {
    let Some(pixels) = pret() else { return };
    let largeur = fb::width();
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let (cx1, cy1) = (cx1.min(largeur), cy1.min(fb::height()));
    if cx1 <= cx0 || cy1 <= cy0 {
        return;
    }
    // Un seul coeur, expres : l'equipe de peinture raccourcit la trame de
    // 0,7 ms, mais ses reveils doublent la charge du bureau au repos (4 a 8 %
    // mesures sur le Trigkey), pour une trame qui tient deja dans son creneau.
    for y in cy0..cy1 {
        let destination = fb::ligne_mut(cx0, y, cx1 - cx0);
        peint(cx0, y, destination, pixels, None);
    }
    fb::note_pixels_dessines(((cx1 - cx0) * (cy1 - cy0)) as u64);
}

/// Le verre des widgets : le fond floute sous chaque carte arrondie, puis
/// `dessus(y)`. Rend `false` si le fond floute manque : a l'appelant de flouter.
///
/// Seulement pour ce qui repose directement sur le fond d'ecran.
pub fn dessine_verre(cartes: &[Rect], rayon: i32, dessus: impl Fn(usize)) -> bool {
    let Some(pixels) = pret() else { return false };
    let Some(verre) = verre() else { return false };
    let largeur = fb::width();
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let haut = cartes.iter().map(|c| c.y).min().unwrap_or(0).max(cy0 as i32) as usize;
    let bas = cartes.iter().map(|c| c.bottom()).max().unwrap_or(0).clamp(0, cy1.min(fb::height()) as i32) as usize;
    for y in haut..bas {
        for (gauche, droite) in segments(cartes, rayon, y as i32) {
            let gauche = gauche.max(cx0 as i32) as usize;
            let droite = droite.clamp(0, cx1.min(largeur) as i32) as usize;
            if droite <= gauche {
                continue;
            }
            let destination = fb::ligne_mut(gauche, y, droite - gauche);
            peint(gauche, y, destination, pixels, Some(verre));
        }
        dessus(y);
    }
    true
}

/// Le fond floute et assombri, calcule a la premiere ouverture du lanceur.
static mut FLOUTE: Option<(usize, usize, Vec<u32>)> = None;

/// Le fond floute suit-il le fond qui bouge ? Il couvre alors toute sa zone.
pub fn floute_vivant() -> bool {
    let bouge = super::fond_frame::active()
        || (champ().is_some() && super::reglages::animations() == super::animations::Mode::Normal);
    bouge && pret().is_some() && verre().is_some()
}

/// Peint le fond floute sur les lignes `de..a` (sous la decoupe courante).
pub fn dessine_floute(de: usize, a: usize) {
    let (largeur, hauteur) = (fb::width(), fb::height());
    if floute_vivant() {
        let (Some(pixels), Some(verre)) = (pret(), verre()) else { return };
        let (cx0, cy0, cx1, cy1) = fb::clip_rect();
        let cx1 = cx1.min(largeur);
        if cx1 <= cx0 { return; }
        for y in cy0.max(de)..cy1.min(hauteur).min(a) {
            let destination = fb::ligne_mut(cx0, y, cx1 - cx0);
            peint(cx0, y, destination, pixels, Some(verre));
            super::echelle::assombrit(destination, 141, avx2());
            fb::note_pixels_dessines((cx1 - cx0) as u64);
        }
        return;
    }
    // SAFETY : fil unique du gestionnaire de fenetres, comme `CACHE`.
    let pixels = unsafe {
        let cache = &mut *core::ptr::addr_of_mut!(FLOUTE);
        if !matches!(cache, Some((l, h, _)) if *l == largeur && *h == hauteur) {
            // La soie du bureau au repos, pas une autre.
            let flou = match pret() {
                Some(Pixels::Compact(p)) => floute(|i| p[i], largeur, hauteur),
                Some(Pixels::Separe(p)) => floute(|i| Canaux::neutre(p[i], p[i], 0), largeur, hauteur),
                None => return,
            };
            *cache = Some((largeur, hauteur, flou));
        }
        match cache {
            Some((_, _, p)) => &*p,
            None => return,
        }
    };
    let (cx0, cy0, cx1, cy1) = fb::clip_rect();
    let cx1 = cx1.min(largeur);
    if cx1 <= cx0 {
        return;
    }
    for y in cy0.max(de)..cy1.min(hauteur).min(a) {
        let destination = fb::ligne_mut(cx0, y, cx1 - cx0);
        let n = destination.len();
        let debut = y * largeur + cx0;
        destination.copy_from_slice(&pixels[debut..debut + n]);
        fb::note_pixels_dessines(n as u64);
    }
}

/// Reduction au 1/16, trois passes de moyenne 3x3, agrandissement bilineaire,
/// puis 55 % de la luminosite.
fn floute(net: impl Fn(usize) -> u32, largeur: usize, hauteur: usize) -> Vec<u32> {
    let (l, h) = ((largeur / 16).max(1), (hauteur / 16).max(1));
    let mut petit: Vec<u32> = (0..l * h)
        .map(|i| net((i / l) * hauteur / h * largeur + (i % l) * largeur / l))
        .collect();
    for _ in 0..3 {
        let source = petit.clone();
        for y in 0..h {
            for x in 0..l {
                let mut somme = [0u32; 3];
                for dy in 0..3 {
                    for dx in 0..3 {
                        let p = source[(y + dy).saturating_sub(1).min(h - 1) * l
                            + (x + dx).saturating_sub(1).min(l - 1)];
                        somme[0] += (p >> 16) & 0xff;
                        somme[1] += (p >> 8) & 0xff;
                        somme[2] += p & 0xff;
                    }
                }
                petit[y * l + x] = (somme[0] / 9) << 16 | (somme[1] / 9) << 8 | somme[2] / 9;
            }
        }
    }
    let mut grand = super::echelle::couvre(&petit, l, h, largeur, hauteur);
    for p in grand.iter_mut() {
        *p = super::echelle::mix(0, *p, 141);
    }
    grand
}

/// Le bureau montre-t-il la premiere image du fond choisi ?
pub fn image_gardee() -> bool {
    // SAFETY : fil unique du gestionnaire de fenetres, comme `CACHE`.
    unsafe { *core::ptr::addr_of!(GARDEE) }
}

/// La premiere image du fond choisi, laissee par le lecteur a la session
/// d'avant (`userland/apps/frame/src/main.rs`) : les pixels de l'ecran, puis
/// leur origine. L'accueil couvre l'ecran pendant qu'on attend le disque.
fn gardee(largeur: usize, hauteur: usize) -> Option<Vec<u32>> {
    const IMAGE: &str = "/home/atelier/Applications/.maison/.local/share/frame-rust/premiere-image";
    if !crate::fs::atelier::attend(2_000) { return None; }
    let noeud = {
        let fs = crate::fs::ramfs::fs();
        let n = fs.resolve_checked(IMAGE, 0).ok()?;
        (fs.nodes[n].kind == crate::fs::ramfs::NodeKind::File).then_some(n)?
    };
    let mut pixels: Vec<u32> = Vec::new();
    pixels.try_reserve_exact(largeur * hauteur).ok()?;
    let mut rang = Vec::new();
    rang.try_reserve_exact(largeur * 4 * 64).ok()?;
    while pixels.len() < largeur * hauteur {
        rang.resize((largeur * hauteur - pixels.len()).min(largeur * 64) * 4, 0u8);
        if crate::fs::backing::read_at(noeud, pixels.len() * 4, &mut rang) != rang.len() { return None; }
        pixels.extend(rang.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0])));
    }
    Some(pixels)
}

fn prepare(largeur: usize, hauteur: usize, apparence: Apparence) -> Vec<u32> {
    let debut = crate::kernel::timer::monotonic_ms();
    let gardee = anime_voulu().then(|| gardee(largeur, hauteur)).flatten();
    // SAFETY : voir `pret`, seul appelant.
    unsafe { *core::ptr::addr_of_mut!(GARDEE) = gardee.is_some() };
    if let Some(pixels) = gardee {
        crate::serial_println!("BOUCHAUD_ATELIER_FOND source=choisi ecran={}x{} ms={}", largeur, hauteur,
            crate::kernel::timer::monotonic_ms().saturating_sub(debut));
        return pixels;
    }
    let graine = graine();
    let mobile = anime_voulu() && avx2();
    let soie = Pile::neuve(largeur, hauteur, graine, mobile).and_then(|mut p| Some((p.a_plat()?, p)));
    let (pixels, source, nom) = match soie {
        Some((image, pile)) => {
            // SAFETY : voir `pret`, seul appelant.
            if mobile { unsafe { *core::ptr::addr_of_mut!(PILE) = Some(pile) } }
            (image, "soie", if mobile { "vivante" } else { "immobile" })
        }
        None => {
            let (pixels, nom) = super::ondes::genere(largeur, hauteur, apparence);
            (pixels, "procedural", nom)
        }
    };
    crate::serial_println!(
        "BOUCHAUD_ATELIER_FOND source={} variante={} graine={} ecran={}x{} ms={} ram_kio={}",
        source, nom, graine, largeur, hauteur,
        crate::kernel::timer::monotonic_ms().saturating_sub(debut),
        pixels.len() * 4 / 1024);
    pixels
}
