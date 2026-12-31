//! La peinture : l'arbre, sa barre, et le detail de la ligne choisie.

use crate::etat::*;
use crate::services::registre::{pire_de, prerequis, Entree, Etat as Sante, Genre, Id, Kpi};
use crate::services::texte::Systeme;
use crate::services::vue::{self, Ligne, TIRET};
use bo::theme::{contraste, Palette};
use bo::{Boite, Corps, Toile};

/// Les abscisses des colonnes. Elles suivent la largeur : posees en constantes,
/// elles se tassaient dans un coin sur un grand ecran.
struct Colonnes { service: i32, pid: i32, etat: i32, raison: i32, cpu: i32, ram: i32, disque: i32, reseau: i32, latence: i32, erreurs: i32 }

fn colonnes(largeur: i32) -> Colonnes {
    // service, pid, etat, raison, cpu, ram, disque, reseau, latence, erreurs
    const MINIMA: [i32; 10] = [170, 52, 88, 120, 54, 70, 104, 118, 66, 40];
    let montre_raison = largeur >= MINIMA.iter().sum::<i32>() + 24;
    let total: i32 = MINIMA.iter().enumerate().filter(|(i, _)| montre_raison || *i != 3).map(|(_, m)| m).sum::<i32>() + 24;
    // Le surplus va aux deux seules colonnes dont le contenu s'allonge.
    let surplus = (largeur - total).max(0);
    let pour_service = if montre_raison { surplus / 3 } else { surplus };
    let mut x = 12;
    let mut suivante = |i: usize| {
        let ici = x;
        x += match i { 0 => MINIMA[0] + pour_service, 3 if !montre_raison => 0, 3 => MINIMA[3] + surplus - pour_service, _ => MINIMA[i] };
        ici
    };
    let (service, pid, etat) = (suivante(0), suivante(1), suivante(2));
    let raison = suivante(3);
    Colonnes {
        service, pid, etat, raison: if montre_raison { raison } else { 0 },
        cpu: suivante(4), ram: suivante(5), disque: suivante(6), reseau: suivante(7), latence: suivante(8), erreurs: suivante(9),
    }
}

/// Le dernier segment d'un identifiant : « net.config » -> « config ».
fn court(id: &str) -> &str { id.rsplit('.').next().unwrap_or(id) }

fn octets(v: u64) -> String {
    match v {
        v if v >= 1 << 30 => format!("{},{} Gio", v >> 30, (v % (1 << 30)) * 10 >> 30),
        v if v >= 1 << 20 => format!("{} Mio", v >> 20),
        v if v >= 1 << 10 => format!("{} Kio", v >> 10),
        v => format!("{v} o"),
    }
}

fn duree(us: u64) -> String {
    match us {
        us if us >= 3_600_000_000 => format!("{} h {:02} min", us / 3_600_000_000, us / 60_000_000 % 60),
        us if us >= 60_000_000 => format!("{} min {:02} s", us / 60_000_000, us / 1_000_000 % 60),
        us if us >= 1_000_000 => format!("{},{} s", us / 1_000_000, us % 1_000_000 / 100_000),
        us if us >= 1_000 => format!("{} ms", us / 1_000),
        us => format!("{us} µs"),
    }
}

fn ou_tiret(v: Option<String>) -> String { v.unwrap_or_else(|| TIRET.into()) }
fn cpu(k: &Kpi) -> Option<String> { k.cpu_pour_mille.map(|m| format!("{},{} %", m / 10, m % 10)) }
fn latence(k: &Kpi) -> Option<String> { k.latence_us.or(k.latence_max_us).map(duree) }
fn paire(a: Option<u64>, b: Option<u64>) -> Option<String> {
    (a.is_some() || b.is_some()).then(|| format!("{} / {}", ou_tiret(a.map(octets)), ou_tiret(b.map(octets))))
}

/// La couleur d'un etat, pourvu qu'elle se lise sur ce fond.
fn teinte(p: &Palette, etat: Sante) -> u32 {
    let c = vue::couleur_etat(etat);
    if contraste(c, p.contenu) >= 70 { c } else if etat.problematique() { p.danger } else { p.encre_douce }
}

fn ecris(t: &mut Toile, x: i32, y: i32, place: i32, s: &str, rgb: u32, gras: bool) {
    let s = t.polices.tient(s, place, Corps::C13, gras);
    t.texte(x, y, &s, rgb, Corps::C13, gras);
}

pub fn dessine(t: &mut Toile, e: &Etat) {
    let (arbre, detail) = partage((t.l, t.h));
    t.bande(Boite::neuve(0, 0, t.l, t.h), t.palette.contenu);
    peins_la_barre(t, arbre, e);
    peins_le_resume(t, arbre, &e.systeme);
    let cols = colonnes(arbre.w);
    peins_l_entete(t, arbre, &cols);
    for (i, ligne) in e.lignes.iter().skip(e.defil).take(visibles(arbre)).enumerate() {
        let b = Boite::neuve(4, HAUT + i as i32 * LIGNE_H, arbre.w - 8, LIGNE_H);
        peins_la_ligne(t, b, ligne, &cols, e.selection.egale(ligne.entree.id.texte()), b.contient(e.survol.0, e.survol.1), (e.defil + i) % 2 == 1);
    }
    peins_le_defilement(t, arbre, e);
    peins_le_detail(t, detail, e);
}

/// Ce que la pile vaut en une ligne, et l'action de la ligne choisie.
fn peins_la_barre(t: &mut Toile, arbre: Boite, e: &Etat) {
    let p = t.palette;
    let titre = format!("{} services", e.nombre());
    ecris(t, 14, 15, 110, &titre, p.encre, true);
    let action = action_de(e.selection.texte(), e.systeme.navigateur);
    let place = arbre.w - 130 - if action.is_some() { 184 } else { 14 };
    if e.muet {
        ecris(t, 130, 15, place, "Le système ne répond pas : ces chiffres ne bougent plus.", p.danger, true);
    } else if let Some(pire) = pire_de(&e.entrees) {
        let raison = if pire.raison.est_vide() { String::new() } else { format!(" ({})", pire.raison.texte()) };
        ecris(t, 130, 15, place, &format!("{} : {}{raison}", pire.id.texte(), vue::etat_affiche(pire.etat)), teinte(&p, pire.etat), true);
    } else {
        ecris(t, 130, 15, place, "Tout fonctionne", teinte(&p, Sante::Actif), false);
    }
    if let Some((nom, demarre)) = action {
        let b = bouton(arbre);
        t.pave(b, 8, if demarre { p.accent } else { p.champ }, 0xff);
        if b.contient(e.survol.0, e.survol.1) { t.pave(b, 8, p.survol, p.survol_opacite); }
        t.texte_centre(b.x, b.w, b.y + 7, nom, if demarre { p.sur_accent } else { p.encre }, Corps::C13, true);
    }
    t.bande(Boite::neuve(0, BARRE_H - 1, arbre.w, 1), p.separateur);
}

/// Le systeme en une ligne : la memoire du noyau d'abord, seule a avoir un plafond.
fn peins_le_resume(t: &mut Toile, arbre: Boite, s: &Systeme) {
    let p = t.palette;
    let y = BARRE_H + 9;
    let part = (s.tas_utilise * 1000 / s.tas_total.max(1)).min(1000) as i32;
    let jauge = Boite::neuve(14, y + 5, 110, 6);
    t.pave(jauge, 3, p.champ, 0xff);
    t.pave(Boite { w: (jauge.w * part / 1000).max(4), ..jauge }, 3, if part > 850 { p.danger } else { p.accent }, 0xff);
    let texte = format!(
        "Mémoire du noyau {} sur {}  ·  En marche depuis {}  ·  {} processus  ·  {} périphériques PCI",
        octets(s.tas_utilise), octets(s.tas_total), duree(s.maintenant_ns / 1000), s.processus, s.pci,
    );
    ecris(t, 136, y, arbre.w - 150, &texte, p.encre_douce, false);
}

fn peins_l_entete(t: &mut Toile, arbre: Boite, cols: &Colonnes) {
    let p = t.palette;
    let y = HAUT - ENTETE_H;
    t.bande(Boite::neuve(0, y, arbre.w, 1), p.separateur);
    for (x, titre) in [
        (cols.service, "Service"), (cols.pid, "PID"), (cols.etat, "État"),
        (cols.raison, if cols.raison == 0 { "" } else { "Raison" }), (cols.cpu, "CPU"), (cols.ram, "Mémoire"),
        (cols.disque, "Disque"), (cols.reseau, "Réseau"), (cols.latence, "Latence"), (cols.erreurs, "Err."),
    ] {
        t.texte(x, y + 5, titre, p.encre_tenue, Corps::C12, false);
    }
}

fn peins_la_ligne(t: &mut Toile, b: Boite, l: &Ligne, cols: &Colonnes, choisie: bool, survolee: bool, paire_: bool) {
    let p = t.palette;
    // LE FOND DIT LE ROLE : une branche plus claire, la ligne choisie franche.
    if choisie {
        t.pave(b, 6, p.accent, 0x38);
    } else if l.est_un_noeud {
        t.pave(b, 6, p.survol, p.survol_opacite);
    } else if survolee || paire_ {
        t.pave(b, 6, p.survol, p.survol_opacite / if survolee { 2 } else { 4 });
    }
    let (y, gras) = (b.y + 3, l.est_un_noeud);
    let indent = cols.service + l.profondeur as i32 * 14;
    if l.a_des_enfants { chevron(t, indent, b.y + 8, l.deploye, p.encre_douce); }
    ecris(t, indent + 14, y, cols.pid - indent - 20, l.libelle(), if gras || choisie { p.encre } else { p.encre_douce }, gras);
    // Un faux PID sur un protocole ferait chercher un fil qui n'existe pas.
    if vue::porte_un_pid(l.entree.genre) { cellule(t, cols.pid, y, l.kpi_effectif.pid.map(|p| p.to_string()), gras); }
    ecris(t, cols.etat, y, 84, vue::etat_affiche(l.etat_effectif), if choisie { p.encre } else { teinte(&p, l.etat_effectif) }, false);
    if cols.raison != 0 && !l.raison_effective.est_vide() {
        // Sur un groupe, la raison vient d'un descendant : on le nomme.
        let mot = if l.est_un_noeud && !l.raison_source.est_vide() {
            format!("{} : {}", court(l.raison_source.texte()), l.raison_effective.texte())
        } else {
            l.raison_effective.texte().into()
        };
        ecris(t, cols.raison, y, cols.cpu - cols.raison - 10, &mot, p.encre_tenue, false);
    }
    let k = &l.kpi_effectif;
    cellule(t, cols.cpu, y, cpu(k), gras);
    cellule(t, cols.ram, y, k.rss_octets.map(octets), gras);
    cellule(t, cols.disque, y, paire(k.disque_lu, k.disque_ecrit), gras);
    cellule(t, cols.reseau, y, paire(k.rx_octets, k.tx_octets), gras);
    cellule(t, cols.latence, y, latence(k), gras);
    match l.erreurs_effectives {
        0 => cellule(t, cols.erreurs, y, None, gras),
        n => t.texte(cols.erreurs, y, &n.to_string(), p.danger, Corps::C13, true),
    }
}

fn cellule(t: &mut Toile, x: i32, y: i32, v: Option<String>, gras: bool) {
    let p = t.palette;
    let encre = if v.is_none() { p.encre_tenue } else if gras { p.encre } else { p.encre_douce };
    t.texte(x, y, &ou_tiret(v), encre, Corps::C13, false);
}

fn chevron(t: &mut Toile, x: i32, y: i32, ouvert: bool, rgb: u32) {
    for i in 0..4 {
        // La pointe en bas (ouvert) ou a droite (ferme).
        for (a, b) in [(3 - i, 3 + i), (3 - i, 3 - i)] {
            let (dx, dy) = if ouvert { (b, a + 1) } else { (a + 1, b) };
            t.bande(Boite::neuve(x + dx, y + dy, 1, 1), rgb);
            t.bande(Boite::neuve(x + dx + !ouvert as i32, y + dy + ouvert as i32, 1, 1), rgb);
        }
    }
}

fn peins_le_defilement(t: &mut Toile, arbre: Boite, e: &Etat) {
    let (n, vus) = (e.lignes.len() as i32, visibles(arbre) as i32);
    if n <= vus { return; }
    let course = vus * LIGNE_H;
    let h = (course * vus / n).max(24);
    let y = HAUT + (course - h) * e.defil as i32 / (n - vus);
    t.pave(Boite::neuve(arbre.w - 6, y, 4, h), 2, t.palette.encre_tenue, 0x90);
}

/// Le premier maillon qui ne va pas dans la chaine des prerequis : la reponse a
/// « a quelle etape ca bloque ».
fn bloque_sur(entrees: &[Entree], id: &str) -> Option<(Id, Sante)> {
    let mut trouve = None;
    let mut courant = id;
    for _ in 0..8 {
        let Some(avant) = prerequis(courant) else { break };
        let Some(e) = entrees.iter().find(|e| e.id.egale(avant)) else { break };
        let etat = if vue::a_des_enfants(entrees, avant) { vue::etat_agrege(entrees, avant) } else { e.etat };
        trouve = Some((e.id, etat));
        if !matches!(etat, Sante::Actif | Sante::Repos) { break; }
        courant = avant;
    }
    trouve
}

fn peins_le_detail(t: &mut Toile, d: Boite, etat: &Etat) {
    let p = t.palette;
    t.bande(d, p.lateral);
    let a_droite = d.y == 0;
    t.bande(if a_droite { Boite { w: 1, ..d } } else { Boite { h: 1, ..d } }, p.separateur);
    let choisi = etat.selection.texte();
    let Some(e) = etat.entrees.iter().find(|e| e.id.egale(choisi)) else {
        let mot = if etat.muet { "Le système n'a rien donné à lire." } else { "Ce service n'existe plus." };
        return ecris(t, d.x + 14, d.y + 12, d.w - 28, mot, p.encre_tenue, false);
    };
    let entrees = &etat.entrees;
    let noeud = vue::a_des_enfants(entrees, choisi) && matches!(e.genre, Genre::Groupe);
    let sante = if noeud { vue::etat_agrege(entrees, choisi) } else { e.etat };
    let k = if noeud { vue::kpi_agrege(entrees, choisi) } else { e.kpi };
    let erreurs = if noeud { vue::erreurs_agregees(entrees, choisi) } else { e.erreurs };
    const SAUT: i32 = 18;
    let (x, large) = (d.x + 14, if a_droite { d.w } else { d.w / 3 });
    let mut y = d.y + 12;
    ecris(t, x, y, large - 28, choisi, p.encre, true);
    y += SAUT;
    ecris(t, x, y, large - 28, &format!("{}{}", e.genre.nom(), if noeud { " (ensemble)" } else { "" }), p.encre_tenue, false);
    y += SAUT + 4;
    let depuis = (e.derniere_transition_ns != 0).then(|| duree(etat.systeme.maintenant_ns.saturating_sub(e.derniere_transition_ns) / 1000));
    let avant = bloque_sur(entrees, choisi);
    let raison = (!e.raison.est_vide()).then(|| e.raison.texte().to_string());
    for (nom, valeur, rgb) in [
        ("État", vue::etat_affiche(sante).to_string(), teinte(&p, sante)),
        ("Raison", ou_tiret(raison), p.encre_douce),
        ("Depuis", ou_tiret(depuis), p.encre_douce),
        ("Dépend de", ou_tiret(avant.map(|(id, s)| format!("{} ({})", id.texte(), vue::etat_affiche(s)))), avant.map_or(p.encre_tenue, |a| teinte(&p, a.1))),
    ] {
        ecris(t, x, y, 84, nom, p.encre_tenue, false);
        ecris(t, x + 88, y, large - 110, &valeur, if valeur == TIRET { p.encre_tenue } else { rgb }, false);
        y += SAUT;
    }
    y += 4;
    let s = &etat.systeme;
    let mut mesures = vec![
        ("Erreurs", erreurs.to_string()),
        ("Reprises", e.reprises.to_string()),
        ("Relances", e.redemarrages.to_string()),
        // Un seul PID quand il y en a trois designerait le mauvais processus.
        ("PID", match (k.pid, k.instances) { (_, Some(n)) if n > 1 => format!("{n} processus"), (p, _) => ou_tiret(p.map(|p| p.to_string())) }),
        ("CPU", ou_tiret(cpu(&k))),
        ("Mémoire", ou_tiret(k.rss_octets.map(octets))),
        ("Réservée", ou_tiret(k.vss_octets.map(octets))),
        ("Réseau", ou_tiret(paire(k.rx_octets, k.tx_octets))),
        ("Disque", ou_tiret(paire(k.disque_lu, k.disque_ecrit))),
        // Le nombre ET le temps : mille fautes a une milliseconde au total ne
        // sont rien, dix qui en coutent quarante sont un probleme.
        ("Fautes", ou_tiret(k.fautes_nombre.map(|n| match k.fautes_total_us { Some(us) => format!("{n} / {}", duree(us)), None => n.to_string() }))),
        ("Pire faute", ou_tiret(k.fautes_pire_us.map(duree))),
        ("Latence", ou_tiret(latence(&k))),
        ("Lat. max", ou_tiret(k.latence_max_us.map(duree))),
        ("Opérations", ou_tiret(k.operations.map(|o| o.to_string()))),
    ];
    if choisi == vue::RACINES[0] {
        mesures.extend([
            ("Fichiers en mémoire", s.fichiers_ram.to_string()),
            ("Touches : applis", s.touches_client.to_string()),
            ("Touches : bureau", s.touches_bureau.to_string()),
            ("Écran redessiné", format!("{} fois", s.plein_ecran)),
        ]);
    }
    // En bas, le panneau est large et court : la liste va A COTE, en deux colonnes.
    let haut = if a_droite { y } else { d.y + 12 };
    let par_colonne = ((d.y + d.h - 6 - haut) / SAUT).max(0) as usize;
    for (i, (nom, valeur)) in mesures.iter().enumerate().take(par_colonne * if a_droite { 1 } else { 2 }) {
        let (cx, y) = (x + if a_droite { 0 } else { large * (1 + i / par_colonne) as i32 }, haut + (i % par_colonne) as i32 * SAUT);
        let retrait = t.polices.largeur(nom, Corps::C13, false).max(78) + 10;
        ecris(t, cx, y, large - 28, nom, p.encre_tenue, false);
        ecris(t, cx + retrait, y, large - retrait - 22, valeur, if valeur == TIRET { p.encre_tenue } else { p.encre_douce }, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_colonnes_tiennent_et_ne_se_chevauchent_pas() {
        for l in [620, 760, 900, 1040, 1580, 3500] {
            let c = colonnes(l);
            let xs = [c.service, c.pid, c.etat, c.cpu, c.ram, c.disque, c.reseau, c.latence, c.erreurs];
            assert!(xs.windows(2).all(|p| p[0] + 30 < p[1]), "{l}");
            assert!(l < 900 || c.erreurs + 36 <= l, "{l}");
        }
    }

    #[test]
    fn les_mesures_se_lisent() {
        assert_eq!((octets(1536 << 20), octets(3 << 20), octets(12)), ("1,5 Gio".into(), "3 Mio".into(), "12 o".into()));
        assert_eq!((duree(90_000_000), duree(1_250_000), duree(8)), ("1 min 30 s".into(), "1,2 s".into(), "8 µs".into()));
        // Ne pas avoir mesure n'est pas mesurer zero.
        assert_eq!((paire(None, None), paire(Some(0), None)), (None, Some(format!("0 o / {TIRET}"))));
    }
}
