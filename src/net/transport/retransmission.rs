//! Ce que TCP doit savoir : quel octet est parti sans avoir ete acquitte, et
//! quand le renvoyer.
//!
//! # Ce que la pile n'avait pas
//!
//! L'en-tete de `tcp.rs` le disait sans detour : « Pas de retransmission ni de
//! controle de congestion ». Concretement, un segment perdu n'etait JAMAIS
//! renvoye par nous. La connexion ne tenait que parce que SLIRP, en face,
//! retransmet pour son propre compte et parce qu'un `GET` tient dans un seul
//! segment. Sur un reseau qui perd, la requete disparaissait et la connexion
//! attendait son delai d'inactivite complet avant d'abandonner -- trente
//! secondes pour un paquet perdu.
//!
//! Et l'absence de mesure de RTT avait une consequence plus insidieuse :
//! l'attente etait un BUSY-POLL de huit secondes, choisi parce qu'on ne savait
//! pas combien de temps attendre. Un coeur entier occupe a interroger l'anneau,
//! sur un systeme qui compte ses cycles.
//!
//! # Ce que ce module etablit
//!
//!   * une file d'emission bornee des segments ENVOYES ET NON ACQUITTES ;
//!   * la mesure du RTT, avec l'algorithme de Karn -- un segment retransmis ne
//!     donne jamais d'echantillon, parce qu'on ne sait pas laquelle des deux
//!     copies a ete acquittee, et se tromper divise le RTO par deux a chaque
//!     perte ;
//!   * le calcul du RTO de la RFC 6298 : `SRTT`, `RTTVAR`, plancher, plafond,
//!     et doublement a chaque expiration ;
//!   * le comptage des ACK dupliques, donc la RETRANSMISSION RAPIDE : trois
//!     doublons valent une perte, et attendre le RTO complet pour s'en rendre
//!     compte est ce qui fait passer un transfert de une seconde a trente.
//!
//! # Ce que ce module ne fait pas
//!
//! Pas de controle de congestion. `cwnd` et `ssthresh` demandent de decider
//! quand REDUIRE le debit, et cette decision se prend sur des mesures qu'on n'a
//! pas encore. La file d'emission est ce qui rend cette suite possible ; la
//! faire sans elle serait un reglage, pas un algorithme.
//!
//! # Sans allocation PAR PAQUET, et sur le TAS et non la pile
//!
//! Une pile reseau qui alloue par paquet alloue depuis un gestionnaire
//! d'interruption, et une allocation qui descend dans le backing global y coute
//! plus cher que le paquet ne rapporte. La file reste donc de taille fixe et
//! n'alloue rien apres l'ouverture de la connexion.
//!
//! Elle vit en revanche sur le TAS, et cette correction n'est pas cosmetique.
//! `SEGMENTS_MAX` segments de `CHARGE_MAX` octets font quatre-vingt-treize
//! kibioctets. Tant que la file etait un tableau EN LIGNE, `Emission` faisait
//! cette taille, et `tcp::fetch` -- qui en pose une sur sa pile -- reservait
//! une trame de quatre-vingt-dix-sept kibioctets.
//!
//! La pile noyau d'une tache en fait SOIXANTE-QUATRE. Le prologue de `fetch`
//! sortait donc `RSP` de la pile AVANT d'executer la moindre instruction du
//! corps, puis la remise a zero de la file ecrivait trente kibioctets dans ce
//! qui precede la pile en memoire. Le symptome est un DOUBLE FAULT : la
//! premiere faute survient sur une pile qui n'existe plus, et le processeur ne
//! peut plus empiler de quoi la traiter.
//!
//! Une seule allocation, a l'ouverture de la connexion, suffit a l'eviter.
//! `tools/mesure-pile-noyau.py` mesure la trame et le refuse si elle revient.

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// Segments en vol suivis simultanement.
///
/// Borne la memoire ET la fenetre d'emission : au-dela, l'emetteur attend un
/// acquittement plutot que de gonfler une file que personne ne draine.
pub const SEGMENTS_MAX: usize = 64;

/// Octets d'un segment retenus pour une eventuelle retransmission.
pub const CHARGE_MAX: usize = 1460;

/// RTO plancher, en millisecondes (RFC 6298 recommande 1 s ; 200 ms convient a
/// un lien local ou SLIRP, ou attendre une seconde est une eternite).
pub const RTO_MIN_MS: u64 = 200;
/// RTO plafond. Au-dela, la connexion est morte, pas lente.
pub const RTO_MAX_MS: u64 = 60_000;
/// RTO initial, avant tout echantillon de RTT (RFC 6298, section 2.1).
pub const RTO_INITIAL_MS: u64 = 1_000;
/// ACK dupliques valant une perte.
pub const DOUBLONS_POUR_RETRANSMISSION: u32 = 3;
/// Retransmissions consecutives d'un meme segment avant abandon.
pub const RETRANSMISSIONS_MAX: u32 = 8;

/// Un segment envoye et pas encore acquitte.
#[derive(Clone, Copy)]
pub struct SegmentEnVol {
    pub seq: u32,
    pub longueur: u16,
    /// Consomme un numero de sequence sans porter d'octet (SYN, FIN).
    pub controle: bool,
    /// Instant d'emission, en millisecondes.
    pub envoye_ms: u64,
    /// Prochaine expiration.
    pub echeance_ms: u64,
    pub retransmissions: u32,
    pub occupe: bool,
    pub octets: [u8; CHARGE_MAX],
}

impl SegmentEnVol {
    const fn vide() -> Self {
        Self {
            seq: 0,
            longueur: 0,
            controle: false,
            envoye_ms: 0,
            echeance_ms: 0,
            retransmissions: 0,
            occupe: false,
            octets: [0u8; CHARGE_MAX],
        }
    }

    /// Numeros de sequence consommes par ce segment.
    #[inline]
    pub const fn consomme(&self) -> u32 {
        if self.controle { self.longueur as u32 + 1 } else { self.longueur as u32 }
    }

    /// Premier numero de sequence APRES ce segment.
    #[inline]
    pub const fn fin(&self) -> u32 {
        self.seq.wrapping_add(self.consomme())
    }

    pub fn charge(&self) -> &[u8] {
        &self.octets[..self.longueur as usize]
    }
}

/// Ce qu'une expiration demande a l'appelant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiration {
    /// Rien a faire pour l'instant.
    Rien,
    /// Renvoyer ce segment (indice dans la file).
    Retransmettre(usize),
    /// Ce segment a ete renvoye trop de fois : la connexion est perdue.
    Abandon(usize),
}

/// Ce qu'un appel a `Emission::renvoie` a fait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Renvoi {
    /// Segments re-emis (tentes : la trame peut ne pas etre partie).
    pub renvoyes: u32,
    /// Une retransmission rapide a eu lieu.
    pub rapide: bool,
    /// Un segment a epuise ses essais : la connexion est perdue.
    pub abandon: bool,
}

/// Ce que demande une fenetre close ([`Emission::sonde`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sonde { Rien, Envoie, Abandon }

/// L'etat d'emission d'une connexion.
pub struct Emission {
    /// La file, sur le TAS. Voir l'en-tete du module : en ligne, elle faisait
    /// d'`Emission` un objet de quatre-vingt-treize kibioctets, et de toute
    /// pile qui en portait une une pile debordee.
    file: Box<[SegmentEnVol]>,
    /// Plus petit numero de sequence non acquitte.
    pub snd_una: u32,
    /// Prochain numero de sequence a emettre.
    pub snd_nxt: u32,

    /// RTT lisse, en millisecondes. Zero = aucun echantillon.
    srtt_ms: u64,
    /// Variation du RTT.
    rttvar_ms: u64,
    /// Delai de retransmission courant.
    rto_ms: u64,

    /// Dernier ACK recu, pour compter les doublons.
    dernier_ack: u32,
    doublons: u32,
    /// Dernier renvoi rapide.
    rapide_ms: u64,

    /// BOUCHAUD_TCP_FENETRE_DU_PAIR_V1 : la place qu'il annonce, et le premier
    /// numero qu'il ne peut pas encore recevoir.
    fenetre: u32,
    bord: u32,
    /// Des octets attendent que sa fenetre s'ouvre.
    retenue: bool,
    /// Prochaine sonde (0 : pas armee), son pas, celles restees sans reponse.
    sonde_ms: u64,
    sonde_pas_ms: u64,
    sondes_muettes: u32,

    // --- mesures ---
    pub segments_emis: u64,
    pub segments_retransmis: u64,
    pub retransmissions_rapides: u64,
    pub expirations: u64,
    pub echantillons_rtt: u64,
    pub echantillons_ecartes_karn: u64,
    pub refus_file_pleine: u64,
}

impl Default for Emission {
    fn default() -> Self { Self::neuve(0) }
}

impl Emission {
    /// Ouvre un etat d'emission.
    ///
    /// N'est plus `const` : la file est allouee. C'est l'unique allocation de
    /// toute la vie de la connexion -- le chemin par paquet n'en fait aucune.
    pub fn neuve(isn: u32) -> Self {
        Self {
            file: vec![SegmentEnVol::vide(); SEGMENTS_MAX].into_boxed_slice(),
            snd_una: isn,
            snd_nxt: isn,
            srtt_ms: 0,
            rttvar_ms: 0,
            rto_ms: RTO_INITIAL_MS,
            dernier_ack: isn,
            doublons: 0,
            rapide_ms: 0,
            fenetre: 65_535,
            bord: isn.wrapping_add(65_535),
            retenue: false,
            sonde_ms: 0,
            sonde_pas_ms: 0,
            sondes_muettes: 0,
            segments_emis: 0,
            segments_retransmis: 0,
            retransmissions_rapides: 0,
            expirations: 0,
            echantillons_rtt: 0,
            echantillons_ecartes_karn: 0,
            refus_file_pleine: 0,
        }
    }

    #[inline]
    pub const fn rto_ms(&self) -> u64 { self.rto_ms }
    #[inline]
    pub const fn srtt_ms(&self) -> u64 { self.srtt_ms }
    #[inline]
    pub const fn rttvar_ms(&self) -> u64 { self.rttvar_ms }

    /// Segments encore en vol.
    pub fn en_vol(&self) -> usize {
        self.file.iter().filter(|s| s.occupe).count()
    }

    pub fn vide(&self) -> bool { self.en_vol() == 0 }

    pub fn segment(&self, index: usize) -> Option<&SegmentEnVol> {
        self.file.get(index).filter(|s| s.occupe)
    }

    /// Enregistre un segment qui vient de partir.
    ///
    /// Rend l'indice dans la file, ou `None` si elle est pleine. Un `None` ne
    /// doit PAS etre traite comme un envoi reussi : le segment ne serait jamais
    /// retransmis, et la perte serait silencieuse.
    pub fn enregistre(
        &mut self,
        seq: u32,
        charge: &[u8],
        controle: bool,
        maintenant_ms: u64,
    ) -> Option<usize> {
        if charge.len() > CHARGE_MAX {
            return None;
        }
        let Some(index) = self.file.iter().position(|s| !s.occupe) else {
            self.refus_file_pleine += 1;
            return None;
        };
        let segment = &mut self.file[index];
        segment.seq = seq;
        segment.longueur = charge.len() as u16;
        segment.controle = controle;
        segment.envoye_ms = maintenant_ms;
        segment.echeance_ms = maintenant_ms.saturating_add(self.rto_ms);
        segment.retransmissions = 0;
        segment.occupe = true;
        segment.octets[..charge.len()].copy_from_slice(charge);
        let fin = segment.fin();
        if seq_apres_ou_egal(fin, self.snd_nxt) {
            self.snd_nxt = fin;
        }
        self.segments_emis += 1;
        Some(index)
    }

    /// Traite un acquittement cumulatif.
    ///
    /// Rend `true` si l'ACK a fait avancer la fenetre. Un ACK qui n'avance pas
    /// ET qui repete le precedent est un DOUBLON, et trois doublons valent une
    /// perte : c'est ce que `retransmission_rapide` rendra alors.
    pub fn acquitte(&mut self, ack: u32, maintenant_ms: u64) -> bool {
        // Un ACK qui remonte dans le passe vient d'un segment reordonne ou
        // d'un pair confus. Le suivre ferait reculer la fenetre.
        if seq_avant(ack, self.snd_una) {
            return false;
        }
        if ack == self.dernier_ack && ack == self.snd_una {
            self.doublons += 1;
            return false;
        }

        let avance = seq_avant(self.snd_una, ack);
        self.dernier_ack = ack;
        if !avance {
            return false;
        }
        self.doublons = 0;
        self.snd_una = ack;

        for index in 0..SEGMENTS_MAX {
            let segment = self.file[index];
            if !segment.occupe {
                continue;
            }
            if !seq_apres_ou_egal(ack, segment.fin()) {
                continue;
            }
            // ALGORITHME DE KARN : un segment retransmis ne donne aucun
            // echantillon. On ne sait pas laquelle des deux copies a ete
            // acquittee ; prendre la plus recente diviserait le RTO par deux a
            // chaque perte, exactement quand il faut l'augmenter.
            if segment.retransmissions == 0 {
                self.echantillon_rtt(maintenant_ms.saturating_sub(segment.envoye_ms));
            } else {
                self.echantillons_ecartes_karn += 1;
            }
            self.file[index].occupe = false;
        }
        true
    }

    /// Les ACK dupliques accumules depuis le dernier progres.
    #[inline]
    pub const fn doublons(&self) -> u32 { self.doublons }

    /// Faut-il retransmettre sans attendre le RTO ?
    ///
    /// Trois ACK dupliques disent que le pair recoit des segments mais qu'il
    /// lui manque celui qu'on attend. Attendre le RTO complet pour s'en rendre
    /// compte est ce qui fait passer un transfert d'une seconde a trente.
    pub fn retransmission_rapide(&mut self) -> Option<usize> {
        if self.doublons < DOUBLONS_POUR_RETRANSMISSION {
            return None;
        }
        let cible = self.snd_una;
        let index = self
            .file
            .iter()
            .position(|s| s.occupe && s.seq == cible)?;
        self.doublons = 0;
        self.retransmissions_rapides += 1;
        Some(index)
    }

    /// Un segment est-il expire ?
    ///
    /// Rend le PLUS ANCIEN expire : retransmettre dans le desordre ferait
    /// compter au pair des doublons qui n'en sont pas.
    pub fn expire(&mut self, maintenant_ms: u64) -> Expiration {
        let mut choisi: Option<usize> = None;
        let mut plus_ancienne = u64::MAX;
        for (index, segment) in self.file.iter().enumerate() {
            if !segment.occupe || maintenant_ms < segment.echeance_ms {
                continue;
            }
            if segment.echeance_ms < plus_ancienne {
                plus_ancienne = segment.echeance_ms;
                choisi = Some(index);
            }
        }
        let Some(index) = choisi else { return Expiration::Rien };
        if self.file[index].retransmissions >= RETRANSMISSIONS_MAX {
            return Expiration::Abandon(index);
        }
        Expiration::Retransmettre(index)
    }

    /// Note qu'un segment vient d'etre renvoye.
    ///
    /// Double le RTO -- le repli exponentiel de la RFC 6298 -- et rearme
    /// l'echeance. Le doublement est ce qui empeche une pile de participer a un
    /// effondrement de congestion en insistant.
    pub fn note_retransmission(&mut self, index: usize, maintenant_ms: u64) {
        if index >= SEGMENTS_MAX || !self.file[index].occupe {
            return;
        }
        self.rto_ms = (self.rto_ms.saturating_mul(2)).min(RTO_MAX_MS);
        let segment = &mut self.file[index];
        segment.retransmissions += 1;
        segment.echeance_ms = maintenant_ms.saturating_add(self.rto_ms);
        self.segments_retransmis += 1;
        self.expirations += 1;
    }

    /// Un echantillon de RTT. RFC 6298, section 2.
    fn echantillon_rtt(&mut self, mesure_ms: u64) {
        let mesure = mesure_ms.max(1);
        if self.srtt_ms == 0 {
            self.srtt_ms = mesure;
            self.rttvar_ms = mesure / 2;
        } else {
            // RTTVAR = 3/4 RTTVAR + 1/4 |SRTT - R|
            let ecart = self.srtt_ms.abs_diff(mesure);
            self.rttvar_ms = (self.rttvar_ms * 3 + ecart) / 4;
            // SRTT = 7/8 SRTT + 1/8 R
            self.srtt_ms = (self.srtt_ms * 7 + mesure) / 8;
        }
        self.echantillons_rtt += 1;
        self.recalcule_rto();
    }

    fn recalcule_rto(&mut self) {
        // RTO = SRTT + max(G, 4 * RTTVAR), borne.
        let rto = self.srtt_ms.saturating_add(self.rttvar_ms.saturating_mul(4).max(1));
        self.rto_ms = rto.clamp(RTO_MIN_MS, RTO_MAX_MS);
    }

    /// Traite l'ACK porte par un segment entrant.
    ///
    /// BOUCHAUD_TCP_SOCKETS_FIABLES_V1 : un segment qui PORTE DES DONNEES et
    /// repete l'ACK n'est pas un doublon (RFC 5681, section 2). Le pair qui
    /// envoie une reponse en dix segments les estampille tous du meme ACK ;
    /// les compter declencherait une retransmission rapide a chaque page.
    /// Seuls les ACK purs comptent comme doublons. Un segment de donnees qui
    /// AVANCE l'ACK acquitte normalement.
    pub fn acquitte_segment(&mut self, ack: u32, porte_donnees: bool, maintenant_ms: u64) -> bool {
        if porte_donnees && !seq_avant(self.snd_una, ack) {
            return false;
        }
        self.acquitte(ack, maintenant_ms)
    }

    /// Traite l'ACK d'un segment entrant ET la place qu'il annonce, en octets.
    ///
    /// Vu le 30 decembre 2026 : nous envoyions 64 segments a un telephone qui
    /// lisait lentement, sans regarder sa fenetre. Il jetait l'excedent en
    /// repetant son ACK ; pris pour des pertes, ces ACK faisaient renvoyer huit
    /// fois le meme segment en quelques millisecondes, puis tout abandonner.
    /// N'est un doublon (RFC 5681) que l'ACK qui n'annonce rien de neuf pendant
    /// que des octets sont en vol.
    pub fn recoit(&mut self, ack: u32, porte_donnees: bool, fenetre: u32, maintenant_ms: u64) -> bool {
        let compte = seq_avant(self.snd_una, ack) || (fenetre == self.fenetre && !self.vide());
        let avance = compte && self.acquitte_segment(ack, porte_donnees, maintenant_ms);
        if !seq_avant(ack, self.snd_una) { self.annonce(ack, fenetre); }
        avance
    }

    /// Le pair peut recevoir `fenetre` octets a partir de `ack`.
    pub fn annonce(&mut self, ack: u32, fenetre: u32) {
        self.fenetre = fenetre;
        self.bord = ack.wrapping_add(fenetre);
        self.sondes_muettes = 0;
    }

    fn place(&self) -> usize { (self.bord.wrapping_sub(self.snd_nxt) as i32).max(0) as usize }

    /// Taille du prochain segment, quand il reste `reste` octets a envoyer. Zero :
    /// attendre. Un bout de segment ne part que si rien d'autre n'est en vol :
    /// sinon une fenetre qui s'entrouvre donnerait une pluie de miettes.
    pub fn permis(&self, mss: usize, reste: usize) -> usize {
        let (voulu, place) = (mss.min(reste), self.place());
        if !self.a_de_la_place() { 0 } else if place >= voulu { voulu } else if self.vide() { place } else { 0 }
    }

    /// L'appelant a, ou n'a plus, d'octets que [`Self::permis`] refuse.
    pub fn retient(&mut self, oui: bool) { self.retenue = oui; }

    /// Le pair a dit n'avoir plus de place, et rien n'est en vol.
    pub fn pair_plein(&self) -> bool { self.retenue && self.place() == 0 && self.vide() }

    /// Fenetre close, plus rien en vol : l'annonce de sa reouverture a pu se
    /// perdre, et chacun attendrait l'autre. On la redemande (RFC 9293, 3.8.6.1),
    /// sans fin tant qu'il repond.
    pub fn sonde(&mut self, maintenant_ms: u64) -> Sonde {
        if !self.pair_plein() { self.sonde_ms = 0; return Sonde::Rien; }
        if self.sonde_ms == 0 {
            (self.sonde_pas_ms, self.sondes_muettes) = (self.rto_ms, 0);
        } else if maintenant_ms < self.sonde_ms {
            return Sonde::Rien;
        } else if self.sondes_muettes >= RETRANSMISSIONS_MAX {
            return Sonde::Abandon;
        } else {
            self.sondes_muettes += 1;
            self.sonde_pas_ms = (self.sonde_pas_ms * 2).min(RTO_MAX_MS);
            self.sonde_ms = maintenant_ms + self.sonde_pas_ms;
            return Sonde::Envoie;
        }
        self.sonde_ms = maintenant_ms + self.sonde_pas_ms;
        Sonde::Rien
    }

    /// Renvoie ce qui doit l'etre a `maintenant_ms`, par `emet(seq, charge)`.
    ///
    /// D'abord la retransmission rapide (trois ACK purs dupliques) : le pair
    /// recoit, il lui manque un trou, et le RTO n'est PAS double -- ce n'est
    /// pas une congestion. Ensuite les expirations : TOUS les segments
    /// expires repartent, dans l'ordre des numeros de sequence, et le RTO ne
    /// double qu'UNE fois pour cette expiration. Le doubler par segment ferait
    /// passer trois pertes simultanees d'une seconde a huit.
    ///
    /// `emet` rend `false` si la trame n'est pas partie (ARP a refaire,
    /// anneau plein) : le segment reste en file et repartira a la prochaine
    /// echeance. C'est precisement le cas qu'aucun code ne couvrait.
    pub fn renvoie<F: FnMut(u32, &[u8]) -> bool>(&mut self, maintenant_ms: u64, mut emet: F) -> Renvoi {
        let mut bilan = Renvoi::default();

        // Une perte donne un ACK repete par segment arrive apres elle : jusqu'a
        // 63. Un seul renvoi y repond ; le suivant laisse a celui-ci le temps
        // d'arriver, sinon les huit essais partaient dans le meme aller-retour.
        let patience = RTO_MIN_MS.max(self.srtt_ms);
        let rapide = self.retransmission_rapide()
            .filter(|&i| self.file[i].retransmissions == 0 || maintenant_ms.saturating_sub(self.rapide_ms) >= patience);
        if let Some(index) = rapide {
            self.rapide_ms = maintenant_ms;
            // Revue #338 : la retransmission rapide est bornee comme le RTO.
            // Des ACK dupliques entretenus repoussaient sinon l'echeance a
            // chaque renvoi, et l'abandon (ETIMEDOUT) n'arrivait jamais.
            if self.file[index].retransmissions >= RETRANSMISSIONS_MAX {
                bilan.abandon = true;
                return bilan;
            }
            let segment = &mut self.file[index];
            emet(segment.seq, &segment.octets[..segment.longueur as usize]);
            segment.retransmissions += 1;
            segment.echeance_ms = maintenant_ms.saturating_add(self.rto_ms);
            self.segments_retransmis += 1;
            bilan.renvoyes += 1;
            bilan.rapide = true;
        }

        // Les expires, tries par numero de sequence relatif a `snd_una`.
        let mut expires = [0usize; SEGMENTS_MAX];
        let mut nombre = 0usize;
        for (index, segment) in self.file.iter().enumerate() {
            if segment.occupe && maintenant_ms >= segment.echeance_ms {
                if segment.retransmissions >= RETRANSMISSIONS_MAX {
                    bilan.abandon = true;
                    return bilan;
                }
                expires[nombre] = index;
                nombre += 1;
            }
        }
        if nombre == 0 {
            return bilan;
        }
        let base = self.snd_una;
        expires[..nombre].sort_unstable_by_key(|&i| self.file[i].seq.wrapping_sub(base));

        self.rto_ms = (self.rto_ms.saturating_mul(2)).min(RTO_MAX_MS);
        self.expirations += 1;
        for &index in &expires[..nombre] {
            let segment = &mut self.file[index];
            emet(segment.seq, &segment.octets[..segment.longueur as usize]);
            segment.retransmissions += 1;
            self.segments_retransmis += 1;
            bilan.renvoyes += 1;
        }
        // Revue #338 : UN temporisateur par connexion (RFC 6298, section 5).
        // Toute la volee en vol est rearmee sur la meme echeance. Avec des
        // echeances par segment, une volee emise a quelques millisecondes
        // d'ecart expirait en autant de passes de pompe, et chacune doublait
        // le RTO : neuf segments a 2 ms d'ecart le portaient de 1 s a 60 s.
        let echeance = maintenant_ms.saturating_add(self.rto_ms);
        for segment in self.file.iter_mut().filter(|s| s.occupe) {
            segment.echeance_ms = echeance;
        }
        bilan
    }

    /// Reste-t-il une place dans la file ? Sans place, un emetteur doit
    /// attendre un acquittement : envoyer sans enregistrer serait renoncer a
    /// renvoyer.
    pub fn a_de_la_place(&self) -> bool {
        self.file.iter().any(|s| !s.occupe)
    }

    /// Combien de temps attendre avant la prochaine echeance.
    ///
    /// C'est ce qui remplace le busy-poll a duree fixe : on dort exactement
    /// jusqu'a ce qu'il y ait quelque chose a faire, et pas huit secondes
    /// choisies parce qu'on ne savait pas.
    pub fn attente_ms(&self, maintenant_ms: u64) -> Option<u64> {
        self.file
            .iter()
            .filter(|s| s.occupe)
            .map(|s| s.echeance_ms.saturating_sub(maintenant_ms))
            .min()
    }
}

/// `a` est-il strictement avant `b` dans l'espace circulaire des numeros de
/// sequence ?
///
/// La comparaison signee sur la difference est la seule correcte : les numeros
/// bouclent a 2^32, et `a < b` en non signe se trompe des qu'une connexion
/// traverse ce point.
#[inline]
pub fn seq_avant(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

#[inline]
pub fn seq_apres_ou_egal(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) >= 0
}

// --- Compteurs globaux -------------------------------------------------------

static TCP_RETRANSMISSIONS: AtomicU64 = AtomicU64::new(0);
static TCP_RETRANSMISSIONS_RAPIDES: AtomicU64 = AtomicU64::new(0);
static TCP_ECHANTILLONS_RTT: AtomicU64 = AtomicU64::new(0);
static TCP_SRTT_DERNIER_MS: AtomicU64 = AtomicU64::new(0);
static TCP_RTO_DERNIER_MS: AtomicU64 = AtomicU64::new(0);
/// TOURS d'attente active : un tour vaut mille instructions `pause`,
/// donc quelques microsecondes, pas une milliseconde.
///
/// C'est le chiffre que le chantier 9 doit faire baisser. Il n'existait pas :
/// le busy-poll etait une constante de huit secondes dans une boucle, et rien
/// ne disait combien de temps on y restait reellement.
static TCP_BUSY_POLL_TOURS: AtomicU64 = AtomicU64::new(0);
static TCP_ATTENTES_DORMIES: AtomicU64 = AtomicU64::new(0);

// BOUCHAUD_C13_RTT_DE_POIGNEE_V1
//
// LA SONDE RESEAU QUI NE MESURAIT RIEN
// ------------------------------------
// Le journal d'une session de navigateur rend, invariablement :
//
//     [NET-TCP] retransmissions=0 echantillons_rtt=0 srtt_ms=0 rto_ms=0
//
// `rto_ms=0` est le detail qui trahit tout le reste : `Emission::neuf` part de
// `RTO_INITIAL_MS`, jamais de zero. Un zero ici ne veut donc pas dire « RTO
// nul », il veut dire que `note_connexion` n'a JAMAIS ete appelee. On ne
// pouvait rien conclure du reseau depuis cette trace -- ni pour l'accuser, ni
// pour l'innocenter.
//
// La raison : cet estimateur vit dans `tcp::fetch`, le recuperateur HTTP du
// noyau. Or un navigateur ring 3 n'y passe pas. Ses sockets descendent par
// `sys_connect` -> `TcpConn::connect`, un chemin qui n'a ni suivi de segments,
// ni estimation de RTT. La sonde etait branchee sur le code que Ladybird
// n'execute pas.
//
// Ce qui est mesurable sur CE chemin, et qui est mesure ici : la poignee de
// main. L'intervalle entre le SYN et son SYN-ACK est un aller-retour complet
// sur le chemin reseau -- la definition meme du RTT, et la premiere chose
// qu'un navigateur paie a chaque connexion.
//
// L'algorithme de Karn s'applique tel quel : `TcpConn::connect` retransmet son
// SYN jusqu'a cinq fois, et si le SYN-ACK arrive apres une retransmission on
// ne sait pas AUQUEL des SYN il repond. L'echantillon est alors ecarte, et
// seule la perte est comptee.
//
// Ce qui est publie est ce qui est exactement maintenable sous concurrence :
// un minimum, un maximum, une somme et un compte -- tous par operation
// atomique unique, donc sans mise a jour perdue quand deux coeurs ouvrent une
// connexion en meme temps. Une moyenne lissee a la RFC 6298 aurait demande de
// lire-modifier-ecrire deux valeurs liees, et un RTO global n'aurait de toute
// facon aucun sens : le RTO est une commande par connexion, pas une
// statistique. Le minimum et le maximum disent d'ailleurs plus que ne dirait
// une moyenne : ils montrent la DISPERSION, c'est-a-dire ce qui distingue un
// lien lent d'un lien irregulier.

static TCP_POIGNEES: AtomicU64 = AtomicU64::new(0);
static TCP_SYN_RETRANSMIS: AtomicU64 = AtomicU64::new(0);
/// `u64::MAX` = aucun echantillon. Zero serait un minimum plausible.
static TCP_RTT_MIN_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static TCP_RTT_MAX_MS: AtomicU64 = AtomicU64::new(0);
static TCP_RTT_SOMME_MS: AtomicU64 = AtomicU64::new(0);

/// Une poignee de main achevee ou abandonnee.
///
/// `rtt_ms` vaut `None` quand l'echantillon est ambigu au sens de Karn -- le
/// SYN a ete retransmis -- ou quand la connexion a echoue. `syn_retransmis`
/// compte les SYN renvoyes, qu'il y ait eu echantillon ou non : c'est un signal
/// de PERTE, et il vaut d'etre compte meme quand la mesure ne l'est pas.
pub fn note_poignee(rtt_ms: Option<u64>, syn_retransmis: u64) {
    TCP_POIGNEES.fetch_add(1, Ordering::Relaxed);
    if syn_retransmis != 0 {
        TCP_SYN_RETRANSMIS.fetch_add(syn_retransmis, Ordering::Relaxed);
    }
    let Some(rtt) = rtt_ms else { return };
    TCP_ECHANTILLONS_RTT.fetch_add(1, Ordering::Relaxed);
    TCP_RTT_SOMME_MS.fetch_add(rtt, Ordering::Relaxed);
    TCP_RTT_MIN_MS.fetch_min(rtt, Ordering::Relaxed);
    TCP_RTT_MAX_MS.fetch_max(rtt, Ordering::Relaxed);
}

/// poignees, SYN retransmis, RTT min, RTT max, RTT moyen -- tous en ms.
///
/// Sans aucun echantillon, les trois RTT valent zero : c'est le meme « rien a
/// dire » que le compte d'echantillons annonce deja, pas un RTT nul.
pub fn stats_poignee() -> (u64, u64, u64, u64, u64) {
    let poignees = TCP_POIGNEES.load(Ordering::Relaxed);
    let syn = TCP_SYN_RETRANSMIS.load(Ordering::Relaxed);
    let minimum = TCP_RTT_MIN_MS.load(Ordering::Relaxed);
    let maximum = TCP_RTT_MAX_MS.load(Ordering::Relaxed);
    let somme = TCP_RTT_SOMME_MS.load(Ordering::Relaxed);
    let compte = TCP_ECHANTILLONS_RTT.load(Ordering::Relaxed);
    if compte == 0 || minimum == u64::MAX {
        return (poignees, syn, 0, 0, 0);
    }
    (poignees, syn, minimum, maximum, somme / compte)
}

pub fn note_connexion(emission: &Emission, busy_poll_tours: u64, attentes_dormies: u64) {
    TCP_RETRANSMISSIONS.fetch_add(emission.segments_retransmis, Ordering::Relaxed);
    TCP_RETRANSMISSIONS_RAPIDES
        .fetch_add(emission.retransmissions_rapides, Ordering::Relaxed);
    TCP_ECHANTILLONS_RTT.fetch_add(emission.echantillons_rtt, Ordering::Relaxed);
    TCP_SRTT_DERNIER_MS.store(emission.srtt_ms, Ordering::Relaxed);
    TCP_RTO_DERNIER_MS.store(emission.rto_ms, Ordering::Relaxed);
    TCP_BUSY_POLL_TOURS.fetch_add(busy_poll_tours, Ordering::Relaxed);
    TCP_ATTENTES_DORMIES.fetch_add(attentes_dormies, Ordering::Relaxed);
}

/// retransmissions, rapides, echantillons RTT, SRTT, RTO, tours de busy-poll, sommeils
pub fn stats() -> (u64, u64, u64, u64, u64, u64, u64) {
    (
        TCP_RETRANSMISSIONS.load(Ordering::Relaxed),
        TCP_RETRANSMISSIONS_RAPIDES.load(Ordering::Relaxed),
        TCP_ECHANTILLONS_RTT.load(Ordering::Relaxed),
        TCP_SRTT_DERNIER_MS.load(Ordering::Relaxed),
        TCP_RTO_DERNIER_MS.load(Ordering::Relaxed),
        TCP_BUSY_POLL_TOURS.load(Ordering::Relaxed),
        TCP_ATTENTES_DORMIES.load(Ordering::Relaxed),
    )
}

// BOUCHAUD_TCP_SOCKETS_FIABLES_V1 -- LE CHEMIN DES SOCKETS D'ANNEAU 3.
//
// `retransmissions=0 rto_ms=0` dans `[NET-TCP]` ne parlait que de `tcp::fetch`.
// Le TCP de Ladybird (`TcpConn`) n'avait ni file ni renvoi : une trame qui ne
// partait pas -- entree ARP expiree, anneau plein -- etait perdue sans trace,
// et la connexion attendait l'echeance d'inactivite du serveur. Ces compteurs
// disent desormais ce qui se passe sur CE chemin, au moment ou cela arrive.
static SOCK_NON_PARTIS: AtomicU64 = AtomicU64::new(0);
static SOCK_RENVOIS: AtomicU64 = AtomicU64::new(0);
static SOCK_RENVOIS_RAPIDES: AtomicU64 = AtomicU64::new(0);
static SOCK_ABANDONS: AtomicU64 = AtomicU64::new(0);
static SOCK_FILE_PLEINE: AtomicU64 = AtomicU64::new(0);

/// Une trame de donnees n'est pas partie a sa premiere emission.
pub fn note_socket_non_parti() {
    SOCK_NON_PARTIS.fetch_add(1, Ordering::Relaxed);
}

/// Bilan d'un passage de `Emission::renvoie` sur une socket.
pub fn note_socket_renvoi(bilan: &Renvoi) {
    if bilan.renvoyes != 0 {
        SOCK_RENVOIS.fetch_add(bilan.renvoyes as u64, Ordering::Relaxed);
    }
    if bilan.rapide {
        SOCK_RENVOIS_RAPIDES.fetch_add(1, Ordering::Relaxed);
    }
    if bilan.abandon {
        SOCK_ABANDONS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Un emetteur a trouve la file pleine (64 segments non acquittes).
pub fn note_socket_file_pleine() {
    SOCK_FILE_PLEINE.fetch_add(1, Ordering::Relaxed);
}

/// non partis, renvois, renvois rapides, abandons, files pleines.
pub fn stats_sockets() -> (u64, u64, u64, u64, u64) {
    (
        SOCK_NON_PARTIS.load(Ordering::Relaxed),
        SOCK_RENVOIS.load(Ordering::Relaxed),
        SOCK_RENVOIS_RAPIDES.load(Ordering::Relaxed),
        SOCK_ABANDONS.load(Ordering::Relaxed),
        SOCK_FILE_PLEINE.load(Ordering::Relaxed),
    )
}
