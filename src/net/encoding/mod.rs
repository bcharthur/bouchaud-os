//! Couche presentation (OSI L6) : codages de transfert de contenu.
//! `inflate` : DEFLATE / zlib / gzip. Brotli n'est ni demande ni decode par le
//! noyau ; le navigateur a le sien, en ring 3.
pub mod inflate;
