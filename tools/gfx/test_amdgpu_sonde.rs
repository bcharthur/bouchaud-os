//! BOUCHAUD_AMDGPU_SONDE_SCANOUT_V1 : decalages DCN 2.1 et choix du pipe.
//! rustc --edition 2021 --test tools/gfx/test_amdgpu_sonde.rs -o /tmp/t && /tmp/t
#[path = "../../src/drivers/display/amdgpu_sonde.rs"]
mod amdgpu_sonde;
use amdgpu_sonde::*;

#[test]
fn decalages_conformes_aux_entetes_linux() {
    // (0x34C0 + 0x060a) * 4 : HUBPREQ0_DCSURF_PRIMARY_SURFACE_ADDRESS.
    assert_eq!(octet_pipe(HUBPREQ0_PRIMARY_SURFACE_ADDRESS, 0), 0xeb28);
    // mmHUBP1_DCSURF_PRI_VIEWPORT_DIMENSION = 0x06c6, mmHUBPREQ1_... = 0x06e6.
    assert_eq!(octet_pipe(HUBP0_PRI_VIEWPORT_DIMENSION, 1), (0x34c0 + 0x06c6) * 4);
    assert_eq!(octet_pipe(HUBPREQ0_PRIMARY_SURFACE_ADDRESS, 1), (0x34c0 + 0x06e6) * 4);
    assert_eq!(octet(GC_SEG0, GRBM_STATUS), 0x8010);
    // Tout registre lu tient dans l'ouverture projetee.
    let dernier = octet_pipe(HUBPREQ0_PRIMARY_SURFACE_ADDRESS_HIGH, PIPES_DCN21 - 1) + 4;
    assert!(dernier as u64 <= OUVERTURE_OCTETS);
}

#[test]
fn viewport_decode() {
    assert_eq!(viewport((1080 << 16) | 1920), (1920, 1080));
    assert_eq!(viewport(0xC000_0000 | (768 << 16) | 0xC000 | 1366), (1366, 768));
}

#[test]
fn choix_du_pipe() {
    let p = |l, h, a| Pipe { largeur: l, hauteur: h, adresse: a, format: 8 };
    let pipes = [p(0, 0, 0), p(1920, 1080, 0xf4_0000_0000), p(0, 0, 0), p(0, 0, 0)];
    assert_eq!(pipe_du_gop(&pipes, 1920, 1080), Some(1));
    assert_eq!(pipe_du_gop(&pipes, 2560, 1440), None);
    let doubles = [p(1920, 1080, 1), p(1920, 1080, 2), p(0, 0, 0), p(0, 0, 0)];
    assert_eq!(pipe_du_gop(&doubles, 1920, 1080), None, "ambigu : refuser");
    let sans_surface = [p(1920, 1080, 0), p(0, 0, 0), p(0, 0, 0), p(0, 0, 0)];
    assert_eq!(pipe_du_gop(&sans_surface, 1920, 1080), None);
}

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
