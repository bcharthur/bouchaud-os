//! Wi-Fi : couches pures (BOUCHAUD_WIFI_V1). Le pilote de la puce (Intel AX200
//! du Trigkey) viendra s'y brancher ; ici, tout ce qui se verifie sans elle.
pub mod trame;
pub mod wpa;
pub mod ccmp;
pub mod eapol;
pub mod essai;
pub mod memoire;
