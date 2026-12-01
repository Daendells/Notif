//! Sends one encrypted Web Push message and turns the push service's reply into an outcome.

use crate::store::Subscription;
use crate::webpush::{self, VapidKey};
use std::sync::Arc;
use std::time::Duration;

pub const SUB: &str = "https://daendells.github.io/Notif/";
pub const TTL_SECS: u32 = 43200;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent(u16),
    Gone(u16),
    Rejected(u16),
    TooLarge,
    TooMany,
    Failed(String),
}

impl Outcome {
    pub fn is_ok(&self) -> bool {
        matches!(self, Outcome::Sent(_))
    }

    pub fn message(&self) -> String {
        match self {
            Outcome::Sent(_) => "Terkirim.".to_string(),
            Outcome::Gone(_) => "Perangkat ini sudah tidak menerima notifikasi, jadi dihapus dari daftar. Kalau masih dipakai, buka Kabar di perangkat itu dan pasangkan lagi.".to_string(),
            Outcome::Rejected(n) => format!("Layanan push menolak pesan (status {n}). Kunci di laptop mungkin tidak cocok dengan kode di HP. Jalankan kabar pair dengan kode terbaru."),
            Outcome::TooLarge => "Pesan terlalu besar (status 413).".to_string(),
            Outcome::TooMany => "Terlalu banyak pesan. Coba lagi beberapa menit lagi.".to_string(),
            Outcome::Failed(d) => format!("Gagal mengirim: {d}."),
        }
    }

    /// One line, no control characters: goes into `kabar.log`.
    pub fn log_word(&self) -> String {
        match self {
            Outcome::Sent(n) => format!("sent {n}"),
            Outcome::Gone(n) => format!("gone {n}"),
            Outcome::Rejected(n) => format!("rejected {n}"),
            Outcome::TooLarge => "too-large".to_string(),
            Outcome::TooMany => "too-many".to_string(),
            Outcome::Failed(d) => format!(
                "failed {}",
                d.chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect::<String>()
            ),
        }
    }
}

pub fn classify(status: u16) -> Outcome {
    match status {
        200..=299 => Outcome::Sent(status),
        404 | 410 => Outcome::Gone(status),
        400 | 401 | 403 => Outcome::Rejected(status),
        413 => Outcome::TooLarge,
        429 => Outcome::TooMany,
        _ => Outcome::Failed(format!("status {status}")),
    }
}

pub fn send(sub: &Subscription, key: &VapidKey, payload_json: &str, now_secs: u64) -> Outcome {
    post(sub, key, payload_json, now_secs).unwrap_or_else(Outcome::Failed)
}

fn post(
    sub: &Subscription,
    key: &VapidKey,
    payload_json: &str,
    now_secs: u64,
) -> Result<Outcome, String> {
    let authorization = key.auth_header(&sub.endpoint, SUB, now_secs)?;
    let body = webpush::encrypt(payload_json.as_bytes(), &sub.p256dh, &sub.auth)?;
    let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout(Duration::from_secs(10))
        // A push service must never send us to a host outside the allowlist.
        .redirects(0)
        .build();
    let result = agent
        .post(&sub.endpoint)
        .set("TTL", &TTL_SECS.to_string())
        .set("Urgency", "high")
        .set("Content-Encoding", "aes128gcm")
        .set("Content-Type", "application/octet-stream")
        .set("Authorization", &authorization)
        .send_bytes(&body);
    match result {
        Ok(response) => Ok(classify(response.status())),
        Err(ureq::Error::Status(code, _)) => Ok(classify(code)),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webpush::{VapidKey, b64url_decode, decrypt};
    use p256::SecretKey;
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    use rand_core::OsRng;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    const CREATED: &str = "HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

    #[test]
    fn classify_table() {
        for s in [200, 201, 202] {
            assert_eq!(classify(s), Outcome::Sent(s));
        }
        for s in [404, 410] {
            assert_eq!(classify(s), Outcome::Gone(s));
        }
        for s in [400, 401, 403] {
            assert_eq!(classify(s), Outcome::Rejected(s));
        }
        assert_eq!(classify(413), Outcome::TooLarge);
        assert_eq!(classify(429), Outcome::TooMany);
        assert_eq!(classify(500), Outcome::Failed("status 500".to_string()));
    }

    #[test]
    fn messages_match_spec() {
        assert_eq!(Outcome::Sent(201).message(), "Terkirim.");
        assert_eq!(
            Outcome::Gone(410).message(),
            "Perangkat ini sudah tidak menerima notifikasi, jadi dihapus dari daftar. Kalau masih dipakai, buka Kabar di perangkat itu dan pasangkan lagi."
        );
        assert_eq!(
            Outcome::Rejected(403).message(),
            "Layanan push menolak pesan (status 403). Kunci di laptop mungkin tidak cocok dengan kode di HP. Jalankan kabar pair dengan kode terbaru."
        );
        assert_eq!(
            Outcome::TooLarge.message(),
            "Pesan terlalu besar (status 413)."
        );
        assert_eq!(
            Outcome::TooMany.message(),
            "Terlalu banyak pesan. Coba lagi beberapa menit lagi."
        );
        assert_eq!(
            Outcome::Failed("status 500".to_string()).message(),
            "Gagal mengirim: status 500."
        );
        assert!(Outcome::Sent(200).is_ok());
        assert!(!Outcome::Gone(410).is_ok());
    }

    #[test]
    fn log_words() {
        assert_eq!(Outcome::Sent(201).log_word(), "sent 201");
        assert_eq!(Outcome::Gone(410).log_word(), "gone 410");
        assert_eq!(Outcome::Rejected(403).log_word(), "rejected 403");
        assert_eq!(Outcome::TooLarge.log_word(), "too-large");
        assert_eq!(Outcome::TooMany.log_word(), "too-many");
        assert_eq!(Outcome::Failed("a\nb".to_string()).log_word(), "failed a b");
    }

    /// Waits up to 5 s for one connection, so a missing request fails the test instead of hanging it.
    fn accept_within(listener: &TcpListener) -> TcpStream {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    return stream;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("no request reached the test server within 5 s: {e}"),
            }
        }
    }

    /// Reads one HTTP request (head and body), sends `reply`, returns both.
    fn serve_once(listener: TcpListener, reply: &'static str) -> (String, Vec<u8>) {
        let stream = accept_within(&listener);
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            head.push_str(&line);
        }
        let len = head
            .to_lowercase()
            .lines()
            .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse()))
            .unwrap_or(Ok(0))
            .unwrap();
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body).unwrap();
        reader.get_mut().write_all(reply.as_bytes()).unwrap();
        (head, body)
    }

    #[test]
    fn request_shape_and_decrypt() {
        let receiver = SecretKey::random(&mut OsRng);
        let sub_public = receiver.public_key().to_encoded_point(false);
        let auth = [7u8; 16];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || serve_once(listener, CREATED));

        let key = VapidKey::generate();
        let sub = Subscription {
            endpoint: format!("http://127.0.0.1:{port}/push/x"),
            p256dh: sub_public.as_bytes().to_vec(),
            auth: auth.to_vec(),
        };
        let payload = r#"{"v":1,"kind":"test","project":"","at":5}"#;
        assert_eq!(send(&sub, &key, payload, 1_700_000_000), Outcome::Sent(201));

        let (head, body) = server.join().unwrap();
        assert_eq!(head.lines().next().unwrap(), "POST /push/x HTTP/1.1");
        let header = |name: &str| {
            head.lines()
                .find_map(|l| {
                    let (n, v) = l.split_once(':')?;
                    n.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                })
                .unwrap_or_else(|| panic!("no header {name}"))
        };
        assert_eq!(header("ttl"), "43200");
        assert_eq!(header("urgency"), "high");
        assert_eq!(header("content-encoding"), "aes128gcm");
        assert_eq!(header("content-type"), "application/octet-stream");

        let authz = header("authorization");
        let (jwt, k) = authz
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(k, key.public_b64());
        let claims = b64url_decode(jwt.split('.').nth(1).unwrap()).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&claims).unwrap();
        assert_eq!(claims["aud"], format!("http://127.0.0.1:{port}"));
        assert_eq!(claims["sub"], SUB);
        assert_eq!(claims["exp"], 1_700_000_000u64 + 43200);

        let private: [u8; 32] = receiver.to_bytes().into();
        let plain = decrypt(&body, &private, &auth).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(v["kind"], "test");
    }

    #[test]
    fn redirect_is_not_followed() {
        for status in [302, 307] {
            let first = TcpListener::bind("127.0.0.1:0").unwrap();
            let second = TcpListener::bind("127.0.0.1:0").unwrap();
            let first_port = first.local_addr().unwrap().port();
            let second_port = second.local_addr().unwrap().port();
            second.set_nonblocking(true).unwrap();
            let reply: &'static str = Box::leak(
                format!(
                    "HTTP/1.1 {status} Redirect\r\nLocation: http://127.0.0.1:{second_port}/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .into_boxed_str(),
            );
            let server = std::thread::spawn(move || serve_once(first, reply));
            let receiver = SecretKey::random(&mut OsRng);
            let sub = Subscription {
                endpoint: format!("http://127.0.0.1:{first_port}/push/x"),
                p256dh: receiver
                    .public_key()
                    .to_encoded_point(false)
                    .as_bytes()
                    .to_vec(),
                auth: vec![1u8; 16],
            };
            let outcome = send(&sub, &VapidKey::generate(), "{}", 1);
            server.join().unwrap();
            assert_eq!(outcome, Outcome::Failed(format!("status {status}")));
            std::thread::sleep(Duration::from_secs(1));
            assert!(second.accept().is_err(), "{status} redirect was followed");
        }
    }

    #[test]
    fn send_to_closed_port_fails_fast() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let receiver = SecretKey::random(&mut OsRng);
        let sub = Subscription {
            endpoint: format!("http://127.0.0.1:{port}/push/x"),
            p256dh: receiver
                .public_key()
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
            auth: vec![1u8; 16],
        };
        let start = Instant::now();
        let outcome = send(&sub, &VapidKey::generate(), "{}", 1);
        assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
        assert!(start.elapsed().as_secs() < 11);
    }
}
