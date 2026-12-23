//! Fabrique `modele.bin` : regression logistique multiclasse, descente de
//! gradient, poids arrondis sur un octet. Sans hasard, donc rejouable.
use bouchaud_agent_core::{catalogue, modele::{bit, mots, traits, CASES, LEXIQUE}};

fn main() {
    let noms: Vec<&str> = catalogue().map(|i| i.nom).collect();
    let k = noms.len();
    let familles: Vec<Vec<&str>> = include_str!("../synonymes.txt").lines().filter(|l| !l.starts_with('#'))
        .map(|l| l.split(' ').collect()).collect();
    let mut classe = 0;
    let mut lexique = vec![0u8; LEXIQUE];
    let mut exemples: Vec<(Vec<u16>, usize, f64)> = Vec::new();
    for l in include_str!("../phrases.txt").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(n) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            classe = noms.iter().position(|x| *x == n).unwrap_or_else(|| panic!("intention inconnue : {n}"));
            continue;
        }
        // Les marques xip, xfichier... deviennent de vraies valeurs : le modele
        // apprend par le meme chemin qu'une phrase tapee.
        let l: Vec<&str> = l.split(' ').map(|m| match m { "xip" => "10.1.2.3", "xfichier" => "a.txt", "xnombre" => "12", "xtexte" => "\"b\"", m => m }).collect();
        let l = l.join(" ");
        // Une variante par synonyme, un mot remplace a la fois.
        let mut variantes = vec![(l.clone(), 1.0)];
        let decoupe: Vec<&str> = l.split(' ').collect();
        for (i, m) in decoupe.iter().enumerate() {
            // « coupe le son » n'est pas « termine le son » : le hors-sujet et
            // les intentions du son gardent leurs verbes.
            if noms[classe] == "hors_sujet" || (noms[classe].starts_with("son_") && i == 0) { break }
            for f in &familles { if f.contains(m) { for autre in f.iter().filter(|a| *a != m) {
                let mut v = decoupe.clone();
                v[i] = autre;
                variantes.push((v.join(" "), 0.35));
            } } }
        }
        for (l, part) in variantes {
        for (debut, fin, poids) in [("", "", 1.0), ("peux tu ", "", 0.3), ("je veux ", " stp", 0.3), ("est ce que tu peux ", " s'il te plait", 0.2), ("dis moi ", "", 0.2)] {
            let p = format!("{debut}{l}{fin}");
            for m in mots(&p) { let b = bit(&m); lexique[b / 8] |= 1 << (b % 8) }
            exemples.push((traits(&p), classe, poids * part));
        }
        }
    }
    let mut par_classe = vec![0.0; k];
    for (_, c, p) in &exemples { par_classe[*c] += p }
    assert!(par_classe.iter().all(|n| *n > 0.0), "une intention n'a aucune phrase");
    let moyenne: f64 = par_classe.iter().sum::<f64>() / k as f64;
    let mut w = vec![0f64; k * CASES];
    for tour in 0..40 {
        let pas = 0.6 / (1.0 + tour as f64 * 0.06);
        // Un ordre melange mais fixe : un pas premier avec le nombre d'exemples.
        let n = exemples.len();
        let saut = (1..).map(|i| 7919 + i).find(|s| { let (mut a, mut b) = (*s, n); while b != 0 { (a, b) = (b, a % b) } a == 1 }).unwrap();
        for i in 0..n {
            let (t, c, p) = &exemples[i * saut % n];
            let x = 1.0 / (t.len() as f64).sqrt();
            let mut z: Vec<f64> = (0..k).map(|j| t.iter().map(|&f| w[j * CASES + f as usize]).sum::<f64>() * x).collect();
            let m = z.iter().cloned().fold(f64::MIN, f64::max);
            let mut s = 0.0;
            for v in z.iter_mut() { *v = (*v - m).exp(); s += *v }
            let poids = p * (moyenne / par_classe[*c]).sqrt().min(2.0);
            for j in 0..k {
                let g = poids * (z[j] / s - (j == *c) as u8 as f64) * x * pas;
                if g.abs() > 1e-7 { for &f in t { w[j * CASES + f as usize] -= g } }
            }
        }
        for v in w.iter_mut() { *v *= 0.9985 }
    }
    let grand = w.iter().fold(0f64, |a, v| a.max(v.abs()));
    let mut octets: Vec<u8> = w.iter().map(|v| (v / grand * 127.0).round() as i8 as u8).collect();
    octets.extend(&lexique);
    std::fs::write(std::env::args().nth(1).expect("fichier de sortie"), octets).unwrap();
    println!("MODELE_AGENT intentions={k} exemples={} octets={} poids_max={grand:.2}", exemples.len(), k * CASES + LEXIQUE);
}
