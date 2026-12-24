//! Extinction de la machine.
//!
//! Un noyau qui ne sait pas s'arreter ne peut pas etre teste automatiquement :
//! sans extinction, l'emulateur tourne jusqu'a ce qu'on le tue, et il n'y a
//! aucun code de retour a interpreter. C'est la brique qui manque a
//! [`crate::kernel::autorun`].
//!
//! Les ports `0xF4`, `0x604`, `0xB004` et `0x4004` ne sont pas standard PC :
//! ce sont des conventions d'emulateurs, essayees dans l'ordre du plus
//! specifique au plus general. Elles ne coupent RIEN sur une machine reelle.
//!
//! La vraie extinction vit dans [`crate::kernel::acpi_s5`] : bloc PM1 de la
//! FADT et valeurs `SLP_TYP` de l'objet `\_S5_` du DSDT. Elle est tentee en
//! dernier, une fois que les conventions d'emulateur ont montre qu'elles
//! n'avaient rien coupe.

use crate::arch::x86_64::ports::{outb, outw};
use core::sync::atomic::{AtomicU8, Ordering};

/// Code passe au peripherique `isa-debug-exit` quand tout s'est bien passe.
///
/// QEMU sort avec `(code << 1) | 1`, soit 33 ici : il lui est impossible de
/// rendre 0, puisque 0 signifierait « QEMU s'est arrete tout seul ».
pub const EXIT_OK: u8 = 0x10;
/// Code passe a `isa-debug-exit` en cas d'echec (QEMU sortira avec 35).
pub const EXIT_FAIL: u8 = 0x11;

/// Port du peripherique de test `isa-debug-exit` de QEMU.
const QEMU_DEBUG_EXIT: u16 = 0xF4;
/// Port d'extinction ACPI de QEMU (>= 2.0).
const QEMU_ACPI_SHUTDOWN: u16 = 0x604;
/// Meme role sur les anciennes versions de QEMU et sur Bochs.
const BOCHS_SHUTDOWN: u16 = 0xB004;
/// Meme role sous VirtualBox.
const VBOX_SHUTDOWN: u16 = 0x4004;

/// Arrete la machine, en signalant `code` a l'hote quand c'est possible.
///
/// `code` n'est lu que par le peripherique de test de QEMU : c'est par lui que
/// le lanceur de sondes apprend si le scenario a reussi. Les autres voies
/// eteignent sans rien rapporter.
// ===========================================================================
// BOUCHAUD_RAPPORT_EXTINCTION_V1 : dire ce qui a echoue, pendant qu'on le sait
// ===========================================================================
//
// L'extinction ne peut plus renvoyer vers un journal : c'est ce journal-la
// qui vient d'echouer. Les lignes ci-dessous sont donc composees ICI, a partir
// de compteurs qui vivent en RAM, et peintes a l'ecran avant la coupure.
//
// Aucune allocation : l'allocateur est un des sous-systemes qui peuvent avoir
// lache, et un rapport de panne qui a besoin du tas ne sort pas quand le tas
// est le probleme.
struct Ligne {
    octets: [u8; 96],
    n: usize,
}

impl Ligne {
    const fn neuve() -> Self {
        Self { octets: [0; 96], n: 0 }
    }
    fn texte(&self) -> &str {
        // Tout ce qu'on ecrit est ASCII ; la coupure ne peut pas tomber au
        // milieu d'un caractere. En cas de doute on rend une chaine vide
        // plutot que de paniquer dans le chemin d'extinction.
        core::str::from_utf8(&self.octets[..self.n]).unwrap_or("")
    }
}

impl core::fmt::Write for Ligne {
    fn write_str(&mut self, texte: &str) -> core::fmt::Result {
        let source = texte.as_bytes();
        let place = self.octets.len().saturating_sub(self.n);
        let pris = place.min(source.len());
        self.octets[self.n..self.n + pris].copy_from_slice(&source[..pris]);
        self.n += pris;
        // Une ligne tronquee vaut mieux qu'un rapport absent : on ne remonte
        // pas l'erreur, on ecrit ce qui tient.
        Ok(())
    }
}

/// Compose et affiche le detail d'une sauvegarde incomplete.
fn rapporte_echec(vidage: &crate::kernel::blackbox::Vidage, persisted: i64) {
    use core::fmt::Write as _;
    let souffle = crate::kernel::blackbox::souffle();
    let (ecritures, echecs, consecutifs, derniere_erreur, sautes, dernier_ok_ns) =
        crate::drivers::xhci_active::blackbox_storage_extended_counters();
    let (trouves, prets, transferts, _octets, stalls, _rec, _rep, bulk_echecs, _des, occupes) =
        crate::drivers::xhci_active::stockage_stats();

    let mut couche = Ligne::neuve();
    let _ = write!(
        couche,
        "COUCHE     : enregistreur de vol -> cle USB (supports {}/{} prets)",
        prets, trouves,
    );
    let mut etape = Ligne::neuve();
    let _ = write!(
        etape,
        "ETAPE      : support={} draine={} marque={} sync={}",
        vidage.support as u8, vidage.draine as u8,
        vidage.marque as u8, vidage.synchronise as u8,
    );
    let mut support = Ligne::neuve();
    let _ = write!(
        support,
        "SUPPORT    : ecritures={} echecs={} consecutifs={} err={:#x} sautes_occupe={}",
        ecritures, echecs, consecutifs, derniere_erreur, sautes,
    );
    let mut bulk = Ligne::neuve();
    let _ = write!(
        bulk,
        "BULK USB   : {} transfert(s) {} stall(s) {} echec(s) {} refus_occupe",
        transferts, stalls, bulk_echecs, occupes,
    );
    // LA CLEF DE L'ENREGISTREUR A SES PROPRES CHIFFRES.
    //
    // La ligne ci-dessus decrit le VOLUME, qui sur la machine de reference est
    // cede a l'enregistreur et affiche donc des zeros. Celle-ci decrit la clef
    // que l'enregistreur vient d'essayer d'ecrire -- la seule qui compte quand
    // la sauvegarde echoue.
    let (stalls_bb, reculs_bb, lot_bb) = crate::drivers::xhci_active::blackbox_lot_stats();
    let mut clef = Ligne::neuve();
    let _ = write!(
        clef,
        "CLE BB     : {} arret(s) de point, {} recul(s), lot={} enregistrements",
        stalls_bb, reculs_bb, lot_bb,
    );
    let mut dernier = Ligne::neuve();
    let _ = write!(
        dernier,
        "DERNIER OK : t={} ms  poses={}  silence={} ms",
        dernier_ok_ns / 1_000_000, souffle.poses, souffle.silence_ms,
    );
    let mut serie = Ligne::neuve();
    let _ = write!(
        serie,
        "PERTES     : {} echec(s), serie={} (pire={}), perdu genre={} seq={}",
        souffle.echecs, souffle.serie, souffle.pire_serie,
        souffle.dernier_genre, souffle.derniere_seq,
    );
    let mut persist = Ligne::neuve();
    if persisted == crate::fs::persistance::SANS_ZONE {
        // « Rien a ecrire » et « je n'ai pas pu ecrire » demandent deux
        // enquetes differentes. Les confondre a fait titrer « Sauvegarde
        // incomplete » sur une archive intacte.
        let _ = write!(persist, "PERSIST    : aucune zone sur cette machine, rien a ecrire");
    } else if persisted < 0 {
        let _ = write!(persist, "PERSIST    : ECHEC d ecriture, /persist n est PAS a jour");
    } else {
        let _ = write!(persist, "PERSIST    : {} fichier(s) ecrit(s)", persisted);
    }

    // La meme chose part sur la console serie : quand elle existe, elle est
    // relue plus confortablement qu'une photo d'ecran.
    for ligne in [&couche, &etape, &support, &bulk, &clef, &dernier, &serie, &persist] {
        crate::serial_println!("BOUCHAUD_EXTINCTION_RAPPORT {}", ligne.texte());
    }

    crate::gui::power_screen::detail_echec(
        "SAUVEGARDE INCOMPLETE",
        &[
            couche.texte(), etape.texte(), support.texte(), bulk.texte(),
            clef.texte(), dernier.texte(), serie.texte(), persist.texte(),
        ],
    );
}

/// Extinction dont la RAISON est connue.
///
/// BOUCHAUD_C40_AUCUN_ARRET_SILENCIEUX
///
/// Le run #347 s'est arrete tout seul vers 342 s, en pleine matrice de
/// workers, et le journal ne disait pas pourquoi. Chercher la cause a demande
/// de relire le code de quatre appelants pour deviner lequel avait tire -- ce
/// qui est exactement le travail qu'une ligne de journal doit eviter.
///
/// Tous les chemins d'extinction volontaire passent ici. La ligne est emise
/// AVANT tout le reste : la persistance, l'enregistreur de vol et l'ecran
/// peuvent echouer ou bloquer, et c'est precisement quand ils echouent qu'on a
/// besoin de savoir qui a demande l'arret.
pub fn shutdown_avec_raison(code: u8, raison: &str) -> ! {
    crate::serial_println!(
        "BOUCHAUD_SYSTEM_EXIT raison={} code={} pid={} t={}",
        raison,
        code,
        // `_local` et non `current_process` : l'extinction peut venir d'un fil
        // noyau ou de l'autorun, ou il n'y a PAS de processus courant. La
        // variante qui panique transformerait un arret explique en panique.
        crate::kernel::task::current_process_local()
            .map(|p| p.pid as i64)
            .unwrap_or(-1),
        crate::kernel::timer::monotonic_ms(),
    );
    // BOUCHAUD_EXTINCTION_FIL_NOYAU_V1
    //
    // L'EXTINCTION DORT PARFOIS, ET DORMIR DEMANDE UNE TACHE.
    //
    // `persistance::synchronise` prend un verrou dormant (`TRANSACTION`) puis
    // le controleur ATA ; contestes, tous deux se garent sur une `WaitQueue`.
    // L'autorun appelle pourtant l'extinction depuis le contexte d'amorcage,
    // ou `CURRENT` vaut `NO_TASK` : un processus orphelin qui ecrit encore
    // sous /persist -- un service Ladybird qui survit au navigateur -- suffit
    // a faire paniquer la machine au lieu de l'eteindre (sites reels, run
    // 38475302676 ; `extinction-contention-probe`, SMP1) :
    //
    //     panicked at src/kernel/process/thread/blocage.rs:105:5:
    //     task: parking demande hors de toute tache
    //
    // Le bureau a deja la reponse (`window_manager::run`) : le travail qui
    // peut dormir tourne dans un vrai fil noyau. Ici de meme, et seulement
    // quand c'est necessaire ET possible : aucune tache courante, coeur zero
    // (`run_noyau` y epingle son fil), interruptions ouvertes. Partout
    // ailleurs -- une tache qui demande l'arret, un coeur secondaire --, le
    // chemin d'avant est garde a la lettre. `run_noyau` ne rend la main que
    // s'il n'a pas pu creer le fil : l'extinction se fait alors en place,
    // comme avant, plutot que pas du tout.
    if crate::kernel::task::try_current().is_none()
        && crate::arch::x86_64::usermode::cpu_index() == 0
        && crate::arch::x86_64::cpu::interrupts_enabled()
    {
        CODE_EXTINCTION.store(code, Ordering::Release);
        crate::serial_println!("[kernel] extinction: contexte sans tache, confiee a un fil noyau");
        let rendu = crate::kernel::task::run_noyau(fil_extinction, "extinction");
        crate::serial_println!(
            "[kernel] extinction: fil noyau impossible (rendu={}), extinction en place",
            rendu
        );
    }
    shutdown_interne(code)
}

/// Le code de sortie transmis au fil d'extinction.
static CODE_EXTINCTION: AtomicU8 = AtomicU8::new(0);

/// Corps du fil noyau d'extinction : une vraie tache, qui peut attendre un
/// verrou dormant ou le disque.
fn fil_extinction() -> ! {
    shutdown_interne(CODE_EXTINCTION.load(Ordering::Acquire))
}

/// Extinction dont la raison n'a pas ete transmise.
///
/// Conserve pour les appelants qui n'ont pas encore ete convertis : mieux vaut
/// `raison=indetermine` qu'un arret muet. Tout nouvel appelant doit utiliser
/// `shutdown_avec_raison`.
pub fn shutdown(code: u8) -> ! {
    shutdown_avec_raison(code, "indetermine")
}

fn shutdown_interne(code: u8) -> ! {
    // BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : les dernieres lignes avant de couper
    // le courant ne dependent d'aucun fil.
    crate::drivers::serial::arrete_console_asynchrone();
    crate::serial_println!("[kernel] extinction demandee (code {})", code);
    crate::gui::power_screen::begin_si_bureau();
    crate::kernel::fermeture::applications();

    // L'ENREGISTREUR DE VOL EN PREMIER, ET AVANT LA PERSISTANCE.
    //
    // Les trois premieres sessions physiques ont fini au bouton
    // d'alimentation, et chaque archive s'arretait aux premieres dizaines de
    // secondes -- celles ou tout allait bien. Ce sont les dernieres qu'on
    // cherche.
    //
    // Avant la persistance, parce que celle-ci peut echouer et qu'un echec ne
    // doit pas emporter le releve qui l'explique.
    crate::gui::services::arrete();
    let _ = crate::kernel::blackbox::vide_avant_extinction("extinction");
    crate::gui::power_screen::progress("Enregistrement des fichiers", 4);

    // La zone persistante n'atteint le disque que sur `fsync` explicite. Un
    // programme qui ecrit sous /persist et se contente de fermer son fichier --
    // ce que fait la plupart du code, et notamment le telechargement d'un
    // fichier par le navigateur -- laissait donc ses octets dans le RAMFS, et
    // l'extinction les emportait. Une persistance qui ne survit qu'aux
    // programmes pensant a `fsync` n'est pas une persistance.
    //
    // L'ecriture a lieu ICI, avant de couper : c'est le dernier instant ou elle
    // est possible, et `synchronise` ecrit son en-tete en dernier, donc une
    // coupure pendant l'operation laisse l'etat precedent plutot qu'un melange.
    //
    // `synchronise` rend `-1` sur ECHEC, pas sur « zone vide » : une zone vide
    // rend zero. Annoncer « rien a ecrire » sur un `-1` presentait donc une
    // panne d'ecriture comme une situation normale -- exactement le genre de
    // message qui a fait chercher la cause de « disk I/O error » ailleurs
    // pendant plusieurs runs. La ligne dit maintenant ce qui s'est passe ; la
    // raison precise, elle, est deja journalisee par `synchronise`.
    crate::fs::atelier::synchronise();
    let persisted = crate::fs::persistance::synchronise();
    match persisted {
        crate::fs::persistance::SANS_ZONE => crate::serial_println!(
            "[kernel] persistance: aucune zone sur cette machine, rien a ecrire"
        ),
        -1 => crate::serial_println!(
            "[kernel] persistance: ECHEC de l'ecriture a l'extinction, /persist n'est pas a jour"
        ),
        ecrits => crate::serial_println!(
            "[kernel] persistance: {} fichier(s) ecrit(s) a l'extinction",
            ecrits
        ),
    }
    // Persist the result of the filesystem flush as well.
    let vidage = crate::kernel::blackbox::vide_avant_extinction("fin-extinction");
    // UNE MACHINE SANS ZONE DE PERSISTANCE N'A RIEN RATE.
    //
    // La session physique du 17 septembre a titre « Sauvegarde incomplete »
    // sur une archive PARFAITE : `draine=1 marque=1 sync=1`, quatre mille cinq
    // cents enregistrements poses, zero perdu, zero manquant. Le seul « echec »
    // etait l'absence de zone /persist sur un Stage 2 a cle unique -- qui n'en
    // demande aucune, et qui le dit lui-meme au demarrage.
    //
    // Le titre le plus visible de l'extinction faisait donc douter de la seule
    // chose qui avait parfaitement marche.
    let complet = vidage.complet() && persisted >= crate::fs::persistance::SANS_ZONE;
    // LE DETAIL AVANT LA PAUSE, ET C'EST L'ORDRE QUI COMPTE.
    //
    // `finish(false)` s'arrete deux secondes pour laisser lire l'echec. Appele
    // AVANT le detail, ces deux secondes affichaient « Sauvegarde incomplete »
    // seul -- puis le detail apparaissait juste avant que le courant ne soit
    // coupe, c'est-a-dire jamais. C'est exactement ce que montre la photo de
    // l'ecran d'extinction du 16 septembre : le titre, et rien dessous.
    if !complet {
        rapporte_echec(&vidage, persisted as i64);
    }
    // BOUCHAUD_M12_MEGA_V1: frontiere UI/IO/ACPI prouvee par etapes.
    crate::serial_println!("BOUCHAUD_M12_SHUTDOWN_STAGE before_finish complete={}", complet as u8);
    crate::gui::power_screen::finish(complet);
    crate::serial_println!("BOUCHAUD_M12_SHUTDOWN_STAGE after_finish");
    crate::serial_println!("BOUCHAUD_M12_SHUTDOWN_STAGE before_emulator_ports code={}", code);
    unsafe {
        // Ne repond que si QEMU a ete lance avec `-device isa-debug-exit` ;
        // sinon l'ecriture part dans le vide, ce qui est sans consequence.
        outb(QEMU_DEBUG_EXIT, code);
        outw(QEMU_ACPI_SHUTDOWN, 0x2000);
        outw(BOCHS_SHUTDOWN, 0x2000);
        outw(VBOX_SHUTDOWN, 0x3400);
    }

    // LA VRAIE EXTINCTION, EN DERNIER ET SUR LE MATERIEL REEL.
    //
    // Les quatre ecritures ci-dessus sont des conventions d'EMULATEUR. Aucune
    // n'existe sur la machine de reference : choisir « Eteindre » y figeait
    // l'ecran sans couper le courant, et il fallait tenir le bouton
    // d'alimentation -- ce qui emporte le releve de vol qu'on venait d'ecrire.
    //
    // En dernier parce que sous QEMU les conventions ci-dessus ont deja coupe,
    // et que sur une vraie machine elles n'ont rien fait du tout.
    crate::serial_println!("BOUCHAUD_M12_ACPI_S5_ATTEMPT disponible={}", crate::kernel::acpi_s5::disponible() as u8);
    if crate::kernel::acpi_s5::eteint() {
        // `eteint` ne rend la main que sur echec : ce chemin n'est pas atteint.
        halt()
    }
    crate::serial_println!("BOUCHAUD_M12_ACPI_S5_RETURNED power_still_on=1");
    crate::serial_println!(
        "[kernel] extinction: aucune voie n'a coupe le courant (acpi={})",
        crate::kernel::acpi_s5::disponible() as u8,
    );
    halt()
}

/// Registre de reinitialisation PCI, present sur tout chipset moderne.
const RESET_PCI: u16 = 0xCF9;
/// Port de commande du controleur clavier 8042, qui sait aussi reinitialiser.
const CMD_8042: u16 = 0x64;

/// Redemarre la machine.
///
/// # Trois voies, de la plus propre a la plus brutale
///
/// 1. Le registre `0xCF9` : c'est la voie du chipset, celle qu'utilisent les
///    systemes modernes. `0x02` arme, `0x06` declenche une reinitialisation
///    complete.
/// 2. Le controleur clavier 8042 : la voie historique du PC, encore emulee
///    partout. Elle demande d'attendre que son tampon d'entree soit vide,
///    faute de quoi la commande est perdue en silence.
/// 3. Une IDT vide : le processeur ne trouve plus de gestionnaire, ne trouve
///    pas non plus de double faute, et se reinitialise. C'est laid, c'est
///    documente, et cela ne rate pas.
///
/// L'enregistreur de vol est vide AVANT, comme a l'extinction : un
/// redemarrage est une fin de session comme une autre.
pub fn reboot() -> ! {
    crate::drivers::serial::arrete_console_asynchrone();
    // BOUCHAUD_GARDE_REDEMARRAGE_V1 : le chemin ordonne est borne.
    crate::kernel::garde_redemarrage::arme();
    crate::serial_println!("[kernel] redemarrage demande");
    crate::gui::power_screen::begin_si_bureau();
    crate::kernel::fermeture::applications();
    crate::gui::services::arrete();
    let _ = crate::kernel::blackbox::vide_avant_extinction("redemarrage");
    crate::gui::power_screen::progress("Enregistrement des fichiers", 4);
    crate::fs::atelier::synchronise();
    let persisted = crate::fs::persistance::synchronise();
    match persisted {
        crate::fs::persistance::SANS_ZONE => crate::serial_println!(
            "[kernel] persistance: aucune zone sur cette machine, rien a ecrire"
        ),
        -1 => crate::serial_println!(
            "[kernel] persistance: ECHEC de l'ecriture au redemarrage, /persist n'est pas a jour"
        ),
        ecrits => crate::serial_println!(
            "[kernel] persistance: {} fichier(s) ecrit(s) au redemarrage",
            ecrits
        ),
    }

    let vidage = crate::kernel::blackbox::vide_avant_extinction("fin-redemarrage");
    // UNE MACHINE SANS ZONE DE PERSISTANCE N'A RIEN RATE.
    //
    // La session physique du 17 septembre a titre « Sauvegarde incomplete »
    // sur une archive PARFAITE : `draine=1 marque=1 sync=1`, quatre mille cinq
    // cents enregistrements poses, zero perdu, zero manquant. Le seul « echec »
    // etait l'absence de zone /persist sur un Stage 2 a cle unique -- qui n'en
    // demande aucune, et qui le dit lui-meme au demarrage.
    //
    // Le titre le plus visible de l'extinction faisait donc douter de la seule
    // chose qui avait parfaitement marche.
    let complet = vidage.complet() && persisted >= crate::fs::persistance::SANS_ZONE;
    // LE DETAIL AVANT LA PAUSE, ET C'EST L'ORDRE QUI COMPTE.
    //
    // `finish(false)` s'arrete deux secondes pour laisser lire l'echec. Appele
    // AVANT le detail, ces deux secondes affichaient « Sauvegarde incomplete »
    // seul -- puis le detail apparaissait juste avant que le courant ne soit
    // coupe, c'est-a-dire jamais. C'est exactement ce que montre la photo de
    // l'ecran d'extinction du 16 septembre : le titre, et rien dessous.
    if !complet {
        rapporte_echec(&vidage, persisted as i64);
    }
    crate::gui::power_screen::finish(complet);
    reinitialise_materiel()
}

/// Les trois voies de reinitialisation, SANS rien d'autre : ni ecran, ni
/// persistance, ni verrou. Appelable depuis la panique (voir
/// BOUCHAUD_LAB_PANIQUE_REDEMARRE_V1), ou aucun verrou n'est sur.
pub fn reinitialise_materiel() -> ! {
    x86_64::instructions::interrupts::disable();
    unsafe {
        // 1. Le chipset.
        outb(RESET_PCI, 0x02);
        outb(RESET_PCI, 0x06);

        // 2. Le 8042. Son tampon d'entree doit etre vide, sinon la commande
        //    est jetee sans rien dire.
        for _ in 0..100_000 {
            if crate::arch::x86_64::ports::inb(CMD_8042) & 0x02 == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        outb(CMD_8042, 0xFE);
    }

    // 3. Une IDT vide : sans gestionnaire ni double faute, le processeur se
    //    reinitialise. Dernier recours, et il aboutit toujours.
    unsafe {
        let idt_vide: [u8; 10] = [0; 10];
        core::arch::asm!("lidt [{}]", in(reg) idt_vide.as_ptr(), options(nostack));
        core::arch::asm!("int3", options(nostack));
    }
    halt()
}

/// Arrete le processeur pour de bon.
///
/// Interruptions masquees avant le `hlt` : sans cela, la moindre IRQ reveillerait
/// le processeur et la boucle repartirait, consommant un cœur pour rien.
pub fn halt() -> ! {
    loop {
        x86_64::instructions::interrupts::disable();
        x86_64::instructions::hlt();
    }
}
