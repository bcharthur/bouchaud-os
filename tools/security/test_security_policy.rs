extern crate alloc;

mod capability {
    include!("../../src/kernel/security/capability.rs");
}
mod credentials {
    include!("../../src/kernel/security/credentials.rs");
}
mod profile {
    include!("../../src/kernel/security/profile.rs");
}
mod access {
    include!("../../src/kernel/security/access.rs");
}
mod path {
    include!("../../src/kernel/security/path.rs");
}

use access::{mode_allows, sticky_allows, AccessMask};
use capability::Capabilities;
use credentials::{CredentialError, Credentials};
use profile::{
    capabilities, classify, eligible_jit_rwx, initial_capabilities, runtime_java_image, runtime_jit_image, runtime_wine_image,
    transition_capabilities, transition_exec, SecurityProfile,
};

const PROT_WRITE: u32 = 2;
const PROT_EXEC: u32 = 4;

fn protection_allowed(caps: Capabilities, prot: u32, anonymous: bool) -> bool {
    if prot & PROT_WRITE != 0 && prot & PROT_EXEC != 0 {
        return false;
    }
    if prot & PROT_EXEC != 0 && !caps.contains(Capabilities::EXEC) {
        return false;
    }
    if prot & PROT_EXEC != 0 && anonymous && !caps.contains(Capabilities::JIT) {
        return false;
    }
    true
}

#[test]
fn strict_wx_even_for_system() {
    assert!(!protection_allowed(
        capabilities(SecurityProfile::System),
        PROT_WRITE | PROT_EXEC,
        true
    ));
}

#[test]
fn anonymous_exec_is_a_jit_capability() {
    let user = capabilities(SecurityProfile::User);
    assert!(!protection_allowed(user, PROT_EXEC, true));
    let system = capabilities(SecurityProfile::System);
    assert!(protection_allowed(system, PROT_EXEC, true));
}

#[test]
fn browser_content_is_not_device_or_admin() {
    let caps = capabilities(SecurityProfile::BrowserContent);
    assert!(caps.contains(Capabilities::IPC_TRANSFER));
    assert!(caps.contains(Capabilities::JIT));
    assert!(!caps.contains(Capabilities::DEVICE_IO));
    assert!(!caps.contains(Capabilities::SYSTEM_ADMIN));
    assert!(!caps.contains(Capabilities::SET_IDENTITY));
}

#[test]
fn untrusted_location_wins_over_browser_name() {
    assert_eq!(
        classify("/tmp/BrowserHost", 0),
        SecurityProfile::Untrusted
    );
}

#[test]
fn non_root_cannot_gain_broker_device_capability_by_exec_name() {
    let caps = initial_capabilities("/usr/bin/bo-navigateur", 1000);
    assert!(caps.contains(Capabilities::EXEC));
    assert!(!caps.contains(Capabilities::DEVICE_IO));
    assert!(!caps.contains(Capabilities::SYSTEM_ADMIN));
}

#[test]
fn root_launch_of_trusted_broker_is_deliberately_reduced() {
    let caps = initial_capabilities("/usr/bin/bo-navigateur", 0);
    assert!(caps.contains(Capabilities::DEVICE_IO));
    assert!(caps.contains(Capabilities::JIT));
    assert!(caps.contains(Capabilities::IPC_TRANSFER));
    assert!(!caps.contains(Capabilities::SYSTEM_ADMIN));
}

#[test]
fn profile_transition_never_manufactures_authority() {
    let user = capabilities(SecurityProfile::User);
    let attempted_system = transition_capabilities(user, SecurityProfile::System);
    assert_eq!(attempted_system, user);
    assert!(!attempted_system.contains(Capabilities::SYSTEM_ADMIN));
}

#[test]
fn privileged_setuid_is_irreversible_after_cap_drop() {
    let mut creds = Credentials::new(0, 0);
    creds.set_uid(1000, Capabilities::ALL).unwrap();
    assert_eq!(creds.euid, 1000);
    assert_eq!(
        creds.set_uid(0, capabilities(SecurityProfile::User)),
        Err(CredentialError::PermissionDenied)
    );
}

#[test]
fn unix_mode_owner_group_other_is_enforced() {
    let owner = Credentials::new(1000, 1000);
    let other = Credentials::new(2000, 2000);
    assert!(mode_allows(owner, 1000, 1000, 0o640, AccessMask::READ, false));
    assert!(mode_allows(owner, 1000, 1000, 0o640, AccessMask::WRITE, false));
    assert!(!mode_allows(other, 1000, 1000, 0o640, AccessMask::READ, false));
}

#[test]
fn root_still_needs_an_execute_bit_for_files() {
    let root = Credentials::new(0, 0);
    assert!(!mode_allows(root, 1000, 1000, 0o644, AccessMask::EXECUTE, false));
    assert!(mode_allows(root, 1000, 1000, 0o744, AccessMask::EXECUTE, false));
}

#[test]
fn sticky_directory_protects_other_users_files() {
    let alice = Credentials::new(1000, 1000);
    let root = Credentials::new(0, 0);
    assert!(!sticky_allows(alice, 0, 0o1777, 1001));
    assert!(sticky_allows(alice, 0, 0o1777, 1000));
    assert!(sticky_allows(root, 0, 0o1777, 1001));
}

#[test]
fn untrusted_profile_has_minimal_authority() {
    let caps = capabilities(SecurityProfile::Untrusted);
    assert!(caps.contains(Capabilities::EXEC));
    assert!(!caps.contains(Capabilities::IPC_TRANSFER));
    assert!(!caps.contains(Capabilities::DEVICE_IO));
    assert!(!caps.contains(Capabilities::DEBUG));
}


#[test]
fn canonical_path_collapses_dotdot_before_policy() {
    assert_eq!(path::normalize_absolute("/tmp/a/../ok"), "/tmp/ok");
    assert_eq!(path::normalize_absolute("/tmp/../../etc/x"), "/etc/x");
    assert_eq!(path::normalize_absolute("//dev/./fb0"), "/dev/fb0");
}

#[test]
fn canonical_relative_path_uses_exact_dirfd_base() {
    assert_eq!(path::canonical_from_base("/tmp", "x"), "/tmp/x");
    assert_eq!(
        path::canonical_from_base("/persist/private", "../../tmp/x"),
        "/tmp/x"
    );
    assert_eq!(
        path::canonical_from_base("/tmp", "/dev/fb0"),
        "/dev/fb0"
    );
}

/// BOUCHAUD_HERITAGE_APRES_EXEC_V1 : un fils de posix_spawn qui a DEJA
/// execute son image quand le pere lui transmet son contexte. Il herite de
/// l'etat du courtier au moment du fork, puis subit la transition d'exec :
/// role de rendu, droits du courtier perdus, no_new_privs pose. L'ancien
/// heritage collait l'etat du courtier sous l'image du WebWorker (profil
/// BrowserBroker, no_new_privs=0 : endurance 37654172489, NNP_ABSENT).
#[test]
fn fils_deja_execute_herite_puis_transite_vers_son_role() {
    let courtier = "/usr/libexec/ladybird/BouchaudBrowserHost";
    let pere_profil = classify(courtier, 0);
    assert_eq!(pere_profil, SecurityProfile::BrowserBroker);
    let pere_droits = initial_capabilities(courtier, 0);
    assert!(pere_droits.contains(Capabilities::NET_CONNECT));

    let (profil, droits, nnp) =
        profile::transition_exec(pere_droits, false, "/usr/libexec/ladybird/WebWorker", 0);
    assert_eq!(profil, SecurityProfile::BrowserContent);
    assert!(nnp, "un role de rendu herite d'un courtier doit porter no_new_privs");
    assert!(!droits.contains(Capabilities::NET_CONNECT));
    assert!(!droits.contains(Capabilities::DEVICE_IO));
    // Le rendu garde JIT (LibJS) : seul ce que le courtier a EN PLUS tombe.
    assert_eq!(droits, pere_droits.intersection(capabilities(SecurityProfile::BrowserContent)));
}

/// no_new_privs ne redescend jamais, meme vers une image plus privilegiee.
#[test]
fn transition_exec_ne_retire_jamais_no_new_privs() {
    let rendu = capabilities(SecurityProfile::BrowserContent);
    let (profil, droits, nnp) =
        profile::transition_exec(rendu, true, "/usr/libexec/ladybird/BouchaudBrowserHost", 0);
    assert_eq!(profil, SecurityProfile::BrowserBroker);
    assert!(nnp);
    // Les droits sont intersectes : un exec vers le courtier ne rend rien.
    assert!(!droits.contains(Capabilities::NET_CONNECT));
}

// BOUCHAUD_JIT_RWX_V1

#[test]
fn seul_le_lanceur_java_d_un_jdk_installe_est_reconnu() {
    for image in [
        "/usr/lib/jvm/java-21-openjdk/bin/java",
        "/usr/lib/jvm/jdk-21.0.5+11/bin/java",
        "/usr/lib/jvm/jre8/jre/bin/java",
    ] {
        assert!(runtime_java_image(image), "{image}");
        assert_eq!(classify(image, 1000), SecurityProfile::RuntimeJit, "{image}");
    }
    for image in [
        "/tmp/usr/lib/jvm/x/bin/java",
        "/tmp/java",
        "/home/user/jdk/bin/java",
        "/usr/lib/jvm/x/bin/javac",
        "/usr/lib/jvm/x/bin/java/x",
        "/usr/lib/jvm//bin/java",
        "/usr/lib/jvm/../bin/java",
        "/usr/lib/jvm/./bin/java",
        "/usr/lib/jvm/a/b/bin/java",
        "/usr/lib/jvm/x/lib/java",
        "usr/lib/jvm/x/bin/java",
    ] {
        assert!(!runtime_java_image(image), "{image}");
        assert_ne!(classify(image, 1000), SecurityProfile::RuntimeJit, "{image}");
    }
}

#[test]
fn seuls_les_deux_lanceurs_wine_du_systeme_sont_reconnus() {
    for image in ["/usr/bin/wine", "/usr/bin/wine-preloader"] {
        assert!(runtime_wine_image(image) && runtime_jit_image(image) && !runtime_java_image(image), "{image}");
        assert_eq!(classify(image, 1000), SecurityProfile::RuntimeJit, "{image}");
    }
    for image in [
        "/usr/bin/wineserver",
        "/usr/bin/wine/x",
        "/usr/bin/../bin/wine",
        "/usr/bin//wine",
        "/usr/local/bin/wine",
        "/tmp/usr/bin/wine",
        "/home/atelier/Applications/wine",
        "/home/atelier/Applications/jeu/usr/bin/wine-preloader",
        "usr/bin/wine",
        "wine",
        "",
    ] {
        assert!(!runtime_wine_image(image) && !runtime_jit_image(image), "{image}");
        assert_ne!(classify(image, 1000), SecurityProfile::RuntimeJit, "{image}");
    }
}

#[test]
fn seul_runtime_jit_hors_no_new_privs_est_eligible_a_jit_rwx() {
    for profil in [
        SecurityProfile::System,
        SecurityProfile::User,
        SecurityProfile::BrowserBroker,
        SecurityProfile::BrowserContent,
        SecurityProfile::BrowserNetwork,
        SecurityProfile::Installee,
        SecurityProfile::Untrusted,
    ] {
        assert!(!eligible_jit_rwx(profil, false), "{profil:?}");
        assert!(!eligible_jit_rwx(profil, true), "{profil:?}");
        assert!(!capabilities(profil).contains(Capabilities::JIT_RWX), "{profil:?}");
    }
    assert!(eligible_jit_rwx(SecurityProfile::RuntimeJit, false));
    assert!(!eligible_jit_rwx(SecurityProfile::RuntimeJit, true));
    assert!(!Capabilities::ALL.contains(Capabilities::JIT_RWX));
}

#[test]
fn jit_rwx_ne_traverse_pas_l_intersection_des_droits() {
    // Meme un processus qui la porterait la perd a l'exec : seule la
    // politique (proprietaire root verifie) peut la rendre.
    let porte = capabilities(SecurityProfile::RuntimeJit).union(Capabilities::JIT_RWX);
    assert!(!transition_capabilities(porte, SecurityProfile::RuntimeJit).contains(Capabilities::JIT_RWX));
    let (profil, droits, nnp) =
        transition_exec(porte, false, "/usr/lib/jvm/jdk/bin/java", 0);
    assert_eq!(profil, SecurityProfile::RuntimeJit);
    assert!(!droits.contains(Capabilities::JIT_RWX));
    assert!(!nnp);
    assert!(!initial_capabilities("/usr/lib/jvm/jdk/bin/java", 0).contains(Capabilities::JIT_RWX));
}

#[test]
fn un_rendu_web_qui_execute_java_reste_sandboxe() {
    // no_new_privs est monotone : un WebContent compromis qui lancerait java
    // n'obtiendrait ni le profil eligible sans le drapeau, ni JIT_RWX.
    let (profil, _droits, nnp) = transition_exec(
        capabilities(SecurityProfile::BrowserContent),
        true,
        "/usr/lib/jvm/jdk/bin/java",
        1000,
    );
    assert!(nnp);
    assert!(!eligible_jit_rwx(profil, nnp));
}

/// Une application telechargee puis installee n'est ni le systeme, meme lancee
/// par root, ni un role du navigateur, meme si elle en prend le nom.
#[test]
fn une_application_installee_n_est_jamais_le_systeme() {
    for image in [
        "/home/atelier/Applications/jeu/programme",
        "/home/atelier/Applications/jeu/squashfs-root/AppRun",
        "/home/atelier/Applications/RequestServer",
        "/Applications/x/bo-navigateur",
        "/usr/bin/wineserver",
        "/usr/bin/wine64-preloader",
    ] {
        assert_eq!(classify(image, 0), SecurityProfile::Installee, "{image}");
        let droits = initial_capabilities(image, 0);
        assert!(!droits.contains(Capabilities::DEVICE_IO) && !droits.contains(Capabilities::JIT_RWX), "{image}");
        // Et rien ne se regagne en lancant ensuite un programme du systeme.
        let (_, apres, _) = transition_exec(droits, false, "/bin/sh", 0);
        assert!(!apres.contains(Capabilities::DEVICE_IO), "{image}");
    }
    // Le lanceur Wine a son profil, avec exactement les memes droits.
    // Un seul ecart : l'IDE, programme Java, lance Git et Claude.
    assert_eq!(capabilities(SecurityProfile::RuntimeJit),
        capabilities(SecurityProfile::Installee).union(Capabilities::SECRETS));
    assert!(!initial_capabilities("/usr/bin/wine", 0).contains(Capabilities::DEVICE_IO));
    assert_eq!(classify("/home/atelier/projet/outil", 0), SecurityProfile::System);
    assert_eq!(classify("/tmp/Applications/x", 0), SecurityProfile::Untrusted);
}

/// BOUCHAUD_SECRETS_V1 : qui peut lire les identifiants de l'utilisateur.
#[test]
fn une_application_installee_ne_lit_pas_les_identifiants() {
    let lit = |c: Capabilities| c.contains(Capabilities::SECRETS);
    for image in ["/usr/bin/git", "/usr/bin/bash", "/usr/lib/jvm/java-25-openjdk/bin/java", "/bo-navigateur"] {
        assert!(lit(initial_capabilities(image, 0)), "{image}");
        assert!(lit(initial_capabilities(image, 1000)), "{image}");
    }
    for image in ["/home/atelier/Applications/jeu/jeu", "/usr/bin/wine", "/usr/bin/wine-preloader",
        "/usr/lib/wine/wineserver", "/usr/lib/frame/frame-fond", "/persist/Downloads/x", "/tmp/x"] {
        assert!(!lit(initial_capabilities(image, 0)), "{image}");
        // Ni en passant ensuite par un programme de confiance.
        let (_, droits, nnp) = transition_exec(initial_capabilities("/usr/bin/bash", 0), false, image, 0);
        assert!(!lit(droits), "{image}");
        for relais in ["/usr/bin/bash", "/usr/bin/git", "/usr/lib/jvm/java-25-openjdk/bin/java"] {
            assert!(!lit(transition_exec(droits, nnp, relais, 0).1), "{image} puis {relais}");
        }
    }
}
