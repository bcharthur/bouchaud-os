//! Le releve periodique des images du bureau : ce qu'il a compose, et pourquoi.

use crate::gui::{framebuffer as fb, window::Win};

pub fn releve(wins: &[Win], periode_ms: u64) {
    // BOUCHAUD_GPU_COMPOSITION_V2 : ce que le GPU a compose, ce que le
    // processeur a encore recopie des clients.
    let trames_clients: u64 = wins.iter().filter_map(|w| w.app.client()).map(|c| c.trames).sum();
    crate::gui::composition::releve(periode_ms, trames_clients);

    // BOUCHAUD_UX_KEY_DAMAGE_V1 : la preuve que la frappe ne repeint plus le
    // bureau. Taper du texte dans une page doit faire monter `vers_client`
    // seul ; `plein_ecran` ne bouge que sur une fermeture de fenetre ou de
    // menu. Une ligne par releve, pas une par touche.
    let (touches_client, touches_bureau, degats_pleins) = crate::gui::window_manager::stats_entree();
    crate::serial_println!(
        "[GUI-INPUT] touches_client={} touches_bureau={} degats_plein_ecran={}",
        touches_client, touches_bureau, degats_pleins,
    );

    // BOUCHAUD_GUI_DAMAGE_ORIGIN_V1 : d'ou viennent les degats, et ce que la
    // composition finit par copier. Une ligne par releve, jamais par evenement.
    let (par_origine, trames, pixels) = crate::gui::degats::stats_degats();
    let (rects, demandes, boite_gate0, fusions, debordements) =
        crate::gui::degats::stats_regions();
    let evites = boite_gate0.saturating_sub(pixels);
    crate::serial_println!(
        "[GUI-DAMAGE] full={} window={} cursor={} client={} taskbar={} menu={} icon={} topbar={} presents={} rects={} presented_pixels={} requested_pixels={} gate0_bbox_pixels={} saved_pixels={} merges={} overflows={} drawn_pixels={} text_pixels={}",
        par_origine[0], par_origine[1], par_origine[2], par_origine[3],
        par_origine[4], par_origine[5], par_origine[6], par_origine[7],
        trames, rects, pixels,
        demandes, boite_gate0, evites, fusions, debordements, fb::pixels_dessines(),
        // BOUCHAUD_GFX_TEXTE_SEGMENT_V1 : la depense qui n'apparaissait nulle
        // part. `blend_rgb` ne comptait rien, donc le rendu du texte etait le
        // seul chemin de dessin invisible aux metriques -- et c'est celui que
        // le compositeur repayait a CHAQUE rectangle de degat.
        fb::pixels_texte(),
    );
    // BOUCHAUD_GUI_EVENT_DRIVEN_V1 : ce que le compositeur a reellement fait,
    // et surtout ce qu'il n'a PAS fait. Une ligne par releve.
    crate::gui::reveil::publie();
    {
        let (succes, echecs) = crate::gui::atelier::matiere::stats_cache_flou();
        crate::serial_println!("[GUI-FLOU] cache_succes={} cache_echecs={}", succes, echecs);
    }
}
