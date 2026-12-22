extern crate alloc;
#[path = "dcn_atom_exec.rs"]
pub mod exec;
// Tables de la ROM AMD embarquee dans ACPI VFCT. Lecture seule.
// Disposition publique AMD, atombios.h et atomfirmware.h (MIT).
fn mot(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}
fn entier(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn rom(v: &[u8], device: u16) -> Option<&[u8]> {
    if v.get(..4)? != b"VFCT"
        || entier(v, 4)? != v.len()
        || v.iter().fold(0u8, |s, b| s.wrapping_add(*b)) != 0
    {
        return None;
    }
    let mut i = entier(v, 52)?;
    if i < 76 {
        return None;
    }
    while i < v.len() {
        let n = entier(v, i + 24)?;
        let b = v.get(i + 28..i + 28 + n)?;
        if mot(v, i + 12)? == 0x1002
            && mot(v, i + 14)? == device as usize
            && b.starts_with(&[0x55, 0xaa])
        {
            return Some(b);
        }
        i += 28 + n;
    }
    None
}
fn table(b: &[u8], repertoire: usize, index: usize) -> Option<&[u8]> {
    let h = mot(b, 0x48)?;
    if b.get(h + 4..h + 8)? != b"ATOM" {
        return None;
    }
    let r = mot(b, h + repertoire)?;
    let taille = mot(b, r)?;
    if r == 0 || index >= taille.checked_sub(4)? / 2 {
        return None;
    }
    let d = mot(b, r + 4 + 2 * index)?;
    let n = mot(b, d)?;
    if d == 0 || n < 4 {
        return None;
    }
    b.get(d..d + n)
}
/// Copie de la ROM : la zone ACPI d'origine n'appartient pas au pilote.
#[cfg(not(test))]
static ROM: crate::kernel::sync::SpinLock<alloc::vec::Vec<u8>> =
    crate::kernel::sync::SpinLock::new(alloc::vec::Vec::new());

/// Prete la ROM a l'executeur. Le verrou ne couvre pas l'execution : les
/// commandes attendent le materiel.
#[cfg(not(test))]
pub fn avec_rom<T>(f: impl FnOnce(&[u8]) -> T) -> T {
    let copie = ROM.lock().clone();
    f(&copie)
}

#[cfg(not(test))]
pub fn lit_rom(start: usize, combien: usize, mut octet: impl FnMut(u8)) {
    let rom = ROM.lock();
    let fin = start.saturating_add(combien).min(rom.len());
    for &o in rom.get(start..fin).unwrap_or(&[]) {
        octet(o);
    }
}

#[cfg(not(test))]
pub fn releve(acpi: &crate::platform::pc::acpi_probe::Summary, gop: usize) {
    use crate::arch::x86_64::pci;
    let Some(g) = pci::find_display().filter(|g| g.vendor == 0x1002 && g.device == 0x1638) else {
        return;
    };
    if !acpi.root_checksum_ok || !acpi.rsdp_checksum_ok {
        return;
    }
    let Some(t) = acpi
        .tables
        .iter()
        .find(|t| t.signature == "VFCT" && t.checksum_ok && (76..=1048576).contains(&t.length))
    else {
        crate::serial_println!("BOUCHAUD_ATOM vfct=absente");
        return;
    };
    // La sonde ACPI vient de parcourir et de valider cette plage physique.
    let v = unsafe {
        core::slice::from_raw_parts(
            crate::kernel::memory::phys_to_virt(t.address),
            t.length as usize,
        )
    };
    let Some(b) = rom(v, g.device) else {
        crate::serial_println!("BOUCHAUD_ATOM rom=absente");
        return;
    };
    let copie = b.to_vec();
    *ROM.lock() = copie;
    crate::serial_println!(
        "BOUCHAUD_ATOM rom={} bar0={:x}:{:08x}",
        b.len(),
        pci::bar(&g, 1),
        pci::bar(&g, 0)
    );
    let compatibles = [(4, [1, 5]), (12, [1, 7]), (46, [2, 2]), (76, [1, 6])]
        .iter()
        .all(|(id, version)| {
            table(b, 30, *id).is_some_and(|t| t.len() >= 7 && &t[2..4] == version)
        });
    TABLES.store(compatibles, core::sync::atomic::Ordering::Release);
    for (index, nom) in [(4, "dig"), (12, "pixel"), (46, "dce"), (76, "phy")] {
        if let Some(cmd) = table(b, 30, index).filter(|c| c.len() >= 6) {
            crate::serial_println!(
                "BOUCHAUD_ATOM commande={} version={}.{} octets={} espace={} param={}",
                nom,
                cmd[2],
                cmd[3],
                cmd.len(),
                cmd[4],
                cmd[5] & 127
            );
        }
    }
    if let Some(mem) = table(b, 32, 11).filter(|m| m.len() >= 12) {
        // Sur la table 2.1, une reservation nulle place la limite en haut
        // de la VRAM. Garder les 64 derniers Mio pour la plateforme.
        if mem[2..4] == [2, 1] && mot(mem, 10) == Some(0) {
            let limite = if mot(mem, 8) == Some(0) {
                (3072 - 64) * 1024
            } else {
                entier(mem, 4).unwrap().min((3072 - 64) * 1024)
            };
            if !crate::drivers::gfx::prepare_echange() {
                crate::serial_println!("BOUCHAUD_DCN_ECHANGE pret=0");
            }
            if crate::drivers::dcn_curseur::prepare(limite as u32, gop as u64).is_none() {
                crate::serial_println!("BOUCHAUD_DCN_CURSEUR pret=0 repli=cpu");
            }
        }
        crate::serial_println!(
            "BOUCHAUD_ATOM vram={}.{} debut_kio={} reserve_kio={} pilote_kio={}",
            mem[2],
            mem[3],
            entier(mem, 4).unwrap(),
            mot(mem, 8).unwrap(),
            mot(mem, 10).unwrap()
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tables_bornees() {
        let mut v = [0u8; 360];
        v[..4].copy_from_slice(b"VFCT");
        v[4..8].copy_from_slice(&360u32.to_le_bytes());
        v[52] = 76;
        v[88..92].copy_from_slice(&[2, 16, 56, 22]);
        v[100..104].copy_from_slice(&256u32.to_le_bytes());
        let b = &mut v[104..];
        b[..2].copy_from_slice(&[85, 170]);
        b[0x48] = 80;
        b[84..88].copy_from_slice(b"ATOM");
        b[110] = 128;
        b[128] = 30;
        b[156] = 200;
        b[200] = 6;
        v[9] = v.iter().fold(0u8, |s, x| s.wrapping_sub(*x));
        let b = rom(&v, 0x1638).unwrap();
        assert_eq!(table(b, 30, 12).unwrap().len(), 6);
        assert!(table(b, 30, 13).is_none());
        for i in 0..v.len() {
            assert!(rom(&v[..i], 0x1638).is_none());
        }
        for i in 0..206 {
            assert!(table(&b[..i], 30, 12).is_none());
        }
        v[120] ^= 1;
        assert!(rom(&v, 0x1638).is_none());
    }
}

#[cfg(not(test))]
static TABLES: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

// La présence des tables n'atteste ni l'horloge ni le câblage.
#[cfg(not(test))]
pub fn tables_connues() -> bool {
    TABLES.load(core::sync::atomic::Ordering::Acquire)
}

/// Registres (index absolus) qu'une commande ATOM d'affichage peut toucher.
/// Tout le reste -- memoire, GFX, SMU -- arrete l'execution.
pub fn registre_affichage(r: u32) -> bool {
    matches!(r, 0x34c0..=0xffff | 0x00c0..=0x01ff)
}
