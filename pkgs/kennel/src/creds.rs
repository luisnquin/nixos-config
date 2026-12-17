use crate::Res;
use serde_json::Value;
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
};

pub struct Creds {
    keys: Vec<String>,
    map: RwLock<Vec<(String, String)>>,
}

fn norm(key: &str) -> String {
    key.chars()
        .filter(|c| !matches!(c, '_' | '-'))
        .collect::<String>()
        .to_ascii_lowercase()
}

pub fn sentinel(real: &str) -> String {
    let parts: Vec<&str> = real.split('.').collect();
    if parts.len() == 3 && real.starts_with("eyJ") {
        return format!("{}.{}.{}", parts[0], parts[1], scramble(parts[2]));
    }
    let keep = real
        .char_indices()
        .take_while(|(i, _)| *i < 16)
        .filter(|(_, c)| matches!(c, '-' | '_'))
        .map(|(i, _)| i + 1)
        .last()
        .filter(|k| real.len() - k >= 16)
        .unwrap_or(0);
    format!("{}{}", &real[..keep], scramble(&real[keep..]))
}

fn scramble(s: &str) -> String {
    let mut rnd = vec![0u8; s.len()];
    getrandom::fill(&mut rnd).expect("getrandom");
    s.chars()
        .zip(rnd)
        .map(|(c, r)| match c {
            '0'..='9' => (b'0' + r % 10) as char,
            'a'..='z' => (b'a' + r % 26) as char,
            'A'..='Z' => (b'A' + r % 26) as char,
            _ => c,
        })
        .collect()
}

impl Creds {
    pub fn new(keys: &[String]) -> Self {
        Self {
            keys: keys.iter().map(|k| norm(k)).collect(),
            map: RwLock::new(Vec::new()),
        }
    }

    fn is_key(&self, key: &str) -> bool {
        self.keys.contains(&norm(key))
    }

    fn is_sentinel(&self, s: &str) -> bool {
        self.map
            .read()
            .expect("lock holders never panic")
            .iter()
            .any(|(f, _)| f == s)
    }

    pub fn mask(&self, real: &str) -> String {
        let mut map = self.map.write().expect("lock holders never panic");
        if let Some((fake, _)) = map.iter().find(|(f, r)| r == real || f == real) {
            return fake.clone();
        }
        let fake = sentinel(real);
        if fake != real {
            map.push((fake.clone(), real.to_string()));
        }
        fake
    }

    pub fn mask_json(&self, v: &mut Value) {
        match v {
            Value::Object(o) => {
                for (k, x) in o.iter_mut() {
                    match x {
                        Value::String(s) if self.is_key(k) && !s.is_empty() => *s = self.mask(s),
                        _ => self.mask_json(x),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| self.mask_json(x)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    pub fn substitute(&self, s: &str) -> Option<String> {
        let map = self.map.read().expect("lock holders never panic");
        if !map.iter().any(|(f, _)| s.contains(f.as_str())) {
            return None;
        }
        Some(
            map.iter()
                .fold(s.to_string(), |acc, (f, r)| acc.replace(f.as_str(), r)),
        )
    }

    fn masked_values<'a>(&self, v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    match x {
                        Value::String(s) if self.is_key(k) && !s.is_empty() => out.push(s),
                        _ => self.masked_values(x, out),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| self.masked_values(x, out)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    fn rebind(&self, fake: &Value, real: &Value) {
        if let (Value::Object(f), Value::Object(r)) = (fake, real) {
            for (k, fv) in f {
                let Some(rv) = r.get(k) else { continue };
                match (fv, rv) {
                    (Value::String(fs), Value::String(rs)) if self.is_key(k) => {
                        let mut map = self.map.write().expect("lock holders never panic");
                        if let Some(e) = map.iter_mut().find(|(x, _)| x == fs) {
                            e.1 = rs.clone();
                        }
                    }
                    _ => self.rebind(fv, rv),
                }
            }
        } else if let (Value::Array(f), Value::Array(r)) = (fake, real) {
            f.iter().zip(r).for_each(|(fv, rv)| self.rebind(fv, rv));
        }
    }
}

pub struct FileSync {
    host: PathBuf,
    fake: PathBuf,
    seen_fake: Mutex<Vec<u8>>,
    seen_host: Mutex<Vec<u8>>,
}

impl FileSync {
    pub fn new(creds: &Creds, host: PathBuf, fake: PathBuf) -> Res<Self> {
        let real = match fs::read(&host) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("{}: {e}", host.display()).into()),
        };
        if let Some(dir) = fake.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut masked = Vec::new();
        if !real.is_empty() {
            let mut v: Value =
                serde_json::from_slice(&real).map_err(|e| format!("{}: {e}", host.display()))?;
            creds.mask_json(&mut v);
            masked = serde_json::to_vec_pretty(&v)?;
            write_file(&fake, &masked, 0o600)?;
        }
        Ok(Self {
            host,
            fake,
            seen_fake: Mutex::new(masked),
            seen_host: Mutex::new(real),
        })
    }

    pub fn sync(&self, creds: &Creds) {
        let fake = fs::read(&self.fake).unwrap_or_default();
        let mut seen_fake = self.seen_fake.lock().expect("lock holders never panic");
        let mut seen_host = self.seen_host.lock().expect("lock holders never panic");
        if !fake.is_empty() && fake != *seen_fake {
            if let Some(real) = unmask(creds, &fake)
                && write_atomic(&self.host, real.as_bytes()).is_ok()
            {
                *seen_fake = fake;
                *seen_host = real.into_bytes();
            }
            return;
        }
        let host = fs::read(&self.host).unwrap_or_default();
        if !host.is_empty() && host != *seen_host {
            if let (Ok(f), Ok(h)) = (
                serde_json::from_slice::<Value>(&fake),
                serde_json::from_slice::<Value>(&host),
            ) {
                creds.rebind(&f, &h);
            }
            *seen_host = host;
        }
    }
}

fn unmask(creds: &Creds, fake: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(fake).ok()?;
    let mut vals = Vec::new();
    creds.masked_values(&v, &mut vals);
    if vals.is_empty() || !vals.iter().all(|s| creds.is_sentinel(s)) {
        return None;
    }
    let text = std::str::from_utf8(fake).ok()?;
    Some(creds.substitute(text).unwrap_or_else(|| text.to_string()))
}

pub fn write_file(p: &Path, data: &[u8], mode: u32) -> std::io::Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(p)?
        .write_all(data)
}

fn write_atomic(p: &Path, data: &[u8]) -> std::io::Result<()> {
    let mode = fs::metadata(p).map_or(0o600, |m| m.permissions().mode() & 0o777);
    let name = p.file_name().unwrap_or_default().to_string_lossy();
    let tmp = p.with_file_name(format!(".{name}.kennel"));
    write_file(&tmp, data, mode)?;
    fs::rename(&tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JWT: &str = "eyJhbGciOiJSUzI1NiJ9.eyJlbWFpbCI6InhAeS56In0.c2lnbmF0dXJlLXNpZ25hdHVyZQ";

    fn creds() -> Creds {
        Creds::new(&[
            "accessToken".into(),
            "refresh_token".into(),
            "id_token".into(),
        ])
    }

    #[test]
    fn sentinel_keeps_shape() {
        let real = "sk-ant-oat01-AbCdEfGh0123456789AbCdEfGh0123456789";
        let s = sentinel(real);
        assert_ne!(s, real);
        assert_eq!(s.len(), real.len());
        assert!(s.starts_with("sk-ant-oat01-"));
        let j = sentinel(JWT);
        assert_ne!(j, JWT);
        assert_eq!(
            j.rsplit_once('.').unwrap().0,
            JWT.rsplit_once('.').unwrap().0
        );
    }

    #[test]
    fn mask_then_substitute_round_trips() {
        let c = creds();
        let real = format!(
            r#"{{"o":{{"accessToken":"sk-ant-oat01-{0}","refreshToken":"{1}","id_token":"{1}","expiresAt":1}}}}"#,
            "A".repeat(40),
            JWT
        );
        let mut v: Value = serde_json::from_str(&real).unwrap();
        c.mask_json(&mut v);
        let fake = v.to_string();
        assert!(!fake.contains(&"A".repeat(40)) && !fake.contains(JWT));
        let back: Value = serde_json::from_str(&c.substitute(&fake).unwrap()).unwrap();
        assert_eq!(back, serde_json::from_str::<Value>(&real).unwrap());
    }

    #[test]
    fn sync_back_rejects_foreign_tokens() {
        let dir = std::env::temp_dir().join(format!("kennel-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let host = dir.join("host.json");
        let original = format!(r#"{{"accessToken":"tok-{}"}}"#, "x".repeat(40));
        fs::write(&host, &original).unwrap();
        let c = creds();
        let f = FileSync::new(&c, host.clone(), dir.join("fake.json")).unwrap();

        fs::write(
            dir.join("fake.json"),
            r#"{"accessToken":"attacker-chosen"}"#,
        )
        .unwrap();
        f.sync(&c);
        assert_eq!(fs::read_to_string(&host).unwrap(), original);

        let rotated = c.mask(&format!("new-{}", "y".repeat(40)));
        fs::write(
            dir.join("fake.json"),
            format!(r#"{{"accessToken":"{rotated}"}}"#),
        )
        .unwrap();
        f.sync(&c);
        assert!(fs::read_to_string(&host).unwrap().contains(&"y".repeat(40)));

        let refreshed = format!(r#"{{"accessToken":"host-{}"}}"#, "z".repeat(40));
        fs::write(&host, &refreshed).unwrap();
        f.sync(&c);
        assert_eq!(
            c.substitute(&rotated).unwrap(),
            format!("host-{}", "z".repeat(40))
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
