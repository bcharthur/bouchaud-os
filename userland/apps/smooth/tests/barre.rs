//! La barre vue du bureau : ce qu'elle annonce est ce qu'elle dessine (BOUCHAUD_SMOOTH_V1).
//! Le programme est essayé tel qu'il est livré : les tests internes de Smooth demandent Windows.
use std::process::Command;

const ETAT: &str = "sombre=1\naccent=#ff5577\nloupe=100\nbond=1\nprocesseur=1\nmemoire=1\ndate=1\ncpu=12\nram=1000 4000\nheure=2026 12 30 3 5 7\nreseau=1 0\nson=1 40 0\npastille=Notes\napp=fichiers\tFichiers\t1\t\napp=notes\tNotes\t1\t*7,\napp=\tCarnet\t0\t9,\n";

/// Un ELF qui n'a qu'un segment de notes : une icône unie.
fn native(rvba: [u8; 4]) -> Vec<u8> {
    let mut note = vec![];
    for m in [9u32, 64 * 64 * 4, 0x4249] {
        note.extend(m.to_le_bytes());
    }
    note.extend(b"Bouchaud\0\0\0\0");
    note.extend(rvba.repeat(64 * 64));
    let mut e = vec![0u8; 120];
    e[..6].copy_from_slice(b"\x7fELF\x02\x01");
    e[32] = 64;
    e[56] = 1;
    e[64] = 4;
    e[72] = 120;
    e[96..104].copy_from_slice(&(note.len() as u64).to_le_bytes());
    e.extend(note);
    e
}

#[test]
fn une_application_native_a_son_icone() {
    let f = std::env::temp_dir().join(format!("smooth-native-{}.bo", std::process::id()));
    let teinte = |octets: &[u8]| {
        std::fs::write(&f, octets).unwrap();
        let etat = ETAT.replace("app=\tCarnet", &format!("app={}\tCarnet", f.display()));
        let ((_, ilots, cases), image) = barre_et_image("native", &etat, 1280);
        let (x, y) = (((cases[3].0 + cases[3].1) / 2.0) as usize - 9, (ilots[4][1] + ilots[4][3] / 2) as usize - 9);
        let p = &image.bgra[(y * image.w as usize + x) * 4..][..4];
        [p[2], p[1], p[0], p[3]]
    };
    assert_eq!(teinte(&native([200, 30, 60, 255])), [200, 30, 60, 255]);
    // Abîmée, elle laisse la lettre du nom : jamais une panne de la barre.
    let coupee = native([200, 30, 60, 255]);
    assert_ne!(teinte(&coupee[..9000])[..3], [200, 30, 60]);
    assert_ne!(teinte(b"\x7fELF")[..3], [200, 30, 60]);
    std::fs::remove_file(&f).unwrap();
}

/// Le nombre de cases annoncé, les îlots `[x, y, w, h]`, et les cases dessinées `(gauche, droite)`.
type Barre = (usize, Vec<[i32; 4]>, Vec<(f32, f32)>);
fn barre(nom: &str, etat: &str, largeur: i32) -> Barre {
    barre_et_image(nom, etat, largeur).0
}

fn barre_et_image(nom: &str, etat: &str, largeur: i32) -> (Barre, smooth_platform::image::Pixels) {
    let d = std::env::temp_dir().join(format!("smooth-barre-{}-{nom}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("etat.txt"), etat).unwrap();
    let s = Command::new(env!("CARGO_BIN_EXE_smooth")).arg("barre").arg(d.join("etat.txt")).arg(d.join("barre.png")).arg(largeur.to_string()).output().unwrap();
    let image = std::fs::read(d.join("barre.png"));
    std::fs::remove_dir_all(&d).unwrap();
    assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
    let (mut n, mut ilots, mut cases) = (0, vec![], vec![]);
    for l in String::from_utf8(s.stdout).unwrap().lines() {
        let v: Vec<f32> = l.split(' ').skip(1).map(|v| v.parse().unwrap()).collect();
        if l.starts_with("ilots ") {
            n = v[0] as usize;
            ilots = v[1..].chunks(4).map(|c| [c[0] as i32, c[1] as i32, c[2] as i32, c[3] as i32]).collect();
        } else if l.starts_with("case ") {
            cases.push((v[0], v[1]));
        }
    }
    ((n, ilots, cases), smooth_platform::image::decode(&image.unwrap(), 0).unwrap())
}

/// `dock::pose_par_smooth` : une case tous les 42 points, 5 après le bord de l'îlot.
fn sont_visees(ilots: &[[i32; 4]], cases: &[(f32, f32)]) {
    for (n, c) in cases.iter().enumerate() {
        let gauche = (ilots[4][0] + 5 + 42 * n as i32) as f32;
        assert!(c.0 >= gauche - 0.5 && c.1 <= gauche + 42.5, "case {n} : {c:?}, visée à {gauche}");
    }
}

fn tiennent(ilots: &[[i32; 4]], largeur: i32) {
    for [x, y, w, h] in ilots {
        assert!(*x >= 0 && x + w <= largeur && *y >= 0 && y + h <= 80, "{x} {y} {w} {h}");
    }
}

#[test]
fn les_cases_sont_la_ou_le_bureau_les_vise() {
    let (n, ilots, cases) = barre("cases", ETAT, 1280);
    assert_eq!((n, cases.len(), ilots.len()), (4, 4, 5));
    assert!(ilots.iter().all(|i| i[2] > 0));
    sont_visees(&ilots, &cases);
    tiennent(&ilots, 1280);
}

#[test]
fn ce_qui_ne_tient_pas_n_est_ni_montre_ni_annonce() {
    let etat = ETAT.to_string() + &(0..30).map(|i| format!("app=\tF{i}\t0\t{},\n", 100 + i)).collect::<String>();
    let (n, ilots, cases) = barre("etroit", &etat, 800);
    assert!(n >= 1 && n < 34);
    assert_eq!(cases.len(), n);
    sont_visees(&ilots, &cases);
    tiennent(&ilots, 800);
    // Un tres grand ecran les tiendrait toutes : le bureau, lui, en refuse plus de 24.
    let (n, ilots, cases) = barre("large", &etat, 3840);
    assert_eq!((n, cases.len()), (24, 24));
    sont_visees(&ilots, &cases);
}

#[test]
fn une_mesure_retiree_ne_prend_plus_de_place() {
    let (_, ilots, _) = barre("mesures", &ETAT.replace("processeur=1", "processeur=0").replace("memoire=1", "memoire=0"), 1280);
    assert_eq!((ilots[0][2], ilots[1][2]), (0, 0));
}

#[test]
fn un_etat_vide_ou_illisible_ne_l_arrete_pas() {
    barre("vide", "", 1280);
    barre("illisible", "heure=\nram=x\naccent=rouge\napp=\napp=a\tb\tc\td,*,\n=\n", 1280);
}
