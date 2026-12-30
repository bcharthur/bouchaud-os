use alloc::string::String;
use alloc::vec::Vec;

use crate::drivers::keyboard;
use crate::gui::event::Key;
use crate::gui::framebuffer as fb;
use crate::platform::pc::installation::{self, Erreur, Etape, Rapport};

const FOND: u32 = 0x0d1117;
const PANNEAU: u32 = 0x161b22;
const CONTOUR: u32 = 0x30363d;
const TEXTE: u32 = 0xeff3f8;
const DISCRET: u32 = 0x9da8b8;
const ACCENT: u32 = 0x44a8ff;
const BON: u32 = 0x3fb950;
const ALERTE: u32 = 0xf0883e;
const ERREUR: u32 = 0xf85149;

enum Ecran {
    Accueil,
    Confirme(String),
    Travail,
    Fin(Rapport),
    Echec(Erreur),
}

struct Disque {
    gio: u64,
    partitions: Vec<(String, u64)>,
    etrangeres: usize,
}

fn lit_disque() -> Option<Disque> {
    let etat = installation::examine();
    if !etat.present {
        return None;
    }
    let octets = etat.blocs.saturating_mul(etat.taille_bloc as u64);
    let partitions: Vec<(String, u64)> = etat
        .partitions
        .iter()
        .map(|(nom, _, blocs)| (nom.clone(), blocs.saturating_mul(etat.taille_bloc as u64) >> 20))
        .collect();
    let etrangeres = partitions.iter().filter(|(nom, _)| !nom.starts_with("BOUCHAUD")).count();
    Some(Disque { gio: octets >> 30, partitions, etrangeres })
}

pub fn doit_s_afficher() -> bool {
    if crate::drivers::ecriture_interne::LECTURE_SEULE {
        return false;
    }
    let etat = installation::examine();
    if etat.illisible {
        use crate::gui::notifications::{pose, Cible, Icone};
        pose(Icone::Alerte, "Le disque interne ne se lit pas", "Rien n'y sera \u{e9}crit. Sauvegardez ce qui peut l'\u{ea}tre.", Cible::Aucune);
    }
    etat.present && !etat.bouchaud && !etat.illisible
}

pub fn avant_le_bureau() {
    if !doit_s_afficher() {
        return;
    }
    crate::serial_println!("BOUCHAUD_INSTALLATEUR_ECRAN affiche=1");
    fb::enter();
    let mut ecran = Ecran::Accueil;
    let mut disque = match lit_disque() {
        Some(d) => d,
        None => return,
    };
    peint(&ecran, &disque, None);
    loop {
        match ecran {
            Ecran::Travail => {
                let etrangeres = disque.etrangeres > 0;
                let mut progres = |etape: Etape| peint(&Ecran::Travail, &disque, Some(etape));
                ecran = match installation::installe(etrangeres, &mut progres) {
                    Ok(rapport) => {
                        crate::serial_println!("BOUCHAUD_INSTALLATEUR_FIN ok=1");
                        Ecran::Fin(rapport)
                    }
                    Err(erreur) => {
                        crate::serial_println!("BOUCHAUD_INSTALLATEUR_FIN ok=0 erreur={:?}", erreur);
                        Ecran::Echec(erreur)
                    }
                };
                peint(&ecran, &disque, None);
                continue;
            }
            _ => {}
        }
        let Some(evenement) = keyboard::try_key_event() else {
            crate::kernel::task::sleep_ticks(20);
            continue;
        };
        if !evenement.appui {
            continue;
        }
        let touche = evenement.logique;
        crate::serial_println!("BOUCHAUD_INSTALLATEUR_TOUCHE unicode={}", evenement.unicode);
        let caractere = match touche {
            Key::Char(c) => Some((c as char).to_ascii_uppercase()),
            _ => None,
        };
        let mut redessine = true;
        ecran = match ecran {
            Ecran::Accueil => match (touche, caractere) {
                (_, Some('I')) => Ecran::Confirme(String::new()),
                (_, Some('E')) | (Key::Other, _) => {
                    crate::serial_println!("BOUCHAUD_INSTALLATEUR_ESSAI_SANS_INSTALLER");
                    return;
                }
                _ => {
                    redessine = false;
                    Ecran::Accueil
                }
            },
            Ecran::Confirme(mut saisie) => {
                let attendu = if disque.etrangeres > 0 { "EFFACER" } else { "INSTALLER" };
                match (touche, caractere) {
                    (Key::Other, _) => Ecran::Accueil,
                    (Key::Backspace, _) => {
                        saisie.pop();
                        Ecran::Confirme(saisie)
                    }
                    (Key::Enter, _) => {
                        if saisie == attendu {
                            Ecran::Travail
                        } else {
                            Ecran::Confirme(String::new())
                        }
                    }
                    (_, Some(c)) if c.is_ascii_alphabetic() && saisie.len() < 12 => {
                        saisie.push(c);
                        Ecran::Confirme(saisie)
                    }
                    _ => {
                        redessine = false;
                        Ecran::Confirme(saisie)
                    }
                }
            }
            Ecran::Fin(rapport) => match touche {
                Key::Enter => {
                    crate::serial_println!("BOUCHAUD_INSTALLATEUR_REDEMARRAGE");
                    crate::kernel::power::reboot();
                }
                _ => {
                    redessine = false;
                    Ecran::Fin(rapport)
                }
            },
            Ecran::Echec(erreur) => match (touche, caractere) {
                (_, Some('R')) => {
                    if let Some(d) = lit_disque() {
                        disque = d;
                    }
                    Ecran::Accueil
                }
                (_, Some('E')) | (Key::Other, _) => return,
                _ => {
                    redessine = false;
                    Ecran::Echec(erreur)
                }
            },
            Ecran::Travail => Ecran::Travail,
        };
        if redessine {
            peint(&ecran, &disque, None);
        }
    }
}

fn texte(x: usize, y: usize, s: &str, couleur: u32, px: f32, gras: bool) {
    fb::draw_text_prop(x, y, s, couleur, px, gras);
}

fn peint(ecran: &Ecran, disque: &Disque, etape: Option<Etape>) {
    fb::reset_clip();
    let (l, h) = (fb::width(), fb::height());
    fb::fill_rect_rgb(0, 0, l, h, FOND);
    let largeur = 760usize.min(l.saturating_sub(48));
    let x = (l - largeur) / 2;
    let mut y = (h.saturating_sub(520)) / 2;
    texte(x, y, "BOUCHAUD OS", TEXTE, 34.0, true);
    y += 52;
    fb::fill_rect_rgb(x, y, largeur, 1, CONTOUR);
    y += 20;

    match ecran {
        Ecran::Accueil => {
            texte(x, y, "Installation sur le disque interne", TEXTE, 22.0, true);
            y += 40;
            let resume = alloc::format!("Disque interne : {} Gio", disque.gio);
            texte(x, y, &resume, DISCRET, 17.0, false);
            y += 30;
            if disque.partitions.is_empty() {
                texte(x, y, "Aucune partition : disque vierge.", DISCRET, 16.0, false);
                y += 26;
            }
            for (nom, mio) in disque.partitions.iter().take(6) {
                let ligne = alloc::format!("  {}  ({} Mio)", nom, mio);
                texte(x, y, &ligne, DISCRET, 16.0, false);
                y += 24;
            }
            y += 12;
            if disque.etrangeres > 0 {
                let avert = alloc::format!(
                    "ATTENTION : {} partition(s) qui ne sont pas a Bouchaud seront DETRUITES.",
                    disque.etrangeres
                );
                texte(x, y, &avert, ALERTE, 17.0, true);
            } else {
                texte(x, y, "Le disque sera partitionné et le système installé.", TEXTE, 17.0, false);
            }
            y += 56;
            texte(x, y, "[I]  Installer Bouchaud OS sur ce disque", ACCENT, 20.0, true);
            y += 36;
            texte(x, y, "[E]  Essayer sans installer (session vive, rien n'est ecrit)", DISCRET, 18.0, false);
        }
        Ecran::Confirme(saisie) => {
            let attendu = if disque.etrangeres > 0 { "EFFACER" } else { "INSTALLER" };
            texte(x, y, "Confirmation", TEXTE, 22.0, true);
            y += 40;
            let phrase = alloc::format!("Le disque interne ({} Gio) va etre ecrit.", disque.gio);
            texte(x, y, &phrase, DISCRET, 17.0, false);
            y += 28;
            if disque.etrangeres > 0 {
                texte(x, y, "Les partitions existantes seront perdues, sans retour possible.", ALERTE, 17.0, true);
            } else {
                texte(x, y, "Aucune partition etrangere ne sera touchee.", DISCRET, 17.0, false);
            }
            y += 44;
            let invite = alloc::format!("Tapez {} puis Entree :", attendu);
            texte(x, y, &invite, TEXTE, 18.0, false);
            y += 36;
            fb::fill_rect_rgb(x, y, 360, 40, PANNEAU);
            fb::fill_rect_rgb(x, y + 39, 360, 1, ACCENT);
            texte(x + 12, y + 8, saisie, TEXTE, 20.0, true);
            y += 70;
            texte(x, y, "Echap : retour", DISCRET, 16.0, false);
        }
        Ecran::Travail => {
            texte(x, y, "Installation en cours", TEXTE, 22.0, true);
            y += 34;
            texte(x, y, "Ne coupez pas l'alimentation et ne retirez pas la cle.", ALERTE, 17.0, false);
            y += 40;
            let courant = etape.map(|e| e.rang()).unwrap_or(0);
            let etapes = [
                Etape::Verification,
                Etape::Table,
                Etape::Esp,
                Etape::SlotA,
                Etape::SlotB,
                Etape::Recovery,
                Etape::Etat,
                Etape::Meta,
                Etape::Vidange,
            ];
            for e in etapes {
                let (marque, couleur) = if e.rang() < courant {
                    ("[ok]", BON)
                } else if e.rang() == courant {
                    ("[..]", ACCENT)
                } else {
                    ("[  ]", DISCRET)
                };
                let ligne = alloc::format!("{}  {}", marque, e.libelle());
                texte(x, y, &ligne, couleur, 18.0, e.rang() == courant);
                y += 28;
            }
            y += 14;
            fb::fill_rect_rgb(x, y, largeur, 10, PANNEAU);
            let rempli = largeur * (courant + 1) / Etape::TOTAL;
            fb::fill_rect_rgb(x, y, rempli, 10, ACCENT);
        }
        Ecran::Fin(rapport) => {
            texte(x, y, "Installation terminee", BON, 24.0, true);
            y += 44;
            let l1 = alloc::format!(
                "{} fichiers, {} Mio ecrits. Systemes A et B, recuperation et donnees en place.",
                rapport.fichiers,
                rapport.octets >> 20
            );
            texte(x, y, &l1, TEXTE, 17.0, false);
            y += 30;
            if !rapport.barriere_reelle {
                texte(x, y, "Ce disque n'a pas confirme l'ecriture : patientez quelques secondes.", ALERTE, 17.0, false);
                y += 30;
            }
            texte(x, y, "Retirez la cle USB, puis appuyez sur Entree pour redemarrer.", TEXTE, 19.0, true);
            y += 40;
            texte(x, y, "La machine demarrera sur le disque interne, sans la cle.", DISCRET, 17.0, false);
        }
        Ecran::Echec(erreur) => {
            texte(x, y, "Installation impossible", ERREUR, 24.0, true);
            y += 44;
            texte(x, y, erreur.phrase(), TEXTE, 18.0, false);
            y += 44;
            texte(x, y, "[R]  Revoir le disque", ACCENT, 19.0, true);
            y += 32;
            texte(x, y, "[E]  Continuer en session vive", DISCRET, 18.0, false);
        }
    }
    fb::present();
}
