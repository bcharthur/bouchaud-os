//! Bouchaud OS — noyau experimental from scratch en Rust `no_std`.
//!
//! Point d'entree du noyau. La logique est decoupee en modules :
//!   - `arch`    : code dependant de l'architecture (x86_64 : ports, CPU, GDT/IDT) ;
//!   - `drivers` : pilotes materiels (VGA, serie COM1, clavier AZERTY-FR) ;
//!   - `fs`      : systeme de fichiers (RAMFS) ;
//!   - `kernel`  : coeur du noyau (dmesg, timer, panic) ;
//!   - `users`   : modele utilisateur et sessions ;
//!   - `shell`   : shell interactif Unix-like ;
//!   - `net`     : feuille de route reseau (non activee).
//!
//! Objectif long terme : un OS souverain francais experimental, Unix-like,
//! pedagogique et extensible.

#![no_std]
#![no_main]
#![allow(dead_code)]
#![allow(static_mut_refs)]
#![feature(abi_x86_interrupt)]

extern crate alloc;

#[cfg(feature = "legacy-boot")]
use bootloader::{entry_point, BootInfo as LegacyBootInfo};

#[cfg(all(feature = "legacy-boot", feature = "uefi-boot"))]
compile_error!("legacy-boot et uefi-boot sont mutuellement exclusifs");

#[cfg(not(any(feature = "legacy-boot", feature = "uefi-boot")))]
compile_error!("un chemin de boot doit etre selectionne");

#[cfg(all(feature = "reference-desktop", not(feature = "uefi-boot")))]
compile_error!("reference-desktop exige le chemin uefi-boot");

#[macro_use]
mod macros;

mod app;
mod arch;
mod boot;
mod diag;
mod drivers;
mod fs;
mod gui;
mod kernel;
mod lang;
mod net;
mod platform;
mod shell;
mod users;

/// Version courante de Bouchaud OS.
pub const VERSION: &str = "0.35.0";
/// Profil de construction, tel qu'affiche (badge, `uname`, telemetrie).
pub const PROFIL: &str = if cfg!(feature = "lab-nvme") {
    "LAB-NVME"
} else if cfg!(feature = "cle-lab") {
    "LAB"
} else {
    "production"
};
/// Nom du systeme.
pub const OS_NAME: &str = "Bouchaud OS";

#[cfg(feature = "legacy-boot")]
entry_point!(legacy_boot_entry);

/// Frontiere temporaire du chargeur historique.
#[cfg(feature = "legacy-boot")]
fn legacy_boot_entry(legacy: &'static LegacyBootInfo) -> ! {
    let boot_info = boot::from_bootloader_09(legacy);
    kernel_main(boot_info)
}

#[cfg(feature = "uefi-boot")]
static UEFI_BOOTLOADER_CONFIG: bootloader_api::BootloaderConfig = {
    let mut config = bootloader_api::BootloaderConfig::new_default();
    config.mappings.physical_memory =
        Some(bootloader_api::config::Mapping::Dynamic);
    config
};

#[cfg(feature = "uefi-boot")]
bootloader_api::entry_point!(
    uefi_boot_entry,
    config = &UEFI_BOOTLOADER_CONFIG
);

#[cfg(feature = "uefi-boot")]
fn uefi_boot_entry(api: &'static mut bootloader_api::BootInfo) -> ! {
    let boot_info = boot::from_bootloader_api(api);
    kernel_main(boot_info)
}

/// Entree generique du noyau, independante du chargeur.
fn kernel_main(boot_info: &'static boot::BootInfo) -> ! {
    // 1. Sorties de base : serie d'abord (pour tracer le boot), puis VGA.
    drivers::serial::init();
    // L'IDENTITE DU BINAIRE, EN CLAIR, AVANT TOUT LE RESTE.
    //
    // La session du 17 septembre a cherche une panne dans du code qui n'etait
    // pas dans l'image testee. Cette ligne-la coute six mots et supprime la
    // question -- sur les DEUX chemins d'amorcage, sans quoi le chemin BIOS
    // que QEMU emprunte ne verifierait jamais ce que le chemin UEFI livre.
    crate::serial_println!(
        "BOUCHAUD_BUILD commit={} lot={}",
        kernel::blackbox::BUILD_COMMIT,
        kernel::blackbox::BUILD_LOTS,
    );
    // IMAGE TEMOIN : une option de banc (jamais dans `default`) rend l'image
    // non livrable et non qualifiable. Elle le dit avant tout, et la chaine
    // n'existe QUE dans ces images -- un `grep -a` sur le binaire livre doit
    // la trouver absente.
    #[cfg(feature = "banc-reveil-historique")]
    crate::serial_println!("BOUCHAUD_IMAGE_TEMOIN feature=banc-reveil-historique livrable=non qualifiable=non");
    #[cfg(feature = "banc-console-sans-contre-pression")]
    crate::serial_println!("BOUCHAUD_IMAGE_TEMOIN feature=banc-console-sans-contre-pression livrable=non qualifiable=non");
    #[cfg(feature = "banc-rejet-election")]
    crate::serial_println!("BOUCHAUD_IMAGE_TEMOIN feature=banc-rejet-election livrable=non qualifiable=non");
    #[cfg(feature = "banc-minuteur-perdu")]
    crate::serial_println!("BOUCHAUD_IMAGE_TEMOIN feature=banc-minuteur-perdu livrable=non qualifiable=non");
    #[cfg(feature = "banc-minuteur-historique")]
    crate::serial_println!("BOUCHAUD_IMAGE_TEMOIN feature=banc-minuteur-historique livrable=non qualifiable=non");
    kernel::services::declare_arbre();
    kernel::services::phase("sys");
    if boot_info.firmware == boot::FirmwareKind::Uefi {
        crate::serial_println!("BOUCHAUD_UEFI_ENTRY_OK");
    }
    // BOUCHAUD_DEMARRAGE_SANS_ECRAN_V1
    #[cfg(feature = "uefi-boot")]
    if boot::sans_ecran() {
        crate::serial_println!("BOUCHAUD_ECRAN_ABSENT remplacement=memoire");
    }
    if boot_info.firmware == boot::FirmwareKind::LegacyBios {
        drivers::vga::clear();
    }

    // L'ecran de faute AVANT l'horloge et le tas : une exception noyau
    // pendant l'initialisation doit s'afficher, pas laisser un ecran arrete.
    // Le chemin de faute n'alloue pas et ne prend aucun verrou ; il n'a besoin
    // que de l'adresse du framebuffer, que le chargeur a deja mappee.
    if let Some(fb) = boot_info.framebuffer {
        platform::pc::ecran_faute::installe_framebuffer(fb);
    }
    platform::pc::ecran_faute::point("kernel-main");
    platform::pc::ecran_faute::jalon_diag(0); // 1 : noyau entre, framebuffer recu

    // 2. Horloge, journal noyau, puis tas (alloc).
    kernel::timer::init();
    platform::pc::ecran_faute::point("horloge");
    platform::pc::ecran_faute::jalon_diag(1); // 2 : horloge
    kernel::dmesg::init();
    kernel::heap::init();
    platform::pc::ecran_faute::jalon_diag(2); // 3 : tas
    let reference_bringup = platform::pc::bringup::enabled();
    if reference_bringup {
        platform::pc::bringup::announce(boot_info);
    }
    kernel::memory::init(boot_info);
    platform::pc::ecran_faute::jalon_diag(3); // 4 : memoire physique
    kernel::dmesg::log("kernel: boot Bouchaud OS");
    if boot_info.firmware == boot::FirmwareKind::LegacyBios {
        kernel::dmesg::log("vga: text mode initialise");
    } else {
        kernel::dmesg::log("boot: framebuffer firmware transmis");
    }
    kernel::dmesg::log("serial: COM1 initialise (debug QEMU)");

    // 3. Briques architecture. La pagination par processus doit etre prete
    //    avant `usermode::init` (appele par `arch::init`) : c'est elle qui
    //    fournit les frames et le creneau d'adressage du ring 3.
    kernel::vmm::init();
    platform::pc::ecran_faute::jalon_diag(4); // 5 : pagination

    // LA PAT ICI, ET PAS DANS `arch::init`.
    //
    // Sur la machine de reference -- UEFI, `reference-desktop` --, `stage2::run`
    // est appele quelques lignes plus bas et NE REND JAMAIS LA MAIN :
    // `arch::x86_64::init()` n'est donc jamais atteint. La configuration y
    // vivait, et le releve le disait sans que je le lise -- `coeurs_pat=0`,
    // `pat=0x0007040600070406`, soit la valeur de sortie d'usine.
    //
    // Elle vit desormais au seul endroit que TOUS les chemins traversent :
    // apres la pagination, qui est tout ce dont elle a besoin, et avant le
    // premier pixel.
    arch::x86_64::pat::configure_ce_coeur();
    platform::pc::ecran_faute::jalon_diag(5); // 6 : PAT

    // L'EXTINCTION SE PREPARE AU DEMARRAGE, PAS AU MOMENT DE COUPER.
    //
    // Chercher le RSDP, la FADT puis `\_S5_` alors que le systeme est deja en
    // train de s'arreter, c'est parcourir la memoire physique au pire moment.
    // Ici, la pagination est prete, rien n'a encore d'effet de bord, et le
    // releve de vol portera la preuve que la machine SAIT s'eteindre -- bien
    // avant qu'on le lui demande.
    kernel::acpi_s5::prepare(boot_info);
    platform::pc::ecran_faute::jalon_diag(6); // 7 : ACPI S5
    // BOUCHAUD_SMP_MADT_V1 : la liste des processeurs vient de la MADT.
    arch::x86_64::smp::note_madt(boot_info);
    platform::pc::ecran_faute::jalon_diag(7); // 8 : MADT

    // Stage 1 UEFI: preuve memoire + vraie ecriture framebuffer, toujours
    // AVANT GDT/IDT/PIC/PCI et avant tout pilote a effets de bord.
    if reference_bringup && boot_info.firmware == boot::FirmwareKind::Uefi {
        #[cfg(feature = "reference-desktop")]
        {
            platform::pc::stage2::run(boot_info);
        }
        #[cfg(not(feature = "reference-desktop"))]
        {
            platform::pc::bringup::complete_uefi_stage1_and_halt(boot_info);
        }
    }

    arch::x86_64::init();
    // BOUCHAUD_PREUVE_HOTE_V1 : sous KVM, l'hote publie le temps qu'il vole
    // a ce coeur (sans effet ailleurs). Les AP le demandent a leur entree.
    kernel::vol_hote::active_ce_coeur(0);
    // P13_EOI_PARAVIRTUALISE_V1 : sous KVM, l'EOI sans sortie de VM.
    arch::x86_64::eoi_pv::active_ce_coeur(0);
    if reference_bringup {
        kernel::dmesg::log("bringup: SMP/AP startup volontairement ignore");
    } else {
        arch::x86_64::smp::init_probe();
    }

    // Calibre le TSC (cycles -> ms reels) maintenant que IRQ0 fait avancer les
    // ticks PIT : necessaire pour que les logs de diagnostic (reseau, layout,
    // peinture) affichent un temps reel exploitable, pas juste des "Mc" bruts.
    kernel::timer::calibrate();

    if reference_bringup {
        platform::pc::bringup::complete_legacy_foundation_and_halt(boot_info);
    }

    // 4. Pilotes et sous-systemes.
    drivers::keyboard::init();
    kernel::dmesg::log("keyboard: PS/2 AZERTY-FR pilote par IRQ1");
    users::init();
    kernel::dmesg::log("users: base initialisee (root, guest)");
    fs::ramfs::fs().init();
    users::create_home_dirs();
    kernel::dmesg::log("ramfs: monte sur /");
    kernel::sysroot::install();
    // Archive userland du second disque : c'est ce qui permet d'installer un
    // programme sans reconstruire le noyau. Le pilote est sonde juste avant,
    // pour que le journal montre les disques avant ce qu'on en a tire.
    // BOUCHAUD_CLE_USB_TEST_V1 : avant le premier pilote de stockage.
    drivers::ecriture_interne::annonce();
    drivers::ata::probe();
    // La couche bloc generique, juste apres la detection : le systeme de
    // fichiers peut alors parler a un VOLUME plutot qu'a une nappe, et un
    // pilote NVMe s'ajoutera en s'enregistrant, sans qu'un appelant change.
    drivers::ata_bloc::installe();
    // LE DISQUE INTERNE NE DEPEND PAS DU MICROLOGICIEL QUI NOUS A DEMARRES.
    //
    // Le NVMe n'etait mis en service que sur le chemin UEFI du bureau de
    // reference. Un demarrage BIOS -- celui de TOUTES les campagnes QEMU --
    // n'initialisait donc jamais le pilote. Il n'etait execute que sur la
    // machine physique, ou il a double-faute : un pilote qui ne tourne que la
    // ou l'on ne peut pas l'observer n'a pas de preuve, il a des temoignages.
    //
    // Le montage de la partition est DEMANDE, pas fait : il part dans son
    // propre fil une fois le bureau peint. Voir `installation::differe_le_montage`.
    if drivers::interne::bring_up() {
        platform::pc::installation::differe_le_montage();
    }
    // BOUCHAUD_VIRTIO_PCI_V1 : premier composant de P10 -- transport virtio
    // et GET_DISPLAY_INFO si QEMU expose un virtio-gpu ; une ligne sinon.
    drivers::virtio_gpu::sonde();
    fs::tar::mount_data_disk();
    // Ce que la machine a retenu du demarrage precedent. Vient apres l'archive :
    // un fichier persistant doit pouvoir remplacer celui que l'archive depose,
    // pas l'inverse.
    fs::persistance::monte();
    // A partir d'ici le tas, le RAMFS et le timer sont prets : le journal peut
    // mesurer la charge de la machine sans risquer d'echouer dans la ligne meme
    // qui devait l'expliquer.
    kernel::journal::demarre();
    kernel::process::init();
    kernel::dmesg::log("process: table initialisee (init, desktop, shell)");
    kernel::dmesg::log("abi: appels systeme POSIX/Linux x86-64 disponibles (ring 3)");
    // Le reseau est mis en service ici, pas laisse a une commande. Le driver
    // e1000 existait et marchait, mais il fallait taper `ifup` puis `dhcp`
    // avant de pouvoir ouvrir une page : un systeme dont l'interface graphique
    // demarre doit avoir son reseau en service, comme il a son clavier.
    // `net::demarre` n'echoue jamais — voir sa documentation.
    kernel::services::phase("net");
    net::demarre();
    kernel::services::etat(
        kernel::services::carte_active(),
        if drivers::e1000::is_ready() {
            kernel::services::Etat::Actif
        } else {
            kernel::services::Etat::Panne
        },
    );

    // LE LIEN SE VEILLE, IL NE SE CONSTATE PAS UNE FOIS.
    //
    // Sur la machine de reference, l'autonegociation cuivre n'avait pas fini
    // trois secondes apres la mise sous tension : le verdict « lien bas »
    // etait definitif, et le navigateur repondait « Unable to resolve host »
    // pour le reste de la session.
    net::demarre_le_veilleur_de_lien();
    // BOUCHAUD_ECRITURE_DIFFEREE_V1 : /persist n'attend plus un `sync`.
    crate::fs::ecriture_differee::demarre();
    crate::gui::maj_applications::demarre();
    // L'auditeur LAB : il lit ce que les pilotes publient, et n'ecrit que
    // dans l'anneau. Voir `kernel/debug/lab/auditd.rs`.
    kernel::lab::auditd::demarre();
    // Le canal de diagnostic, sur une adresse link-local derivee de la MAC :
    // il ne demande rien a DHCP, dont l'OFFER est une trame entrante.
    net::diag_distant::ouvre(drivers::e1000::mac());
    // LA POLITIQUE DES DEUX CANAUX VIT DANS `demarre_services`, PAS ICI.
    // `stage2.rs` amorce la meme machine par une autre route et appelle la
    // meme fonction : deux blocs separes resteraient identiques le jour de la
    // livraison et divergeraient la semaine suivante, sans un mot.
    net::diag_distant::demarre_services();
    kernel::services::etat(
        "net.link",
        if drivers::e1000::link_up() {
            kernel::services::Etat::Actif
        } else {
            kernel::services::Etat::Attente
        },
    );
    kernel::services::phase("sys.graphique");
    kernel::dmesg::log("shell: initialise");

    // 5. Banniere d'accueil.
    banner();

    // Le BSP a fini toute l'initialisation materielle et systeme. Les AP, deja
    // en long mode, peuvent maintenant entrer dans la runqueue SMP. Tant
    // qu'aucune tache n'est enregistree ils restent en HLT et ne touchent
    // ni le tas ni les structures historiques.
    // BOUCHAUD_VDSO_V1 : apres le test de synchronisation du TSC (SMP) et la
    // calibration, avant le premier exec.
    kernel::vdso::init();
    arch::x86_64::smp::enable_scheduler();

    // LA PERSISTANCE NE DEPEND PAS DU BUREAU GRAPHIQUE.
    //
    // Le montage differe n'avait qu'un seul declencheur : la troisieme trame
    // du compositeur. Un demarrage sans bureau -- celui du shell interactif,
    // celui de toutes les campagnes QEMU en mode serie -- armait donc le
    // drapeau et ne le consommait JAMAIS. Le journal disait
    // `BOUCHAUD_NVME_PERSISTENCE_DEFERRED`, puis plus rien, indefiniment.
    //
    // Le defaut n'est pas seulement un scenario de campagne muet : sur une
    // machine ou le bureau ne demarre pas, la persistance restait absente
    // sans qu'aucune ligne ne dise pourquoi.
    //
    // Le lancement appartient donc a l'amorcage, ici, des que l'ordonnanceur
    // peut faire tourner une tache -- et pas une trame plus tard. L'appel du
    // compositeur reste en place : il ne fait plus rien quand celui-ci a deja
    // eu lieu (`montage_differe_en_attente`), et rattrape le cas ou la tache
    // n'a pas pu etre creee a cet instant precis.
    platform::pc::installation::lance_le_montage_differe();
    // Voir la note d'amorcage equivalente dans `stage2.rs` : l'entree ne doit
    // pas dependre de la cadence du rendu.
    drivers::xhci_active::service::demarre();
    drivers::xhci_active::demarre_le_fil_hid();

    // LE PONT EP0 SUR SON PROPRE FIL.
    //
    // Un peripherique muet en Interrupt-IN -- le clavier de la machine de
    // reference -- n'a pas d'autre transport que `GET_REPORT`, et ce transfert
    // est synchrone. Le laisser dans la boucle de scrutation ramenait celle-ci
    // de mille tours par seconde a cent soixante-six.
    drivers::xhci_active::demarre_le_fil_repli_ep0();

    // L'enregistreur de vol part avec son propre fil : il ecrit sur la cle
    // USB par transferts synchrones, et ce cout n'a rien a faire sur le
    // chemin de l'entree.
    // BOUCHAUD_V13_SERVICES_SAMPLER_DEDIE : l'observabilite processus est un
    // service generique, pas un effet de bord du thread USB/blackbox.
    // BOUCHAUD_RELEVES_HORS_IRQ_V1 : le fil qui imprime ce que les
    // interruptions capturent (sonde d'ordonnancement, veille d'attente).
    // BOUCHAUD_CONSOLE_ASYNCHRONE_V1 : desormais une ligne attend dans un
    // anneau, et le fil `console` l'emet interruptions ouvertes.
    drivers::serial::demarre_console_asynchrone();
    kernel::task::demarre_fil_diagnostic();
    gui::services::demarre_fil_mesures_processus();
    drivers::xhci_active::demarre_le_fil_blackbox();

    // LE BRING-UP EST FINI : LES BUDGETS PASSENT EN MODE RUNTIME.
    //
    // Jusqu'ici, une cle lente avait le droit de prendre une demi-seconde par
    // transfert -- personne n'attendait devant l'ecran. A partir de la, le
    // clavier et la souris attendent, et une commande de stockage qui traine
    // se voit a l'ecran. Voir `budget_bot`.
    drivers::xhci_active::bring_up_termine();
    // BOUCHAUD_SOUFFRANCE_PROPRIETAIRE_V1 (#283) : temoin qui fige
    // VOLONTAIREMENT tous les coeurs. Jamais livre.
    #[cfg(feature = "banc-souffrance-verrou")]
    platform::pc::banc_souffrance::demarre();
    // BOUCHAUD_FENETRE_MIGRATION_V1 (#283) : temoin, jamais livre.
    #[cfg(feature = "banc-fenetre-migration")]
    platform::pc::banc_fenetre::demarre();
    // BOUCHAUD_INVALIDATION_MIGREE_V1 : temoin, jamais livre.
    #[cfg(feature = "banc-fork-migration")]
    platform::pc::banc_migration_fork::demarre();

    // PRECHAUFFER LE NAVIGATEUR, SANS LE LANCER.
    //
    // « Sur le deuxieme demarrage Ladybird a demarre bien plus vite » : ce qui
    // change entre les deux, c'est le cache de pages propres. Ce fil le
    // remplit une fois, trois secondes apres le bureau, et se tait.
    kernel::prechauffage::demarre();
    // BOUCHAUD_MEM_KRECLAIMD_V1 : recuperation en arriere-plan, avant que l'allocation n'attende.
    kernel::reclamation_fond::demarre();

    // BOUCHAUD_COMPOSITORD_PRESENTATION_V1 : `/bin/composited`, s'il est sur
    // le disque, part avec la capacite d'affichage (seule origine de cette
    // capacite). Aucune image livree ne le contient encore.
    kernel::native::affichage::lance_compositeur();

    // 6. Mode non interactif : si le disque de donnees a depose un `/autorun`,
    //    on le joue et la machine s'eteint. Ne rend la main que sans script.
    kernel::security::autorisations::charge_retirees();
    kernel::autorun::run_if_present();

    // 7. Boucle interactive.
    shell::run();
}

/// Affiche la banniere d'accueil de Bouchaud OS.
fn banner() {
    use drivers::vga::{self, COLOR_CYAN, COLOR_DEFAULT};
    vga::set_color(COLOR_CYAN);
    println!("Bouchaud OS");
    vga::set_color(COLOR_DEFAULT);
    println!("Version: {} - kernel foundation", VERSION);
    println!("Clavier: AZERTY-FR");
    println!("Shell: Unix-like CLI");
    println!("FS: RAMFS");
    println!("Serial: COM1 debug enabled");
    println!("Objectif: OS souverain francais experimental");
    println!("");
}
