use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::SecretKey;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use rand_core::OsRng;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const STOP: &str = r#"{"hook_event_name":"Stop","cwd":"/tmp/Portfolio"}"#;

/// A temp data dir plus extra environment for the child process.
struct Home(PathBuf, Vec<(String, String)>);

impl Home {
    fn new(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("kabar-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Home(dir, Vec::new())
    }

    fn run(&self, args: &[&str], stdin: Option<&str>) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kabar"))
            .args(args)
            .env("KABAR_HOME", &self.0)
            .env("KABAR_NO_AUDIO", "1")
            .env("KABAR_SETTLE_SECS", "0")
            .env_remove("CLAUDE_PROJECT_DIR")
            .envs(self.1.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(text) = stdin {
            // The child may exit without reading; a broken pipe is fine.
            let _ = child.stdin.take().unwrap().write_all(text.as_bytes());
        }
        child.wait_with_output().unwrap()
    }

    fn with_env(mut self, key: &str, value: &str) -> Home {
        self.1.push((key.to_string(), value.to_string()));
        self
    }

    fn log(&self) -> String {
        fs::read_to_string(self.0.join("kabar.log")).unwrap_or_default()
    }

    /// Writes a subscription pointing at `endpoint` with a fresh receiver key, in the
    /// single-object format of the first version.
    fn pair_with(&self, endpoint: &str) {
        fs::write(
            self.0.join("subscription.json"),
            subscription_json(endpoint),
        )
        .unwrap();
    }

    /// Writes several subscriptions in the list format.
    fn pair_many(&self, endpoints: &[&str]) {
        let items: Vec<String> = endpoints.iter().map(|e| subscription_json(e)).collect();
        fs::write(
            self.0.join("subscription.json"),
            format!("[{}]", items.join(",")),
        )
        .unwrap();
    }
}

fn subscription_json(endpoint: &str) -> String {
    let receiver = SecretKey::random(&mut OsRng);
    let public = receiver.public_key().to_encoded_point(false);
    let b64 = |b: &[u8]| URL_SAFE_NO_PAD.encode(b);
    format!(
        r#"{{"endpoint":"{endpoint}","keys":{{"p256dh":"{}","auth":"{}"}}}}"#,
        b64(public.as_bytes()),
        b64(&[3u8; 16])
    )
}

impl Home {}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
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
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("no request reached the test server within 5 s: {e}"),
        }
    }
}

/// Accepts one request, reads it completely, answers with `status`.
fn serve(listener: TcpListener, status: u16) -> JoinHandle<String> {
    std::thread::spawn(move || {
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
        let len: usize = head
            .lines()
            .find_map(|l| {
                let (n, v) = l.split_once(':')?;
                n.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse().unwrap())
            })
            .unwrap_or(0);
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body).unwrap();
        let reply =
            format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        reader.get_mut().write_all(reply.as_bytes()).unwrap();
        head
    })
}

fn local_endpoint() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, format!("http://127.0.0.1:{port}/push/x"))
}

fn assert_silent_ok(o: &Output) {
    assert_eq!(code(o), 0);
    assert!(o.stdout.is_empty(), "stdout: {}", text(&o.stdout));
}

#[test]
fn help_prints_usage() {
    let h = Home::new("help");
    for args in [&[][..], &["--help"], &["-h"]] {
        let o = h.run(args, None);
        assert_eq!(code(&o), 0);
        let out = text(&o.stdout);
        assert!(out.starts_with(
            "Kabar memberi tahu Anda saat Claude Code berhenti, lewat HP dan bunyi di laptop.\n"
        ));
        assert!(out.contains("kabar pair [kode]"));
        assert!(out.contains("kabar sound on|off"));
        assert!(out.contains("kabar sound test"));
        assert!(out.contains("kabar off|on"));
    }
}

#[test]
fn unknown_command_fails() {
    let h = Home::new("unknown");
    let o = h.run(&["bogus"], None);
    assert_eq!(code(&o), 1);
    assert!(o.stdout.is_empty());
    assert!(text(&o.stderr).contains("Pemakaian:"));
}

#[test]
fn init_prints_public_key_only() {
    let h = Home::new("init");
    let o = h.run(&["init"], None);
    assert_eq!(code(&o), 0);
    let out = text(&o.stdout);
    assert_eq!(out.lines().count(), 1);
    let bytes = URL_SAFE_NO_PAD.decode(out.trim()).unwrap();
    assert_eq!(bytes.len(), 65);
    assert_eq!(bytes[0], 0x04);
    assert!(text(&o.stderr).contains("Kunci tersimpan di "));
    assert!(text(&o.stderr).contains("docs/config.js."));
    let again = h.run(&["init"], None);
    assert_eq!(text(&again.stdout), out);
}

#[test]
fn pair_rejects_bad_code_with_message() {
    let h = Home::new("pair-bad");
    h.run(&["init"], None);
    let o = h.run(&["pair", "halo"], None);
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains("Kode tidak berisi JSON"));
}

#[test]
fn pair_without_key_fails_with_message() {
    let h = Home::new("pair-nokey");
    let code_json = r#"{"endpoint":"https://fcm.googleapis.com/x","keys":{"p256dh":"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4","auth":"BTBZMqHH6r4Tts7J_aSIgg"}}"#;
    let o = h.run(&["pair"], Some(code_json));
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains("Kunci laptop belum dibuat. Jalankan kabar init dulu."));
    assert!(!Path::new(&h.0.join("subscription.json")).exists());
}

#[test]
fn test_without_pairing_fails_with_message() {
    let h = Home::new("test-unpaired");
    let o = h.run(&["test"], None);
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains(
        "Kabar belum dipasangkan. Jalankan kabar init, lalu kabar pair dengan kode dari HP."
    ));
}

#[test]
fn test_command_sends_and_reports() {
    let h = Home::new("test-send");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    let server = serve(listener, 201);
    let o = h.run(&["test"], None);
    server.join().unwrap();
    assert_eq!(code(&o), 0);
    assert_eq!(text(&o.stdout).trim(), "Terkirim.");
}

#[test]
fn test_command_reports_gone_on_stderr() {
    let h = Home::new("test-gone");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    let server = serve(listener, 410);
    let o = h.run(&["test"], None);
    server.join().unwrap();
    assert_eq!(code(&o), 1);
    assert!(
        text(&o.stderr)
            .contains("Perangkat ini sudah tidak menerima notifikasi, jadi dihapus dari daftar."),
        "{}",
        text(&o.stderr)
    );
    assert!(!h.0.join("subscription.json").exists());
}

#[test]
fn test_reaches_every_device_and_drops_the_gone_one() {
    let h = Home::new("test-two");
    h.run(&["init"], None);
    let (first, first_endpoint) = local_endpoint();
    let (second, second_endpoint) = local_endpoint();
    h.pair_many(&[&first_endpoint, &second_endpoint]);
    let ok = serve(first, 201);
    let gone = serve(second, 410);
    let o = h.run(&["test"], None);
    ok.join().unwrap();
    gone.join().unwrap();
    assert_eq!(code(&o), 1);
    assert!(
        text(&o.stdout).contains("Perangkat 1: Terkirim."),
        "{}",
        text(&o.stdout)
    );
    assert!(text(&o.stderr).contains("Perangkat 2: Perangkat ini sudah tidak menerima notifikasi"));
    let stored = fs::read_to_string(h.0.join("subscription.json")).unwrap();
    assert!(
        stored.contains(&first_endpoint) && !stored.contains(&second_endpoint),
        "{stored}"
    );
}

#[test]
fn hook_sends_to_every_device() {
    let h = Home::new("hook-two");
    h.run(&["init"], None);
    let (first, first_endpoint) = local_endpoint();
    let (second, second_endpoint) = local_endpoint();
    h.pair_many(&[&first_endpoint, &second_endpoint]);
    let a = serve(first, 201);
    let b = serve(second, 201);
    let o = h.run(&["hook"], Some(STOP));
    assert!(a.join().unwrap().starts_with("POST /push/x"));
    assert!(b.join().unwrap().starts_with("POST /push/x"));
    assert_silent_ok(&o);
    assert!(
        h.log().trim_end().ends_with("sound sent 201, sent 201"),
        "{}",
        h.log()
    );
}

#[test]
fn hook_without_pairing_exits_zero_silently() {
    let h = Home::new("hook-unpaired");
    let o = h.run(&["hook"], Some(STOP));
    assert_silent_ok(&o);
    let log = h.log();
    assert!(log.contains("Stop"), "{log}");
    assert!(log.trim_end().ends_with("sound belum-dipasangkan"), "{log}");
}

#[test]
fn hook_stays_quiet_when_sound_is_off() {
    let h = Home::new("hook-sound-off");
    let o = h.run(&["sound", "off"], None);
    assert_eq!(code(&o), 0);
    assert!(text(&o.stdout).contains("Bunyi di laptop dimatikan."));
    let o = h.run(&["hook"], Some(STOP));
    assert_silent_ok(&o);
    let log = h.log();
    assert!(
        log.trim_end()
            .ends_with("Stop bg=- p=Portfolio belum-dipasangkan"),
        "{log}"
    );
}

#[test]
fn sound_on_off_and_test() {
    let h = Home::new("sound-cmd");
    assert!(text(&h.run(&["sound", "off"], None).stdout).contains("Bunyi di laptop dimatikan."));
    assert!(h.0.join("sound-off").exists());
    let o = h.run(&["sound", "test"], None);
    assert_eq!(code(&o), 0);
    assert!(
        text(&o.stdout).contains("Bunyi otomatis sedang mati."),
        "{}",
        text(&o.stdout)
    );
    assert!(text(&h.run(&["sound", "on"], None).stdout).contains("Bunyi di laptop menyala."));
    assert!(!h.0.join("sound-off").exists());
    let o = h.run(&["sound", "test"], None);
    assert_eq!(code(&o), 0);
    assert!(!text(&o.stdout).contains("sedang mati"));
    let o = h.run(&["sound", "keras"], None);
    assert_eq!(code(&o), 1);
    assert!(text(&o.stderr).contains("Pemakaian:"));
}

#[test]
fn off_silences_everything_until_on() {
    let h = Home::new("off-on");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);

    let o = h.run(&["off"], None);
    assert_eq!(code(&o), 0);
    assert!(
        text(&o.stdout).contains("Kabar dimatikan."),
        "{}",
        text(&o.stdout)
    );
    listener.set_nonblocking(true).unwrap();
    let o = h.run(&["hook"], Some(STOP));
    assert_silent_ok(&o);
    assert!(
        h.log().trim_end().ends_with("Stop bg=- p=Portfolio off"),
        "{}",
        h.log()
    );
    assert!(listener.accept().is_err(), "nothing is sent while off");
    listener.set_nonblocking(false).unwrap();

    let o = h.run(&["on"], None);
    assert!(
        text(&o.stdout).contains("Kabar menyala lagi."),
        "{}",
        text(&o.stdout)
    );
    let server = serve(listener, 201);
    let o = h.run(&["hook"], Some(STOP));
    server.join().unwrap();
    assert_silent_ok(&o);
    assert!(h.log().trim_end().ends_with("sent 201"), "{}", h.log());
}

#[test]
fn hook_skip_plays_no_sound() {
    let h = Home::new("hook-skip-sound");
    let o = h.run(&["hook"], Some(r#"{"hook_event_name":"SessionStart"}"#));
    assert_silent_ok(&o);
    assert!(!h.log().contains("sound"), "{}", h.log());
}

#[test]
fn hook_with_garbage_stdin_exits_zero() {
    let h = Home::new("hook-garbage");
    let o = h.run(&["hook"], Some("bukan json \u{0}\u{1}"));
    assert_silent_ok(&o);
    assert!(h.log().trim_end().ends_with("invalid-json skip"));
}

#[test]
fn hook_sends_to_local_endpoint() {
    let h = Home::new("hook-send");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    let server = serve(listener, 201);
    let o = h.run(&["hook"], Some(STOP));
    let head = server.join().unwrap();
    assert!(head.starts_with("POST /push/x HTTP/1.1"), "{head}");
    assert_silent_ok(&o);
    assert!(
        h.log().trim_end().ends_with("sound sent 201"),
        "{}",
        h.log()
    );
}

#[test]
fn hook_logs_gone_on_410() {
    let h = Home::new("hook-gone");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    let server = serve(listener, 410);
    let o = h.run(&["hook"], Some(STOP));
    server.join().unwrap();
    assert_silent_ok(&o);
    assert!(h.log().trim_end().ends_with("gone 410"), "{}", h.log());
}

#[test]
fn hook_skips_while_subagent_runs() {
    let h = Home::new("hook-skip");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    listener.set_nonblocking(true).unwrap();
    let input = r#"{"hook_event_name":"Stop","cwd":"/a/p","background_tasks":[{"type":"subagent","status":"running"}]}"#;
    let o = h.run(&["hook"], Some(input));
    assert_silent_ok(&o);
    assert!(h.log().trim_end().ends_with("skip"), "{}", h.log());
    assert!(listener.accept().is_err(), "no request should arrive");
}

/// Writes a transcript like Claude Code's: the turn's last reply, the stop summary written at
/// `stop`, then `after` (extra lines).
fn transcript(h: &Home, after: &[&str]) -> String {
    let stamp = |ms: u128| {
        // UTC in the shape Claude Code writes, e.g. 2026-12-01T19:20:14.352Z.
        let secs = (ms / 1000) as i64;
        let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
        let (y, m, d) = civil(days);
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
            rem / 3600,
            rem % 3600 / 60,
            rem % 60,
            ms % 1000
        )
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let mut lines = vec![
        format!(
            r#"{{"timestamp":"{}","type":"assistant"}}"#,
            stamp(now - 50)
        ),
        format!(
            r#"{{"timestamp":"{}","type":"system","subtype":"stop_hook_summary"}}"#,
            stamp(now)
        ),
    ];
    lines.extend(after.iter().map(|l| l.replace("{NOW}", &stamp(now + 30))));
    fs::create_dir_all(&h.0).unwrap();
    let path = h.0.join("session.jsonl");
    fs::write(&path, lines.join("\n") + "\n").unwrap();
    path.to_string_lossy().replace('\\', "/")
}

/// Civil date from days since 1970-01-01 (Howard Hinnant).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[test]
fn a_stop_followed_by_a_new_turn_is_not_sent() {
    // 1 Dec: a queued task notice started a new turn right after the Stop, and the phone got
    // "Claude selesai" while Claude went on working.
    let h = Home::new("stop-resumed");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    listener.set_nonblocking(true).unwrap();
    let path = transcript(
        &h,
        &[
            r#"{"timestamp":"{NOW}","type":"queue-operation"}"#,
            r#"{"timestamp":"{NOW}","type":"user"}"#,
        ],
    );
    let input = format!(
        r#"{{"hook_event_name":"Stop","cwd":"/tmp/Portfolio","transcript_path":"{path}"}}"#
    );
    let o = h.run(&["hook"], Some(&input));
    assert_silent_ok(&o);
    assert!(
        h.log()
            .trim_end()
            .ends_with("Stop bg=- p=Portfolio resumed"),
        "{}",
        h.log()
    );
    assert!(listener.accept().is_err(), "no notification should be sent");
}

#[test]
fn a_stop_with_a_quiet_transcript_is_sent() {
    let h = Home::new("stop-quiet");
    h.run(&["init"], None);
    let (listener, endpoint) = local_endpoint();
    h.pair_with(&endpoint);
    let server = serve(listener, 201);
    let path = transcript(&h, &[r#"{"type":"last-prompt"}"#]);
    let input = format!(
        r#"{{"hook_event_name":"Stop","cwd":"/tmp/Portfolio","transcript_path":"{path}"}}"#
    );
    let o = h.run(&["hook"], Some(&input));
    server.join().unwrap();
    assert_silent_ok(&o);
    assert!(
        h.log().trim_end().ends_with("sound sent 201"),
        "{}",
        h.log()
    );
}

#[test]
fn the_project_name_comes_from_the_session_start_folder() {
    let h =
        Home::new("project-dir").with_env("CLAUDE_PROJECT_DIR", r"C:\Users\me\Documents\Portfolio");
    let o = h.run(
        &["hook"],
        Some(r#"{"hook_event_name":"Stop","cwd":"C:/Users/me/Desktop/kabar/e2e"}"#),
    );
    assert_silent_ok(&o);
    assert!(h.log().contains("Stop bg=- p=Portfolio"), "{}", h.log());
}
