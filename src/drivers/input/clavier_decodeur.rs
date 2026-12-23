//! Decodage clavier PS/2 : la partie qui ne touche a aucun materiel.
//!
//! # Pourquoi ce fichier existe
//!
//! Tout ce qui est ici est une fonction du seul flux d'octets : la disposition
//! AZERTY, l'etat des modificateurs, et la transition appui/relachement. Rien
//! n'y lit un port, ne masque une IRQ ni n'ecrit a l'ecran.
//!
//! C'est ce qui permet de l'exercer sur la machine de developpement, sans QEMU
//! -- voir `tools/gui/test_clavier.rs`. Un decodeur clavier est exactement le
//! genre de code ou une faute ne se voit pas : une touche manquante se prend
//! pour une frappe ratee, un relachement perdu pour une bizarrerie de la page.
//!
//! `ps2_keyboard.rs` garde ce qui parle au controleur 8042 et n'a plus qu'un
//! etat a tenir.

fn ascii_letter(ch: u8, shift: bool) -> char {
    if shift && ch >= b'a' && ch <= b'z' {
        (ch - 32) as char
    } else {
        ch as char
    }
}

/// Traduit un scancode en caractere selon la disposition AZERTY-FR.
///
/// `altgr` active la 3e couche (AltGr) qui fournit les symboles indispensables
/// au shell ( | < > { } [ ] \ @ # ~ ` ^ ), utile notamment sur les claviers
/// portables depourvus de la touche ISO `<>` (ex. Dell a pave numerique).
///
/// `verr_maj` agit sur les lettres et sur la rangee des chiffres, comme sur un
/// clavier francais : Verr.Maj donne les chiffres, Maj les inverse.
fn scancode_to_char(sc: u8, shift: bool, altgr: bool, verr_maj: bool) -> Option<char> {
    // Espace, Entree, Retour, Tab et Echap n'ont pas de couche AltGr : la main
    // qui tape « { » garde souvent AltGr sur la touche suivante, et l'espace
    // disparaissait.
    if altgr && !matches!(sc, 0x01 | 0x0e | 0x0f | 0x1c | 0x39) {
        // Couche AltGr (FR) + raccourcis Bouchaud OS pour < et > sans touche ISO.
        return match sc {
            0x03 => Some('~'),   // AltGr+2
            0x04 => Some('#'),   // AltGr+3
            0x05 => Some('{'),   // AltGr+4
            0x06 => Some('['),   // AltGr+5
            0x07 => Some('|'),   // AltGr+6
            0x08 => Some('`'),   // AltGr+7
            0x09 => Some('\\'),  // AltGr+8
            0x0a => Some('^'),   // AltGr+9
            0x0b => Some('@'),   // AltGr+0
            0x0c => Some(']'),   // AltGr+)
            0x0d => Some('}'),   // AltGr+=
            0x12 => Some('€'),   // AltGr+E
            0x1b => Some('¤'),   // AltGr+$
            0x32 => Some('<'),   // AltGr+, (touche virgule)
            0x33 => Some('>'),   // AltGr+; (touche point-virgule)
            _ => None,
        };
    }
    let majuscule = shift ^ verr_maj;
    let paire = |bas: char, haut: char| Some(if shift { haut } else { bas });
    let chiffre = |bas: char, haut: char| Some(if majuscule { haut } else { bas });
    let lettre = |c: u8| Some(ascii_letter(c, majuscule));
    match sc {
        0x01 => Some('\x1b'),
        0x0e => Some('\x08'),
        0x0f => Some('\t'),
        0x1c => Some('\n'),
        0x39 => Some(' '),

        // Ligne numerique AZERTY.
        0x29 => if shift { None } else { Some('²') },
        0x02 => chiffre('&', '1'),
        0x03 => chiffre('é', '2'),
        0x04 => chiffre('"', '3'),
        0x05 => chiffre('\'', '4'),
        0x06 => chiffre('(', '5'),
        0x07 => chiffre('-', '6'),
        0x08 => chiffre('è', '7'),
        0x09 => chiffre('_', '8'),
        0x0a => chiffre('ç', '9'),
        0x0b => chiffre('à', '0'),
        0x0c => paire(')', '°'),
        0x0d => paire('=', '+'),

        // AZERTY lettres principales
        0x10 => lettre(b'a'),
        0x11 => lettre(b'z'),
        0x12 => lettre(b'e'),
        0x13 => lettre(b'r'),
        0x14 => lettre(b't'),
        0x15 => lettre(b'y'),
        0x16 => lettre(b'u'),
        0x17 => lettre(b'i'),
        0x18 => lettre(b'o'),
        0x19 => lettre(b'p'),
        // 0x1a : touche morte, traitee avant d'arriver ici.
        0x1b => paire('$', '£'),

        0x1e => lettre(b'q'),
        0x1f => lettre(b's'),
        0x20 => lettre(b'd'),
        0x21 => lettre(b'f'),
        0x22 => lettre(b'g'),
        0x23 => lettre(b'h'),
        0x24 => lettre(b'j'),
        0x25 => lettre(b'k'),
        0x26 => lettre(b'l'),
        0x27 => lettre(b'm'),
        0x28 => paire('ù', '%'),
        0x2b => paire('*', 'µ'),

        0x2c => lettre(b'w'),
        0x2d => lettre(b'x'),
        0x2e => lettre(b'c'),
        0x2f => lettre(b'v'),
        0x30 => lettre(b'b'),
        0x31 => lettre(b'n'),
        0x32 => paire(',', '?'),
        0x33 => paire(';', '.'),
        0x34 => paire(':', '/'),
        0x35 => paire('!', '§'),

        // Touche ISO "<>" (a gauche de W) presente sur la plupart des AZERTY.
        0x56 => paire('<', '>'),
        _ => None,
    }
}

/// La touche morte (^ ou ¨) appliquee a la lettre qui la suit. Une lettre qui
/// ne se compose pas sort telle quelle ; l'espace rend l'accent seul.
fn compose(accent: char, c: char) -> char {
    const BASES: &str = "aeiouyAEIOUY";
    let formes = if accent == '^' { "âêîôûyÂÊÎÔÛY" } else { "äëïöüÿÄËÏÖÜŸ" };
    if c == ' ' {
        return accent;
    }
    match BASES.chars().position(|b| b == c) {
        Some(rang) => formes.chars().nth(rang).unwrap_or(c),
        None => c,
    }
}

/// La lettre ASCII que recoivent les applications du noyau, qui n'affichent pas
/// encore les accents. Le caractere exact voyage dans `unicode`.
fn repli_ascii(c: char) -> u8 {
    match c {
        c if c.is_ascii() => c as u8,
        'é' | 'è' | 'ê' | 'ë' => b'e',
        'à' | 'â' | 'ä' => b'a',
        'ù' | 'û' | 'ü' => b'u',
        'î' | 'ï' => b'i',
        'ô' | 'ö' => b'o',
        'ç' => b'c',
        'ÿ' => b'y',
        'Ê' | 'Ë' => b'E',
        'Â' | 'Ä' => b'A',
        'Û' | 'Ü' => b'U',
        'Î' | 'Ï' => b'I',
        'Ô' | 'Ö' => b'O',
        'Ÿ' => b'Y',
        '€' => b'E',
        '°' => b')',
        '£' | '¤' => b'$',
        'µ' => b'|',
        '§' => b'/',
        '²' => b'2',
        '¨' => b'"',
        _ => b'?',
    }
}

/// Le pave numerique (scancodes SANS prefixe 0xE0). Avec Verr.Num et sans Maj,
/// des chiffres ; sinon la navigation gravee sous les chiffres.
fn pave_numerique(sc: u8, chiffres: bool) -> Option<(Key, u32)> {
    let car = |c: u8| Some((Key::Char(c), c as u32));
    let nav = |k: Key| Some((k, 0));
    match sc {
        0x37 => car(b'*'),
        0x4a => car(b'-'),
        0x4e => car(b'+'),
        0x47 => if chiffres { car(b'7') } else { nav(Key::Home) },
        0x48 => if chiffres { car(b'8') } else { nav(Key::Up) },
        0x49 => if chiffres { car(b'9') } else { nav(Key::PageUp) },
        0x4b => if chiffres { car(b'4') } else { nav(Key::Left) },
        0x4c => if chiffres { car(b'5') } else { None },
        0x4d => if chiffres { car(b'6') } else { nav(Key::Right) },
        0x4f => if chiffres { car(b'1') } else { nav(Key::End) },
        0x50 => if chiffres { car(b'2') } else { nav(Key::Down) },
        0x51 => if chiffres { car(b'3') } else { nav(Key::PageDown) },
        0x52 => if chiffres { car(b'0') } else { nav(Key::Insert) },
        0x53 => if chiffres { car(b'.') } else { nav(Key::Delete) },
        0x59 => car(b'='),
        _ => None,
    }
}

/// Numero d'une touche de fonction, ou `None`.
///
/// F1 a F10 se suivent (0x3b..0x44), puis F11 et F12 ont ete ajoutees plus tard
/// a la fin du jeu 1 (0x57, 0x58) : c'est de l'histoire du materiel, pas une
/// regle, et l'ecrire en table plutot qu'en arithmetique evite d'avoir a s'en
/// souvenir.
fn touche_de_fonction(sc: u8) -> Option<u8> {
    match sc {
        0x3b..=0x44 => Some(sc - 0x3b + 1),
        0x57 => Some(11),
        0x58 => Some(12),
        _ => None,
    }
}

/// Touche logique, apres application de la disposition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(u8),
    Enter,
    Backspace,
    Tab,
    Up,
    Down,
    Left,
    Right,
    /// Le pave de navigation, et la touche Suppr.
    ///
    /// # Pourquoi elles arrivent si tard
    ///
    /// Le decodeur ne reconnaissait que les quatre fleches parmi les sequences
    /// etendues, et rendait `None` pour tout le reste. Origine, Fin, Page
    /// precedente et Page suivante etaient donc PERDUES entre le controleur et
    /// le client : sur le bureau, aucune consequence visible ; dans un
    /// navigateur, l'impossibilite de faire defiler une page sans molette.
    ///
    /// Suppr etait pire que perdue. `0xE0 0x53` etait traduit en
    /// [`Key::Backspace`], si bien que la touche effacait le caractere de
    /// GAUCHE. Ce n'est pas une touche manquante, c'est une touche qui fait
    /// autre chose que ce qu'elle annonce.
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Insert,
    /// F1 a F12. Le numero, pas le scancode : c'est ce que tout le reste de la
    /// chaine manipule, et le traduire une seule fois evite que chaque
    /// consommateur refasse la table.
    Fonction(u8),
    /// La touche « menu contextuel », entre AltGr et Ctrl droit.
    Menu,
    /// La touche au logo, a gauche ou a droite.
    Super,
    Impression,
    Pause,
    ArretDefil,
    Other,
}

/// Etat des modificateurs a l'instant d'une transition.
///
/// Des booleens, et non un masque : l'assignation des bits appartient au
/// protocole GUI, pas au pilote PS/2. Elle est faite une seule fois, dans
/// `window_manager::modificateur`, ou la barriere du protocole sait la lire.
/// Un pilote qui inventerait ses propres bits en ferait une seconde source de
/// verite, et le desaccord ne se verrait qu'a l'execution.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modificateurs {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub altgr: bool,
}

/// Une transition physique de touche, telle que le controleur l'a produite.
///
/// # Pourquoi ce type existe
///
/// [`Key`] est une touche DEJA interpretee : elle ne dit pas si elle est un
/// appui ou un relachement, et l'ancien decodeur jetait purement et simplement
/// les codes de relachement. Le protocole GUI transportait pourtant un champ
/// `appui` depuis le debut, et le pont Ladybird fabriquait un `KeyUp`
/// synthetique juste apres chaque `KeyDown` faute de recevoir le vrai. Une page
/// qui compte les deux -- un jeu, un raccourci maintenu, une saisie qui suit
/// `keyup` -- voyait donc toutes ses touches relachees dans l'instant.
///
/// L'information existe des l'IRQ. Ce type la conserve jusqu'au client.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    /// Scancode du jeu 1, bit de relachement retire.
    pub scancode: u8,
    /// La sequence portait le prefixe 0xE0.
    pub etendue: bool,
    /// Touche logique apres application de la disposition.
    pub logique: Key,
    /// Point de code produit, 0 si la touche n'en produit aucun.
    pub unicode: u32,
    /// Etat des modificateurs au moment de la transition.
    pub modificateurs: Modificateurs,
    /// Appui (`true`) ou relachement (`false`).
    pub appui: bool,
    /// Repetition automatique du controleur, et non une nouvelle frappe.
    pub repeat: bool,
}

/// Tout ce que le decodeur doit retenir entre deux octets.
///
/// Explicite plutot que global : c'est ce qui rend un scenario reproductible.
/// Un test peut derouler « Shift enfonce, A, A, Shift relache » sur un etat
/// neuf et affirmer ce qui sort, sans que l'ordre des tests compte.
#[derive(Clone, Copy, Default)]
pub struct EtatClavier {
    shift: bool,
    ctrl: bool,
    alt: bool,
    altgr: bool,
    verr_maj: bool,
    /// Verr.Num est ALLUME au demarrage : on note donc l'extinction.
    verr_num_eteint: bool,
    /// Accent d'une touche morte, en attente de sa lettre.
    accent: Option<char>,
    /// Prefixe 0xE0 recu, second octet attendu.
    etendu_en_attente: bool,
    /// Touches physiquement enfoncees : 128 codes de base + 128 etendus.
    enfoncees: [u64; 4],
    /// Ce que chaque touche tenue a produit a l'appui : (code, touche, unicode).
    ///
    /// Le relachement rend la MEME touche, meme si Maj ou AltGr a change entre
    /// temps. Recalcule, il rendait une autre lettre, ou rien du tout quand la
    /// couche AltGr n'en a pas : la touche restait enfoncee pour le client.
    tenues: [Option<(u8, Key, u32)>; 12],
    /// Octets de la sequence Pause (0xE1 ...) encore a jeter.
    a_jeter: u8,
}

impl EtatClavier {
    pub const fn neuf() -> Self {
        Self {
            shift: false,
            ctrl: false,
            alt: false,
            altgr: false,
            verr_maj: false,
            verr_num_eteint: false,
            accent: None,
            etendu_en_attente: false,
            enfoncees: [0; 4],
            tenues: [None; 12],
            a_jeter: 0,
        }
    }

    /// (Verr.Maj, Verr.Num), pour les voyants.
    pub fn verrous(&self) -> (bool, bool) {
        (self.verr_maj, !self.verr_num_eteint)
    }

    pub fn modificateurs(&self) -> Modificateurs {
        Modificateurs {
            shift: self.shift,
            ctrl: self.ctrl,
            alt: self.alt,
            altgr: self.altgr,
        }
    }

    /// Note l'etat physique et rend `true` si c'est une REPETITION.
    ///
    /// Le controleur PS/2 renvoie le meme code d'appui, sans relachement
    /// intermediaire, quand une touche reste enfoncee. Sans cette memoire, une
    /// touche maintenue produirait une rafale que rien ne distinguerait de
    /// frappes distinctes -- et le client compterait des caracteres que
    /// personne n'a tapes.
    fn marque(&mut self, base: u8, etendue: bool, appui: bool) -> bool {
        let index = base as usize | if etendue { 0x80 } else { 0 };
        let mot = index / 64;
        let bit = 1u64 << (index % 64);
        let etait = self.enfoncees[mot] & bit != 0;
        if appui {
            self.enfoncees[mot] |= bit;
        } else {
            self.enfoncees[mot] &= !bit;
        }
        appui && etait
    }

    /// Touche logique seule, relachements ecartes.
    ///
    /// C'est ce que veulent le shell, l'invite de connexion et l'editeur de
    /// ligne : un caractere, pas une transition.
    pub fn decode_touche(&mut self, sc: u8) -> Option<Key> {
        self.decode(sc).filter(|e| e.appui).map(|e| e.logique)
    }

    /// Transition complete. Rend `None` pour les octets qui ne portent qu'un
    /// etat : prefixe 0xE0, et les modificateurs eux-memes.
    pub fn decode(&mut self, sc: u8) -> Option<KeyEvent> {
        // Pause sur un clavier PS/2 : E1 1D 45, puis E1 9D C5. Lue octet par
        // octet, elle basculait Verr.Num et tout le pave numerique avec.
        if self.a_jeter > 0 {
            self.a_jeter -= 1;
            return None;
        }
        if sc == 0xe1 {
            self.a_jeter = 2;
            return None;
        }
        let etendue = core::mem::replace(&mut self.etendu_en_attente, false);

        if !etendue && sc == 0xe0 {
            self.etendu_en_attente = true;
            return None;
        }

        let appui = sc & 0x80 == 0;
        let base = sc & 0x7f;

        // Les modificateurs portent un etat, ils ne produisent pas
        // d'evenement. Leur transition est prise dans les DEUX sens : un Shift
        // dont on ignorerait le relachement resterait actif pour toujours.
        match (base, etendue) {
            (0x2a, false) | (0x36, false) => { self.shift = appui; return None; }
            (0x1d, _) => { self.ctrl = appui; return None; }
            (0x38, false) => { self.alt = appui; return None; }
            (0x38, true) => { self.altgr = appui; return None; }
            _ => {}
        }

        let repeat = self.marque(base, etendue, appui);
        let index = base | (etendue as u8) << 7;

        if !appui {
            let tenue = self.tenues.iter_mut().find(|t| t.is_some_and(|(i, ..)| i == index));
            if let Some((_, logique, unicode)) = tenue.and_then(|t| t.take()) {
                return Some(self.evenement(base, etendue, logique, unicode, false, false));
            }
        }

        // Deux fois la touche morte : l'accent seul, sans attendre d'espace.
        if appui && !etendue && base == 0x1a && !self.altgr && !repeat {
            if let Some(accent) = self.accent.take() {
                let (logique, unicode) = (Key::Char(repli_ascii(accent)), accent as u32);
                self.tenue(index, logique, unicode);
                return Some(self.evenement(base, etendue, logique, unicode, true, false));
            }
        }

        if !etendue && self.verrou_ou_touche_morte(base, appui, repeat) {
            return None;
        }

        let (logique, unicode) = if etendue {
            // Le pave de navigation d'un clavier 104 touches : il ne veut dire
            // qu'une chose, quel que soit Verr.Num.
            match base {
                0x47 => (Key::Home, 0),
                0x48 => (Key::Up, 0),
                0x49 => (Key::PageUp, 0),
                0x4b => (Key::Left, 0),
                0x4d => (Key::Right, 0),
                0x4f => (Key::End, 0),
                0x50 => (Key::Down, 0),
                0x51 => (Key::PageDown, 0),
                0x52 => (Key::Insert, 0),
                // Suppr, et non Retour arriere : voir [`Key::Delete`].
                0x53 => (Key::Delete, 0),
                // Entree et « / » du pave numerique.
                0x1c => (Key::Enter, 0),
                0x35 => (Key::Char(b'/'), b'/' as u32),
                0x37 => (Key::Impression, 0),
                0x46 => (Key::Pause, 0),
                0x5b | 0x5c => (Key::Super, 0),
                0x5d => (Key::Menu, 0),
                _ => return None,
            }
        } else if base == 0x46 {
            (Key::ArretDefil, 0)
        } else if let Some(numero) = touche_de_fonction(base) {
            (Key::Fonction(numero), numero as u32)
        } else if let Some(touche) = pave_numerique(base, !self.verr_num_eteint && !self.shift) {
            touche
        } else {
            match scancode_to_char(base, self.shift, self.altgr, self.verr_maj)? {
                '\n' => (Key::Enter, 0),
                '\x08' => (Key::Backspace, 0),
                '\t' => (Key::Tab, 0),
                '\x1b' => (Key::Other, 0),
                c => {
                    let c = match self.accent {
                        Some(accent) if appui => {
                            self.accent = None;
                            compose(accent, c)
                        }
                        _ => c,
                    };
                    (Key::Char(repli_ascii(c)), c as u32)
                }
            }
        };

        if appui {
            // Un accent en attente ne survit pas a une fleche ou a Entree : il
            // se posait sur la lettre suivante, ailleurs dans le texte.
            if unicode == 0 && logique != Key::Super {
                self.accent = None;
            }
            self.tenue(index, logique, unicode);
        }
        Some(self.evenement(base, etendue, logique, unicode, appui, repeat))
    }

    fn tenue(&mut self, index: u8, logique: Key, unicode: u32) {
        let place = self.tenues.iter().position(|t| t.is_some_and(|(i, ..)| i == index))
            .or_else(|| self.tenues.iter().position(|t| t.is_none()));
        if let Some(i) = place {
            self.tenues[i] = Some((index, logique, unicode));
        }
    }

    fn evenement(&self, scancode: u8, etendue: bool, logique: Key, unicode: u32, appui: bool, repeat: bool) -> KeyEvent {
        KeyEvent { scancode, etendue, logique, unicode, modificateurs: self.modificateurs(), appui, repeat }
    }

    /// Les touches qui ne changent qu'un etat : Verr.Maj, Verr.Num et la touche
    /// morte. Rend vrai si la touche s'arrete ici.
    fn verrou_ou_touche_morte(&mut self, base: u8, appui: bool, repeat: bool) -> bool {
        // Les verrous basculent a l'appui, jamais sur une repetition.
        let bascule = appui && !repeat;
        match base {
            0x3a => self.verr_maj ^= bascule,
            0x45 => self.verr_num_eteint ^= bascule,
            // La touche morte ne produit rien : elle modifie la suivante.
            0x1a if !self.altgr => {
                if appui {
                    self.accent = Some(if self.shift { '¨' } else { '^' });
                }
            }
            _ => return false,
        }
        true
    }
}
