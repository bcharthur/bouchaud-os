// BOUCHAUD_COW_V1 -- la casse d'une copie-a-l'ecriture pour le processus
// courant, AUCUN verrou tenu a l'entree.
//
// Trois appelants, une seule regle :
//   * la faute de page d'ECRITURE sur une PTE presente (ring 3) ;
//   * `fault_in_user_range` (compat Linux) et `usercopy::resident_range` (ABI
//     native), avant toute ecriture du noyau vers l'utilisateur ;
//   * la sortie d'un fil (`clear_child_tid`).
//
// `prepare_casse_cow` rend la page une fois l'ancienne traduction retiree de
// tous les coeurs de cet espace (BOUCHAUD_COW_SANS_DOUBLE_VUE_V1) ; la part de
// l'ancienne frame n'est rendue qu'apres. L'autre proprietaire ne peut donc
// promouvoir l'ancienne frame (et y ecrire) qu'une fois qu'aucun coeur de cet
// espace ne peut plus la lire.

/// Issue de `casse_cow_courant`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IssueCow {
    /// La page est desormais inscriptible pour ce processus.
    Resolue,
    /// Ce n'est pas une page COW inscriptible : rien a faire (la faute reste
    /// une faute).
    PasCow,
    /// Plus de memoire, et l'OOM n'a rien pu rendre.
    SansMemoire,
}

pub fn casse_cow_courant(adresse: u64) -> IssueCow {
    let process = current_process();
    let page = adresse & !(crate::kernel::vmm::PAGE_SIZE - 1);
    loop {
        let issue = process.mm.lock().space.prepare_casse_cow(page, true);
        match issue {
            crate::kernel::vmm::CasseCow::Promue => return IssueCow::Resolue,
            crate::kernel::vmm::CasseCow::Copiee { ancienne } => {
                crate::kernel::vmm::rend_frame_possedee(ancienne);
                return IssueCow::Resolue;
            }
            crate::kernel::vmm::CasseCow::DejaInscriptible => return IssueCow::Resolue,
            crate::kernel::vmm::CasseCow::PasCow => {
                // Decide sous le verrou de `prepare_casse_cow` : la page n'est
                // ni COW inscriptible ni inscriptible. Releve pour le cas ou
                // la faute serait inattendue (un SIGSEGV suit).
                if let Some((pte, possedee, proprietaires)) = process.mm.lock().space.etat_cow(page) {
                    // Au plus dix lignes par seconde : un programme en boucle
                    // rendait la machine muette, son journal plein de ce refus.
                    static DERNIER_NS: AtomicU64 = AtomicU64::new(0);
                    let ici = crate::kernel::timer::monotonic_ns();
                    let avant = DERNIER_NS.load(Ordering::Relaxed);
                    if pte & crate::kernel::vmm::PTE_PRESENT != 0
                        && ici.saturating_sub(avant) >= 100_000_000
                        && DERNIER_NS.compare_exchange(avant, ici, Ordering::Relaxed, Ordering::Relaxed).is_ok()
                    {
                        crate::kernel::dmesg::log_fmt(format_args!(
                            "COW_REFUS pid={} page={:#x} pte={:#x} possedee={} proprietaires={}",
                            process.pid, page, pte, possedee, proprietaires,
                        ));
                    }
                }
                return IssueCow::PasCow;
            }
            crate::kernel::vmm::CasseCow::SansMemoire => {
                // BOUCHAUD_OOM_CONTROLE_V1 : la copie manque de frame comme
                // une faute anonyme -- meme politique, verrou deja rendu.
                if !sur_faute_sans_memoire(process.pid) {
                    return IssueCow::SansMemoire;
                }
            }
        }
    }
}
