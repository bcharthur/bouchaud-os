//! BOUCHAUD_DCN_AUDIO_V1 : le son par le cable HDMI sur le moteur d'affichage
//! AMD (DCN 2.1, Ryzen 5700U).
//!
//! Le micrologiciel allume l'ecran en mode DVI, qui ne transporte aucun son.
//! `active` bascule la sortie en HDMI et programme son circuit audio ;
//! `retablit` remet exactement les registres d'origine (l'appelant le fait si
//! l'utilisateur ne confirme pas que l'image est toujours la).
//!
//! Sequence reprise du pilote d'AMD publie sous licence MIT dans Linux
//! (`display/dc/dce/dce_audio.c`, `display/dc/dio/dcn10/dcn10_stream_encoder.c`,
//! offsets `asic_reg/dcn/dcn_2_1_0_offset.h`, `renoir_ip_offset.h`).

use crate::kernel::sync::SleepMutex;

use crate::arch::x86_64::pci::{self, Bar};

/// Bases de segment du bloc DMU, en mots de 32 bits.
const SEG1: usize = 0x00C0;
const SEG2: usize = 0x34C0;
/// Ecart entre deux encodeurs numeriques consecutifs.
const PAS_DIG: usize = 0x100;
const ENCODEURS: usize = 5;

/// Ouverture des registres (BAR 5 : 512 Kio sur Renoir et Cezanne).
pub(super) const OUVERTURE: u64 = 0x80000;

/// Les registres du moteur d'affichage.
#[derive(Clone, Copy)]
pub(crate) struct Registres(usize);

impl Registres {
    /// Puces graphiques de la famille Renoir / Lucienne / Cezanne seulement :
    /// ces offsets n'ont aucun sens ailleurs.
    pub(crate) fn ouvre() -> Option<Registres> {
        let gpu = pci::find_display().filter(|d| d.vendor == 0x1002)?;
        if !matches!(gpu.device, 0x1636 | 0x1638 | 0x164c | 0x15e7) {
            return None;
        }
        let bar = match pci::bar_decode(&gpu, 5) {
            Bar::Memoire32 { adresse, .. } => adresse as u64,
            Bar::Memoire64 { adresse, .. } => adresse,
            _ => return None,
        };
        crate::kernel::memory::mappe_mmio(bar, OUVERTURE).ok().map(|p| Registres(p as usize))
    }

    // SAFETY (les deux acces) : tous les offsets de ce module sont des
    // constantes sous les 512 Kio projetes, alignees sur quatre octets.
    pub(super) fn lis(self, segment: usize, offset: usize) -> u32 {
        unsafe { core::ptr::read_volatile((self.0 + (segment + offset) * 4) as *const u32) }
    }

    /// BOUCHAUD_DCN_CADENCE_V1 : lecture seule d'un registre de l'OTG `otg`
    /// (segment 2, ecart 0x80 entre deux OTG).
    pub(crate) fn lis_otg(self, otg: usize, registre: usize) -> u32 {
        self.lis(SEG2, registre + (otg & 3) * 0x80)
    }

    pub(super) fn ecris(self, segment: usize, offset: usize, valeur: u32) {
        unsafe { core::ptr::write_volatile((self.0 + (segment + offset) * 4) as *mut u32, valeur) }
    }
}

pub fn releve() {
    let Some(r) = Registres::ouvre() else { return };
    let lis = |segment: usize, offset: usize| r.lis(segment, offset);
    crate::serial_println!("BOUCHAUD_DCN_SONDE dto_audio={:#010x}", lis(SEG1, 0x00ab));
    for i in 0..ENCODEURS {
        let d = i * PAS_DIG;
        let be = lis(SEG2, 0x20af + d);
        crate::serial_println!(
            "BOUCHAUD_DCN_DIG n={} actif={} mode={} fe={:#04x} hpd={} be={:#010x} en={:#010x} fe_cntl={:#010x} hdmi={:#010x} afmt={:#010x} paquets={:#010x} dp_sec={:#010x}",
            i, lis(SEG2, 0x20b0 + d) & 1, (be >> 16) & 7, (be >> 8) & 0x7f, (be >> 28) & 7,
            be, lis(SEG2, 0x20b0 + d), lis(SEG2, 0x2068 + d), lis(SEG2, 0x2071 + d),
            lis(SEG2, 0x20e6 + d), lis(SEG2, 0x20aa + d), lis(SEG2, 0x212b + d));
    }
}

// ---------------------------------------------------------------------------
// Activation du son HDMI
// ---------------------------------------------------------------------------

const DIO_MEM_PWR_CTRL: usize = 0x1ede; // SEG2
const DTO_SOURCE: usize = 0x00ab; // SEG1
const DTO0_PHASE: usize = 0x00ac;
const DTO0_MODULE: usize = 0x00ad;
// Point de sortie audio 0 (Azalia) : acces indirect, SEG2.
const AZ_INDEX: usize = 0x0386;
const AZ_DONNEE: usize = 0x0387;
const IX_HAUT_PARLEURS: u32 = 0x25;
const IX_FORMAT_PCM: u32 = 0x28;
const IX_BRANCHEMENT: u32 = 0x54;
const MODE_DVI: u32 = 2;
const MODE_HDMI: u32 = 3;

const MODIFIES: usize = 24;

/// Ce qu'il faut remettre pour revenir a l'etat du micrologiciel.
struct Sauvegarde {
    registres: [(usize, usize, u32); MODIFIES],
    n: usize,
    haut_parleurs: u32,
    format: u32,
    branchement: u32,
}

static SAUVEGARDE: SleepMutex<Option<Sauvegarde>> = SleepMutex::new(None);

fn az_lis(r: Registres, index: u32) -> u32 {
    r.ecris(SEG2, AZ_INDEX, index);
    r.lis(SEG2, AZ_DONNEE)
}

fn az_ecris(r: Registres, index: u32, valeur: u32) {
    r.ecris(SEG2, AZ_INDEX, index);
    r.ecris(SEG2, AZ_DONNEE, valeur);
}

/// Remplace les bits de `masque` par ceux de `valeur`, en retenant l'original.
fn maj(r: Registres, s: &mut Sauvegarde, segment: usize, offset: usize, masque: u32, valeur: u32) {
    let avant = r.lis(segment, offset);
    if !s.registres[..s.n].iter().any(|x| x.0 == segment && x.1 == offset) && s.n < MODIFIES {
        s.registres[s.n] = (segment, offset, avant);
        s.n += 1;
    }
    r.ecris(segment, offset, (avant & !masque) | (valeur & masque));
}

/// L'encodeur numerique actif : (rang de l'encodeur de flux, rang de la
/// liaison, mode).
fn encodeur_actif(r: Registres) -> Option<(usize, usize, u32)> {
    (0..ENCODEURS).find_map(|i| {
        if r.lis(SEG2, 0x20b0 + i * PAS_DIG) & 1 == 0 {
            return None;
        }
        let be = r.lis(SEG2, 0x20af + i * PAS_DIG);
        let sources = (be >> 8) & 0x7f;
        let flux = if sources == 0 { i } else { sources.trailing_zeros() as usize };
        (flux < ENCODEURS).then_some((flux, i, (be >> 16) & 7))
    })
}

/// BOUCHAUD_DCN_CADENCE_V1 : l'OTG qui alimente la sortie numerique active
/// (meme lecture que `active`, sans rien ecrire).
pub(crate) fn otg_affichant(r: Registres) -> Option<usize> {
    let (flux, _, _) = encodeur_actif(r)?;
    Some((r.lis(SEG2, 0x2068 + flux * PAS_DIG) & 7) as usize).filter(|&otg| otg < 4)
}

/// Horloge pixel en kHz, mesuree : taille totale de l'image x images par
/// seconde, ramenee a la frequence normalisee la plus proche.
fn horloge_pixel_khz(r: Registres, otg: usize) -> Option<u32> {
    let base = otg * 0x80;
    let largeur = (r.lis(SEG2, 0x1b2a + base) & 0x7fff) as u64 + 1;
    let hauteur = (r.lis(SEG2, 0x1b2f + base) & 0x7fff) as u64 + 1;
    let image = || r.lis(SEG2, 0x1b4c + base) & 0x00ff_ffff;
    let maintenant = crate::kernel::timer::monotonic_ns;
    let limite = maintenant() + 1_500_000_000;
    let suivante = |courante: u32| loop {
        let c = image();
        if c != courante {
            return Some(c);
        }
        if maintenant() > limite {
            return None;
        }
        core::hint::spin_loop();
    };
    let depart = suivante(image())?;
    let t0 = maintenant();
    let mut courante = depart;
    for _ in 0..30 {
        courante = suivante(courante)?;
    }
    let duree = (maintenant() - t0).max(1);
    let images = (courante.wrapping_sub(depart) & 0x00ff_ffff) as u64;
    let khz = (largeur * hauteur * images * 1_000_000 / duree) as u32;
    let normalisees = [25_200, 27_000, 54_000, 74_250, 108_000, 148_500, 241_500, 297_000];
    let proche = normalisees.into_iter().find(|n| khz.abs_diff(*n) * 100 <= *n);
    crate::serial_println!("BOUCHAUD_HDMI_HORLOGE total={}x{} mesuree_khz={} retenue_khz={}",
        largeur, hauteur, khz, proche.unwrap_or(khz));
    Some(proche.unwrap_or(khz))
}

/// Bascule la sortie en HDMI avec le son. `Ok(true)` : quelque chose a change
/// et demande confirmation ; `Ok(false)` : deja en HDMI, rien a confirmer.
pub fn active() -> Result<bool, &'static str> {
    let r = Registres::ouvre().ok_or("pas de puce graphique AMD prise en charge")?;
    let mut sauvegarde = SAUVEGARDE.lock();
    if sauvegarde.is_some() {
        return Ok(false);
    }
    let (flux, liaison, mode) = encodeur_actif(r).ok_or("aucune sortie numerique active")?;
    if mode != MODE_DVI && mode != MODE_HDMI {
        return Err("l'ecran n'est pas sur une sortie HDMI/DVI");
    }
    let d = flux * PAS_DIG;
    let otg = (r.lis(SEG2, 0x2068 + d) & 7) as usize;
    let khz = horloge_pixel_khz(r, otg).ok_or("image arretee, horloge illisible")?;
    if khz > 340_000 {
        return Err("resolution trop elevee pour cette premiere version");
    }
    let mut s = Sauvegarde {
        registres: [(0, 0, 0); MODIFIES],
        n: 0,
        haut_parleurs: az_lis(r, IX_HAUT_PARLEURS),
        format: az_lis(r, IX_FORMAT_PCM),
        branchement: az_lis(r, IX_BRANCHEMENT),
    };
    let mut m = |seg: usize, off: usize, masque: u32, valeur: u32| maj(r, &mut s, seg, off, masque, valeur);

    // 0. Les memoires audio HDMI sont laissees EN VEILLE par le micrologiciel :
    // horloge, flux et paquets sont alors corrects et l'ecran ne recoit que du
    // silence. Le pilote d'AMD remet ce registre a zero a son initialisation.
    m(SEG2, DIO_MEM_PWR_CTRL, u32::MAX, 0);

    // 1. La liaison passe en HDMI.
    m(SEG2, 0x20af + liaison * PAS_DIG, 7 << 16, MODE_HDMI << 16);
    // HDMI_CONTROL : generateur de paquets v1, sans couleur profonde ni brouillage.
    m(SEG2, 0x2071 + d, 0x3100_001f, 0x19);
    // Paquets de controle general et nuls ; pas d'AVMUTE.
    m(SEG2, 0x2075 + d, 0x1031, 0x31);
    m(SEG2, 0x207b + d, 1, 0);

    // 2. Horloge audio : 24 MHz tires de l'horloge pixel (unites de 100 Hz).
    m(SEG1, DTO_SOURCE, 0x37, otg as u32);
    m(SEG1, DTO0_MODULE, u32::MAX, khz * 10);
    m(SEG1, DTO0_PHASE, u32::MAX, 240_000);
    m(SEG2, 0x20e6 + d, 1, 1); // AFMT_CNTL : horloge audio

    // 3. Paquets audio : horodatage (N=6144 a 48 kHz), description, etat.
    m(SEG2, 0x2073 + d, 1 << 4, 1 << 4);
    m(SEG2, 0x2074 + d, 0x8000_1100, 0x1000);
    m(SEG2, 0x209a + d, 0xffff_f000, khz << 12);
    m(SEG2, 0x209b + d, 0x000f_ffff, 6144);
    m(SEG2, 0x20a0 + d, 0x30f0_0000, 1 << 20);
    m(SEG2, 0x20a1 + d, 0x00f0_0000, 2 << 20);
    m(SEG2, 0x20a7 + d, 0x00ff_ffff, 0x0087_6543);
    m(SEG2, 0x209e + d, 7 << 8, 1 << 8); // deux voies
    m(SEG2, 0x20ac + d, 1 << 7, 1 << 7);
    m(SEG2, 0x2076 + d, 0x30, 0x30);
    m(SEG2, 0x2077 + d, 0x3f << 8, 2 << 8);

    // 4. Le point de sortie audio 0 : stereo PCM 32/44,1/48 kHz, 16 a 24 bits.
    az_ecris(r, IX_BRANCHEMENT, s.branchement | 1);
    az_ecris(r, IX_HAUT_PARLEURS, (s.haut_parleurs & !0x0003_007f) | 1 | (1 << 16));
    az_ecris(r, IX_FORMAT_PCM, 1 | (0x07 << 8) | (0x07 << 16) | (0x07 << 24));
    az_ecris(r, IX_BRANCHEMENT, s.branchement | 1 | (1 << 31));
    az_ecris(r, IX_BRANCHEMENT, (s.branchement & !1) | (1 << 31));

    // 5. L'encodeur envoie les echantillons du point 0.
    maj(r, &mut s, SEG2, 0x20ad + d, 7, 0);
    maj(r, &mut s, SEG2, 0x207c + d, 0x1000_ff01, 3 << 8);
    maj(r, &mut s, SEG2, 0x20aa + d, 0x0400_0001, 0x0400_0001);

    crate::serial_println!(
        "BOUCHAUD_HDMI_ACTIF flux={} liaison={} otg={} be={:#010x} hdmi={:#010x} afmt={:#010x} point={:#010x}",
        flux, liaison, otg, r.lis(SEG2, 0x20af + liaison * PAS_DIG), r.lis(SEG2, 0x2071 + d),
        r.lis(SEG2, 0x20e6 + d), az_lis(r, IX_BRANCHEMENT));
    *sauvegarde = Some(s);
    Ok(true)
}

/// Le circuit audio HDMI est programme pour l'horloge pixel actuelle.
pub fn son_ouvert() -> bool {
    SAUVEGARDE.lock().is_some()
}

/// Remet les registres du micrologiciel.
pub fn retablit() {
    let Some(r) = Registres::ouvre() else { return };
    let Some(s) = SAUVEGARDE.lock().take() else { return };
    az_ecris(r, IX_BRANCHEMENT, s.branchement);
    az_ecris(r, IX_HAUT_PARLEURS, s.haut_parleurs);
    az_ecris(r, IX_FORMAT_PCM, s.format);
    for &(segment, offset, valeur) in s.registres[..s.n].iter().rev() {
        r.ecris(segment, offset, valeur);
    }
    crate::serial_println!("BOUCHAUD_HDMI_RETABLI registres={}", s.n);
}

/// L'etat de la sortie video et de son circuit audio, relu des registres.
pub fn releve_json(t: &mut impl core::fmt::Write) {
    let Some(r) = Registres::ouvre() else {
        let _ = write!(t, ",\"dcn\":false");
        return;
    };
    let Some((flux, liaison, mode)) = encodeur_actif(r) else {
        let _ = write!(t, ",\"dcn\":true,\"encodeur\":null");
        return;
    };
    let d = flux * PAS_DIG;
    let _ = write!(t, ",\"dcn\":true,\"liaison\":{},\"mode\":{},\"hdmi_ouvert\":{},\"hdmi_control\":{},\"afmt_cntl\":{},\"afmt_paquets\":{},\"afmt_voies\":{},\"dto_source\":{},\"dto_module\":{},\"dto_phase\":{},\"point_branchement\":{},\"point_haut_parleurs\":{}",
        liaison, mode, SAUVEGARDE.lock().is_some(), r.lis(SEG2, 0x2071 + d),
        r.lis(SEG2, 0x20e6 + d), r.lis(SEG2, 0x20aa + d), r.lis(SEG2, 0x207c + d),
        r.lis(SEG1, DTO_SOURCE), r.lis(SEG1, DTO0_MODULE), r.lis(SEG1, DTO0_PHASE),
        az_lis(r, IX_BRANCHEMENT), az_lis(r, IX_HAUT_PARLEURS));
}

// BOUCHAUD_LAB_REGISTRES_AUDIO_V1 : mise au point a distance (BRDP, LAB).

fn base_segment(segment: u8) -> Option<usize> {
    match segment {
        1 => Some(SEG1),
        2 => Some(SEG2),
        _ => None,
    }
}

/// Index absolus lisibles hors DCN (segment 3) : horloges CLK1, boites aux
/// lettres du SMU, etat du GPU. Rien qui se consomme en se lisant.
fn hors_dcn_lisible(o: usize) -> bool {
    matches!(o, 0x16e00..=0x16eff | 0x16200..=0x162ff | 0x16040..=0x160ff | 0x2004)
}

/// Lit un registre du moteur d'affichage, dans la fenetre projetee.
pub fn lab_lit(segment: u8, offset: u32) -> Option<u32> {
    if segment == 3 {
        let o = offset as usize;
        return hors_dcn_lisible(o).then(|| Registres::ouvre().map(|r| r.lis(0, o)))?;
    }
    let base = base_segment(segment)?;
    ((base + offset as usize) * 4 < 0x40000).then_some(())?;
    Some(Registres::ouvre()?.lis(base, offset as usize))
}

/// N'ECRIT que dans les registres du son : horloge audio (segment 1), blocs
/// HDMI/AFMT des encodeurs, point de sortie Azalia et alimentation des
/// memoires DIO. Rien de la synchronisation video, des plans ni de la liaison.
pub fn lab_ecrit(segment: u8, offset: u32, valeur: u32) -> bool {
    let permis = match segment {
        1 => (0x00ab..=0x00ad).contains(&offset),
        2 => (0..ENCODEURS as u32).any(|i| (0x2071..=0x20a9 + 0x3d).contains(&offset.wrapping_sub(i * PAS_DIG as u32))
                && offset.wrapping_sub(i * PAS_DIG as u32) != 0x20af
                && offset.wrapping_sub(i * PAS_DIG as u32) != 0x20b0)
            || matches!(offset, 0x0386 | 0x0387 | 0x03c2 | 0x03c3 | 0x1ede),
        _ => false,
    };
    let (true, Some(base), Some(r)) = (permis, base_segment(segment), Registres::ouvre()) else {
        return false;
    };
    r.ecris(base, offset as usize, valeur);
    true
}
