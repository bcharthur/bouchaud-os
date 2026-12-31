//! Politique pure de la touche Echap dans Atelier.
//! Echap ne quitte jamais la session : seules les actions explicites le font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchapSansMenu {
    FermerFenetre,
    Ignorer,
}

/// Une application recoit Echap elle-meme : il ne reste ici que les vues du noyau.
pub const fn action_echap(a_des_fenetres: bool) -> EchapSansMenu {
    if a_des_fenetres { EchapSansMenu::FermerFenetre } else { EchapSansMenu::Ignorer }
}
