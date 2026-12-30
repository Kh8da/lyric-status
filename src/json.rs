//! Just enough JSON for LRCLib and Discord.

#[derive(Clone, PartialEq, Debug)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

impl Json {
    /// None when the text is not valid JSON.
    pub fn parse(text: &str) -> Option<Self> {
        let mut r = Reader { s: text, at: 0 };
        let v = r.value(0)?;
        r.space();
        (r.at == text.len()).then_some(v)
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Map(m) => m.iter().find(|p| p.0 == key).map(|p| &p.1),
            _ => None,
        }
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn num(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn list(&self) -> &[Json] {
        match self {
            Json::List(l) => l,
            _ => &[],
        }
    }
}

impl std::fmt::Display for Json {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Num(n) => write!(f, "{n}"),
            Json::Str(s) => f.write_str(&quote(s)),
            Json::List(l) => {
                f.write_str("[")?;
                for (i, v) in l.iter().enumerate() {
                    write!(f, "{}{v}", if i > 0 { "," } else { "" })?;
                }
                f.write_str("]")
            }
            Json::Map(m) => {
                f.write_str("{")?;
                for (i, (k, v)) in m.iter().enumerate() {
                    write!(f, "{}{}:{v}", if i > 0 { "," } else { "" }, quote(k))?;
                }
                f.write_str("}")
            }
        }
    }
}

/// `s` as a JSON string, quotes included.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct Reader<'a> {
    s: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.at).copied()
    }
    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Option<()> {
        self.space();
        (self.peek()? == c).then(|| self.at += 1)
    }
    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.s[self.at..].starts_with(w).then(|| {
            self.at += w.len();
            v
        })
    }

    fn value(&mut self, depth: u32) -> Option<Json> {
        if depth > 60 {
            return None;
        }
        self.space();
        match self.peek()? {
            b'n' => self.word("null", Json::Null),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'"' => Some(Json::Str(self.string()?)),
            b'[' => {
                self.at += 1;
                let mut l = vec![];
                if self.eat(b']').is_some() {
                    return Some(Json::List(l));
                }
                loop {
                    l.push(self.value(depth + 1)?);
                    if self.eat(b',').is_none() {
                        self.eat(b']')?;
                        return Some(Json::List(l));
                    }
                }
            }
            b'{' => {
                self.at += 1;
                let mut m = vec![];
                if self.eat(b'}').is_some() {
                    return Some(Json::Map(m));
                }
                loop {
                    self.space();
                    let k = self.string()?;
                    self.eat(b':')?;
                    m.push((k, self.value(depth + 1)?));
                    if self.eat(b',').is_none() {
                        self.eat(b'}')?;
                        return Some(Json::Map(m));
                    }
                }
            }
            _ => {
                let n = self.s[self.at..].bytes().take_while(|b| matches!(b, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')).count();
                let v = self.s[self.at..self.at + n].parse().ok()?;
                self.at += n;
                Some(Json::Num(v))
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if self.peek()? != b'"' {
            return None;
        }
        self.at += 1;
        let mut o = String::new();
        loop {
            let rest = &self.s[self.at..];
            let n = rest.find(['"', '\\'])?;
            o.push_str(&rest[..n]);
            self.at += n + 1;
            if rest.as_bytes()[n] == b'"' {
                return Some(o);
            }
            let c = self.peek()?;
            self.at += 1;
            o.push(match c {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'"' | b'\\' | b'/' => c as char,
                b'u' => {
                    let a = self.hex()?;
                    if (0xD800..0xDC00).contains(&a) && self.s[self.at..].starts_with("\\u") {
                        self.at += 2;
                        let b = self.hex()?;
                        char::decode_utf16([a, b]).next()?.unwrap_or('\u{FFFD}')
                    } else {
                        char::from_u32(a as u32).unwrap_or('\u{FFFD}')
                    }
                }
                _ => return None,
            });
        }
    }

    fn hex(&mut self) -> Option<u16> {
        let v = u16::from_str_radix(self.s.get(self.at..self.at + 4)?, 16).ok()?;
        self.at += 4;
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_services_send() {
        let j = Json::parse(r#" [{"id":7,"trackName":"\u0633\u0627\u0642\u06cc \"x\"","duration":241.5,"instrumental":false,"syncedLyrics":null,"e":"\ud83c\udfb5"}] "#).unwrap();
        let o = &j.list()[0];
        assert_eq!(o.str("trackName"), Some("ساقی \"x\""));
        assert_eq!(o.num("duration"), Some(241.5));
        assert_eq!(o.get("instrumental"), Some(&Json::Bool(false)));
        assert_eq!(o.str("syncedLyrics"), None);
        assert_eq!(o.str("e"), Some("🎵"));
    }

    #[test]
    fn writes_what_it_reads() {
        let t = r#"{"a":[1,2.5,null,true],"b":{"c":"x\"\\\u000a"},"d":[],"e":{}}"#;
        assert_eq!(Json::parse(t).unwrap().to_string(), t);
    }

    #[test]
    fn broken_text_is_refused_without_a_crash() {
        for t in ["", "[", "{", "\"", "\"\\", "\"\\u12", "[1,]", "{\"a\"}", "{\"a\":}", "nul", "1 2", "-", "\"\\u00é\"", "[1 2]", &"[".repeat(9000)] {
            assert_eq!(Json::parse(t), None, "{t:.20}");
        }
    }
}
