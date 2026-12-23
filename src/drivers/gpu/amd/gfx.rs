//! Le moteur graphique du GPU AMD (GFX 9.3). BOUCHAUD_AMD_GFX_V1.
//!
//! Etape 0 de `PILOTE_AMD_3D.md` : relever l'etat ou le micrologiciel le
//! laisse, en lecture seule. Uniquement sur ordre du labo, sous chien de garde :
//! lire un moteur endormi peut bloquer la machine.
//!
//! Sources : Linux v6.12, amdgpu (MIT) -- `gc_9_1_offset.h`,
//! `renoir_ip_offset.h`, `nbio_7_0_offset.h`, `psp_v12_0.c`.

const GC_SEG0: u32 = 0x0000_2000;
/// `PPSMC_MSG_DisableGfxOff`, smu_v12_0_ppsmc.h.
#[cfg(not(test))]
const SMU_GFXOFF_SUSPENDU: u32 = 8;
/// `PPSMC_MSG_GfxDeviceDriverReset`, mode 2 : le bloc graphique seul, comme
/// `soc15_asic_reset` le choisit pour cette puce. La memoire est conservee.
#[cfg(not(test))]
const SMU_REMISE_A_ZERO: (u32, u32) = (0x1e, 2);
/// `PPSMC_MSG_SetGfxCGPG` : le SMU gere les coupures du bloc avec le RLC.
#[cfg(not(test))]
const SMU_ENERGIE_GFX: u32 = 0x2f;
/// `(nom, index absolu du registre, stable)` ; `stable` : doit etre identique
/// d'un demarrage a l'autre. Sources MIT d'AMD dans Linux v6.12 :
/// `gc_9_1_offset.h`, `renoir_ip_offset.h`, `nbio_7_0_offset.h`, `psp_v12_0.c`.
pub const GC_SEG1: u32 = 0x0000_A000;
pub const GFX: [(&str, u32, bool); 31] = [
    // Bloc allume, au repos ?
    ("grbm", GC_SEG0 + 0x0004, false),
    ("grbm2", GC_SEG0 + 0x0002, false),
    ("cp_stat", GC_SEG0 + 0x01a0, false),
    // Processeurs de commandes : arretes, sans microcode ?
    ("cp_me", GC_SEG0 + 0x01b6, true),
    ("cp_mec", GC_SEG0 + 0x008d, true),
    ("rlc", GC_SEG1 + 0x4c00, true),
    ("rlc_stat", GC_SEG1 + 0x4c04, false),
    ("rlc_gpm", GC_SEG1 + 0x4c40, false),
    ("rlc_pg", GC_SEG1 + 0x4c43, true),
    ("rlc_horloges", GC_SEG1 + 0x4c49, true),
    ("rlc_files", GC_SEG1 + 0x4caa, true),
    // Geometrie de la puce.
    ("adresses", GC_SEG0 + 0x063e, true),
    ("unites_fusibles", GC_SEG0 + 0x026f, true),
    ("unites_pilote", GC_SEG0 + 0x0270, true),
    ("rendu_fusibles", GC_SEG0 + 0x063d, true),
    ("rendu_pilote", GC_SEG0 + 0x06df, true),
    // Traduction d'adresses propre au moteur graphique (GFXHUB).
    ("hub_vram_bas", GC_SEG0 + 0x0980, true),
    ("hub_vram_haut", GC_SEG0 + 0x0981, true),
    ("hub_vram_decalage", GC_SEG0 + 0x096b, true),
    ("hub_ouverture_bas", GC_SEG0 + 0x0985, true),
    ("hub_ouverture_haut", GC_SEG0 + 0x0986, true),
    ("hub_tlb", GC_SEG0 + 0x0987, true),
    ("hub_cache", GC_SEG0 + 0x0840, true),
    ("hub_contexte0", GC_SEG0 + 0x0880, true),
    ("hub_table0", GC_SEG0 + 0x08eb, true),
    ("hub_faute", GC_SEG0 + 0x084b, true),
    ("hub_faute_bas", GC_SEG0 + 0x084c, true),
    // Memoire reservee (Mio) et processeur de securite.
    ("memoire_mio", 0x0d20 + 0x00c3, true),
    // Signe de vie : une valeur qui change a chaque demarrage.
    ("psp_vivant", 0x1_6000 + 0x91, false),
    ("psp_version", 0x1_6000 + 0x7a, true),
    ("smu_reponse", 0x1_629a, false),
];

/// Unites de calcul utilisables : les 8 du seul groupe de la puce, moins celles
/// que les fusibles ou le micrologiciel ont fermees (bits 16 a 23).
pub const fn unites_actives(fusibles: u32, pilote: u32) -> u32 {
    8 - ((fusibles | pilote) >> 16 & 0xff).count_ones()
}

/// Un bloc hors tension ou hors d'atteinte rend tous les bits a un.
pub const fn eteint(grbm: u32) -> bool {
    grbm == u32::MAX
}

#[cfg(not(test))]
pub use materiel::{essaie, releve_json};
#[cfg(not(test))]
mod materiel {
    use super::*;
    use crate::drivers::dcn_audio::Registres;
    use super::super::acces::{jusqua, ouvre, smu, suite, Gpu};
    use super::super::{releve, bureau, calcul, triangle};
    use super::super::memoire::{decode_faute, HUB_GFX};
    use super::super::psp;
    use crate::kernel::sync::SpinLock;
    use crate::platform::pc::chien_fch;
    use core::fmt::Write;

    static ETAPE: SpinLock<&str> = SpinLock::new("jamais-essayee");

    /// Microcodes, dans l'ordre de Linux : `(fichier, decoupage)`.
    type Decoupage = fn(&[u8]) -> Option<psp::Parties<'_>>;
    const MICROCODES: [(&str, Decoupage); 5] = [
        ("ce", |f| psp::entier(f, 3)),
        ("pfp", |f| psp::entier(f, 2)),
        ("me", |f| psp::entier(f, 1)),
        ("mec", psp::calcul),
        ("rlc", psp::energie),
    ];

    /// Sur ordre du labo seulement. 1 : le traducteur d'adresses du moteur
    /// graphique, VMID 0, toutes pages fermees. 2 : puis les microcodes,
    /// verifies par le PSP. 3 : puis une file de calcul et sa premiere commande.
    /// 4 : 100 000 soumissions relues. 5 : une page fermee, faute attendue.
    /// 6 : tout arreter. 7 : 20 blocages volontaires, chacun releve.
    /// 8 : remise a zero du bloc graphique entier par le SMU. 9 : un programme
    /// dessine hors ecran, compare point par point au processeur. 10 : le fond
    /// vivant du bureau, de meme. 11 : le GPU le peint a l'ecran ; 12 : le
    /// processeur le reprend. 13 : l'anneau graphique et ses premiers triangles.
    pub fn essaie(etape: u8) -> bool {
        if !chien_fch::arme(60) {
            *ETAPE.lock() = "sans-chien-de-garde";
            return false;
        }
        let issue = joue(etape);
        chien_fch::desarme();
        *ETAPE.lock() = match issue { Ok(v) | Err(v) => v };
        crate::serial_println!("BOUCHAUD_AMD_GFX etape={} verdict={}", etape, *ETAPE.lock());
        issue.is_ok()
    }
    fn joue(etape: u8) -> Result<&'static str, &'static str> {
        if etape == 12 {
            return Ok(bureau::cesse());
        }
        // La file sert le bureau : aucun essai ne la touche. Le 7 la bloque
        // expres, une fois, pour voir le bureau se reprendre.
        if bureau::en_service() && etape == 7 {
            bureau::bloque()?;
            let vu = jusqua(200, || !bureau::en_service());
            let issue = releve(ouvre()?);
            return if vu { issue.map(|()| "bureau-repris") } else { Err("blocage-non-vu") };
        }
        if bureau::en_service() && etape != 11 {
            return Err("file-au-bureau");
        }
        if etape == 6 {
            calcul::arrete(ouvre()?);
            return Ok("arrete");
        }
        if etape == 8 {
            return remet_a_zero(ouvre()?).map(|()| "bloc-remis-a-zero");
        }
        // Du premier reglage a l'anneau muet : la suite que `suite` compare a Linux.
        if etape <= 3 { suite::ouvre(); }
        if etape <= 3 {
            ouvre_hub()?;
        }
        if etape == 1 {
            return Ok("hub-ouvert");
        }
        if etape <= 3 {
            charge_microcodes()?;
        }
        if etape == 2 {
            return Ok("microcodes-charges");
        }
        let g = ouvre()?;
        if etape == 3 {
            let issue = calcul::demarre(g).and_then(|()| calcul::prouve(g));
            if issue.is_err() {
                calcul::arrete(g);
            }
            crate::serial_println!("BOUCHAUD_AMD_CALCUL premiere_commande={:?}", issue);
            return issue.map(|_| "commande-executee");
        }
        if etape != 13 && *ETAPE.lock() == "jamais-essayee" {
            return Err("etape-3-d-abord");
        }
        if etape == 4 {
            let r = calcul::soumissions(g, 100_000)?;
            calcul::etat(g, "sain");
            crate::serial_println!("BOUCHAUD_AMD_CALCUL soumissions={} moyenne_ns={} pire_ns={}", r.0, r.1, r.2);
            return Ok("soumissions-justes");
        }
        if etape == 9 {
            let (points, ecran) = calcul::dessine(g)?;
            crate::serial_println!("BOUCHAUD_AMD_DESSIN points={} faux=0 ecran_1080p_ns={}", points, ecran);
            let (points, ecran) = calcul::floute(g)?;
            crate::serial_println!("BOUCHAUD_AMD_FLOU points={} faux=0 ecran_1080p_ns={}", points, ecran);
            return Ok("dessin-juste");
        }
        if etape == 11 {
            return bureau::commence(g);
        }
        if etape == 10 {
            let (points, ecran) = calcul::fond(g)?;
            crate::serial_println!("BOUCHAUD_AMD_FOND points={} faux=0 ecran_1080p_ns={}", points, ecran);
            return Ok("fond-juste");
        }
        if etape == 13 {
            let issue = anneau(g);
            triangle::arrete(g);
            smu(g, SMU_ENERGIE_GFX, 0)?;
            rallume(g)?;
            let (triangles, points, ns) = issue?;
            crate::serial_println!("BOUCHAUD_AMD_TRIANGLE triangles={} points={} faux=0 premier_ns={}", triangles, points, ns);
            return Ok("triangles-justes");
        }
        if etape == 7 {
            let (remises, pire) = calcul::bloque(g, 20, releve)?;
            crate::serial_println!("BOUCHAUD_AMD_CALCUL blocages=20 files_forcees={} releve_pire_ns={}", remises, pire);
            return Ok("blocages-releves");
        }
        let (statut, adresse) = match calcul::provoque_faute(g) {
            Ok(f) => f,
            // La file ne survit pas a une faute du VMID 0 : elle doit etre relevee.
            Err("borne-muette") => {
                let f = HUB_GFX.faute(g).ok_or("faute-non-signalee")?;
                releve(g)?;
                f
            }
            Err(e) => return Err(e),
        };
        crate::serial_println!("BOUCHAUD_AMD_CALCUL faute={:?} adresse={:#x}", decode_faute(statut), adresse);
        Ok("faute-nommee")
    }
    /// Bloc graphique entier, par le SMU. Rien n'y survit : traducteur et
    /// microcodes sont a refaire. L'affichage et la copie n'en dependent pas.
    fn remet_a_zero(g: Gpu) -> Result<(), &'static str> {
        calcul::etat(g, "avant-remise");
        calcul::arrete(g);
        smu(g, SMU_REMISE_A_ZERO.0, SMU_REMISE_A_ZERO.1)?;
        let revenu = jusqua(500, || !eteint(g.lit(GC_SEG0 as usize + 4)));
        smu(g, SMU_GFXOFF_SUSPENDU, 0)?;
        calcul::etat(g, "apres-remise");
        if revenu { Ok(()) } else { Err("bloc-perdu") }
    }
    /// Ce que Linux fait sur cette puce avant de lancer l'anneau, geste par geste.
    #[derive(Clone, Copy, Debug)]
    struct Depart {
        /// Le bloc repart de zero (il est neuf au demarrage de la machine).
        remise: bool,
        /// `DisableGfxOff`, que Linux n'envoie jamais ici.
        gfxoff_suspendu: bool,
        energie: bool,
        prepare: bool,
        sonnette: bool,
        /// Les deux groupes de calcul tournent.
        deux_groupes: bool,
        /// La file du noyau est la ou Linux met la sienne.
        file_linux: bool,
    }
    const LINUX: Depart = Depart {
        remise: true, gfxoff_suspendu: false, energie: true, prepare: true, sonnette: true, deux_groupes: true, file_linux: true,
    };
    impl Depart {
        fn groupes(self) -> u32 { if self.deux_groupes { 0 } else { 1 << 28 } }
        fn joue(self, g: Gpu) -> Result<(), &'static str> {
            triangle::arrete(g);
            calcul::arrete(g);
            if self.remise {
                smu(g, SMU_REMISE_A_ZERO.0, SMU_REMISE_A_ZERO.1)?;
                if !jusqua(500, || !eteint(g.lit(GC_SEG0 as usize + 4))) {
                    return Err("bloc-perdu");
                }
            }
            if self.gfxoff_suspendu { smu(g, SMU_GFXOFF_SUSPENDU, 0)?; }
            regle_hub(g)?;
            charge_microcodes()?;
            if self.energie { smu(g, SMU_ENERGIE_GFX, 1)?; }
            if self.prepare { triangle::prepare(g); }
            calcul::demarre_en(g, if self.file_linux { calcul::FILE_LINUX } else { 1 << 2 }, self.groupes())
        }
        fn essaie(self, g: Gpu) -> Result<(), &'static str> {
            let issue = self.joue(g).and_then(|()| triangle::demarre(g, self.sonnette, self.groupes()));
            crate::serial_println!("BOUCHAUD_AMD_ANNEAU issue={:?} {:?}", issue, self);
            issue
        }
    }

    fn anneau(g: Gpu) -> Result<(u32, u32, u64), &'static str> {
        // Le bloc est neuf si aucune etape n'a ete jouee : le seul instant ou
        // l'essayer sans remise a zero, comme le micrologiciel l'a laisse.
        let neuf = *ETAPE.lock() == "jamais-essayee";
        let mut bon = None;
        for d in [
            Depart { remise: false, ..LINUX }, LINUX, Depart { file_linux: false, ..LINUX },
        ] {
            if !d.remise && !neuf { continue; }
            suite::ouvre();
            let issue = d.essaie(g);
            suite::annonce();
            releve::annonce(g);
            if issue.is_ok() { bon = Some(d); break; }
        }
        let bon = bon.ok_or("anneau-non-lu")?;
        // L'anneau tourne : retirer un geste a la fois nomme ceux qui comptent.
        for d in [
            Depart { remise: true, ..bon }, Depart { gfxoff_suspendu: true, ..bon }, Depart { energie: false, ..bon },
            Depart { prepare: false, ..bon }, Depart { sonnette: false, ..bon }, Depart { deux_groupes: false, file_linux: false, ..bon },
        ] {
            let _ = Depart { remise: true, ..d }.essaie(g);
        }
        let d = Depart { remise: true, ..bon };
        d.joue(g)?;
        triangle::essaie(g, d.groupes())
    }

    /// Releve une file bloquee : la file seule, puis le bloc entier.
    fn releve(g: Gpu) -> Result<(), &'static str> {
        let Err(cause) = calcul::demarre(g).and_then(|()| calcul::prouve(g)) else { return Ok(()) };
        crate::serial_println!("BOUCHAUD_AMD_GFX releve=bloc-entier cause={}", cause);
        rallume(g)
    }
    /// Remet le bloc a zero et refait tout ce qu'il a perdu.
    fn rallume(g: Gpu) -> Result<(), &'static str> {
        remet_a_zero(g)?;
        ouvre_hub()?;
        charge_microcodes()?;
        calcul::demarre(g).and_then(|()| calcul::prouve(g)).map(|_| ())
    }
    fn ouvre_hub() -> Result<(), &'static str> {
        let g = ouvre()?;
        // Le moteur ne doit pas s'eteindre pendant qu'on le regle.
        smu(g, SMU_GFXOFF_SUSPENDU, 0)?;
        regle_hub(g)
    }
    fn regle_hub(g: Gpu) -> Result<(), &'static str> {
        if eteint(g.lit(GC_SEG0 as usize + 4)) {
            return Err("bloc-eteint");
        }
        HUB_GFX.vide(g);
        HUB_GFX.ouvre_vram(g);
        HUB_GFX.ouvre_table(g)?;
        HUB_GFX.efface_faute(g);
        Ok(())
    }

    fn charge_microcodes() -> Result<(), &'static str> {
        let g = ouvre()?;
        // CP_ME_CNTL et CP_MEC_CNTL : jamais de microcode sous un processeur en
        // marche. Bits d'arret : CE, PFP, ME ; ME1, ME2.
        g.maj(GC_SEG0 as usize + 0x1b6, 0x1500_0000, 0x1500_0000);
        g.maj(GC_SEG0 as usize + 0x8d, 5 << 28, 5 << 28);
        let mut sauts = 0;
        for (nom, decoupe) in MICROCODES {
            let chemin = alloc::format!("/lib/firmware/amdgpu/green_sardine_{}.bin", nom);
            let fichier = crate::drivers::iwx::pilote::lit_firmware(&chemin).ok_or("microcode-absent")?;
            psp::charge(g, decoupe(&fichier))?;
            // Dans l'ordre de `amdgpu_gfx_rlc_setup_cp_table` : CE, PFP, ME, MEC.
            for m in if nom == "rlc" { None } else { psp::sauts(&fichier) }.unwrap_or(&[]).chunks_exact(4) {
                if sauts == triangle::SAUTS_OCTETS { return Err("sauts-trop-longs"); }
                g.pose(triangle::SAUTS + sauts, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
                sauts += 4;
            }
            crate::serial_println!("BOUCHAUD_AMD_GFX microcode={} version={}", nom, psp::version(&fichier).unwrap_or(0));
        }
        Ok(())
    }

    /// `,"verdict":...,"stables":{nom:valeur},"variables":{...}`.
    pub fn releve_json(t: &mut impl Write) {
        // Renoir et Cezanne seulement, sur tout le BAR 5.
        let Some(r) = Registres::ouvre() else {
            let _ = write!(t, ",\"verdict\":\"puce-inconnue\"");
            return;
        };
        if !chien_fch::arme(60) {
            let _ = write!(t, ",\"verdict\":\"sans-chien-de-garde\"");
            return;
        }
        let mut lu = [0u32; GFX.len()];
        for (k, g) in GFX.iter().enumerate() {
            lu[k] = r.lis(0, g.1 as usize);
            if eteint(lu[0]) { break; }
        }
        chien_fch::desarme();
        if eteint(lu[0]) {
            let _ = write!(t, ",\"verdict\":\"bloc-eteint\"");
            return;
        }
        let _ = write!(t, ",\"etape\":\"{}\"", *ETAPE.lock());
        bureau::releve_json(t);
        if let Some((statut, adresse)) = ouvre().ok().and_then(|g| HUB_GFX.faute(g)) {
            let f = decode_faute(statut);
            let _ = write!(t, ",\"faute\":{{\"cause\":\"{}\",\"ecriture\":{},\"vmid\":{},\"client\":{},\"adresse\":\"{:#x}\"}}",
                f.cause, f.ecriture, f.vmid, f.client, adresse);
        }
        let de = |nom: &str| GFX.iter().position(|g| g.0 == nom).map_or(0, |i| lu[i]);
        let _ = write!(t, ",\"verdict\":\"lu\",\"unites\":{}", unites_actives(de("unites_fusibles"), de("unites_pilote")));
        for (titre, stable) in [("stables", true), ("variables", false)] {
            let _ = write!(t, ",\"{}\":{{", titre);
            let mut virgule = "";
            for ((nom, _, s), v) in GFX.iter().zip(lu) {
                if *s == stable {
                    let _ = write!(t, "{}\"{}\":\"{:#x}\"", virgule, nom, v);
                    virgule = ",";
                }
            }
            let _ = write!(t, "}}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moteur_graphique() {
        // Ryzen 7 5800H : 8 unites, aucune fermee ; bits hors des 8 ignores.
        assert_eq!(unites_actives(0, 0), 8);
        assert_eq!(unites_actives(0xff00_0000, 0), 8);
        assert_eq!(unites_actives(0x0003_0000, 0x0006_0000), 5);
        assert!(eteint(u32::MAX) && !eteint(0x3028));
        // Dans l'ouverture projetee (BAR 5, 512 Kio), noms et registres uniques.
        for (n, a) in GFX.iter().enumerate() {
            assert!(a.1 * 4 < 0x80000, "{}", a.0);
            assert!(GFX[..n].iter().all(|b| b.0 != a.0 && b.1 != a.1), "{}", a.0);
        }
    }
}
