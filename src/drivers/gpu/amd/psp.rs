//! Le processeur de securite (PSP) : lui seul verifie et charge un microcode
//! signe dans un moteur du GPU.
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- psp_v12_0.c, amdgpu_psp.c.

/// Le contenu utile d'un fichier de microcode amdgpu (en-tete commun).
pub fn microcode(f: &[u8]) -> Option<&[u8]> {
    if mot(f, 0)? != f.len() {
        return None;
    }
    let (taille, debut) = (mot(f, 20)?, mot(f, 24)?);
    f.get(debut..debut.checked_add(taille)?).filter(|c| !c.is_empty())
}

/// Ce qu'un fichier de microcode contient a charger, dans l'ordre :
/// `(GFX_FW_TYPE_*, octets)`, et combien. `psp_gfx_if.h`, `amdgpu_ucode.c`.
pub type Parties<'a> = ([(u32, &'a [u8]); 4], usize);
/// Un processeur de commandes simple ou le moteur de copie : tout le fichier.
pub fn entier(f: &[u8], genre: u32) -> Option<Parties<'_>> {
    Some(([(genre, microcode(f)?), (0, &[]), (0, &[]), (0, &[])], 1))
}
/// La table de sauts d'un processeur de commandes, seule.
pub fn sauts(f: &[u8]) -> Option<&[u8]> {
    let (saut, taille) = (mot(f, 36)?.checked_mul(4)?, mot(f, 40)?.checked_mul(4)?);
    microcode(f)?.get(saut..saut.checked_add(taille)?).filter(|t| !t.is_empty())
}
/// Le processeur de calcul (MEC) : le programme, puis sa table de sauts, a part.
pub fn calcul(f: &[u8]) -> Option<Parties<'_>> {
    let code = microcode(f)?;
    let table = sauts(f)?;
    let programme = code.get(..code.len() - table.len()).filter(|p| !p.is_empty())?;
    Some(([(4, programme), (5, table), (0, &[]), (0, &[])], 2))
}
/// Le gestionnaire d'energie du moteur graphique (RLC, en-tete 2.1) : trois
/// listes de sauvegarde, puis le programme.
pub fn energie(f: &[u8]) -> Option<Parties<'_>> {
    if f.get(8..12)? != [2, 0, 1, 0] {
        return None;
    }
    let liste = |o: usize| {
        let (taille, debut) = (mot(f, o)?, mot(f, o + 4)?);
        f.get(debut..debut.checked_add(taille)?).filter(|l| !l.is_empty())
    };
    Some(([(22, liste(116)?), (20, liste(132)?), (21, liste(148)?), (8, microcode(f)?)], 4))
}
fn mot(f: &[u8], o: usize) -> Option<usize> {
    f.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}
/// Version annoncee par l'en-tete.
pub fn version(f: &[u8]) -> Option<usize> { mot(f, 16) }

#[cfg(not(test))]
pub(super) use materiel::*;
#[cfg(not(test))]
mod materiel {
    use super::*;
    use super::super::acces::{jusqua, pause, Gpu};
    use super::super::memoire::{MC, MMHUB, TMR, TMR_OCTETS, ZONE};
    use crate::kernel::sync::SleepMutex;

    // Index absolus : base du bloc (renoir_ip_offset.h) + registre.
    const MP0: usize = 0x16000;
    pub(in super::super) const PSP_COMMANDE: usize = MP0 + 0x80;
    pub(in super::super) const PSP_ECRITURE: usize = MP0 + 0x83;
    const PSP_BAS: usize = MP0 + 0x85;
    const PSP_VIVANT: usize = MP0 + 0x91;

    // Dans la zone du pilote.
    const PSP_ANNEAU: u64 = 0;
    const PSP_TAMPON: u64 = 0x1000;
    const PSP_BORNE: u64 = 0x2000;
    /// Le microcode a verifier : le dernier Mio de la zone, aligne comme le
    /// PSP le demande.
    const FW: u64 = 31 << 20;
    const FW_OCTETS: usize = 1 << 20;

    static ETAT: SleepMutex<Psp> = SleepMutex::new(Psp { pret: false, borne: 0 });
    struct Psp {
        /// Anneau ouvert et memoire de confiance donnee.
        pret: bool,
        borne: u32,
    }

    fn anneau(g: Gpu) -> Result<(), &'static str> {
        if g.lit(PSP_VIVANT) == 0 {
            return Err("psp-absent");
        }
        if g.lit(PSP_COMMANDE) & 0x8000_ffff != 0x8000_0000 {
            return Err("psp-pas-pret");
        }
        for o in (0..0x3000).step_by(4) {
            g.pose(o, 0);
        }
        let a = MC + ZONE + PSP_ANNEAU;
        g.ecrit(PSP_BAS, a as u32);
        g.ecrit(PSP_BAS + 1, (a >> 32) as u32);
        g.ecrit(PSP_BAS + 2, 0x1000);
        // Type 2 : anneau du pilote (PSP_RING_TYPE__KM).
        g.ecrit(PSP_COMMANDE, 2 << 16);
        pause(20);
        if !jusqua(500, || g.lit(PSP_COMMANDE) & 0x8000_0000 != 0) {
            return Err("psp-muet");
        }
        if g.lit(PSP_COMMANDE) & 0xffff != 0 {
            return Err("psp-anneau-refuse");
        }
        Ok(())
    }

    /// Une commande `psp_gfx_cmd_resp` ; rend son mot d'etat.
    fn commande(g: Gpu, e: &mut Psp, id: u32, corps: &[u32]) -> Result<u32, &'static str> {
        for o in (0..1024).step_by(4) {
            g.pose(PSP_TAMPON + o, 0);
        }
        g.pose(PSP_TAMPON + 8, id);
        for (i, &v) in corps.iter().enumerate() {
            g.pose(PSP_TAMPON + 28 + 4 * i as u64, v);
        }
        e.borne += 1;
        let position = g.lit(PSP_ECRITURE);
        // Trames de 64 octets, position en mots dans un anneau de 4 Kio.
        let trame = PSP_ANNEAU + (position % 1024) as u64 * 4;
        let (t, b) = (MC + ZONE + PSP_TAMPON, MC + ZONE + PSP_BORNE);
        let mots = [t as u32, (t >> 32) as u32, 0, b as u32, (b >> 32) as u32, e.borne];
        for i in 0..16 {
            g.pose(trame + 4 * i as u64, mots.get(i).copied().unwrap_or(0));
        }
        // Relire attend que tout soit en memoire avant de prevenir le PSP.
        g.relit(trame + 20);
        g.vidange();
        g.ecrit(PSP_ECRITURE, (position + 16) % 1024);
        if !jusqua(2000, || { g.relecture(); g.relit(PSP_BORNE) == e.borne }) {
            return Err("psp-commande-muette");
        }
        Ok(g.relit(PSP_TAMPON + 864))
    }

    pub(in super::super) fn pret() -> bool { ETAT.lock().pret }

    /// Fait verifier et charger chaque partie d'un fichier decoupe.
    pub(in super::super) fn charge(g: Gpu, parties: Option<Parties>) -> Result<(), &'static str> {
        let (parties, n) = parties.ok_or("microcode-abime")?;
        let mut garde = ETAT.lock();
        let e = &mut *garde;
        if !e.pret {
            anneau(g)?;
            e.pret = true;
            // Adresse vue de la puce, et adresse physique (decalage MMHUB).
            let (mc, phys) = (MC + TMR, ((g.lit(MMHUB + 0x817) as u64) << 24) + TMR);
            let etat = commande(g, e, 5, &[mc as u32, (mc >> 32) as u32, TMR_OCTETS, 2, phys as u32, (phys >> 32) as u32])?;
            crate::serial_println!("BOUCHAUD_PSP tmr etat={:#x} phys={:#x}", etat, phys);
        }
        for (genre, code) in parties.into_iter().take(n) {
            if code.len() > FW_OCTETS {
                return Err("microcode-abime");
            }
            for (i, m) in code.chunks(4).enumerate() {
                let mut b = [0u8; 4];
                b[..m.len()].copy_from_slice(m);
                g.pose(FW + 4 * i as u64, u32::from_le_bytes(b));
            }
            let a = MC + ZONE + FW;
            let etat = commande(g, e, 6, &[a as u32, (a >> 32) as u32, code.len() as u32, genre])?;
            crate::serial_println!("BOUCHAUD_PSP microcode genre={} etat={:#x} octets={}", genre, etat, code.len());
            if etat != 0 {
                return Err("microcode-refuse");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microcode_sain_et_fichiers_abimes() {
        // Un faux fichier au format amdgpu : en-tete, puis 8 octets utiles.
        let mut f = std::vec![0u8; 264];
        f[..4].copy_from_slice(&264u32.to_le_bytes());
        f[20..24].copy_from_slice(&8u32.to_le_bytes());
        f[24..28].copy_from_slice(&256u32.to_le_bytes());
        f[256] = 7;
        assert_eq!(microcode(&f).unwrap(), [7, 0, 0, 0, 0, 0, 0, 0]);
        assert!(microcode(&f[..f.len() - 1]).is_none());
        let mut g = f.clone();
        g[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(microcode(&g).is_none());
        assert!(microcode(&[]).is_none());
    }

    /// Fichier factice : en-tete de 256 octets, puis `utile` octets numerotes.
    fn fichier(utile: usize, mots: &[(usize, u32)]) -> std::vec::Vec<u8> {
        let mut f = std::vec![0u8; 256];
        f.extend((0..utile).map(|i| i as u8));
        let total = f.len() as u32;
        for &(o, v) in [(0, total), (20, utile as u32), (24, 256)].iter().chain(mots) {
            f[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        f
    }

    #[test]
    fn calcul_separe_sa_table_de_sauts() {
        let (p, n) = calcul(&fichier(64, &[(36, 12), (40, 4)])).map(|(p, n)| (p.map(|x| (x.0, x.1.to_vec())), n)).unwrap();
        assert_eq!((n, p[0].0, p[0].1.len(), p[1].0), (2, 4, 48, 5));
        assert_eq!(p[1].1, (48..64).collect::<std::vec::Vec<u8>>());
        for mauvais in [[(36, 13), (40, 4)], [(36, 0), (40, 0)], [(36, u32::MAX), (40, 1)], [(36, 0), (40, 16)]] {
            assert!(calcul(&fichier(64, &mauvais)).is_none());
        }
    }

    #[test]
    fn energie_charge_ses_listes_d_abord() {
        let listes = [(8, 0x1_0002), (116, 4), (120, 260), (132, 8), (136, 264), (148, 12), (152, 272)];
        let f = fichier(64, &listes);
        let (p, n) = energie(&f).unwrap();
        assert_eq!((n, p.map(|x| (x.0, x.1.len()))), (4, [(22, 4), (20, 8), (21, 12), (8, 64)]));
        assert_eq!(p[1].1[0], 8);
        assert!(energie(&fichier(64, &[(8, 2)])).is_none());
        assert!(energie(&fichier(64, &[(8, 0x1_0002), (116, 4), (120, 1 << 20)])).is_none());
    }
}
