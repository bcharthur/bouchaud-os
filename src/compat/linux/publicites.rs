//! Filtre local des domaines publicitaires de Ladybird. Une seule question
//! DNS classique A ou AAAA, sans compression. Les autres formes passent.
const DOMAINES: &[&str] = &[
    "doubleclick.net", "googlesyndication.com", "googleadservices.com",
    "adservice.google.com", "adnxs.com", "amazon-adsystem.com", "adsrvr.org",
    "criteo.com", "criteo.net", "pubmatic.com", "rubiconproject.com", "openx.net",
    "taboola.com", "outbrain.com", "smartadserver.com", "adform.net", "casalemedia.com",
    "adroll.com", "adsafeprotected.com", "moatads.com", "teads.tv", "ad-delivery.net",
    "ads.yahoo.com", "ads.twitter.com", "ads.linkedin.com",
];

/// Renvoie la fin de la question afin de ne pas recopier les options EDNS.
pub fn bloquee(q: &[u8]) -> Option<usize> {
    if q.len()<17 || q[2]&0xf8 != 0 || q[4..10] != [0,1,0,0,0,0] { return None; }
    let mut nom = [0u8;253];
    let (mut n,mut i) = (0usize,12usize);
    loop {
        let l = *q.get(i)? as usize;
        i+=1;
        if l==0 { break; }
        if l>63 || n+l+usize::from(n!=0)>nom.len() { return None; }
        if n!=0 { nom[n]=b'.'; n+=1; }
        let label=q.get(i..i+l)?;
        if !label.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c,b'-'|b'_')) {return None;}
        nom[n..n+l].copy_from_slice(label);
        n+=l;
        i+=l;
    }
    if !matches!(q.get(i..i+4)?, [0,1|28,0,1]) { return None; }
    DOMAINES.iter().any(|d| {
        let Some(debut)=n.checked_sub(d.len()) else {return false};
        (debut==0 || nom[debut-1]==b'.') && nom[debut..n].eq_ignore_ascii_case(d.as_bytes())
    }).then_some(i+4)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn question(nom:&str)->Vec<u8>{
        let mut q=vec![42,1,1,0,0,1,0,0,0,0,0,0];
        for l in nom.split('.') {q.push(l.len() as u8);q.extend_from_slice(l.as_bytes());}
        q.extend([0,0,1,0,1]);q
    }
    #[test]
    fn domaines(){
        for nom in ["doubleclick.net","pub.DouBleClick.net","a.b.googlesyndication.com"] {
            let mut q=question(nom);
            assert_eq!(bloquee(&q),Some(q.len()));
            let i=q.len()-3;q[i]=28;
            assert_eq!(bloquee(&q),Some(q.len()));
            for fin in 0..q.len(){assert_eq!(bloquee(&q[..fin]),None);}
        }
    }
    #[test]
    fn laisse_passer(){
        for nom in ["pasdoubleclick.net","doubleclick.net.exemple.org","youtube.com","googlevideo.com"] {
            assert_eq!(bloquee(&question(nom)),None);
        }
        let mut q=question("doubleclick.net");q[12]=192;
        assert_eq!(bloquee(&q),None);
    }
}
