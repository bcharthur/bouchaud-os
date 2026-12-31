use super::types::{NATIVE_BASE, NATIVE_LAST};

pub const VERSION: u64 = NATIVE_BASE + 0x00;
pub const HANDLE_CLOSE: u64 = NATIVE_BASE + 0x01;
pub const HANDLE_DUP: u64 = NATIVE_BASE + 0x02;
pub const HANDLE_INFO: u64 = NATIVE_BASE + 0x03;
pub const HANDLE_COUNT: u64 = NATIVE_BASE + 0x04;

pub const CHANNEL_CREATE: u64 = NATIVE_BASE + 0x10;
pub const CHANNEL_SEND: u64 = NATIVE_BASE + 0x11;
pub const CHANNEL_RECV: u64 = NATIVE_BASE + 0x12;
/// Envoi avec ATTENUATION des droits transferes.
///
/// `CHANNEL_SEND` reste inchange -- il transfere les droits tels quels --
/// parce qu'un appelant deja compile ne peut pas deviner qu'un sixieme
/// argument est apparu. Le nouveau numero porte un tableau de masques, un par
/// handle : chaque capacite franchit la frontiere avec l'intersection de ses
/// droits et de son masque. C'est ce qui permet a un courtier de donner une
/// vue en LECTURE SEULE d'une region qu'il detient en lecture-ecriture.
pub const CHANNEL_SEND_ATTENUE: u64 = NATIVE_BASE + 0x13;

pub const EVENT_CREATE: u64 = NATIVE_BASE + 0x20;
pub const EVENT_SIGNAL: u64 = NATIVE_BASE + 0x21;
pub const EVENT_RESET: u64 = NATIVE_BASE + 0x22;
pub const EVENT_QUERY: u64 = NATIVE_BASE + 0x23;

pub const WAITSET_CREATE: u64 = NATIVE_BASE + 0x30;
pub const WAITSET_ADD: u64 = NATIVE_BASE + 0x31;
pub const WAITSET_REMOVE: u64 = NATIVE_BASE + 0x32;
pub const WAITSET_POLL: u64 = NATIVE_BASE + 0x33;
/// Attente BLOQUANTE, level-triggered, avec echeance (ABI 1.1).
pub const WAITSET_WAIT: u64 = NATIVE_BASE + 0x34;

pub const SHM_CREATE: u64 = NATIVE_BASE + 0x40;
pub const SHM_SIZE: u64 = NATIVE_BASE + 0x41;
pub const SHM_READ: u64 = NATIVE_BASE + 0x42;
pub const SHM_WRITE: u64 = NATIVE_BASE + 0x43;
/// BOUCHAUD_SHM_RECT_V1 (ABI 1.6) : remplir un rectangle d'une region (WRITE)
/// sans rien lire de l'appelant (region, decalage, couleur, pixels, lignes,
/// pas) -> pixels ecrits. Bornes : `shm_rect_contrat::valide`.
pub const SHM_FILL_RECT: u64 = NATIVE_BASE + 0x44;
/// BOUCHAUD_SHM_PROJECTION_V1 (ABI 1.7) : projeter une region dans l'espace de
/// l'appelant (region, prot : bit 0 lecture, bit 1 ecriture) -> adresse.
/// Droits : MAP, plus READ et/ou WRITE selon `prot`. Sans copie : les frames
/// de la region sont celles que voient le noyau et les autres projections.
pub const SHM_MAP: u64 = NATIVE_BASE + 0x45;
/// (adresse rendue par SHM_MAP) -> 0. Retire la projection ; la region vit
/// tant qu'un handle ou une autre projection la tient.
pub const SHM_UNMAP: u64 = NATIVE_BASE + 0x46;

pub const PROCESS_SPAWN: u64 = NATIVE_BASE + 0x50;
pub const PROCESS_INFO: u64 = NATIVE_BASE + 0x51;
pub const PROCESS_KILL: u64 = NATIVE_BASE + 0x52;

pub const TIME_NOW: u64 = NATIVE_BASE + 0x60;

/// BOUCHAUD_UPDATE_MECANISME_V1 (ABI 1.2) : sur une capacite Update.
/// Etat du boot (passage du chargeur + bloc META) ; exige INSPECT.
pub const UPDATE_STATE: u64 = NATIVE_BASE + 0x70;
/// Declarer le boot courant sain : commit du candidat booste ; exige
/// UPDATE_HEALTH. Le noyau n'accepte que ce que `passage::commit_sante` accepte.
pub const UPDATE_COMMIT_HEALTH: u64 = NATIVE_BASE + 0x71;
/// Installation dans le slot INACTIF ; exigent UPDATE_INSTALL. begin(cible),
/// write(decalage, tampon, longueur), finish(empreinte*, longueur, essais).
pub const UPDATE_INSTALL_BEGIN: u64 = NATIVE_BASE + 0x72;
pub const UPDATE_INSTALL_WRITE: u64 = NATIVE_BASE + 0x73;
pub const UPDATE_INSTALL_FINISH: u64 = NATIVE_BASE + 0x74;
/// Relecture incrementale (au plus 1 Mio par appel) ; rend les octets restants.
pub const UPDATE_INSTALL_VERIFY: u64 = NATIVE_BASE + 0x75;

/// BOUCHAUD_COMPOSITORD_PRESENTATION_V1 (ABI 1.3) : sur une capacite Display
/// (droit DISPLAY_PRESENT), poser un rectangle d'une region partagee (droit
/// READ) a l'ecran. (affichage, region, demande*) -> empreinte relue.
pub const DISPLAY_PRESENT: u64 = NATIVE_BASE + 0x80;
/// BOUCHAUD_BUREAU_RING3_2A (ABI 1.4) : taille de l'ecran (largeur << 32 |
/// hauteur), sur la capacite Display (droit DISPLAY_PRESENT).
pub const DISPLAY_INFO: u64 = NATIVE_BASE + 0x81;
/// Sur une capacite Fenetre (droit READ) : valider les messages du client et
/// ecrire son etat (fenetre, etat*) -> 1 vivant / 0 mort.
pub const FENETRE_POMPE: u64 = NATIVE_BASE + 0x90;
/// Sur une capacite Fenetre (READ) et une region (WRITE) : recopier un
/// rectangle de la face livree (fenetre, region, lecture*) -> pixels copies.
pub const FENETRE_LIT: u64 = NATIVE_BASE + 0x91;
/// BOUCHAUD_BUREAU_RING3_2B (ABI 1.4) : sur une capacite Fenetre (WRITE),
/// nouvelle zone utile et foyer (fenetre, largeur, hauteur, focus).
pub const FENETRE_CONFIGURE: u64 = NATIVE_BASE + 0x92;
/// Sur une capacite Fenetre (WRITE) : demande de fermeture polie.
pub const FENETRE_FERME: u64 = NATIVE_BASE + 0x93;
/// Sur la capacite Display : relancer le client configure de ce rang ; rend
/// une nouvelle capacite Fenetre (affichage, rang).
pub const DISPLAY_RELANCE_CLIENT: u64 = NATIVE_BASE + 0x82;
/// BOUCHAUD_ENTREES_RING3_V1 (ABI 1.5) : sur la capacite Display (droit
/// DISPLAY_PRESENT), lire les entrees (affichage, tampon*, touches_max) ->
/// nombre de transitions de touche ecrites apres l'en-tete.
pub const DISPLAY_ENTREES: u64 = NATIVE_BASE + 0x83;
/// Sur une capacite Fenetre (WRITE) : router une entree vers ce client
/// (fenetre, genre, a, b, c, d).
pub const FENETRE_ENTREE: u64 = NATIVE_BASE + 0x94;

/// ABI 1.9 : capacite Graphismes (`native/graphismes.rs`).
pub const GRAPHICS_STATE: u64 = NATIVE_BASE + 0xA0;
pub const GRAPHICS_ORDER: u64 = NATIVE_BASE + 0xA1;
pub const GRAPHICS_LOADS: u64 = NATIVE_BASE + 0xA2;

/// BOUCHAUD_API_NATIVE_V1 (ABI 1.10), `native/stockage.rs` et `native/flux.rs`.
/// (genre, objet*, longueur) -> racine : dossier prive, documents, cles, ou
/// une destination reseau. Refuse sans manifeste, ou ce qu'il n'annonce pas.
pub const ACCES_OBTIENT: u64 = NATIVE_BASE + 0xB0;
pub const DOSSIER_OUVRE: u64 = NATIVE_BASE + 0xB1;
pub const DOSSIER_LISTE: u64 = NATIVE_BASE + 0xB2;
pub const DOSSIER_RETIRE: u64 = NATIVE_BASE + 0xB3;
pub const DOSSIER_REMPLACE: u64 = NATIVE_BASE + 0xB4;
pub const FICHIER_LIT: u64 = NATIVE_BASE + 0xB5;
pub const FICHIER_ECRIT: u64 = NATIVE_BASE + 0xB6;
pub const FICHIER_TAILLE: u64 = NATIVE_BASE + 0xB7;
pub const FICHIER_RETAILLE: u64 = NATIVE_BASE + 0xB8;
pub const FICHIER_DURABLE: u64 = NATIVE_BASE + 0xB9;
/// BOUCHAUD_CHOIX_V1 (ABI 1.11).
pub const ACCES_CHOISIT: u64 = NATIVE_BASE + 0xBA;
/// BOUCHAUD_PARTAGE_V1 (ABI 1.13).
pub const CANAL_CHOISIT: u64 = NATIVE_BASE + 0xBB;
pub const RESEAU_CONNECTE: u64 = NATIVE_BASE + 0xC0;
pub const FLUX_LIT: u64 = NATIVE_BASE + 0xC1;
pub const FLUX_ECRIT: u64 = NATIVE_BASE + 0xC2;
/// BOUCHAUD_SERVICE_V1 (ABI 1.14).
pub const SERVICE_ACCUEILLE: u64 = NATIVE_BASE + 0xC3;
pub const SERVICE_ADRESSE: u64 = NATIVE_BASE + 0xC4;
/// BOUCHAUD_SON_NATIF_V1 (ABI 1.16).
pub const SON_JOUE: u64 = NATIVE_BASE + 0xC5;
pub const SON_RESTE: u64 = NATIVE_BASE + 0xC6;
/// BOUCHAUD_BUREAU_RING3_V1 : reserve a `/bin/bureau` (`kernel::bureau::appel`).
pub const BUREAU: u64 = NATIVE_BASE + 0xC7;

#[inline]
pub const fn is_native(number: u64) -> bool {
    number >= NATIVE_BASE && number <= NATIVE_LAST
}

pub const fn name(number: u64) -> &'static str {
    match number {
        VERSION => "bo_version",
        HANDLE_CLOSE => "bo_handle_close",
        HANDLE_DUP => "bo_handle_dup",
        HANDLE_INFO => "bo_handle_info",
        HANDLE_COUNT => "bo_handle_count",
        CHANNEL_CREATE => "bo_channel_create",
        CHANNEL_SEND => "bo_channel_send",
        CHANNEL_RECV => "bo_channel_recv",
        CHANNEL_SEND_ATTENUE => "bo_channel_send_attenue",
        EVENT_CREATE => "bo_event_create",
        EVENT_SIGNAL => "bo_event_signal",
        EVENT_RESET => "bo_event_reset",
        EVENT_QUERY => "bo_event_query",
        WAITSET_CREATE => "bo_waitset_create",
        WAITSET_ADD => "bo_waitset_add",
        WAITSET_REMOVE => "bo_waitset_remove",
        WAITSET_POLL => "bo_waitset_poll",
        WAITSET_WAIT => "bo_waitset_wait",
        SHM_CREATE => "bo_shm_create",
        SHM_SIZE => "bo_shm_size",
        SHM_READ => "bo_shm_read",
        SHM_WRITE => "bo_shm_write",
        SHM_FILL_RECT => "bo_shm_fill_rect",
        SHM_MAP => "bo_shm_map",
        SHM_UNMAP => "bo_shm_unmap",
        PROCESS_SPAWN => "bo_process_spawn",
        PROCESS_INFO => "bo_process_info",
        PROCESS_KILL => "bo_process_kill",
        TIME_NOW => "bo_time_now",
        UPDATE_STATE => "bo_update_state",
        UPDATE_COMMIT_HEALTH => "bo_update_commit_health",
        UPDATE_INSTALL_BEGIN => "bo_update_install_begin",
        UPDATE_INSTALL_WRITE => "bo_update_install_write",
        UPDATE_INSTALL_FINISH => "bo_update_install_finish",
        UPDATE_INSTALL_VERIFY => "bo_update_install_verify",
        DISPLAY_PRESENT => "bo_display_present",
        DISPLAY_INFO => "bo_display_info",
        FENETRE_POMPE => "bo_fenetre_pompe",
        FENETRE_LIT => "bo_fenetre_lit",
        FENETRE_CONFIGURE => "bo_fenetre_configure",
        FENETRE_FERME => "bo_fenetre_ferme",
        DISPLAY_RELANCE_CLIENT => "bo_display_relance_client",
        DISPLAY_ENTREES => "bo_display_entrees",
        FENETRE_ENTREE => "bo_fenetre_entree",
        GRAPHICS_STATE => "bo_graphics_state",
        GRAPHICS_ORDER => "bo_graphics_order",
        GRAPHICS_LOADS => "bo_graphics_loads",
        ACCES_OBTIENT => "bo_acces_obtient",
        DOSSIER_OUVRE => "bo_dossier_ouvre",
        DOSSIER_LISTE => "bo_dossier_liste",
        DOSSIER_RETIRE => "bo_dossier_retire",
        DOSSIER_REMPLACE => "bo_dossier_remplace",
        FICHIER_LIT => "bo_fichier_lit",
        FICHIER_ECRIT => "bo_fichier_ecrit",
        FICHIER_TAILLE => "bo_fichier_taille",
        FICHIER_RETAILLE => "bo_fichier_retaille",
        FICHIER_DURABLE => "bo_fichier_durable",
        ACCES_CHOISIT => "bo_acces_choisit",
        CANAL_CHOISIT => "bo_canal_choisit",
        RESEAU_CONNECTE => "bo_reseau_connecte",
        FLUX_LIT => "bo_flux_lit",
        FLUX_ECRIT => "bo_flux_ecrit",
        SERVICE_ACCUEILLE => "bo_service_accueille",
        SERVICE_ADRESSE => "bo_service_adresse",
        SON_JOUE => "bo_son_joue",
        SON_RESTE => "bo_son_reste",
        BUREAU => "bo_bureau",
        _ => "bo_unknown",
    }
}
