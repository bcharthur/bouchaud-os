//! Reflet anime Soie : geometrie, phase et cadence sans allocation.
//! Opt-in ; aucun reveil supplementaire quand le fond est statique.

pub const PERIODE_MS: u64 = 100;
const CYCLE: u32 = 120;
const LUMIERE: u32 = 0x00b8e3ff;

#[derive(Default)]
pub struct Etat {
    phase: Option<u32>,
    prochaine: Option<u64>,
}

impl Etat {
    pub fn phase(&self) -> Option<u32> { self.phase }
    pub fn prochaine(&self) -> Option<u64> { self.prochaine }

    /// Vrai seulement si la zone doit etre repeinte. Pas de rattrapage des
    /// trames manquees, pas de minuterie en mode statique.
    pub fn tour(&mut self, actif: bool, maintenant: u64) -> bool {
        if !actif {
            self.prochaine = None;
            return self.phase.take().is_some();
        }
        if self.prochaine.is_some_and(|date| maintenant < date) {
            return false;
        }
        self.prochaine = Some(maintenant.saturating_add(PERIODE_MS));
        let phase = ((maintenant / PERIODE_MS) % u64::from(CYCLE)) as u32;
        let change = self.phase != Some(phase);
        self.phase = Some(phase);
        change
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone { pub x: usize, pub y: usize, pub l: usize, pub h: usize }

/// Une seule zone fixe, loin des barres ; plafond de 640 x 320 pixels.
pub fn zone(l: usize, h: usize) -> Zone {
    let (zl, zh) = ((l / 2).min(640), (h / 2).min(320));
    Zone { x: (l - zl) / 2, y: (h - zh) / 2, l: zl, h: zh }
}

/// Profil C1, nul au bord, en entiers Q8.
#[inline]
fn profil(distance: usize, rayon: usize) -> u32 {
    if rayon == 0 || distance >= rayon { return 0; }
    let p = 256 - (distance * 256 / rayon) as u32;
    (p * p * (768 - 2 * p)) >> 16
}

fn centre(z: Zone, phase: u32) -> usize {
    let p = phase % CYCLE;
    let aller = p.min(CYCLE - p);
    // Douce acceleration / deceleration aux deux extremites.
    let q = aller * 256 / (CYCLE / 2);
    let q = (q * q * (768 - 2 * q)) >> 16;
    z.x + z.l / 4 + (z.l / 2) * q as usize / 256
}

#[inline]
fn melange(a: u32, t: u32) -> u32 {
    let u = 256 - t;
    let r = (((a >> 16) & 255) * u + ((LUMIERE >> 16) & 255) * t) >> 8;
    let g = (((a >> 8) & 255) * u + ((LUMIERE >> 8) & 255) * t) >> 8;
    let b = ((a & 255) * u + (LUMIERE & 255) * t) >> 8;
    (a & 0xff00_0000) | (r << 16) | (g << 8) | b
}

/// Modifie uniquement l'intersection entre la ligne deja restauree et le
/// reflet. Toujours repartir du fond original : jamais d'accumulation.
pub fn applique_ligne(z: Zone, phase: u32, x0: usize, y: usize, pixels: &mut [u32]) {
    if y < z.y || y >= z.y + z.h || z.l < 4 || z.h < 2 { return; }
    let v = profil(y.abs_diff(z.y + z.h / 2), z.h / 2);
    if v == 0 { return; }
    let debut = x0.max(z.x);
    let fin = x0.saturating_add(pixels.len()).min(z.x + z.l);
    if debut >= fin { return; }
    let c = centre(z, phase);
    for (i, pixel) in pixels[debut - x0..fin - x0].iter_mut().enumerate() {
        let h = profil((debut + i).abs_diff(c), z.l / 4);
        // Intensite maximale : 24/256, soit moins de 10 %.
        let alpha = (24 * h * v) >> 16;
        if alpha != 0 { *pixel = melange(*pixel, alpha); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repos_sans_echeance() {
        let mut e = Etat::default();
        assert!(!e.tour(false, 0));
        assert_eq!(e.prochaine(), None);
        assert_eq!(e.phase(), None);
    }
    #[test]
    fn cadence_et_pause() {
        let mut e = Etat::default();
        assert!(e.tour(true, 0));
        assert_eq!(e.prochaine(), Some(100));
        assert!(!e.tour(true, 99));
        assert!(e.tour(true, 100));
        assert!(e.tour(false, 101));
        assert_eq!(e.phase(), None);
        assert_eq!(e.prochaine(), None);
        assert!(!e.tour(false, 102));
    }
    #[test]
    fn pas_de_rattrapage() {
        let mut e = Etat::default();
        e.tour(true, 0);
        e.tour(true, 30_321);
        assert_eq!(e.prochaine(), Some(30_421));
        assert!(!e.tour(true, 30_322));
    }
    #[test]
    fn zone_bornee() {
        for (l, h) in [(0, 0), (3, 5), (800, 600), (1920, 1080), (3840, 2160)] {
            let z = zone(l, h);
            assert!(z.x + z.l <= l && z.y + z.h <= h);
            assert!(z.l <= 640 && z.h <= 320);
        }
    }
    #[test]
    fn reflet_mobile_et_bords() {
        let z = zone(800, 600);
        let y = z.y + z.h / 2;
        let mut a = [0x00112233; 800];
        let mut b = a;
        applique_ligne(z, 0, 0, y, &mut a);
        applique_ligne(z, 60, 0, y, &mut b);
        assert_ne!(a, b);
        assert_eq!(a[0], 0x00112233);
        assert_eq!(a[z.x], 0x00112233);
        assert_eq!(a[z.x + z.l], 0x00112233);
        assert!(a[centre(z, 0)] > 0x00112233);
    }
    #[test]
    fn decoupe_equivalente() {
        let z = zone(800, 600);
        let y = z.y + z.h / 2;
        let mut entier = [0x00112233; 800];
        let mut partiel = [0x00112233; 100];
        applique_ligne(z, 30, 0, y, &mut entier);
        applique_ligne(z, 30, 300, y, &mut partiel);
        assert_eq!(&entier[300..400], &partiel);
    }
}
