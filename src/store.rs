//! Local files under the Kabar data dir: VAPID key, phone subscription, capped log.

use crate::webpush::{VapidKey, b64url_decode, b64url_encode};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LOG_CAP: u64 = 65536;

const KEY_FILE: &str = "vapid.key";
const SUB_FILE: &str = "subscription.json";
const LOG_FILE: &str = "kabar.log";
const OFF_FLAG: &str = "off";

/// `kabar off` leaves this flag: the hook then sends nothing and plays nothing until `kabar on`.
pub fn is_off(home: &Path) -> bool {
    home.join(OFF_FLAG).exists()
}

pub fn set_off(home: &Path, off: bool) -> Result<(), String> {
    let flag = home.join(OFF_FLAG);
    let result = if off {
        fs::create_dir_all(home).and_then(|()| fs::write(&flag, b""))
    } else {
        match fs::remove_file(&flag) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            other => other,
        }
    };
    result.map_err(|e| format!("Gagal mengubah sakelar Kabar di {}: {e}", home.display()))
}

const ERR_NO_JSON: &str = "Kode tidak berisi JSON langganan dari HP.";
const ERR_BROKEN: &str = "Kode rusak. Salin ulang kode dari halaman Kabar di HP.";
const ERR_HOST: &str =
    "Alamat push di kode tidak dikenal. Salin ulang kode dari halaman Kabar di HP.";
const ERR_P256DH: &str = "Kunci p256dh di kode tidak sah.";
const ERR_AUTH: &str = "Kunci auth di kode tidak sah.";

pub fn home_dir() -> PathBuf {
    resolve_home(
        std::env::var_os("KABAR_HOME"),
        std::env::var_os("USERPROFILE"),
        std::env::var_os("HOME"),
    )
}

pub fn resolve_home(
    kabar_home: Option<OsString>,
    userprofile: Option<OsString>,
    home: Option<OsString>,
) -> PathBuf {
    let present = |v: Option<OsString>| v.filter(|s| !s.is_empty());
    if let Some(dir) = present(kabar_home) {
        PathBuf::from(dir)
    } else if let Some(dir) = present(userprofile).or_else(|| present(home)) {
        PathBuf::from(dir).join(".kabar")
    } else {
        PathBuf::from("./.kabar")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: Vec<u8>,
    pub auth: Vec<u8>,
}

fn host_allowed(endpoint: &str) -> bool {
    let Some(rest) = endpoint.strip_prefix("https://") else {
        return false;
    };
    // Same authority a URL parser sees: it ends at `/`, `?`, `#` or `\`, and `@` means userinfo.
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let host = host.to_lowercase();
    matches!(
        host.as_str(),
        "fcm.googleapis.com" | "android.googleapis.com" | "updates.push.services.mozilla.com"
    ) || host.ends_with(".notify.windows.com")
        || host.ends_with(".push.apple.com")
}

impl Subscription {
    pub fn parse(text: &str) -> Result<Subscription, String> {
        let (start, end) = text
            .find('{')
            .zip(text.rfind('}'))
            .filter(|(s, e)| s < e)
            .ok_or(ERR_NO_JSON)?;
        let v: Value = serde_json::from_str(&text[start..=end]).map_err(|_| ERR_BROKEN)?;
        let field = |ptr: &str| v.pointer(ptr).and_then(Value::as_str).ok_or(ERR_BROKEN);
        let endpoint = field("/endpoint")?;
        let p256dh = field("/keys/p256dh")?;
        let auth = field("/keys/auth")?;

        if !host_allowed(endpoint) {
            return Err(ERR_HOST.to_string());
        }
        let p256dh = b64url_decode(p256dh)
            .ok()
            .filter(|k| k.len() == 65 && p256::PublicKey::from_sec1_bytes(k).is_ok())
            .ok_or(ERR_P256DH)?;
        let auth = b64url_decode(auth)
            .ok()
            .filter(|k| k.len() == 16)
            .ok_or(ERR_AUTH)?;
        Ok(Subscription {
            endpoint: endpoint.to_string(),
            p256dh,
            auth,
        })
    }

    pub fn to_json(&self) -> String {
        json!({
            "endpoint": self.endpoint,
            "keys": {
                "p256dh": b64url_encode(&self.p256dh),
                "auth": b64url_encode(&self.auth),
            },
        })
        .to_string()
    }
}

/// Reads a file, mapping "does not exist" to `None`.
fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("tidak bisa membaca {}: {e}", path.display())),
    }
}

fn write_file(home: &Path, name: &str, content: &str) -> Result<(), String> {
    fs::create_dir_all(home)
        .and_then(|_| fs::write(home.join(name), content))
        .map_err(|e| format!("tidak bisa menulis {name}: {e}"))
}

pub fn init_key(home: &Path) -> Result<VapidKey, String> {
    if let Some(key) = load_key(home)? {
        return Ok(key);
    }
    let key = VapidKey::generate();
    write_file(home, KEY_FILE, &key.private_b64())?;
    Ok(key)
}

pub fn load_key(home: &Path) -> Result<Option<VapidKey>, String> {
    read_optional(&home.join(KEY_FILE))?
        .map(|s| VapidKey::from_private_b64(&s).map_err(|e| format!("{KEY_FILE}: {e}")))
        .transpose()
}

/// Every paired device. The file holds a list, or one object when written by the first,
/// single-device version. The host list was checked when each device was paired.
pub fn load_subscriptions(home: &Path) -> Result<Vec<Subscription>, String> {
    let Some(text) = read_optional(&home.join(SUB_FILE))? else {
        return Ok(Vec::new());
    };
    let v: Value = serde_json::from_str(&text).map_err(|_| format!("{SUB_FILE} rusak"))?;
    match v {
        Value::Array(items) => items.iter().map(decode_stored).collect(),
        one => Ok(vec![decode_stored(&one)?]),
    }
}

fn decode_stored(v: &Value) -> Result<Subscription, String> {
    let field = |ptr: &str| v.pointer(ptr).and_then(Value::as_str);
    let decode = |ptr: &str| {
        field(ptr)
            .and_then(|s| b64url_decode(s).ok())
            .ok_or_else(|| format!("{SUB_FILE} rusak"))
    };
    Ok(Subscription {
        endpoint: field("/endpoint")
            .ok_or_else(|| format!("{SUB_FILE} rusak"))?
            .to_string(),
        p256dh: decode("/keys/p256dh")?,
        auth: decode("/keys/auth")?,
    })
}

fn save_subscriptions(home: &Path, subs: &[Subscription]) -> Result<(), String> {
    if subs.is_empty() {
        return match fs::remove_file(home.join(SUB_FILE)) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                Err(format!("tidak bisa menghapus {SUB_FILE}: {e}"))
            }
            _ => Ok(()),
        };
    }
    let items: Vec<String> = subs.iter().map(Subscription::to_json).collect();
    write_file(home, SUB_FILE, &format!("[{}]", items.join(",")))
}

/// Adds a device, or replaces the keys of one already paired with the same endpoint.
/// Returns how many devices are paired afterwards.
pub fn add_subscription(home: &Path, sub: Subscription) -> Result<usize, String> {
    let mut subs = load_subscriptions(home)?;
    match subs.iter_mut().find(|s| s.endpoint == sub.endpoint) {
        Some(existing) => *existing = sub,
        None => subs.push(sub),
    }
    save_subscriptions(home, &subs)?;
    Ok(subs.len())
}

pub fn remove_endpoints(home: &Path, endpoints: &[String]) -> Result<(), String> {
    let mut subs = load_subscriptions(home)?;
    subs.retain(|s| !endpoints.contains(&s.endpoint));
    save_subscriptions(home, &subs)
}

/// Best effort: a log problem must never break a hook.
pub fn append_log(home: &Path, line: &str) {
    let _ = try_append_log(home, line);
}

fn try_append_log(home: &Path, line: &str) -> std::io::Result<()> {
    fs::create_dir_all(home)?;
    let path = home.join(LOG_FILE);
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_CAP) {
        fs::File::create(&path)?;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    // One write for the whole line, so hooks running at the same time cannot interleave.
    file.write_all(
        format!(
            "{secs} {line}
"
        )
        .as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webpush::{b64url_decode, b64url_encode};
    use std::fs;

    const P256DH: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
    const FCM: &str = "https://fcm.googleapis.com/fcm/send/abc";

    fn code(endpoint: &str) -> String {
        format!(r#"{{"endpoint":"{endpoint}","keys":{{"p256dh":"{P256DH}","auth":"{AUTH}"}}}}"#)
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir =
                std::env::temp_dir().join(format!("kabar-test-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn resolve_home_order() {
        let s = |v: &str| Some(OsString::from(v));
        assert_eq!(resolve_home(s("/k"), s("/u"), s("/h")), PathBuf::from("/k"));
        assert_eq!(
            resolve_home(None, s("/u"), s("/h")),
            PathBuf::from("/u").join(".kabar")
        );
        assert_eq!(
            resolve_home(None, None, s("/h")),
            PathBuf::from("/h").join(".kabar")
        );
        assert_eq!(resolve_home(None, None, None), PathBuf::from("./.kabar"));
        assert_eq!(
            resolve_home(s(""), s("/u"), None),
            PathBuf::from("/u").join(".kabar")
        );
    }

    #[test]
    fn parse_accepts_plain_json() {
        let sub = Subscription::parse(&code(FCM)).unwrap();
        assert_eq!(sub.endpoint, FCM);
        assert_eq!(sub.p256dh, b64url_decode(P256DH).unwrap());
        assert_eq!(sub.auth, b64url_decode(AUTH).unwrap());
    }

    #[test]
    fn parse_accepts_json_inside_text() {
        let text = format!(
            "Pasang kode Kabar ini dengan menjalankan perintah berikut di laptop:\n~/.kabar/kabar.exe pair '{}'",
            code(FCM)
        );
        assert_eq!(Subscription::parse(&text).unwrap().endpoint, FCM);
    }

    #[test]
    fn parse_accepts_wns_host() {
        let url = "https://wns2-par02p.notify.windows.com/w/?token=abc";
        assert_eq!(Subscription::parse(&code(url)).unwrap().endpoint, url);
        for url in [
            "https://android.googleapis.com/gcm/send/x",
            "https://updates.push.services.mozilla.com/wpush/v2/x",
            "https://web.push.apple.com/x",
            "https://FCM.GoogleAPIs.com:443/x",
        ] {
            assert!(Subscription::parse(&code(url)).is_ok(), "{url}");
        }
    }

    #[test]
    fn parse_rejects_unknown_and_lookalike_hosts() {
        for url in [
            "https://evil.example.com/x",
            "https://fcm.googleapis.com.evil.com/x",
            "https://evilnotify.windows.com/x",
            "http://fcm.googleapis.com/x",
            "https://fcm.googleapis.com@evil.com/x",
            "https://fcm.googleapis.com:x@evil.com/p",
            "https://evil.com#.notify.windows.com",
            // `\\` here is one backslash after the JSON in `code()` is parsed.
            "https://evil.com\\\\.notify.windows.com/x",
        ] {
            assert_eq!(
                Subscription::parse(&code(url)).unwrap_err(),
                "Alamat push di kode tidak dikenal. Salin ulang kode dari halaman Kabar di HP.",
                "{url}"
            );
        }
    }

    #[test]
    fn parse_rejects_bad_keys() {
        let with = |p256dh: &str, auth: &str| {
            format!(r#"{{"endpoint":"{FCM}","keys":{{"p256dh":"{p256dh}","auth":"{auth}"}}}}"#)
        };
        let short = b64url_encode(&b64url_decode(P256DH).unwrap()[..64]);
        let mut zeros = vec![0u8; 65];
        zeros[0] = 4;
        let zeros = b64url_encode(&zeros);
        for p in [short.as_str(), zeros.as_str()] {
            assert_eq!(
                Subscription::parse(&with(p, AUTH)).unwrap_err(),
                "Kunci p256dh di kode tidak sah."
            );
        }
        let auth15 = b64url_encode(&b64url_decode(AUTH).unwrap()[..15]);
        assert_eq!(
            Subscription::parse(&with(P256DH, &auth15)).unwrap_err(),
            "Kunci auth di kode tidak sah."
        );
    }

    #[test]
    fn parse_rejects_broken_json() {
        let broken = "Kode rusak. Salin ulang kode dari halaman Kabar di HP.";
        assert_eq!(Subscription::parse("{not json}").unwrap_err(), broken);
        assert_eq!(
            Subscription::parse(r#"{"endpoint":"https://fcm.googleapis.com/x"}"#).unwrap_err(),
            broken
        );
        assert_eq!(
            Subscription::parse(r#"{"endpoint":5,"keys":{"p256dh":"a","auth":"b"}}"#).unwrap_err(),
            broken
        );
    }

    #[test]
    fn parse_reports_missing_json() {
        for text in ["", "halo", "} {"] {
            assert_eq!(
                Subscription::parse(text).unwrap_err(),
                "Kode tidak berisi JSON langganan dari HP.",
                "{text:?}"
            );
        }
    }

    #[test]
    fn subscription_json_roundtrip() {
        let sub = Subscription::parse(&code(FCM)).unwrap();
        assert_eq!(Subscription::parse(&sub.to_json()).unwrap(), sub);
    }

    #[test]
    fn init_key_creates_then_reuses() {
        let t = TempDir::new("init-key");
        let home = t.0.join("nested");
        assert!(load_key(&home).unwrap().is_none());
        let a = init_key(&home).unwrap();
        assert!(home.join("vapid.key").is_file());
        let b = init_key(&home).unwrap();
        assert_eq!(a.public_b64(), b.public_b64());
        assert_eq!(
            load_key(&home).unwrap().unwrap().public_b64(),
            a.public_b64()
        );
    }

    #[test]
    fn subscriptions_add_replace_remove_and_legacy() {
        let t = TempDir::new("sub");
        let home = t.0.join("nested");
        assert!(load_subscriptions(&home).unwrap().is_empty());

        // A file written by the single-device version holds one object.
        let phone = Subscription::parse(&code(FCM)).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("subscription.json"), phone.to_json()).unwrap();
        assert_eq!(load_subscriptions(&home).unwrap(), vec![phone.clone()]);

        let mut laptop = phone.clone();
        laptop.endpoint = "https://wns2-par02p.notify.windows.com/w/?token=abc".to_string();
        assert_eq!(add_subscription(&home, laptop.clone()).unwrap(), 2);

        // Pairing the same device again replaces its keys instead of adding a duplicate.
        let mut phone_again = phone.clone();
        phone_again.auth = vec![9u8; 16];
        assert_eq!(add_subscription(&home, phone_again.clone()).unwrap(), 2);
        assert_eq!(
            load_subscriptions(&home).unwrap(),
            vec![phone_again.clone(), laptop.clone()]
        );

        remove_endpoints(&home, &[phone_again.endpoint.clone()]).unwrap();
        assert_eq!(load_subscriptions(&home).unwrap(), vec![laptop.clone()]);
        remove_endpoints(&home, &[laptop.endpoint]).unwrap();
        assert!(load_subscriptions(&home).unwrap().is_empty());
        assert!(!home.join("subscription.json").exists());

        fs::write(home.join("subscription.json"), "rusak").unwrap();
        assert!(load_subscriptions(&home).is_err());
    }

    #[test]
    fn append_log_caps_size() {
        let t = TempDir::new("log");
        fs::create_dir_all(&t.0).unwrap();
        let path = t.0.join("kabar.log");
        fs::write(&path, vec![b'x'; 70_000]).unwrap();
        append_log(&t.0, "Stop bg=- sent");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.len() < 1000);
        assert!(text.ends_with(" Stop bg=- sent\n"));
        append_log(&t.0, "second");
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
    }
}
