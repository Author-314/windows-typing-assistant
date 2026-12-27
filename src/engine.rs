use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{Globalization::*, System::Com::*},
    core::{HSTRING, PWSTR, w},
};

#[derive(Default, Serialize, Deserialize)]
pub struct Profile {
    words: BTreeMap<String, (u8, u8)>,
    pub reports: bool,
    weeks: BTreeMap<u64, Counts>,
}
#[derive(Default, Serialize, Deserialize, Clone)]
struct Counts {
    skipped: u64,
    undone: u64,
}
pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("Local AppData"))
        .join("TypingAssistantRust")
}
pub fn week(seconds: u64) -> u64 {
    (seconds + 259200) / 604800
}
fn now() -> u64 {
    week(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
}
pub fn valid(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.as_bytes()[s.len() - 1].is_ascii_alphabetic()
        && s.bytes()
            .all(|b| b.is_ascii_alphabetic() || b == 39 || b == 45)
}
pub fn token(text: &str) -> Option<&str> {
    let before = text.strip_suffix([' ', '\u{a0}'])?;
    let word = before
        .rsplit(|c: char| c.is_whitespace() || "([“\"".contains(c))
        .next()?;
    valid(word).then_some(word)
}
impl Profile {
    pub fn load() -> std::io::Result<Self> {
        let file = home().join("profile.json");
        match fs::read(file) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self) -> std::io::Result<()> {
        fs::create_dir_all(home())?;
        let tmp = home().join("profile.tmp");
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, home().join("profile.json"))
    }
    pub fn learns(&mut self, s: &str, typed: u8, undos: u8) {
        if !valid(s) {
            return;
        }
        let key = s.to_ascii_lowercase();
        if self.words.len() < 10000 || self.words.contains_key(&key) {
            let v = self.words.entry(key).or_default();
            v.0 = v.0.saturating_add(typed);
            v.1 = v.1.saturating_add(undos);
        }
        if self.reports && typed < 5 {
            let c = self.weeks.entry(now()).or_default();
            c.skipped = c.skipped.saturating_add(typed.into());
            c.undone = c.undone.saturating_add(undos.into());
        }
    }
    pub fn knows(&self, s: &str) -> bool {
        self.words
            .get(&s.to_ascii_lowercase())
            .is_some_and(|&(n, u)| n >= 5 || u >= 2)
    }
    pub fn reset(&mut self) {
        self.words.clear()
    }
    pub fn opt(&mut self, b: bool) {
        self.reports = b;
        if !b {
            self.weeks.clear()
        }
    }
    pub fn summary(&self) -> String {
        let c = self.weeks.get(&now()).cloned().unwrap_or_default();
        if self.reports {
            format!(
                "This week     {} skipped     {} undone     ·     {} queued",
                c.skipped,
                c.undone,
                self.weeks.range(..now()).count()
            )
        } else {
            "Weekly reports are off".into()
        }
    }
    fn pending(&self) -> Option<(u64, String)> {
        if !self.reports {
            return None;
        }
        let (&week, counts) = self.weeks.range(..now()).next()?;
        Some((week, serde_json::to_string(counts).ok()?))
    }
    pub fn send_one(&mut self) {
        let Some((week, body)) = self.pending() else {
            return;
        };
        let Ok(url) = fs::read_to_string(home().join("endpoint.txt")) else {
            return;
        };
        let url = url.trim();
        if !url.starts_with("https://") || url.contains('@') {
            return;
        }
        let id_file = home().join(format!("delivery-{week}.txt"));
        let id = fs::read_to_string(&id_file)
            .unwrap_or_else(|_| format!("{:?}", windows::core::GUID::new().unwrap_or_default()));
        if id.len() != 36
            || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == 45)
            || fs::write(&id_file, &id).is_err()
        {
            return;
        }
        if post(url, &body, &id) {
            self.weeks.remove(&week);
            if self.save().is_ok() {
                let _ = fs::remove_file(id_file);
            }
        }
    }
}
fn post(url: &str, body: &str, id: &str) -> bool {
    let agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .new_agent();
    agent
        .post(url)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", id)
        .send(body)
        .is_ok_and(|r| r.status().is_success())
}
pub fn dictionary() -> Option<ISpellChecker> {
    unsafe {
        let factory: ISpellCheckerFactory =
            CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_ALL).ok()?;
        factory.CreateSpellChecker(w!("en-US")).ok()
    }
}
#[derive(Debug, PartialEq)]
pub enum Action {
    Keep,
    Correct(String),
    Suggest(String),
    Unknown,
}
pub fn decide(s: &str, p: &Profile, dict: Option<&ISpellChecker>) -> Action {
    if !valid(s) || p.knows(s) {
        return Action::Keep;
    }
    let lower = s.to_ascii_lowercase();
    let case = |word: &str| {
        let mut out = word.to_string();
        if s == s.to_ascii_uppercase() {
            out.make_ascii_uppercase()
        } else if s.as_bytes()[0].is_ascii_uppercase() {
            out[..1].make_ascii_uppercase()
        }
        out
    };
    let clear = match lower.as_str() {
        "teh" => "the",
        "adn" => "and",
        "becuase" => "because",
        "definately" => "definitely",
        "freind" => "friend",
        "recieve" => "receive",
        "thier" => "their",
        "wierd" => "weird",
        "woudl" => "would",
        "taht" => "that",
        "wiht" => "with",
        "hte" => "the",
        "tihs" => "this",
        "somethign" => "something",
        "langauge" => "language",
        "automaticaly" | "automaticly" => "automatically",
        "commite" => "commit",
        "chorme" => "chrome",
        _ => "",
    };
    if !clear.is_empty() {
        return Action::Correct(case(clear));
    }
    if lower == "enviroment" {
        return Action::Suggest(case("environment"));
    }
    let Some(dict) = dict else {
        return Action::Keep;
    };
    unsafe {
        let input = HSTRING::from(s);
        let Ok(errors) = dict.Check(&input) else {
            return Action::Keep;
        };
        let mut err = None;
        if errors.Next(&mut err).is_err() || err.is_none() {
            return Action::Keep;
        }
        if let Ok(list) = dict.Suggest(&input) {
            let mut buf = [PWSTR::null()];
            if list.Next(&mut buf, None).is_ok() && !buf[0].is_null() {
                let value = buf[0].to_string().unwrap_or_default();
                CoTaskMemFree(Some(buf[0].0.cast()));
                if valid(&value) && !value.eq_ignore_ascii_case(s) {
                    return Action::Suggest(case(&value));
                }
            }
        }
    }
    Action::Unknown
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spelling() {
        let p = Profile::default();
        assert_eq!(decide("Teh", &p, None), Action::Correct("The".into()));
        assert_eq!(
            decide("enviroment", &p, None),
            Action::Suggest("environment".into())
        );
        for v in ["https://teh ", "me@teh ", "foo_teh ", "teh1 ", "teh"] {
            assert_eq!(token(v), None)
        }
        assert_eq!(token("a teh "), Some("teh"))
    }
    #[test]
    fn learning() {
        let mut p = Profile::default();
        for _ in 0..4 {
            p.learns("quux", 1, 0)
        }
        assert!(!p.knows("quux"));
        p.learns("quux", 1, 0);
        assert!(p.knows("Quux"));
        for _ in 0..2 {
            p.learns("teh", 0, 1)
        }
        assert_eq!(decide("teh", &p, None), Action::Keep);
        p.reset();
        assert!(!p.knows("teh"));
        p.learns("teh", 5, 0);
        assert!(p.knows("teh"))
    }
    #[test]
    fn reports() {
        assert_eq!(week(345599), 0);
        assert_eq!(week(345600), 1);
        let mut p = Profile::default();
        p.opt(true);
        p.learns("teh", 0, 1);
        assert_eq!(p.pending(), None);
        let c = p.weeks.remove(&now()).unwrap();
        p.weeks.insert(0, c);
        assert_eq!(p.pending().unwrap().1, r#"{"skipped":0,"undone":1}"#);
        p.opt(false);
        assert!(p.weeks.is_empty())
    }
    #[test]
    fn local_sender() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let job = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut msg = Vec::new();
            let mut b = [0; 1024];
            while !msg.ends_with(b"}") {
                let n = s.read(&mut b).unwrap();
                assert!(n > 0);
                msg.extend(&b[..n])
            }
            assert!(
                String::from_utf8(msg)
                    .unwrap()
                    .ends_with("\r\n\r\n{\"skipped\":3,\"undone\":1}")
            );
            s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap()
        });
        assert!(post(&url, r#"{"skipped":3,"undone":1}"#, "demo"));
        job.join().unwrap()
    }
}
