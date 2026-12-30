//! BOUCHAUD_PARTAGE_V1 : une application qui en atteint une autre, et ce qu'elle
//! ne peut pas lui prendre (tools/ci/banc_partage.py). Posee deux fois, elle joue
//! les deux roles.
use bo::{Boite, Channel, Corps, Event, File, Folder, Network, Rights, Task, Window};
use std::time::Duration;

bo::application!(@note concat!("api=1.13\nnom=Essai partage\nversion=1.0\nrecoit=document\nrecoit=silence\nrecoit=reseau\nreseau=", env!("ESSAI_DESTINATION"), "\n"));

fn dis(nom: &str, r: impl std::fmt::Debug) { bo::journal(&format!("PARTAGE {nom}={r:?}")); }

/// Prete UN fichier prive, en lecture, puis le change : l'autre voit le meme.
fn prete() -> bo::Result<String> {
    let prive = Folder::prive()?;
    prive.remplace("lettre", b"bonjour")?;
    let fichier = prive.modifie("lettre")?;
    let Some((nom, canal)) = Channel::vers("document")? else { return Ok("annule".into()) };
    canal.envoie_avec(b"lettre", &[(fichier.capacite(), Rights::READ | Rights::INSPECT)])?;
    let lu = canal.recoit(Duration::from_secs(20))?;
    fichier.ecris_a(0, b"BONSOIR")?;
    canal.envoie(b"change")?;
    let relu = canal.recoit(Duration::from_secs(20))?;
    Ok(format!("{nom}:{}:{}", String::from_utf8_lossy(&lu.octets), String::from_utf8_lossy(&relu.octets)))
}

/// Prete son acces a Internet : il ne sert qu'a elle.
fn prete_reseau() -> bo::Result<String> {
    let reseau = Network::vers(env!("ESSAI_DESTINATION"))?;
    let Some((_, canal)) = Channel::vers("reseau")? else { return Ok("annule".into()) };
    canal.envoie_avec(b"internet", &[(reseau.capacite(), Rights::READ | Rights::WRITE)])?;
    let lui = canal.recoit(Duration::from_secs(20))?;
    Ok(format!("lui:{} moi:{:?}", String::from_utf8_lossy(&lui.octets), reseau.connecte().map(|_| ())))
}

fn connecte(canal: &Channel) -> bo::Result<()> {
    let mut m = canal.recoit(Duration::from_secs(10))?;
    let reseau = Network::recu(m.capacites.pop().ok_or(bo::Error::Invalide)?);
    canal.envoie(format!("{:?}", reseau.connecte().map(|_| ())).as_bytes())
}

fn lis(f: &File) -> String {
    let mut o = [0u8; 16];
    f.lis_a(0, &mut o).map_or_else(|e| format!("{e:?}"), |n| String::from_utf8_lossy(&o[..n]).into_owned())
}

fn recoit(canal: &Channel) -> bo::Result<()> {
    let mut m = canal.recoit(Duration::from_secs(10))?;
    let fichier = File::recu(m.capacites.pop().ok_or(bo::Error::Invalide)?);
    dis("ecrire", fichier.ecris_a(0, b"vole"));
    dis("retailler", fichier.retaille(0));
    dis("elargir", fichier.capacite().reduite(Rights::READ | Rights::WRITE).map(|_| ()));
    canal.envoie(lis(&fichier).as_bytes())?;
    canal.recoit(Duration::from_secs(10))?;
    canal.envoie(lis(&fichier).as_bytes())
}

fn main() -> std::io::Result<()> {
    let mut w = Window::open("Essai partage")?;
    for faux in ["", "Texte", "a b", "texte\nacces=documents"] { dis("genre_faux", Channel::vers(faux).map(|_| ())); }
    bo::journal("PARTAGE pret");
    let mut tache: Option<Task<bo::Result<String>>> = None;
    loop {
        w.presente(|t| {
            let (l, h, p) = (t.l, t.h, t.palette);
            t.bande(Boite::neuve(0, 0, l, h), p.contenu);
            t.texte_centre(0, l, h / 2, "t : un texte. d : un document. s : personne n'ecoute.", p.encre, Corps::C14, true);
        })?;
        let fds: Vec<_> = tache.iter().map(Task::fd).collect();
        match w.attend(&fds, None) {
            Event::Fermeture => return Ok(()),
            Event::Autre(_) => dis("fini", tache.take().and_then(Task::resultat)),
            Event::Recu { genre, de, canal } => {
                dis("recu", (&genre, &de));
                // « silence » : le canal se ferme sans un mot.
                if genre == "reseau" { dis("reseau", connecte(&canal)); }
                if genre == "document" { dis("document", recoit(&canal)); }
            }
            Event::Touche { unicode, .. } if tache.is_none() => tache = match char::from_u32(unicode) {
                Some('t') => Task::lance(|_| Channel::partage_texte("du pain\n[x] du the").map(|n| n.unwrap_or("annule".into()))).ok(),
                Some('d') => Task::lance(|_| prete()).ok(),
                Some('s') => Task::lance(|_| match Channel::vers("silence")? {
                    Some((_, canal)) => canal.recoit(Duration::from_secs(20)).map(|_| "parle".into()),
                    None => Ok("annule".into()),
                }).ok(),
                Some('r') => Task::lance(|_| prete_reseau()).ok(),
                Some('p') => Task::lance(|_| match Channel::vers("perdu")? {
                    Some((_, canal)) => canal.recoit(Duration::from_secs(20)).map(|_| "parle".into()),
                    None => Ok("annule".into()),
                }).ok(),
                Some('i') => Task::lance(|_| Channel::vers("inconnu").map(|c| if c.is_some() { "choisi" } else { "annule" }.into())).ok(),
                _ => None,
            },
            _ => {}
        }
    }
}
