//! Le processeur de securite (PSP) : lui seul verifie et charge un microcode
//! signe dans un moteur du GPU.
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- psp_v12_0.c, amdgpu_psp.c.

/// Le contenu utile d'un fichier de microcode amdgpu (en-tete commun).
pub fn microcode(f: &[u8]) -> Option<&[u8]> {
    let mot = |o: usize| f.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if mot(0)? != f.len() {
        return None;
    }
    let (taille, debut) = (mot(20)?, mot(24)?);
    f.get(debut..debut.checked_add(taille)?).filter(|c| !c.is_empty())
}

#[cfg(not(test))]
pub(super) use materiel::*;
#[cfg(not(test))]
mod materiel {
    use super::super::acces::{jusqua, pause, Gpu};
    use super::super::memoire::{MC, MMHUB, TMR, TMR_OCTETS, ZONE};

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
    /// Le microcode a verifier, 64 Kio.
    const FW: u64 = 0x1_0000;
    const FW_OCTETS: usize = 0x1_0000;

    #[derive(Default)]
    pub(in super::super) struct Psp {
        /// Anneau ouvert et memoire de confiance donnee.
        pub pret: bool,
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

    /// Fait verifier et charger `fichier` ; `genre` : `GFX_FW_TYPE_*`.
    pub(in super::super) fn charge(g: Gpu, e: &mut Psp, fichier: &[u8], genre: u32) -> Result<(), &'static str> {
        let code = super::microcode(fichier).filter(|c| c.len() <= FW_OCTETS).ok_or("microcode-abime")?;
        if !e.pret {
            anneau(g)?;
            e.pret = true;
            // Adresse vue de la puce, et adresse physique (decalage MMHUB).
            let (mc, phys) = (MC + TMR, ((g.lit(MMHUB + 0x817) as u64) << 24) + TMR);
            let etat = commande(g, e, 5, &[mc as u32, (mc >> 32) as u32, TMR_OCTETS, 2, phys as u32, (phys >> 32) as u32])?;
            crate::serial_println!("BOUCHAUD_PSP tmr etat={:#x} phys={:#x}", etat, phys);
        }
        for (i, m) in code.chunks(4).enumerate() {
            let mut b = [0u8; 4];
            b[..m.len()].copy_from_slice(m);
            g.pose(FW + 4 * i as u64, u32::from_le_bytes(b));
        }
        let a = MC + ZONE + FW;
        let etat = commande(g, e, 6, &[a as u32, (a >> 32) as u32, code.len() as u32, genre])?;
        crate::serial_println!("BOUCHAUD_PSP microcode genre={} etat={:#x} octets={}", genre, etat, code.len());
        if etat != 0 { Err("microcode-refuse") } else { Ok(()) }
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
}
