// BOUCHAUD_VEILLE_V1 -- geler les applications pendant la veille.
//
// Un fil d'une application gelee s'endort au moment de RENDRE LA MAIN au ring 3
// (fin d'appel systeme, ou interruption qui l'a surpris en calcul) : il ne tient
// alors aucun verrou du noyau. Un fil deja endormi dans un appel y reste ; il se
// gelera s'il en sort. Les services du systeme ne sont jamais geles, et une
// application gelee peut toujours etre terminee : l'attente est interruptible.

/// Une veille est en cours. Lu sans verrou a chaque retour au ring 3.
static GEL: AtomicBool = AtomicBool::new(false);
static FILE_GEL: crate::kernel::sync::WaitQueue = crate::kernel::sync::WaitQueue::new();

/// Gele les processus `racines` et tous leurs descendants. Rend leur nombre.
pub fn gele_applications(racines: &[u32]) -> usize {
    let mut geles = 0;
    for pid in racines.iter().flat_map(|&racine| arbre_de(racine)) {
        if let Some(processus) = process_by_pid(pid) {
            geles += !processus.gele.swap(true, Ordering::AcqRel) as usize;
        }
    }
    GEL.store(true, Ordering::Release);
    geles
}

/// Tout repart exactement ou il s'etait arrete.
pub fn degele_applications() {
    GEL.store(false, Ordering::Release);
    for processus in processes() {
        processus.gele.store(false, Ordering::Release);
    }
    FILE_GEL.wake_all();
}

#[inline]
pub fn doit_geler() -> bool {
    GEL.load(Ordering::Acquire) && try_current().is_some_and(|t| t.process.gele.load(Ordering::Acquire))
}

/// Au retour vers le ring 3, interruptions ouvertes.
#[inline]
pub fn point_de_gel() {
    while doit_geler() {
        let billet = FILE_GEL.ticket();
        if doit_geler() {
            FILE_GEL.wait(billet);
        }
    }
}
