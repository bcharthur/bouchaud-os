//! Lire du JSON. PUR. Une reponse d'Internet est mal formee, trop profonde ou
//! hostile : `None`, jamais une panique.

#[derive(Clone, Debug, PartialEq)]
pub enum Json { Nul, Bool(bool), Nombre(f64), Texte(String), Liste(Vec<Json>), Objet(Vec<(String, Json)>) }

const PROFONDEUR: usize = 32;

impl Json {
    pub fn lit(o: &[u8]) -> Option<Json> {
        let mut l = Lecteur { o: std::str::from_utf8(o).ok()?, i: 0 };
        let v = l.valeur(0)?;
        l.blancs();
        (l.i == l.o.len()).then_some(v)
    }
    pub fn champ(&self, nom: &str) -> Option<&Json> {
        match self { Json::Objet(c) => c.iter().find(|(n, _)| n == nom).map(|(_, v)| v), _ => None }
    }
    pub fn nombre(&self) -> Option<f64> { match self { Json::Nombre(n) => Some(*n), _ => None } }
    pub fn texte(&self) -> Option<&str> { match self { Json::Texte(t) => Some(t), _ => None } }
    pub fn liste(&self) -> &[Json] { match self { Json::Liste(l) => l, _ => &[] } }
}

struct Lecteur<'a> { o: &'a str, i: usize }

impl Lecteur<'_> {
    fn vu(&self) -> Option<u8> { self.o.as_bytes().get(self.i).copied() }
    fn blancs(&mut self) { while matches!(self.vu(), Some(b' ' | b'\n' | b'\r' | b'\t')) { self.i += 1; } }
    fn prend(&mut self, c: u8) -> Option<()> {
        self.blancs();
        (self.vu()? == c).then(|| self.i += 1)
    }
    fn mot(&mut self, mot: &str, v: Json) -> Option<Json> {
        self.o[self.i..].starts_with(mot).then(|| { self.i += mot.len(); v })
    }

    fn valeur(&mut self, profondeur: usize) -> Option<Json> {
        if profondeur > PROFONDEUR { return None; }
        self.blancs();
        match self.vu()? {
            b'n' => self.mot("null", Json::Nul),
            b't' => self.mot("true", Json::Bool(true)),
            b'f' => self.mot("false", Json::Bool(false)),
            b'"' => self.chaine().map(Json::Texte),
            b'[' => self.suite(b'[', b']', |l| l.valeur(profondeur + 1)).map(Json::Liste),
            b'{' => self.suite(b'{', b'}', |l| {
                l.blancs();
                let nom = l.chaine()?;
                l.prend(b':')?;
                Some((nom, l.valeur(profondeur + 1)?))
            }).map(Json::Objet),
            _ => {
                let debut = self.i;
                while matches!(self.vu(), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) { self.i += 1; }
                self.o[debut..self.i].parse().ok().filter(|n: &f64| n.is_finite()).map(Json::Nombre)
            }
        }
    }

    fn suite<T>(&mut self, ouvre: u8, ferme: u8, un: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        self.prend(ouvre)?;
        let mut v = Vec::new();
        if self.prend(ferme).is_some() { return Some(v); }
        loop {
            v.push(un(self)?);
            if self.prend(ferme).is_some() { return Some(v); }
            self.prend(b',')?;
        }
    }

    fn chaine(&mut self) -> Option<String> {
        if self.vu()? != b'"' { return None; }
        self.i += 1;
        let mut s = String::new();
        loop {
            let c = self.o[self.i..].chars().next()?;
            self.i += c.len_utf8();
            match c {
                '"' => return Some(s),
                '\\' => {
                    let e = self.vu().filter(u8::is_ascii)?;
                    self.i += 1;
                    s.push(match e {
                        b'n' => '\n', b't' => '\t', b'r' => '\r', b'b' => '\u{8}', b'f' => '\u{c}',
                        b'"' | b'\\' | b'/' => e as char,
                        b'u' => self.unicode()?,
                        _ => return None,
                    });
                }
                c if (c as u32) < 0x20 => return None,
                c => s.push(c),
            }
        }
    }
    fn hexa(&mut self) -> Option<u32> {
        let h = self.o.get(self.i..self.i + 4).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
    fn unicode(&mut self) -> Option<char> {
        let haut = self.hexa()?;
        if !(0xd800..0xdc00).contains(&haut) { return char::from_u32(haut); }
        self.mot("\\u", Json::Nul)?;
        let bas = self.hexa().filter(|b| (0xdc00..0xe000).contains(b))?;
        char::from_u32(0x10000 + ((haut - 0xd800) << 10) + (bas - 0xdc00))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_reponse_se_lit() {
        let texte = r#" {"a":[1,-2.5e1,true,null], "b\u00e9\ud83d\ude00":{"c":"d\"\\\n"}, "v":[], "o":{}} "#;
        let j = Json::lit(texte.as_bytes()).unwrap();
        assert_eq!(j.champ("a").unwrap().liste(), [Json::Nombre(1.0), Json::Nombre(-25.0), Json::Bool(true), Json::Nul]);
        assert_eq!(j.champ("bé😀").and_then(|b| b.champ("c")).and_then(Json::texte), Some("d\"\\\n"));
        assert!(j.champ("absent").is_none() && j.champ("v").unwrap().liste().is_empty());
    }

    #[test]
    fn une_reponse_abimee_ne_donne_rien() {
        let bon = r#"{"a":[1,"é\u00e9",{"b":false}]}"#.as_bytes();
        for n in 0..bon.len() { assert!(Json::lit(&bon[..n]).is_none(), "{n}"); }
        for faux in ["[1,]", "{\"a\"}", "[1 2]", "1 2", "\"\\ud800\"", "\"\\u00", "\"\\u00é\"", "\"\\é\"", "nul", "-", "1e999", "\"a\nb\"", "\u{e9}"] {
            assert!(Json::lit(faux.as_bytes()).is_none(), "{faux}");
        }
        assert!(Json::lit("[".repeat(100_000).as_bytes()).is_none());
    }
}
