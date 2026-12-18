// FORK-CONCURRENT-RUST : le motif de `cargo` en Rust musl (BOUCHAUD_FORK_CONCURRENT_V1).
//
//   fork-concurrent-rust [SECONDES] [LANCEURS] [ALLOCATEURS]
//   fork-concurrent-rust enfant
//
// Cargo n'utilise pas fork() a la main : `std::process::Command` avec une
// fermeture `pre_exec` (le client jobserver en pose une) passe par `fork` puis
// `execve`, depuis un fil quelconque d'un processus a plusieurs fils, pendant
// que d'autres fils allouent et liberent entre eux (un bloc alloue par un fil est
// libere par un autre : metadonnees partagees de l'allocateur de musl). Le
// binaire fautif de cargo est lie a musl : `hlt` de `a_crash()`.
//
// Ici : LANCEURS fils lancent des enfants (tubes stdout/stderr lus par
// `wait_with_output`), ALLOCATEURS chaines de fils se passent des blocs
// verifies par somme (alloue par l'un, verifie et libere par le suivant).
// Sortie : RUST_CONC_FIN cycles=<n> corruptions=<n> echecs=<n>.
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const CHEMIN: &str = "/bin/fork-concurrent-rust";

fn somme(graine: u64, v: &[u64]) -> u64 {
    v.iter().enumerate().fold(graine, |a, (i, x)| a.rotate_left(7) ^ x.wrapping_add(i as u64))
}

struct Bloc {
    graine: u64,
    donnees: Vec<u64>,
    etiquette: String,
    attendu: u64,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("enfant") {
        return;
    }
    let secondes: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let lanceurs: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(6);
    let chaines: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);
    let ballast_mib: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
    println!("RUST_CONC_DEBUT secondes={secondes} lanceurs={lanceurs} chaines={chaines} ballast_mib={ballast_mib}");
    let fin = Arc::new(AtomicBool::new(false));
    let cycles = Arc::new(AtomicU64::new(0));
    let corruptions = Arc::new(AtomicU64::new(0));
    let echecs = Arc::new(AtomicU64::new(0));
    let blocs = Arc::new(AtomicU64::new(0));
    let mut fils = Vec::new();

    // Ballast : une grande memoire privee dont les pages sont reecrites par
    // plusieurs fils (comme le tas de cargo : ~3 800 pages partagees par fork).
    // Un mot par page, une tranche par fil, verifie au tour suivant.
    let pages = ballast_mib * 256;
    let ballast: Arc<Vec<AtomicU64>> =
        Arc::new((0..pages * 512).map(|i| AtomicU64::new(if i % 512 == 0 { 0 } else { i as u64 })).collect());
    for t in 0..(if pages > 0 { 4 } else { 0 }) {
        let (ballast, fin, corruptions) = (ballast.clone(), fin.clone(), corruptions.clone());
        fils.push(thread::spawn(move || {
            let mut tour = 1u64;
            while !fin.load(Ordering::Relaxed) {
                let mut p = t;
                while p < pages {
                    let attendu = ((t as u64) << 56) | ((p as u64) << 20) | (tour - 1);
                    let lu = ballast[p * 512].load(Ordering::Relaxed);
                    if tour > 1 && lu != attendu {
                        corruptions.fetch_add(1, Ordering::Relaxed);
                        println!("RUST_CONC_CORRUPTION quoi=ballast fil={t} page={p} tour={tour} lu={lu:x} attendu={attendu:x}");
                    }
                    ballast[p * 512].store(((t as u64) << 56) | ((p as u64) << 20) | tour, Ordering::Relaxed);
                    p += 4;
                }
                tour += 1;
            }
        }));
    }

    // Chaines de trois fils : A alloue -> B verifie, re-alloue -> C verifie et libere.
    for c in 0..chaines {
        let (tx_ab, rx_ab) = mpsc::sync_channel::<Bloc>(64);
        let (tx_bc, rx_bc) = mpsc::sync_channel::<Bloc>(64);
        {
            let (fin, blocs) = (fin.clone(), blocs.clone());
            fils.push(thread::spawn(move || {
                let mut graine = 0x1234_5678u64 + c as u64;
                while !fin.load(Ordering::Relaxed) {
                    graine = graine.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let n = 1 + (graine >> 40) as usize % 3000;
                    let donnees: Vec<u64> = (0..n as u64).map(|i| graine ^ (i * 0x9E37)).collect();
                    let attendu = somme(graine, &donnees);
                    let etiquette = format!("bloc-{graine:x}-{n}");
                    if tx_ab.send(Bloc { graine, donnees, etiquette, attendu }).is_err() {
                        break;
                    }
                    blocs.fetch_add(1, Ordering::Relaxed);
                }
            }));
        }
        {
            let corruptions = corruptions.clone();
            fils.push(thread::spawn(move || {
                for mut b in rx_ab {
                    if somme(b.graine, &b.donnees) != b.attendu
                        || b.etiquette != format!("bloc-{:x}-{}", b.graine, b.donnees.len())
                    {
                        corruptions.fetch_add(1, Ordering::Relaxed);
                        println!("RUST_CONC_CORRUPTION etage=B graine={:x}", b.graine);
                    }
                    b.donnees.extend_from_slice(&[b.graine; 17]);
                    b.attendu = somme(b.graine, &b.donnees);
                    b.etiquette.push_str("-b");
                    if tx_bc.send(b).is_err() {
                        break;
                    }
                }
            }));
        }
        {
            let corruptions = corruptions.clone();
            fils.push(thread::spawn(move || {
                for b in rx_bc {
                    if somme(b.graine, &b.donnees) != b.attendu || !b.etiquette.ends_with("-b") {
                        corruptions.fetch_add(1, Ordering::Relaxed);
                        println!("RUST_CONC_CORRUPTION etage=C graine={:x}", b.graine);
                    }
                }
            }));
        }
    }

    // Lanceurs : Command + pre_exec (force fork+exec), tubes lus jusqu'a la fin.
    for l in 0..lanceurs {
        let (fin, cycles, echecs, corruptions) = (fin.clone(), cycles.clone(), echecs.clone(), corruptions.clone());
        fils.push(thread::spawn(move || {
            let mut tampon: Vec<String> = Vec::new();
            while !fin.load(Ordering::Relaxed) {
                let mut cmd = Command::new(CHEMIN);
                cmd.args(["enfant", "vide"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
                // SAFETY : la fermeture ne fait rien ; elle force le chemin fork + exec.
                unsafe { cmd.pre_exec(|| Ok(())) };
                match cmd.spawn().and_then(|c| c.wait_with_output()) {
                    Ok(sortie) if sortie.status.success() => {
                        cycles.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {
                        echecs.fetch_add(1, Ordering::Relaxed);
                    }
                }
                tampon.push(format!("cycle-{l}-{}", cycles.load(Ordering::Relaxed)));
                if tampon.len() > 200 {
                    if tampon.iter().any(|s| !s.starts_with("cycle-")) {
                        corruptions.fetch_add(1, Ordering::Relaxed);
                    }
                    tampon.clear();
                }
            }
        }));
    }

    let debut = Instant::now();
    let mut prochain = 5;
    while debut.elapsed() < Duration::from_secs(secondes) {
        thread::sleep(Duration::from_millis(200));
        if debut.elapsed().as_secs() >= prochain {
            println!(
                "RUST_CONC t={} cycles={} blocs={} corruptions={} echecs={}",
                debut.elapsed().as_secs(),
                cycles.load(Ordering::Relaxed),
                blocs.load(Ordering::Relaxed),
                corruptions.load(Ordering::Relaxed),
                echecs.load(Ordering::Relaxed)
            );
            prochain += 5;
        }
    }
    fin.store(true, Ordering::Relaxed);
    for f in fils {
        let _ = f.join();
    }
    println!(
        "RUST_CONC_FIN cycles={} corruptions={} echecs={}",
        cycles.load(Ordering::Relaxed),
        corruptions.load(Ordering::Relaxed),
        echecs.load(Ordering::Relaxed)
    );
}
