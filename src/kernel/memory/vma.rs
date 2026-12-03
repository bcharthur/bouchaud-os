//! Virtual Memory Areas (VMA) de Bouchaud OS.
//!
//! Cette couche remplace le vieux modele "promesses" append-only par une vraie
//! carte d'intervalles. Une VMA existe meme si aucune page physique n'existe.
//! `mmap(PROT_NONE)`, `MAP_NORESERVE`, ELF file-backed, `mprotect`, `munmap` et
//! `madvise(DONTNEED)` manipulent donc le meme objet.
//!
//! Invariant principal : une operation sur un sous-intervalle ne doit jamais
//! jeter la metadata des portions gauche/droite encore vivantes.

use alloc::vec::Vec;

pub use crate::kernel::carte_vma::Intervalle;

/// BOUCHAUD_CARTE_VMA_TRIEE_V1 : la carte d'un espace, triee et indexee.
pub type Carte = crate::kernel::carte_vma::Carte<Vma>;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::kernel::vmm::PAGE_SIZE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backing {
    /// Pages anonymes, zero au premier acces.
    Zero,
    /// Mapping prive recharge depuis un fichier.
    File {
        node: usize,
        mapping_start: u64,
        file_offset: u64,
        file_size: u64,
    },
    /// Mapping partage recharge depuis le cache global de pages.
    SharedFile {
        node: usize,
        mapping_start: u64,
        file_offset: u64,
        file_size: u64,
    },
    /// Blob HOST3D, dont la rétention suit l'espace et ses retraits TLB.
    #[cfg(feature = "banc-gpu-venus")]
    GemGpu {
        bail_id: u64,
        phys_base: u64,
        mapping_start: u64,
    },
    /// Memoire d'un peripherique mappee directement (framebuffer physique).
    Framebuffer {
        phys_base: u64,
        mapping_start: u64,
        phys_offset: u64,
    },
    /// BOUCHAUD_SHM_PROJECTION_V1 : une `SharedRegion` de l'ABI native,
    /// physiquement contigue, projetee sans copie. La region est tenue vivante
    /// par `MmState::regions_natives` tant qu'une projection existe.
    RegionNative {
        phys_base: u64,
        mapping_start: u64,
    },
    /// BOUCHAUD_VDSO_V1 : la page vvar ou le texte du vDSO, communs a tous
    /// les processus (`kernel::vdso`). Empruntes, jamais inscriptibles.
    Vdso {
        phys_base: u64,
        mapping_start: u64,
    },
}

impl Backing {
    pub fn label(self) -> &'static str {
        match self {
            Backing::Zero => "zero",
            Backing::File { .. } => "file-private",
            Backing::SharedFile { .. } => "file-shared",
            #[cfg(feature = "banc-gpu-venus")]
            Backing::GemGpu { .. } => "gem-gpu",
            Backing::Framebuffer { .. } => "framebuffer",
            Backing::RegionNative { .. } => "region-native",
            Backing::Vdso { .. } => "vdso",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vma {
    /// Identite monotone du mapping logique. Elle ferme l'ABA adresse/backing
    /// lors d'un fault concurrent avec munmap/MAP_FIXED.
    pub id: u64,
    pub debut: u64,
    pub fin: u64,
    /// Drapeaux feuille x86 a appliquer quand une page devient residente.
    ///
    /// Une VMA `PROT_NONE` existe quand meme ; elle porte simplement des
    /// drapeaux sans `PTE_USER`, donc le fault handler refuse de la peupler.
    pub drapeaux: u64,
    pub backing: Backing,
}

static NEXT_VMA_ID: AtomicU64 = AtomicU64::new(1);

pub fn nouvelle_identite() -> u64 {
    NEXT_VMA_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .expect("vma: monotonic identity space exhausted")
}

impl Intervalle for Vma {
    fn debut(&self) -> u64 { self.debut }
    fn fin(&self) -> u64 { self.fin }
}

impl Vma {
    pub fn contient(self, addr: u64) -> bool {
        addr >= self.debut && addr < self.fin
    }

    pub fn chevauche(self, debut: u64, fin: u64) -> bool {
        self.debut < fin && debut < self.fin
    }
}

fn align_up(value: u64) -> Option<u64> {
    value
        .checked_add(PAGE_SIZE - 1)
        .map(|value| value & !(PAGE_SIZE - 1))
}

/// La VMA effective en `addr`, en O(log n).
///
/// Les PT_LOAD ELF peuvent partager une page de bordure : parmi les VMA qui
/// contiennent l'adresse, celle de plus grand debut fait foi (a debut egal, la
/// plus recente). Pour des PT_LOAD croissants, exiges par la specification
/// ELF, c'est l'ancienne regle « le segment le plus recent fait foi ».
pub fn trouve(regions: &Carte, addr: u64) -> Option<Vma> {
    regions.effective(addr)
}

pub fn chevauche(regions: &Carte, debut: u64, fin: u64) -> bool {
    regions.chevauche(debut, fin)
}

/// Les VMA qui recouvrent `[debut, fin)`, dans l'ordre de la carte.
pub fn recouvrantes(regions: &Carte, debut: u64, fin: u64) -> impl Iterator<Item = Vma> + '_ {
    regions.recouvrantes(debut, fin)
}

/// Retire `[debut, fin)` en preservant les fragments non couverts.
///
/// C'est la correction structurelle du crash Ladybird : retirer quelques pages
/// d'une arene de 1 Gio ne doit pas supprimer la promesse des centaines de Mio
/// restantes.
pub fn retire(regions: &mut Carte, debut: u64, fin: u64) {
    if debut >= fin {
        return;
    }
    // Seule la fenetre des VMA recouvrantes est reecrite (O(log n + k) et un
    // decalage), au lieu de reconstruire toute la carte a chaque munmap.
    regions.reecrit(debut, fin, |region, next| {
        if !region.chevauche(debut, fin) {
            next.push(region);
            return;
        }
        if region.debut < debut {
            let mut gauche = region;
            gauche.fin = debut;
            if gauche.debut < gauche.fin {
                next.push(gauche);
            }
        }
        if region.fin > fin {
            let mut droite = region;
            droite.debut = fin;
            if droite.debut < droite.fin {
                next.push(droite);
            }
        }
    });
}

/// Remplace un intervalle comme `MAP_FIXED` puis ajoute la nouvelle VMA.
pub fn remplace(regions: &mut Carte, region: Vma) {
    retire(regions, region.debut, region.fin);
    regions.insere(region);
}

/// Ajoute un overlay sans supprimer les autres VMA.
///
/// Reserve au chargeur ELF : deux `PT_LOAD` peuvent partager une page et leurs
/// octets doivent etre composes au premier fault.
pub fn overlay(regions: &mut Carte, region: Vma) {
    regions.insere(region);
}

/// L'intervalle est-il entierement couvert par au moins une union de VMA ?
pub fn couvre(regions: &Carte, debut: u64, fin: u64) -> bool {
    if debut >= fin {
        return true;
    }

    let mut spans: Vec<(u64, u64)> = regions
        .recouvrantes(debut, fin)
        .map(|region| (region.debut.max(debut), region.fin.min(fin)))
        .collect();

    if spans.is_empty() {
        return false;
    }

    spans.sort_by_key(|span| span.0);
    let mut cursor = debut;
    for (start, end) in spans {
        if start > cursor {
            return false;
        }
        cursor = cursor.max(end);
        if cursor >= fin {
            return true;
        }
    }
    false
}

/// Change les droits d'un sous-intervalle sans perdre le backing.
///
/// Renvoie `false` si une partie de la plage n'etait pas mappee/reservee.
pub fn protege(regions: &mut Carte, debut: u64, fin: u64, drapeaux: u64) -> bool {
    if !couvre(regions, debut, fin) {
        return false;
    }

    regions.reecrit(debut, fin, |region, next| {
        if !region.chevauche(debut, fin) {
            next.push(region);
            return;
        }

        if region.debut < debut {
            let mut gauche = region;
            gauche.fin = debut;
            if gauche.debut < gauche.fin {
                next.push(gauche);
            }
        }

        let mut milieu = region;
        milieu.debut = region.debut.max(debut);
        milieu.fin = region.fin.min(fin);
        #[cfg(feature = "banc-gpu-venus")]
        let drapeaux = if matches!(region.backing, Backing::GemGpu { .. }) {
            drapeaux | crate::kernel::vmm::PTE_NO_CACHE | crate::kernel::vmm::PTE_WRITE_THROUGH
        } else {
            drapeaux
        };
        let protection_change = region.drapeaux != drapeaux;
        milieu.drapeaux = drapeaux;
        if protection_change {
            milieu.id = nouvelle_identite();
        }
        if milieu.debut < milieu.fin {
            next.push(milieu);
        }

        if region.fin > fin {
            let mut droite = region;
            droite.debut = fin;
            if droite.debut < droite.fin {
                next.push(droite);
            }
        }
    });
    true
}

/// Somme de l'union des VMA, sans double-compter les overlays ELF.
///
/// BOUCHAUD_CARTE_VMA_TRIEE_V1 : la carte est triee par debut ; l'union se
/// fait en un parcours, sans copie ni tri (appelee a chaque mmap/brk quand
/// RLIMIT_AS est pose).
pub fn octets_virtuels(regions: &Carte) -> u64 {
    let mut iter = regions.iter();
    let Some(premiere) = iter.next() else {
        return 0;
    };
    let mut total = 0u64;
    let mut start = premiere.debut;
    let mut end = premiere.fin;
    for region in iter {
        if region.debut <= end {
            end = end.max(region.fin);
        } else {
            total = total.saturating_add(end.saturating_sub(start));
            start = region.debut;
            end = region.fin;
        }
    }
    total.saturating_add(end.saturating_sub(start))
}

/// Trouve un trou d'au moins `longueur` a partir de `depart`.
pub fn trouve_trou(regions: &Carte, depart: u64, longueur: u64, limite: u64) -> Option<u64> {
    let mut candidat = align_up(depart)?;

    loop {
        let fin = candidat.checked_add(longueur)?;
        if fin > limite {
            return None;
        }

        match regions.fin_des_recouvrantes(candidat, fin) {
            None => return Some(candidat),
            Some(end) => {
                candidat = align_up(end.checked_add(PAGE_SIZE)?)?;
            }
        }
    }
}

/// VMA precedente et suivante pour les diagnostics de fault.
pub fn voisines(regions: &Carte, addr: u64) -> (Option<Vma>, Option<Vma>) {
    regions.voisines(addr)
}

/// Petit autotest sans materiel, execute par `meminfo` et la CI health.
pub fn self_test() -> bool {
    use crate::kernel::vmm::{PTE_NO_EXEC, PTE_PRESENT, PTE_USER, PTE_WRITE};

    let rw = PTE_PRESENT | PTE_USER | PTE_WRITE | PTE_NO_EXEC;
    let ro = PTE_PRESENT | PTE_USER | PTE_NO_EXEC;

    let mut regions = Carte::new();
    remplace(
        &mut regions,
        Vma {
            id: nouvelle_identite(),
            debut: 0x1000,
            fin: 0x9000,
            drapeaux: rw,
            backing: Backing::Zero,
        },
    );
    let original_id = trouve(&regions, 0x2000).unwrap().id;

    retire(&mut regions, 0x3000, 0x5000);
    if !couvre(&regions, 0x1000, 0x3000)
        || couvre(&regions, 0x3000, 0x5000)
        || !couvre(&regions, 0x5000, 0x9000)
    {
        return false;
    }
    if trouve(&regions, 0x2000).unwrap().id != original_id
        || trouve(&regions, 0x8000).unwrap().id != original_id
    {
        return false;
    }

    if !protege(&mut regions, 0x5000, 0x7000, ro) {
        return false;
    }
    if trouve(&regions, 0x6000).map(|r| r.drapeaux) != Some(ro) {
        return false;
    }
    if trouve(&regions, 0x6000).unwrap().id == original_id {
        return false;
    }
    if trouve(&regions, 0x8000).map(|r| r.drapeaux) != Some(rw) {
        return false;
    }
    let unchanged_id = trouve(&regions, 0x8000).unwrap().id;
    if !protege(&mut regions, 0x7000, 0x9000, rw)
        || trouve(&regions, 0x8000).unwrap().id != unchanged_id
    {
        return false;
    }

    remplace(
        &mut regions,
        Vma {
            id: nouvelle_identite(),
            debut: 0x3000,
            fin: 0x5000,
            drapeaux: rw,
            backing: Backing::Zero,
        },
    );
    if trouve(&regions, 0x4000).unwrap().id == original_id {
        return false;
    }
    if !couvre(&regions, 0x1000, 0x9000) {
        return false;
    }

    // A single mprotect spanning distinct VMAs renews each changed middle,
    // while the untouched outer fragments retain their logical identities.
    let left_id = trouve(&regions, 0x2000).unwrap().id;
    let replacement_id = trouve(&regions, 0x4000).unwrap().id;
    if !protege(&mut regions, 0x2000, 0x4000, ro)
        || trouve(&regions, 0x1000).unwrap().id != left_id
        || trouve(&regions, 0x2000).unwrap().id == left_id
        || trouve(&regions, 0x3000).unwrap().id == replacement_id
        || trouve(&regions, 0x4000).unwrap().id != replacement_id
    {
        return false;
    }

    trouve_trou(&regions, 0x1000, 0x1000, 0x20_0000)
        .map(|addr| addr >= 0xA000)
        .unwrap_or(false)
}
