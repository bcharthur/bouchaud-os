//! Atelier -- le design system de Bouchaud OS Experience 2.0.
//!
//! # Ce que ce module est
//!
//! La SOURCE UNIQUE de l'apparence du bureau : couleurs, matieres, rayons,
//! espacements, typographie, elevation et mouvement. Les peintres
//! (`widgets.rs`) demandent « une matiere de verre de niveau 1 », pas
//! « 0xffffff a 72 % » : la meme valeur ne peut donc pas diverger entre la
//! barre du haut, le dock et les fenetres.
//!
//! # Comment il est coupe
//!
//!   * [`jetons`]    valeurs pures (couleurs, rayons, espaces, corps, duree) ;
//!   * [`mouvement`] courbes d'acceleration et interpolation, pures ;
//!   * [`ressort`]   ressorts et bonds des panneaux, des icones et de la barre, purs ;
//!   * [`couleur`]   accent tire du fond d'ecran, et les palettes qui en decoulent, pur ;
//!   * [`dock`]      geometrie pure du dock flottant ;
//!   * [`fond`]      fond d'ecran procedural (Atelier 2), calcule une fois puis recopie ;
//!   * [`assets`]    logo, symboles et fond embarques (manifeste verifie) ;
//!   * [`matiere`]   peintres de matieres (verre, ombre douce, fenetre) ;
//!   * [`console`] mise en page pure de Bouchaud Commande, en cases ;
//!   * [`centre`]    geometrie pure du centre de controle ;
//!   * [`reglages`]  reglages reels du bureau (diagnostic, mouvement) ;
//!   * [`animations`] registre borne d'animations datees, pur ;
//!   * [`effets`]    composition de l'ouverture et de la fermeture des fenetres ;
//!   * [`fichiers`]  geometrie, cibles et modele purs de l'application Fichiers ;
//!   * [`theme`]     palettes des apparences claire et sombre (Atelier 2), pures ;
//!   * [`loupe`]     l'ecran entier agrandi au dernier moment, pur ;
//!   * [`toile`]     pont vers vibe-gfx (rendu hors ecran : fond, icones agrandies).
//!
//! `jetons`, `mouvement`, `notification`, `dock`, `centre`, `animations` et `fichiers` ne connaissent ni le framebuffer ni l'allocateur : les
//! tests d'hote les incluent tels quels (`tools/gui/test_atelier.rs`).
//!
//! # Ce qu'il ne fait pas
//!
//! Il ne touche ni a l'ordonnanceur, ni a la mise a jour A/B, ni a la
//! securite, ni a la cadence du compositeur : un bureau plus beau ne doit pas
//! couter un cycle de plus quand rien ne bouge. Le fond est calcule une fois ;
//! une trame ou seule l'horloge change ne recompose que la barre du haut.

pub mod jetons;
pub mod mouvement;
pub mod ressort;
pub mod couleur;
pub mod dock;
pub mod ilots;
pub mod console;
pub mod fond;
pub mod fond_anime;
pub mod fond_frame;
pub mod lanceur;
pub mod recherche;
pub mod menu_fenetre;
pub mod notification;
pub mod question;
pub mod choix;
pub mod matiere;
pub mod ombre;
pub mod personnalisation;
pub mod composants;
pub mod assets;
pub mod echelle;
pub mod centre;
pub mod loupe;
pub mod reglages;
pub mod animations;
pub mod effets;
pub mod saisie;
pub mod session;
pub mod theme;
pub mod ondes;
pub mod soie;
pub mod toile;
pub mod flou;
pub mod version;
