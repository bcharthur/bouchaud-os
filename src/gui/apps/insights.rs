//! Bouchaud Insights M1 — vue de diagnostic native sans fausses metriques.
//! Toutes les valeurs proviennent de compteurs runtime; pas de pourcentages
//! CPU inventes ni de promesse de GPU ou de persistance.
use crate::gui::atelier::{composants as c, reglages};
use crate::gui::framebuffer as fb;
use alloc::format;
use alloc::string::String;

pub(crate) fn draw(bx: usize, by: usize, bw: usize, bh: usize) {
    if bw < 70 || bh < 90 { return; }
    let p = reglages::palette();
    fb::fill_rect_rgb(bx, by, bw, bh, p.contenu);

    // BOUCHAUD_RELEVE_SECONDE_V1 : releve a la seconde, pas a la trame (voir
    // `releve`). `pci::count()` a lui seul re-enumerait le bus a chaque trame.
    let r = super::releve::courant();
    let s = crate::kernel::timer::seconds();
    let kio = |o: usize| if o >= 10 << 20 { format!("{} Mio", o >> 20) } else { format!("{} Kio", o >> 10) };

    // La memoire du noyau d'abord : la seule mesure qui ait un plafond.
    let (x, l) = (bx + 14, bw.saturating_sub(28));
    c::carte(x, by + 14, l, 74);
    fb::draw_text_prop(x + 14, by + 23, "Mémoire du noyau", p.encre, 14.0, true);
    c::texte_droite(x + l - 14, by + 24,
        &format!("{} sur {}", kio(r.heap_utilise), kio(r.heap_total)), p.encre_douce, false);
    let part = (r.heap_utilise as u64 * 1000 / (r.heap_total as u64).max(1)) as u32;
    c::jauge(x + 14, by + 50, l.saturating_sub(28), 6, part, if part > 850 { c::ALERTE } else { p.accent });
    c::texte(x + 14, by + 62, &format!("{} libres", kio(r.heap_libre)), p.encre_tenue, false);

    let duree: String = if s >= 3600 { format!("{} h {:02} min", s / 3600, s / 60 % 60) }
        else { format!("{} min {:02} s", s / 60, s % 60) };
    let lignes = [
        ("En marche depuis", duree),
        ("Processus vivants", format!("{}", r.processus)),
        ("Fichiers en mémoire", format!("{}", r.noeuds_ramfs)),
        ("Périphériques PCI", format!("{}", r.pci)),
        ("Touches envoyées aux applications", format!("{}", r.touches_client)),
        ("Touches gardées par le bureau", format!("{}", r.touches_bureau)),
        ("Écran entièrement redessiné", format!("{} fois", r.invalidations_plein_ecran)),
    ];
    let mut y = by + 102;
    for (i, (nom, valeur)) in lignes.iter().enumerate() {
        if y + 26 > by + bh { break; }
        if i % 2 == 0 { c::voile(x, y, l, 26, 10); }
        c::texte(x + 14, y + 5, nom, p.encre_douce, false);
        c::texte_droite(x + l - 14, y + 5, valeur, p.encre, false);
        y += 28;
    }
}
