//! Cœur générique de Bouchaud OS.
//!
//! Les sources sont désormais classées physiquement par sous-système. Les noms
//! historiques restent temporairement stables grâce à `#[path]` afin que cette
//! migration ne mélange pas refactor structurel et changement de comportement.

#[path = "../compat/linux/mod.rs"]
pub mod abi;
/// Extinction ACPI reelle (bloc PM1 + objet `\_S5_` du DSDT).
pub mod acpi_s5;
pub mod autorun;
#[path = "navigateur/mod.rs"]
pub mod navigateur;
#[path = "memory/page_cache.rs"]
pub mod clean_page_cache;
pub mod etat_systeme;
pub mod diagnostic;
pub mod bureau;
pub mod historique;
pub mod historique_reglages;
pub mod incidents;
pub mod pourquoi;
pub mod releve;
#[path = "memory/readahead.rs"]
pub mod readahead;
/// Prechauffage du cache de pages propres pour le navigateur.
#[path = "memory/prechauffage.rs"]
pub mod prechauffage;
/// Politique pure et fil de recuperation en arriere-plan (filigranes a la kswapd).
#[path = "memory/reclamation_politique.rs"]
pub mod reclamation_politique;
#[path = "memory/reclamation_fond.rs"]
pub mod reclamation_fond;
#[path = "memory/frame_cache.rs"]
pub mod frame_cache;
#[path = "memory/pressure.rs"]
pub mod memory_pressure;
#[path = "memory/oom.rs"]
pub mod oom;
#[path = "memory/cow.rs"]
pub mod cow;
#[path = "debug/dmesg.rs"]
pub mod dmesg;
pub mod fermeture;
/// L'observatoire : UNE source de verite pour le demarrage, l'interface et la
/// boite noire. Voir `services/mod.rs`.
#[path = "services/mod.rs"]
pub mod services;
pub mod service_confine;
#[path = "debug/lab/mod.rs"]
pub mod lab; // LAB MODE : anneau d'evenements, auditeur, debugger distant

#[path = "debug/blackbox.rs"]
pub mod blackbox; // BOUCHAUD_TRIGKEY_BLACKBOX_V1
#[path = "debug/panique_voulue.rs"]
pub mod panique_voulue;
#[path = "debug/blackbox_depart.rs"]
pub mod blackbox_depart;
#[path = "debug/souffle.rs"]
pub mod souffle; // etat de survie de l'enregistreur
#[path = "debug/bobine.rs"]
pub mod bobine; // tambour RAM de l'enregistreur, pur
#[path = "process/elf.rs"]
pub mod elf;
#[path = "process/loader/mod.rs"]
pub mod loader;
#[path = "process/exec.rs"]
pub mod exec;
#[path = "object/fd.rs"]
pub mod fd;
#[path = "object/handle.rs"]
pub mod handle;
#[path = "memory/heap.rs"]
pub mod heap;
#[path = "memory/magasin.rs"]
pub mod magasin;
#[path = "memory/compagnon.rs"]
pub mod compagnon;
#[path = "memory/dma_compagnon.rs"]
pub mod dma_compagnon;
#[path = "memory/pages_tas.rs"]
pub mod pages_tas;
#[path = "memory/dalles_tas.rs"]
pub mod dalles_tas;
#[path = "memory/arene_dma.rs"]
pub mod arene_dma;
pub mod input;
#[path = "debug/journal.rs"]
pub mod journal;
#[path = "memory/physical.rs"]
pub mod memory;
#[path = "debug/panic.rs"]
pub mod panic;
#[path = "memory/shared.rs"]
pub mod partage;
#[path = "debug/perf.rs"]
pub mod perf;
pub mod portable;
pub mod power;
#[path = "process/process.rs"]
pub mod process;
#[path = "process/resource.rs"]
pub mod resource;
// BOUCHAUD_C24_FAUTES_PAR_PROCESSUS
//
// Le livre de comptes des fautes de page. Module PUR : ni `crate::`, ni
// `unsafe`, ni horloge -- l'instant est un parametre. C'est ce qui permet a
// `tools/process/test_fautes.rs` de l'exercer sur l'hote, alors que le chemin
// de faute lui-meme ne s'execute que dans QEMU.
#[path = "process/fautes.rs"]
pub mod fautes;
// BOUCHAUD_C24_TOPOLOGIE_CPU
//
// Ce que le monde utilisateur apprend du nombre de processeurs. Module PUR :
// les plages Linux ont des cas limites tous muets -- « 0 » et non « 0-0 »,
// « 0-15 » et non « 0-16 », rien du tout pour zero -- et chacun se traduit par
// une mauvaise taille de pool de threads, jamais par une erreur.
#[path = "cpu_topologie.rs"]
pub mod cpu_topologie;
// BOUCHAUD_C25_FENETRE_DE_PILE
//
// La place que la pile initiale d'un processus demande vraiment. Module PUR :
// le defaut qu'il evite est MUET -- `AddressSpace::write()` passe par la vue
// noyau des tables, donc une page absente perd l'ecriture au lieu de fauter.
#[path = "process/pile_initiale.rs"]
pub mod pile_initiale;
#[path = "scheduler/core.rs"]
pub mod scheduler;
#[path = "scheduler/echeances.rs"]
pub mod echeances;
#[path = "scheduler/continuation.rs"]
pub mod continuation;
#[path = "scheduler/cycle_vie.rs"]
pub mod cycle_vie;
// BOUCHAUD_PREEMPTION_NOYAU_SURE_V1 : la decision pure, partagee avec le test hote.
#[path = "scheduler/preemption_noyau.rs"]
pub mod preemption_noyau;
#[path = "scheduler/attribution_reveil.rs"]
pub mod attribution_reveil;
#[path = "process/signal.rs"]
pub mod signal;
pub mod sync;
#[path = "syscall/legacy.rs"]
pub mod syscall;
pub mod sysroot;
pub(crate) mod system_metrics;
// BOUCHAUD_UPDATE_MECANISME_V1 : passage du chargeur, commit de sante sur META.
pub mod update;
#[path = "process/thread.rs"]
pub mod task;
#[path = "time/accord.rs"]
pub mod accord_horloges;
#[path = "time/timer.rs"]
pub mod timer;
pub mod garde_redemarrage;
#[path = "time/vol_hote.rs"]
pub mod vol_hote;
/// BOUCHAUD_REVEIL_PRECIS_V1 (P13+) : quelle echeance armer avant `hlt` (pur, teste sur l'hote).
#[path = "time/rafale_pit.rs"]
pub mod rafale_pit;
#[path = "time/reveil_precis.rs"]
pub mod reveil_precis;
/// BOUCHAUD_CARTE_VMA_TRIEE_V1 : carte d'intervalles triee (pur, teste sur l'hote).
#[path = "memory/carte_vma.rs"]
pub mod carte_vma;
#[path = "memory/vma.rs"]
pub mod vma;
#[path = "memory/frames_libres.rs"]
pub mod frames_libres;
#[path = "memory/projection.rs"]
pub mod projection;
#[path = "memory/vdso.rs"]
pub mod vdso;
#[path = "memory/fenetre_basse.rs"]
pub mod fenetre_basse;
#[path = "memory/virtual.rs"]
pub mod vmm;

pub mod security;
pub mod native;
#[path = "object/readiness.rs"]
pub mod readiness;
