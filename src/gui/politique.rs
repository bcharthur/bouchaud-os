//! Quand le compositeur doit-il travailler, et quand peut-il dormir.
//!
//! Module de politique pure : aucune I/O, aucun état global. Les échéances du
//! bureau sont calculées à partir de dates et de booléens.

/// Période minimale entre deux trames composées, en millisecondes.
///
/// # Pourquoi huit, et non seize
///
/// Seize millisecondes plafonnaient le bureau à soixante-deux images par
/// seconde : même en bougeant la souris sans arrêt, le compositeur refusait
/// de composer plus vite, et le relevé physique le montre — le journal de vol
/// du 13 septembre ne contient qu'un réveil de composition toutes les seize
/// millisecondes, pas un de plus.
///
/// Depuis que les pages du framebuffer sont en écriture combinée, une
/// présentation coûte une médiane de 0,00 ms et un p99 de 2,38 ms pour les
/// rectangles endommagés réels (41 000 pixels en moyenne, et non deux
/// millions). Le plafond n'était plus une protection, seulement un plafond.
///
/// Huit millisecondes, soit cent vingt images par seconde **quand il y a
/// quelque chose à dessiner**. Au repos, le compositeur continue de dormir :
/// composer une image identique à la précédente cent vingt fois par seconde
/// ne se voit pas et chauffe la machine.
// Product M1.1 A/B: the Stage2 reference-desktop is single-vCPU by default.
// GUI composition is a non-preemptible kernel thread (see window_manager.rs).
// Give HID/WebContent opportunities to run by bounding GUI composition to
// ~60 Hz. This is a CPU CONTENTION EXPERIMENT, not proof of better FPS.
// Non-Stage2 profiles keep the original 8ms policy.
#[cfg(feature = "reference-desktop")]
pub const PERIODE_TRAME_MS: u64 = 16;
#[cfg(not(feature = "reference-desktop"))]
pub const PERIODE_TRAME_MS: u64 = 8;

/// BOUCHAUD_ATELIER_CADENCE_PHASE_V1 : la cadence de composition EXACTE, en
/// millihertz, que `gui::cadence` tient sur une grille en nanosecondes.
/// `PERIODE_TRAME_MS` (16 ms entieres) donnait 62,5 Hz, et non 60 : sur un
/// ecran a 60 Hz, deux trames et demie par seconde n'etaient jamais vues.
/// La frequence de l'ecran n'est pas lue sur le GOP : 60 Hz est l'hypothese
/// sure ; `BO_ATELIER_HZ=<30..240>` la remplace sur un ecran plus rapide.
#[cfg(feature = "reference-desktop")]
pub const FREQUENCE_TRAME_MHZ: u64 = 60_000;
#[cfg(not(feature = "reference-desktop"))]
pub const FREQUENCE_TRAME_MHZ: u64 = 120_000;

/// Rafraîchissement de l'horloge/indicateurs visibles quand quelque chose
/// change à la seconde (compteur de trames, moniteur).
pub const PERIODE_HORLOGE_MS: u64 = 1000;

/// BOUCHAUD_ATELIER2_REPOS_V1 : la barre n'affiche que HH:MM et l'état du lien.
/// Sans compteur à la seconde, le bureau ne se réveille que pour contrôler le
/// lien (jamais pour composer) et à la minute pleine. 1,5 s : sous le seuil de
/// 2 s du chien de garde du bureau (`watchdog_from_timer`), qui prend un
/// sommeil plus long pour un blocage.
pub const PERIODE_LIEN_MS: u64 = 1500;

/// Cadence d'animation de la jauge de chargement d'un client.
///
/// Elle ne redessine QUE la barre de titre et les trois premières lignes du
/// contenu (voir `window::zone_jauge`), jamais la fenêtre entière — et
/// seulement tant qu'une jauge est visible. Huit rafraîchissements par seconde
/// suffisent à faire avancer une barre de façon continue à l'œil ; la période
/// de trame en donnerait soixante pour rien.
///
/// BOUCHAUD_C13_JAUGE_DE_CHARGEMENT_V1
pub const PERIODE_JAUGE_MS: u64 = 125;

// BOUCHAUD_V16_2_TELEMETRY_CADENCE
//
// Le relevé détaillé produit plusieurs kilo-octets de diagnostics série. Sous
// TCG, COM1 est un périphérique I/O émulé : l'ancien relevé toutes les 5 s
// devenait lui-même une charge interactive et apparaissait dans les traces
// comme une longue tenue BKL hors syscall. 30 s conserve une photographie
// complète exploitable sans transformer le benchmark en générateur de logs.
pub const PERIODE_RELEVE_MS: u64 = 30_000;

// BOUCHAUD_GUI_CHAINE_ENTREE_LFB_V1
pub const DELAI_VEILLE_MS: u64 = 500;

/// Pleine réactivité après interaction avec un client muet.
pub const REACTIVITE_MUETTE_MS: u64 = 600;

/// Cadence de recomposition d'un client muet au repos.
///
/// # Pourquoi 200 ms n'etait plus le bon prix
///
/// Cette valeur a ete choisie quand une presentation plein ecran coutait
/// SOIXANTE-QUINZE millisecondes : le framebuffer du micrologiciel etait
/// decrit non cachable par les MTRR, et le bureau y ecrivait a cent dix
/// megaoctets par seconde. Cinq recompositions par seconde etaient alors tout
/// ce qu'on pouvait se permettre.
///
/// Le releve physique du 12 septembre 2026, depuis que les pages du
/// framebuffer sont en ecriture combinee, chiffre la meme operation :
///
/// ```text
///   1262 presentations,  mediane 0,00 ms,  p99 2,38 ms,  max 2,50 ms
///   temps total presente : 0,2 s sur 72 s de session
/// ```
///
/// Deux ordres de grandeur. A trente hertz, la recopie d'une surface de
/// 1918x950 et sa presentation tiennent dans quelques pour cent d'UN coeur,
/// sur une machine qui en a seize et qui en utilise neuf pour cent.
///
/// # Ce que cela change pour l'utilisateur
///
/// Un client qui n'annonce pas ses trames -- le navigateur, faute de parler le
/// protocole -- etait affiche a cinq images par seconde des qu'on cessait de
/// bouger la souris. Une page qui charge, une animation, un curseur de saisie
/// qui clignote : tout cela avancait par a-coups de deux cents millisecondes.
/// C'est ce que l'utilisateur decrit comme « extremement lent ».
///
/// # Ou en est-on, et pourquoi seize et non huit
///
/// La recomposition aveugle recopie la fenetre ENTIERE, faute de savoir ce
/// qui a change dedans : 1918x950 en quatre octets, soit 7,3 Mio par image.
/// A cent vingt hertz cela represente 875 Mio/s, pres de la moitie du debit
/// mesure vers le framebuffer -- payes en permanence, pour un navigateur qui
/// ne dit toujours pas ce qu'il redessine.
///
/// Seize millisecondes, soit soixante images par seconde au repos (deux fois
/// plus qu'avant), et cent vingt pendant les six cents millisecondes qui
/// suivent une entree, ou le plafond de trame s'applique seul. Le jour ou le
/// navigateur parlera le protocole, cette constante n'aura plus d'objet.
#[cfg(feature = "reference-desktop")]
pub const REPOS_MUET_MS: u64 = 32;
#[cfg(not(feature = "reference-desktop"))]
pub const REPOS_MUET_MS: u64 = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct Etat {
    pub maintenant_ms: u64,
    pub sale: bool,
    pub client_muet_visible: bool,
    pub horloge_visible: bool,
    pub derniere_trame_ms: u64,
    pub derniere_horloge_ms: u64,
    /// Période courante de l'horloge (0 : `PERIODE_HORLOGE_MS`).
    pub periode_horloge_ms: u64,
    pub dernier_releve_ms: u64,
    pub dernier_aveugle_ms: u64,
    pub derniere_entree_ms: u64,
    /// Une jauge de chargement est affichée quelque part.
    pub jauge_visible: bool,
    pub derniere_jauge_ms: u64,
}

impl Etat {
    pub fn periode_horloge(&self) -> u64 {
        if self.periode_horloge_ms == 0 { PERIODE_HORLOGE_MS } else { self.periode_horloge_ms }
    }

    pub fn periode_aveugle(&self) -> u64 {
        if self.maintenant_ms.wrapping_sub(self.derniere_entree_ms) < REACTIVITE_MUETTE_MS {
            PERIODE_TRAME_MS
        } else {
            REPOS_MUET_MS
        }
    }
}

pub fn prochaine_echeance(etat: &Etat) -> Option<u64> {
    let mut echeance: Option<u64> = None;
    let mut retiens = |date: u64| {
        echeance = Some(match echeance {
            Some(actuelle) => actuelle.min(date),
            None => date,
        });
    };

    if etat.sale {
        retiens(etat.derniere_trame_ms.wrapping_add(PERIODE_TRAME_MS));
    }
    if etat.horloge_visible {
        retiens(etat.derniere_horloge_ms.wrapping_add(etat.periode_horloge()));
    }
    if etat.client_muet_visible {
        retiens(etat.dernier_aveugle_ms.wrapping_add(etat.periode_aveugle()));
    }
    // Une jauge qui charge doit avancer, et une jauge terminée doit finir par
    // s'effacer : les deux sont des échéances que personne d'autre n'annonce.
    // Sans cette ligne, le compositeur dormait une seconde entière et la barre
    // avançait par à-coups d'un dixième.
    if etat.jauge_visible {
        retiens(etat.derniere_jauge_ms.wrapping_add(PERIODE_JAUGE_MS));
    }
    retiens(etat.dernier_releve_ms.wrapping_add(PERIODE_RELEVE_MS));

    echeance
}

pub fn doit_composer(etat: &Etat) -> bool {
    etat.sale
        && etat.maintenant_ms.wrapping_sub(etat.derniere_trame_ms) >= PERIODE_TRAME_MS
}

pub fn doit_recomposer_aveugle(etat: &Etat) -> bool {
    etat.client_muet_visible
        && etat.maintenant_ms.wrapping_sub(etat.dernier_aveugle_ms) >= etat.periode_aveugle()
}

pub fn doit_animer_jauge(etat: &Etat) -> bool {
    etat.jauge_visible
        && etat.maintenant_ms.wrapping_sub(etat.derniere_jauge_ms) >= PERIODE_JAUGE_MS
}

pub fn doit_rafraichir_horloge(etat: &Etat) -> bool {
    etat.horloge_visible
        && etat.maintenant_ms.wrapping_sub(etat.derniere_horloge_ms) >= etat.periode_horloge()
}

pub fn duree_sommeil_ms(etat: &Etat) -> Option<u64> {
    prochaine_echeance(etat).map(|date| date.saturating_sub(etat.maintenant_ms))
}

/// La scrutation appartient au fil USB quand il existe. Le bureau est reveille
/// par les rapports, sans minuterie concurrente a 2 ms. En cas d'echec de
/// creation du fil, conserver les echeances de secours, meme sans autre timer.
pub fn avec_scrutation_usb(
    date: Option<u64>, maintenant: u64, fil_actif: bool, hid: bool, ports: bool,
) -> Option<u64> {
    let periode = if fil_actif { None } else if hid { Some(2) }
        else if ports { Some(250) } else { None };
    match periode {
        Some(ms) => Some(date.unwrap_or(u64::MAX).min(maintenant.saturating_add(ms))),
        None => date,
    }
}

/// BOUCHAUD_CLIC_APPLICATION_OCCUPEE_V1 : ce qu'un client a recu du pointeur.
///
/// Un message non lu est remplace par le suivant, pour qu'une application lente
/// ne parcoure pas des positions perimees. Mais celui ou un bouton CHANGE ne
/// l'est jamais : une page occupee 650 ms a peindre lisait le relachement a la
/// place de l'appui, et le clic n'avait pas eu lieu.
#[derive(Clone, Copy, Default)]
pub struct FilPointeur { boutons: u32, simple_mouvement: bool }

impl FilPointeur {
    /// Le dernier message peut-il ceder sa place a celui-ci ?
    pub fn remplacable(&self, boutons: u32) -> bool { self.simple_mouvement && boutons == self.boutons }

    /// Un message de plus est parti.
    pub fn note(&mut self, boutons: u32) {
        *self = Self { boutons, simple_mouvement: boutons == self.boutons };
    }
}

/// BOUCHAUD_CLIC_PERDU_V1 : un appui entier, gauche ou droit, (enfonce PUIS relache)
/// tombe-t-il entre deux tours du bureau ?
///
/// Le bureau lit l'ETAT du bouton a chaque tour : un clic de 40 ms qui
/// commence et finit pendant une trame longue (600 ms sous TCG charge) n'y
/// apparaissait jamais. Le pilote compte desormais les fronts montants
/// (`mouse::appuis_gauche`, `appuis_droit`) ; si le compteur a avance alors que le bouton
/// n'est vu enfonce ni maintenant ni au tour precedent, l'appui est rejoue
/// pour un tour, au point courant. Le tour suivant voit le bouton relache :
/// le clic est complet. Un appui deja vu (front observe, ou bouton maintenu)
/// n'est jamais rejoue.
pub fn appui_a_rejouer(appuis: u64, appuis_vus: u64, enfonce: bool, enfonce_avant: bool) -> bool {
    appuis != appuis_vus && !enfonce && !enfonce_avant
}
