//! Pseudo-terminaux pour les consoles intégrées. Un numéro seul ne confère
//! aucun accès. L'ouvreur doit posséder le maître ou un esclave hérité.
use super::{errno, user_read, user_write};
use crate::kernel::{
    fd::{self, FdKind},
    sync::SpinLock,
    task,
};
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};

const MAX: usize = 65536;
const MAITRE: usize = 0;
const ESCLAVE: usize = 1;
static SUIVANT: AtomicU32 = AtomicU32::new(1);

pub struct Pty {
    id: u32,
    verrouille: bool,
    ouverts: [usize; 2],
    attache: bool,
    fenetre: [u8; 8],
    modes: [u8; 36],
    files: [VecDeque<u8>; 2],
    ligne: Vec<u8>,
    eof: bool,
    /// Groupe au premier plan ; 0 tant que personne ne l'a designe ni demande.
    groupe: u32,
    /// Signaux a envoyer au groupe, une fois le verrou du pty rendu.
    signaux: Vec<(u32, u32)>,
}

type Paire = Arc<SpinLock<Pty>>;

impl Pty {
    fn nouveau(id: u32) -> Self {
        let mut modes = [0; 36];
        for (i, v) in [0o002402u32, 0o5, 0o277, 0o105073].into_iter().enumerate() {
            modes[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        modes[17..24].copy_from_slice(&[3, 28, 127, 21, 4, 0, 1]);
        Self {
            id,
            modes,
            verrouille: true,
            attache: false,
            ouverts: [0; 2],
            fenetre: [24, 0, 80, 0, 0, 0, 0, 0],
            files: Default::default(),
            ligne: Vec::new(),
            eof: false,
            groupe: 0,
            signaux: Vec::new(),
        }
    }
    pub fn ouvre(&mut self, c: usize) {
        self.ouverts[c] += 1;
        self.attache |= c == ESCLAVE;
    }
    pub fn ferme(&mut self, c: usize) {
        self.ouverts[c] -= 1;
    }
    pub fn perdu(&self, c: usize) -> bool {
        self.ouverts[1 - c] == 0 && (c == ESCLAVE || self.attache)
    }
    pub fn lisible(&self, c: usize) -> bool {
        !self.files[c].is_empty() || (c == ESCLAVE && self.eof) || self.perdu(c)
    }
    pub fn inscriptible(&self, c: usize) -> bool {
        if self.perdu(c) {
            return true;
        }
        if c == ESCLAVE {
            return self.files[MAITRE].len() <= MAX - 2;
        }
        self.files[ESCLAVE].len() + self.ligne.len() < MAX
            && (self.modes[12] & 8 == 0 || self.files[MAITRE].len() <= MAX - 3)
    }
    fn sortie(&mut self, b: u8) {
        if b == b'\n' && self.modes[4] & 5 == 5 {
            self.files[MAITRE].push_back(b'\r');
        }
        self.files[MAITRE].push_back(b);
    }
    fn entree(&mut self, mut b: u8) {
        let echo = self.modes[12] & 8 != 0;
        // ISIG : INTR et QUIT ne sont pas des donnees, ils signalent le premier plan
        // (BOUCHAUD_GROUPES_PROCESSUS_V1). Sans groupe designe : rien, comme
        // un terminal sans premier plan.
        if self.modes[12] & 1 != 0 && b != 0 {
            let signal = if b == self.modes[17] {
                Some(2) // SIGINT
            } else if b == self.modes[18] {
                Some(3) // SIGQUIT
            } else {
                None
            };
            if let Some(signal) = signal {
                if self.modes[12] & 0x80 == 0 {
                    self.ligne.clear();
                    self.files[ESCLAVE].clear();
                }
                if echo {
                    self.files[MAITRE].extend(b"^");
                    self.files[MAITRE].push_back(if signal == 2 { b'C' } else { b'\\' });
                }
                if self.groupe > 1 {
                    self.signaux.push((self.groupe, signal));
                }
                return;
            }
        }
        if b == b'\r' && self.modes[1] & 1 != 0 {
            b = b'\n';
        }
        if self.modes[12] & 2 == 0 {
            self.files[ESCLAVE].push_back(b);
        } else if b == self.modes[19] && b != 0 {
            if self.ligne.pop().is_some() && echo {
                self.files[MAITRE].extend(b"\x08 \x08");
            }
            return;
        } else if b == self.modes[21] && b != 0 {
            self.eof = self.ligne.is_empty();
            self.files[ESCLAVE].extend(self.ligne.drain(..));
            return;
        } else if b == b'\n' {
            self.files[ESCLAVE].extend(self.ligne.drain(..));
            self.files[ESCLAVE].push_back(b);
        } else if self.ligne.len() < 4095 {
            self.ligne.push(b);
        } else {
            return;
        }
        if echo {
            self.sortie(b);
        }
    }
}

pub fn existe(path: &str) -> bool {
    path == "/dev/ptmx" || (path.starts_with("/dev/pts/") && matches!(ouvre(path), Some(Ok(_))))
}

pub fn ouvre(path: &str) -> Option<Result<FdKind, i64>> {
    if path == "/dev/ptmx" {
        return Some(
            SUIVANT
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |i| i.checked_add(1))
                .map(|id| FdKind::Pty(Arc::new(SpinLock::new(Pty::nouveau(id))), MAITRE))
                .map_err(|_| -errno::ENOSPC),
        );
    }
    let tty = path == "/dev/tty";
    let id = if tty {
        None
    } else {
        Some(path.strip_prefix("/dev/pts/")?.parse::<u32>().ok()?)
    };
    let process = task::current_process();
    let table = process.files.lock();
    for d in table.iter() {
        let FdKind::Pty(p, c) = &d.kind else { continue };
        let etat = p.lock();
        if tty && *c != ESCLAVE || id.is_some_and(|n| n != etat.id) {
            continue;
        }
        if !tty && (etat.verrouille || etat.ouverts[MAITRE] == 0) {
            return Some(Err(-errno::EIO));
        }
        return Some(Ok(FdKind::Pty(p.clone(), ESCLAVE)));
    }
    if tty {
        None
    } else {
        Some(Err(-errno::ENOENT))
    }
}

pub fn lit(p: &Paire, c: usize, addr: u64, count: usize, non_bloquant: bool) -> i64 {
    loop {
        let ticket = fd::readiness_ticket();
        let mut t = p.lock();
        let mut n = count.min(t.files[c].len()).min(4096);
        if c == ESCLAVE && t.modes[12] & 2 != 0 {
            if let Some(i) = t.files[c].iter().take(n).position(|&b| b == b'\n') {
                n = i + 1;
            }
        }
        if n > 0 {
            let buf: Vec<_> = t.files[c].drain(..n).collect();
            drop(t);
            fd::notifie_cle(fd::cle_de(p));
            return if user_write(addr, &buf) {
                n as i64
            } else {
                -errno::EFAULT
            };
        }
        if c == ESCLAVE && t.eof {
            t.eof = false;
            return 0;
        }
        if t.perdu(c) {
            return if c == MAITRE { -errno::EIO } else { 0 };
        }
        if non_bloquant {
            return -errno::EAGAIN;
        }
        if c == ESCLAVE && t.modes[12] & 2 == 0 && t.modes[23] == 0 && t.modes[22] == 0 {
            return 0;
        }
        drop(t);
        fd::wait_readiness(ticket, None);
    }
}

pub fn ecrit(p: &Paire, c: usize, data: &[u8], non_bloquant: bool) -> i64 {
    loop {
        let ticket = fd::readiness_ticket();
        let mut t = p.lock();
        if t.perdu(c) {
            return -errno::EIO;
        }
        let mut n = 0;
        for &b in data.iter().take(4096) {
            if !t.inscriptible(c) {
                break;
            }
            if c == MAITRE {
                t.entree(b);
            } else {
                t.sortie(b);
            }
            n += 1;
        }
        let signaux = core::mem::take(&mut t.signaux);
        drop(t);
        for (groupe, signal) in signaux {
            super::proc::signale_groupe(groupe, signal);
        }
        if n > 0 {
            fd::notifie_cle(fd::cle_de(p));
            return n;
        }
        if non_bloquant {
            return -errno::EAGAIN;
        }
        fd::wait_readiness(ticket, None);
    }
}

pub fn ioctl(p: &Paire, c: usize, req: u64, arg: u64) -> i64 {
    let taille = match req {
        0x40045431 if c == MAITRE => 4, // TIOCSPTLCK
        0x5414 => 8,                    // TIOCSWINSZ
        0x5402..=0x5404 => 36,          // TCSETS, TCSETSW, TCSETSF
        0x5410 => 4,                    // TIOCSPGRP
        _ => 0,
    };
    if taille != 0 {
        let Some(buf) = user_read(arg, taille) else {
            return -errno::EFAULT;
        };
        let mut t = p.lock();
        match req {
            0x40045431 => t.verrouille = buf.iter().any(|&v| v != 0),
            0x5414 => t.fenetre.copy_from_slice(&buf),
            0x5410 => t.groupe = u32::from_le_bytes(buf.try_into().unwrap()),
            _ => {
                if req == 0x5404 {
                    t.files[ESCLAVE].clear();
                    t.ligne.clear();
                    t.eof = false;
                } else if buf[12] & 2 == 0 {
                    let Pty { files, ligne, .. } = &mut *t;
                    files[ESCLAVE].extend(ligne.drain(..));
                }
                t.modes.copy_from_slice(&buf);
            }
        }
        drop(t);
        fd::notifie_cle(fd::cle_de(p));
        return 0;
    }
    // Le groupe de l'appelant, lu AVANT le verrou du pty (ordre des verrous).
    let appelant = if req == 0x540f { super::proc::sys_getpgid(0) as u32 } else { 0 };
    let mut t = p.lock();
    if req == 0x540f && t.groupe == 0 {
        // Pas de terminal de controle suivi : le premier qui interroge, le
        // shell, est le premier plan.
        t.groupe = appelant;
    }
    let buf = match req {
        0x80045430 if c == MAITRE => t.id.to_le_bytes().to_vec(), // TIOCGPTN
        0x80045439 if c == MAITRE => (t.verrouille as u32).to_le_bytes().to_vec(),
        0x5413 => t.fenetre.to_vec(),
        0x5401 => t.modes.to_vec(),
        0x540f => t.groupe.to_le_bytes().to_vec(),
        0x541b => (t.files[c].len() as u32).to_le_bytes().to_vec(),
        _ => return -errno::ENOTTY,
    };
    drop(t);
    if user_write(arg, &buf) {
        0
    } else {
        -errno::EFAULT
    }
}
