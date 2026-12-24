// SPDX-License-Identifier: GPL-3.0-only
//! Le bureau vu d'ici : une surface a deux tampons et un canal de messages
//! (`src/gui/protocole.rs`, `src/gui/surface_tampons.rs`).

use std::io::{Error, Result};
use std::time::Duration;

const MAGIC: u32 = 0x5547_4F42;
const ENTETE: usize = 16;

pub enum Evenement { Souris(i32, i32), Fin }

pub struct Bureau {
    canal: i32,
    base: *mut u8,
    pub largeur: u32,
    /// L'ecran, puis le quart floute, quatre rangs par ligne.
    hauteur: u32,
    pub ecran: u32,
    libres: [bool; 2],
    recu: Vec<u8>,
    serie: u32,
}

fn env(nom: &str) -> Result<u32> {
    std::env::var(nom).ok().and_then(|v| v.parse().ok()).ok_or_else(|| Error::other(format!("{nom} absent")))
}

fn lit(o: &[u8], i: usize) -> u32 { u32::from_le_bytes(o[i..i + 4].try_into().unwrap()) }

impl Bureau {
    pub fn ouvre() -> Result<Self> {
        let (largeur, hauteur) = (env("BO_SURFACE_WIDTH")?, env("BO_SURFACE_HEIGHT")?);
        let ecran = env("BO_FOND_HAUTEUR")?;
        if hauteur < ecran + ecran.div_ceil(16) || env("BO_SURFACE_TAMPONS")? < 2 || env("BO_SURFACE_STRIDE")? != largeur * 4 {
            return Err(Error::other("surface inattendue"));
        }
        let octets = largeur as usize * 4 * hauteur as usize * 2;
        // SAFETY : descripteur et taille donnes par le bureau pour cet usage.
        let base = unsafe {
            libc::mmap(std::ptr::null_mut(), octets, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, env("BO_SURFACE_FD")? as i32, 0)
        };
        if base == libc::MAP_FAILED { return Err(Error::last_os_error()); }
        Ok(Self { canal: env("BO_GUI_FD")? as i32, base: base.cast(), largeur, hauteur, ecran, libres: [true; 2], recu: Vec::new(), serie: 0 })
    }

    fn envoie(&mut self, genre: u16, charge: &[u32]) -> Result<()> {
        self.serie += 1;
        let mut m = Vec::with_capacity(48);
        for v in [MAGIC, 1 | (genre as u32) << 16, charge.len() as u32 * 4, self.serie].iter().chain(charge) {
            m.extend_from_slice(&v.to_le_bytes());
        }
        loop {
            // SAFETY : `m` porte `m.len()` octets.
            let n = unsafe { libc::write(self.canal, m.as_ptr().cast(), m.len()) };
            if n == m.len() as isize { return Ok(()); }
            let e = Error::last_os_error();
            if n >= 0 || !matches!(e.raw_os_error(), Some(libc::EAGAIN | libc::EINTR)) { return Err(e); }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn salue(&mut self) -> Result<()> { self.envoie(1, &[1, std::process::id(), 1]) }

    /// Attend un message, la sonnette `autre`, ou `attente`.
    pub fn ecoute(&mut self, attente: Duration, autre: i32) -> Result<Vec<Evenement>> {
        let mut o = [0u8; 4096];
        let mut p = [self.canal, autre].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // SAFETY : deux descripteurs, un tampon de la taille annoncee.
        let n = unsafe {
            libc::poll(p.as_mut_ptr(), 2, attente.as_millis() as i32);
            if p[1].revents != 0 { libc::read(autre, o.as_mut_ptr().cast(), 8); }
            if p[0].revents == 0 { return Ok(vec![]); }
            libc::read(self.canal, o.as_mut_ptr().cast(), o.len())
        };
        if n == 0 { return Ok(vec![Evenement::Fin]); }
        if n < 0 {
            let e = Error::last_os_error();
            return if matches!(e.raw_os_error(), Some(libc::EAGAIN | libc::EINTR)) { Ok(vec![]) } else { Err(e) };
        }
        self.recu.extend_from_slice(&o[..n as usize]);
        let mut v = Vec::new();
        while self.recu.len() >= ENTETE {
            let taille = lit(&self.recu, 8) as usize;
            if lit(&self.recu, 0) != MAGIC || taille > 4096 { return Err(Error::other("flux du bureau invalide")); }
            if self.recu.len() < ENTETE + taille { break; }
            let c: Vec<u8> = self.recu.drain(..ENTETE + taille).skip(6).collect();
            let genre = u16::from_le_bytes([c[0], c[1]]);
            let c = &c[ENTETE - 6..];
            match genre {
                0x104 if taille >= 12 => v.push(Evenement::Souris(lit(c, 4) as i32, lit(c, 8) as i32)),
                0x106 => v.push(Evenement::Fin),
                0x108 if taille >= 8 => if let Some(l) = self.libres.get_mut(lit(c, 4) as usize) { *l = true },
                _ => {}
            }
        }
        Ok(v)
    }

    pub fn libre(&self) -> Option<usize> { self.libres.iter().position(|l| *l) }

    pub fn pixels(&mut self, tampon: usize) -> &mut [u8] {
        let n = self.largeur as usize * 4 * self.hauteur as usize;
        // SAFETY : tampon libre (0 ou 1) de la surface projetee ; le bureau ne
        // le lit plus.
        unsafe { std::slice::from_raw_parts_mut(self.base.add(tampon * n), n) }
    }

    pub fn presente(&mut self, tampon: usize) -> Result<()> {
        self.libres[tampon] = false;
        self.envoie(6, &[1, tampon as u32, 0, 0, self.largeur, self.hauteur])
    }
}
