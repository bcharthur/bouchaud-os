//! BOUCHAUD_SON_NATIF_V1 : le son d'une application native. Un seul format, 48 kHz
//! stereo 16 bits : `bo` convertit. Elle ne touche ni au volume, ni aux autres.
//!
//! Aucune question : un son n'apprend rien sur la personne. Mais elle le fait taire
//! dans Permissions, avec les avis de l'application, et fermer la fenetre l'arrete.

use super::abi::types::{Error, HandleId, ObjectKind, Result, Rights};
use super::abi::usercopy;
use super::flux::attend;
use super::handle;
use super::object::Object;
use crate::drivers::{ac97, voix};
use crate::kernel::security::{autorisations, policy};
use alloc::vec::Vec;

pub struct Son { voix: u64 }

impl Son {
    pub fn ouvre() -> Result<Son> {
        if !ac97::pret() && !ac97::init() { return Err(Error::NotFound); }
        voix::ouvre().map(|voix| Son { voix }).ok_or(Error::QueueFull)
    }
}

impl Drop for Son {
    fn drop(&mut self) { voix::ferme(self.voix); }
}

/// Son numero de voix. L'objet ne se tient pas pendant que le pilote dort.
fn numero(id: u64, droit: Rights) -> Result<u64> {
    let e = handle::current_table().lookup_kind(HandleId::from_raw(id), droit, ObjectKind::Son)?;
    let Object::Son(s) = e.object.as_ref() else { return Err(Error::WrongType) };
    Ok(s.voix)
}

/// `joue(son, tampon, trames, delai)` -> trames prises, au moins une.
pub fn joue(args: [u64; 6]) -> Result<u64> {
    if args[2] == 0 { return Ok(0); }
    let trames = args[2].min(voix::FILE_MAX as u64) as usize;
    let mut octets = usercopy::read(args[1], trames * 4)?;
    let s = policy::current();
    // Son temps passe quand meme : elle n'a pas a le savoir.
    if s.application != 0 && autorisations::muette_application(s.application) { octets.fill(0); }
    let pcm: Vec<i16> = octets.chunks_exact(2).map(|o| i16::from_le_bytes([o[0], o[1]])).collect();
    let prises = attend(args[0], Rights::WRITE, ObjectKind::Son, args[3], |o| {
        let Object::Son(s) = o else { return Err(Error::WrongType) };
        Ok(voix::pousse(s.voix, &pcm))
    })?;
    voix::avance();
    Ok(prises as u64)
}

/// `reste(son)` -> trames qu'on n'a pas encore entendues.
pub fn reste(args: [u64; 6]) -> Result<u64> { numero(args[0], Rights::READ).map(|v| voix::reste(v) as u64) }
