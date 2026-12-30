//! Flou de boite entier (BOUCHAUD_ATELIER2_FLOU_V1), pur : ni framebuffer ni
//! allocateur global autre que `alloc`. Le peintre est `matiere::flou_arriere`.

extern crate alloc;

use super::echelle;

fn avx2() -> bool { echelle::AVX2.load(core::sync::atomic::Ordering::Relaxed) }

/// Une passe de flou de boite (rayon `r`, bords repliques) sur `n` pixels
/// espaces de `pas` dans `px`.
fn boite_1d(px: &mut [u32], debut: usize, n: usize, pas: usize, r: usize, tmp: &mut [u32]) {
    if n == 0 { return; }
    let lit = |i: isize| -> u32 {
        let j = i.clamp(0, n as isize - 1) as usize;
        px[debut + j * pas]
    };
    let ri = r as isize;
    let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
    for k in -ri..=ri {
        let p = lit(k);
        sr += (p >> 16) & 0xff; sg += (p >> 8) & 0xff; sb += p & 0xff;
    }
    let d = (2 * r + 1) as u32;
    for i in 0..n as isize {
        tmp[i as usize] = (((sr + d / 2) / d) << 16) | (((sg + d / 2) / d) << 8) | ((sb + d / 2) / d);
        let (e, o) = (lit(i + ri + 1), lit(i - ri));
        sr = sr + ((e >> 16) & 0xff) - ((o >> 16) & 0xff);
        sg = sg + ((e >> 8) & 0xff) - ((o >> 8) & 0xff);
        sb = sb + (e & 0xff) - (o & 0xff);
    }
    for i in 0..n {
        px[debut + i * pas] = tmp[i];
    }
}

/// Floute en place un rectangle de pixels `l` x `h` (`px` ligne par ligne).
/// Pur : l'hote le teste (`tools/gui/test_atelier.rs`).
pub fn floute_pixels(px: &mut [u32], l: usize, h: usize, rayon: usize, passes: usize) {
    if l == 0 || h == 0 || rayon == 0 || px.len() < l * h { return; }
    let mut tmp = alloc::vec![0u32; l.max(h)];
    for _ in 0..passes {
        for y in 0..h { boite_1d(px, y * l, l, 1, rayon, &mut tmp); }
        for x in 0..l { boite_1d(px, x, h, l, rayon, &mut tmp); }
    }
}

/// Moyenne par blocs de `f` x `f` : la grille reduite (largeur, hauteur, pixels).
pub fn reduit(px: &[u32], l: usize, h: usize, f: usize) -> (usize, usize, alloc::vec::Vec<u32>) {
    let (w2, h2) = ((l + f - 1) / f, (h + f - 1) / f);
    let mut petit = alloc::vec![0u32; w2 * h2];
    for by in 0..h2 {
        // SAFETY : AVX2 atteste ; quatre lignes entieres.
        let faits = if f == 4 && by * 4 + 4 <= h && avx2() { unsafe { echelle::reduit4_avx2(&px[by * 4 * l..], l, &mut petit[by * w2..(by + 1) * w2]) } } else { 0 };
        for bx in faits..w2 {
            let (x0, y0) = (bx * f, by * f);
            let (x1, y1) = ((x0 + f).min(l), (y0 + f).min(h));
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for y in y0..y1 {
                for &p in &px[y * l + x0..y * l + x1] {
                    r += (p >> 16) & 0xff; g += (p >> 8) & 0xff; b += p & 0xff;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            petit[by * w2 + bx] = (((r + n / 2) / n) << 16) | (((g + n / 2) / n) << 8) | ((b + n / 2) / n);
        }
    }
    (w2, h2, petit)
}

/// Empreinte (FNV-1a) d'une grille : la cle du cache du flou.
pub fn empreinte(petit: &[u32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &v in petit {
        h ^= v as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Flou a cout reduit : moyenne par blocs de `f` x `f`, flou de boite sur la
/// grille reduite (`rayon_reduit`, 2 passes), puis interpolation bilineaire
/// entiere. Pour un flou large, le resultat est voisin de `floute_pixels` a
/// `f * rayon_reduit` pixels, pour environ `f * f` fois moins de travail.
pub fn floute_reduit(px: &mut [u32], l: usize, h: usize, f: usize, rayon_reduit: usize) {
    if l == 0 || h == 0 || f == 0 || px.len() < l * h { return; }
    let (w2, h2, mut petit) = reduit(px, l, h, f);
    floute_pixels(&mut petit, w2, h2, rayon_reduit, 2);
    agrandit(&petit, w2, h2, px, l, h, f);
}

/// Interpolation bilineaire entiere de la grille floutee vers `px`.
pub fn agrandit(petit: &[u32], w2: usize, h2: usize, px: &mut [u32], l: usize, h: usize, f: usize) {
    // Interpolation : le centre du bloc `i` est en `i * f + f / 2`.
    let fi = f as i32;
    let pos = |x: usize, n: usize| -> (usize, usize, u32) {
        let c = 2 * x as i32 + 1 - fi; // position * 2, relative au centre du bloc 0 (en 1/(2f))
        let t = (c * 256) / (2 * fi);
        let t = t.max(0);
        let i0 = ((t >> 8) as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        (i0, i1, (t & 0xff) as u32)
    };
    let cols: alloc::vec::Vec<(usize, usize, u32)> = (0..l).map(|x| pos(x, w2)).collect();
    // Interpoler rouge et bleu en parallèle. Le maximum par voie vaut
    // 255*256+128, donc pas de retenue dans le canal suivant.
    let mix = |a:u32,b:u32,t:u32| {
        let rb = ((a & 0xff00ff)*(256-t)+(b & 0xff00ff)*t+0x800080)>>8 & 0xff00ff;
        let v = ((a & 0xff00)*(256-t)+(b & 0xff00)*t+0x8000)>>8 & 0xff00;
        rb | v
    };
    // Deux lignes sources consécutives suffisent. En réutilisant leur
    // interpolation horizontale, on garde les deux arrondis dans le même ordre.
    let mut lignes = [alloc::vec![0u32; l],alloc::vec![0u32; l]];
    let mut indices = [usize::MAX; 2];
    for y in 0..h {
        let (j0,j1,ty)=pos(y,h2);
        for j in [j0,j1] {
            if indices[j&1] == j { continue; }
            let src=&petit[j*w2..(j+1)*w2];
            let ligne = &mut lignes[j&1];
            // SAFETY : AVX2 atteste ; memes poids et meme arrondi que `mix`.
            let faits = if f == 4 && avx2() { unsafe { echelle::agrandit_arrondi_avx2(src, 0, 0, ligne, 128) } } else { (0, 0) };
            for x in (0..faits.0).chain(faits.1..l) {
                let (i0,i1,t) = cols[x];
                ligne[x]=mix(src[i0],src[i1],t);
            }
            indices[j&1]=j;
        }
        let haut=&lignes[j0&1];
        let bas=&lignes[j1&1];
        let sortie=&mut px[y*l..(y+1)*l];
        let mut faits=0;
        if avx2() {
            sortie.copy_from_slice(haut);
            // SAFETY : AVX2 atteste ; memes poids et meme arrondi que `mix`.
            faits=unsafe { echelle::mele_arrondi_avx2(sortie,bas,256-ty,128) };
        }
        for ((p,&a),&b) in sortie[faits..].iter_mut().zip(&haut[faits..]).zip(&bas[faits..]) {
            *p=mix(a,b,ty);
        }
    }
}

/// Une entree du cache : le rectangle, l'empreinte de la grille reduite, le
/// resultat floute.
pub struct EntreeCache {
    pub cle: (usize, usize, usize, usize),
    pub empreinte: u64,
    pub pixels: alloc::vec::Vec<u32>,
}

/// Cache du flou d'arriere-plan (BOUCHAUD_ATELIER2_FLOU_CACHE_V1). Un flou ne
/// depend que du contenu sous la plaque : tant que l'empreinte de sa grille
/// reduite ne change pas, le resultat precedent est reutilise tel quel (une
/// copie), sans flou ni interpolation.
#[derive(Default)]
pub struct CacheFlou {
    pub entrees: alloc::vec::Vec<EntreeCache>,
    pub succes: u64,
    pub echecs: u64,
    /// Couleur rendue au fond floute, en 256es au-dela de la sienne : un flou
    /// seul delave.
    pub vivacite: u32,
}

/// Eloigne chaque pixel de son gris, de `plus` 256es.
fn ravive(px: &mut [u32], plus: u32) {
    let k = 256 + plus as i32;
    for p in px.iter_mut() {
        let (r, v, b) = ((*p >> 16 & 255) as i32, (*p >> 8 & 255) as i32, (*p & 255) as i32);
        let gris = (54 * r + 183 * v + 19 * b) >> 8;
        let c = |x: i32| (gris + ((x - gris) * k >> 8)).clamp(0, 255) as u32;
        *p = c(r) << 16 | c(v) << 8 | c(b);
    }
}

impl CacheFlou {
    pub const CAPACITE: usize = 12;

    pub const fn neuf() -> Self {
        CacheFlou { entrees: alloc::vec::Vec::new(), succes: 0, echecs: 0, vivacite: 0 }
    }

    /// Floute `px` (rectangle `cle` = x, y, l, h) ; rend `true` si le cache a servi.
    pub fn floute(&mut self, cle: (usize, usize, usize, usize), px: &mut [u32], f: usize, rayon_reduit: usize) -> bool {
        let (_, _, l, h) = cle;
        if l == 0 || h == 0 || px.len() < l * h { return false; }
        let (w2, h2, mut petit) = reduit(px, l, h, f);
        // Le meme fond, floute ou ravive autrement, n'est pas le meme verre.
        let e = empreinte(&petit) ^ ((self.vivacite as u64) << 32 | rayon_reduit as u64);
        if let Some(i) = self.entrees.iter().position(|x| x.cle == cle && x.empreinte == e) {
            px[..l * h].copy_from_slice(&self.entrees[i].pixels);
            self.succes += 1;
            return true;
        }
        floute_pixels(&mut petit, w2, h2, rayon_reduit, 2);
        if self.vivacite != 0 { ravive(&mut petit, self.vivacite); }
        agrandit(&petit, w2, h2, px, l, h, f);
        match self.entrees.iter().position(|x| x.cle == cle) {
            Some(i) => {
                self.entrees[i].pixels.copy_from_slice(&px[..l*h]);
                self.entrees[i].empreinte = e;
            }
            None => {
                let pixels = px[..l*h].to_vec();
                if self.entrees.len() >= Self::CAPACITE { self.entrees.remove(0); }
                self.entrees.push(EntreeCache { cle, empreinte: e, pixels });
            }
        }
        self.echecs += 1;
        false
    }
}

/// Retrait horizontal du coin arrondi de rayon `r` a la ligne `dy` du bord.
pub fn retrait_coin(r: i32, dy: i32) -> i32 {
    if dy >= r { return 0; }
    let k = r - dy; // distance verticale au centre du coin
    let mut x = 0;
    while (x + 1) * (x + 1) + k * k <= r * r { x += 1; }
    r - x
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_aplat_reste_un_aplat() {
        let mut px = alloc::vec![0x336699u32; 20 * 10];
        floute_pixels(&mut px, 20, 10, 4, 2);
        assert!(px.iter().all(|&p| p == 0x336699));
    }

    #[test]
    fn le_flou_etale_un_point_et_conserve_la_moyenne() {
        let (l, h) = (31usize, 31usize);
        let mut px = alloc::vec![0u32; l * h];
        px[15 * l + 15] = 0xffffff;
        floute_pixels(&mut px, l, h, 3, 2);
        let centre = px[15 * l + 15] & 0xff;
        assert!(centre > 0 && centre < 0xff, "le point s'etale : {centre}");
        assert!(px[15 * l + 18] & 0xff > 0, "voisin atteint");
        assert_eq!(px[0], 0, "loin du point : rien");
    }

    #[test]
    fn le_flou_reduit_garde_les_aplats_et_etale_un_bord() {
        let mut px = alloc::vec![0x445566u32; 37 * 23];
        floute_reduit(&mut px, 37, 23, 4, 2);
        assert!(px.iter().all(|&p| p == 0x445566), "aplat conserve (tailles non multiples)");
        // Un bord net devient un degrade monotone.
        let (l, h) = (64usize, 8usize);
        let mut px = alloc::vec![0u32; l * h];
        for y in 0..h { for x in 32..l { px[y * l + x] = 0xffffff; } }
        floute_reduit(&mut px, l, h, 4, 2);
        let ligne: alloc::vec::Vec<u32> = (0..l).map(|x| px[3 * l + x] & 0xff).collect();
        assert!(ligne.windows(2).all(|w| w[0] <= w[1]), "monotone : {ligne:?}");
        assert!(ligne[20] < 0x20 && ligne[44] > 0xe0, "extremites conservees");
        let milieu = ligne[31] as i32;
        assert!(milieu > 0x30 && milieu < 0xd0, "le bord est adouci : {milieu}");
    }

    #[test]
    fn le_cache_reutilise_un_arriere_plan_inchange_et_recalcule_quand_il_change() {
        let (l, h) = (40usize, 20usize);
        let base: alloc::vec::Vec<u32> = (0..l * h).map(|i| (i as u32).wrapping_mul(2654435761) & 0xffffff).collect();
        let mut cache = CacheFlou::neuf();
        let cle = (10, 5, l, h);
        let mut a = base.clone();
        assert!(!cache.floute(cle, &mut a, 4, 2), "premier passage : calcul");
        let mut b = base.clone();
        assert!(cache.floute(cle, &mut b, 4, 2), "meme arriere-plan : cache");
        assert_eq!(a, b, "le cache rend exactement le resultat calcule");
        let mut c = base.clone();
        c[100] ^= 0x00ff00;
        // Un seul pixel change la moyenne de son bloc : l'empreinte change.
        assert!(!cache.floute(cle, &mut c, 4, 2));
        let mut d = base.clone();
        assert!(!cache.floute((11, 5, l, h), &mut d, 4, 2), "autre rectangle : autre entree");
        assert_eq!((cache.succes, cache.echecs), (1, 3));
        // Plafond d'entrees.
        for k in 0..10 { let mut e = base.clone(); cache.floute((k, 0, l, h), &mut e, 4, 2); }
        assert!(cache.entrees.len() <= CacheFlou::CAPACITE);
    }

    #[test]
    fn rayon_nul_ou_tampon_court_ne_fait_rien() {
        let mut px = alloc::vec![1u32, 2, 3, 4];
        floute_pixels(&mut px, 2, 2, 0, 2);
        assert_eq!(px, [1, 2, 3, 4]);
        floute_pixels(&mut px, 5, 5, 2, 2);
        assert_eq!(px, [1, 2, 3, 4]);
    }

    #[test]
    fn le_retrait_des_coins_decroit_jusqu_a_zero() {
        let mut prec = i32::MAX;
        for dy in 0..=14 {
            let r = retrait_coin(14, dy);
            assert!(r <= prec && r >= 0);
            prec = r;
        }
        assert_eq!(retrait_coin(14, 14), 0);
        assert!(retrait_coin(14, 0) >= 10);
    }
}

#[test]
fn interpolation_identique_aux_trois_canaux() {
    fn reference(petit:&[u32],w2:usize,h2:usize,px:&mut [u32],l:usize,h:usize,f:usize) {
    let fi = f as i32;
    let pos = |x: usize, n: usize| -> (usize, usize, u32) {
        let c = 2 * x as i32 + 1 - fi; // position * 2, relative au centre du bloc 0 (en 1/(2f))
        let t = (c * 256) / (2 * fi);
        let t = t.max(0);
        let i0 = ((t >> 8) as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        (i0, i1, (t & 0xff) as u32)
    };
    let cols: alloc::vec::Vec<(usize, usize, u32)> = (0..l).map(|x| pos(x, w2)).collect();
    let mix = |a: u32, b: u32, t: u32| -> u32 {
        let c = |s: u32| (((a >> s) & 0xff) * (256 - t) + ((b >> s) & 0xff) * t + 128) >> 8;
        (c(16) << 16) | (c(8) << 8) | c(0)
    };
    let mut ligne = alloc::vec![0u32; l];
    for y in 0..h {
        let (j0, j1, ty) = pos(y, h2);
        for x in 0..l {
            let (i0, i1, tx) = cols[x];
            let haut = mix(petit[j0 * w2 + i0], petit[j0 * w2 + i1], tx);
            let bas = mix(petit[j1 * w2 + i0], petit[j1 * w2 + i1], tx);
            ligne[x] = mix(haut, bas, ty);
        }
        px[y * l..(y + 1) * l].copy_from_slice(&ligne);
    }
    }
    for (l,h) in [(1usize,1usize),(2,9),(31,17),(173,131),(360,192)] {
        for f in 1..=6 {
            let (w2,h2)=(l.div_ceil(f),h.div_ceil(f));
            let src:Vec<u32>=(0..w2*h2).map(|i|(i as u32).wrapping_mul(2654435761)).collect();
            let mut a=vec![0;l*h];
            let mut b=a.clone();
            reference(&src,w2,h2,&mut a,l,h,f);
            agrandit(&src,w2,h2,&mut b,l,h,f);
            assert_eq!(a,b);
        }
    }
}
