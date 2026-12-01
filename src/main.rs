mod hook;
mod send;
mod settle;
mod sound;
mod store;
mod webpush;

use hook::Payload;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};
use store::Subscription;
use webpush::VapidKey;

const USAGE: &str =
    "Kabar memberi tahu Anda saat Claude Code berhenti, lewat HP dan bunyi di laptop.

Pemakaian:
  kabar init           Membuat kunci laptop dan mencetak kunci publiknya.
  kabar pair [kode]    Memasang kode dari HP (lewat argumen atau stdin), lalu mengirim tes.
  kabar test           Mengirim notifikasi tes ke HP.
  kabar sound on|off   Menyalakan atau mematikan bunyi di laptop.
  kabar sound test     Memutar kedua bunyi: selesai, lalu butuh Anda.
  kabar off|on         Mematikan atau menyalakan semua kabar: HP, laptop, dan bunyi.
  kabar hook           Dipakai hook Claude Code. Membaca JSON dari stdin.
";

const NOT_PAIRED: &str =
    "Kabar belum dipasangkan. Jalankan kabar init, lalu kabar pair dengan kode dari HP.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = store::home_dir();
    let result = match args.first().map(String::as_str) {
        None | Some("-h" | "--help") => {
            print!("{USAGE}");
            Ok(())
        }
        Some("init") => init(&home),
        Some("pair") => pair(&home, &args[1..].join(" ")),
        Some("test") => test(&home),
        Some("sound") => sound_command(&home, args.get(1).map(String::as_str)),
        Some("off") => store::set_off(&home, true).map(|()| {
            println!("Kabar dimatikan. HP dan laptop tidak menerima apa pun sampai Anda menjalankan kabar on.");
        }),
        Some("on") => store::set_off(&home, false).map(|()| println!("Kabar menyala lagi.")),
        Some("hook") => {
            hook(&home);
            Ok(())
        }
        Some(_) => Err(USAGE.trim_end().to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn init(home: &Path) -> Result<(), String> {
    let key = store::init_key(home)?;
    println!("{}", key.public_b64());
    eprintln!(
        "Kunci tersimpan di {}. Salin kunci publik di atas ke docs/config.js.",
        home.display()
    );
    Ok(())
}

fn pair(home: &Path, arg: &str) -> Result<(), String> {
    let text = if arg.trim().is_empty() {
        std::io::read_to_string(std::io::stdin())
            .map_err(|e| format!("Gagal membaca stdin: {e}"))?
    } else {
        arg.to_string()
    };
    let sub = Subscription::parse(&text)?;
    let Some(key) = store::load_key(home)? else {
        return Err("Kunci laptop belum dibuat. Jalankan kabar init dulu.".to_string());
    };
    match store::add_subscription(home, sub.clone())? {
        1 => println!("Kode tersimpan."),
        count => println!("Kode tersimpan. Kabar terpasang di {count} perangkat."),
    }
    // The test goes only to the device that was just paired.
    report_test(home, &key, &[sub])
}

fn test(home: &Path) -> Result<(), String> {
    let key = store::load_key(home)?;
    let subs = store::load_subscriptions(home)?;
    match key {
        Some(key) if !subs.is_empty() => report_test(home, &key, &subs),
        _ => Err(NOT_PAIRED.to_string()),
    }
}

/// Sends the test message and prints one line per device: successes on stdout, failures
/// returned for stderr.
fn report_test(home: &Path, key: &VapidKey, subs: &[Subscription]) -> Result<(), String> {
    let now = now_ms();
    let outcomes = send_all(home, key, subs, &Payload::test(now).to_json(), now / 1000);
    let many = outcomes.len() > 1;
    let line = |i: usize, o: &send::Outcome| {
        if many {
            format!("Perangkat {}: {}", i + 1, o.message())
        } else {
            o.message()
        }
    };
    let mut failures = Vec::new();
    for (i, outcome) in outcomes.iter().enumerate() {
        if outcome.is_ok() {
            println!("{}", line(i, outcome));
        } else {
            failures.push(line(i, outcome));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Sends to every device at once, so a slow or dead one does not hold up the others, and
/// forgets the devices the push service says are gone.
fn send_all(
    home: &Path,
    key: &VapidKey,
    subs: &[Subscription],
    payload_json: &str,
    now_secs: u64,
) -> Vec<send::Outcome> {
    let outcomes: Vec<send::Outcome> = std::thread::scope(|scope| {
        let handles: Vec<_> = subs
            .iter()
            .map(|sub| scope.spawn(move || send::send(sub, key, payload_json, now_secs)))
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| send::Outcome::Failed("pengiriman berhenti".to_string()))
            })
            .collect()
    });
    let gone: Vec<String> = subs
        .iter()
        .zip(&outcomes)
        .filter(|(_, o)| matches!(o, send::Outcome::Gone(_)))
        .map(|(s, _)| s.endpoint.clone())
        .collect();
    if !gone.is_empty() {
        let _ = store::remove_endpoints(home, &gone);
    }
    outcomes
}

fn sound_command(home: &Path, arg: Option<&str>) -> Result<(), String> {
    match arg {
        Some("on") => {
            sound::set_on(home, true)?;
            println!("Bunyi di laptop menyala.");
        }
        Some("off") => {
            sound::set_on(home, false)?;
            println!("Bunyi di laptop dimatikan. Nyalakan lagi dengan kabar sound on.");
        }
        Some("test") => {
            println!("Bunyi pertama: Claude selesai. Bunyi kedua: Claude butuh Anda.");
            if !sound::is_on(home) {
                println!("Bunyi otomatis sedang mati. Nyalakan dengan kabar sound on.");
            }
            for wav in sound::both() {
                sound::play(wav);
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
        }
        _ => return Err(USAGE.trim_end().to_string()),
    }
    Ok(())
}

/// A Stop waits before it is told: `SETTLE` seconds, then a look at the transcript. If Claude went
/// on with a queued message, this Stop was not the end and the later Stop will notify. While a
/// background task runs, it keeps looking every `POLL` seconds until Claude goes on, or until `CAP`
/// for a task that never ends (a dev server). `KABAR_SETTLE_SECS` replaces all three (tests use 0).
fn resumed(settle: &hook::Settle, stop_ms: u64) -> bool {
    use std::time::{Duration, Instant};
    const SETTLE: u64 = 8;
    const POLL: u64 = 5;
    const CAP: u64 = 600;
    let custom = std::env::var("KABAR_SETTLE_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok());
    let (first, poll, cap) = custom.map_or((SETTLE, POLL, CAP), |s| (s, s, s));
    let started = Instant::now();
    std::thread::sleep(Duration::from_secs(first));
    loop {
        let seen = settle
            .transcript
            .as_deref()
            .and_then(|p| settle::read_tail(Path::new(p)))
            .and_then(|tail| settle::resumed_after(&tail, stop_ms));
        if seen == Some(true) {
            return true;
        }
        if !settle.background_running || started.elapsed() >= Duration::from_secs(cap) {
            return false;
        }
        std::thread::sleep(Duration::from_secs(poll.max(1)));
    }
}

/// Never writes to stdout and never fails: Claude Code forwards async hook stdout to Claude.
fn hook(home: &Path) {
    let _ = std::panic::catch_unwind(|| {
        let input = std::io::read_to_string(std::io::stdin()).unwrap_or_default();
        let now = now_ms();
        let project_dir = std::env::var("CLAUDE_PROJECT_DIR").ok();
        let decision = hook::decide(&input, now, project_dir.as_deref());
        let Some(payload) = decision.payload else {
            store::append_log(home, &format!("{} skip", decision.summary));
            return;
        };
        if store::is_off(home) {
            store::append_log(home, &format!("{} off", decision.summary));
            return;
        }
        if let Some(settle) = &decision.settle
            && resumed(settle, now)
        {
            store::append_log(home, &format!("{} resumed", decision.summary));
            return;
        }
        // The chime plays while the phone message is on its way, so neither waits for the other.
        let chime = sound::is_on(home).then(|| {
            let wav = sound::for_kind(payload.kind);
            std::thread::spawn(move || sound::play(wav))
        });
        let word = match (store::load_key(home), store::load_subscriptions(home)) {
            (Ok(Some(key)), Ok(subs)) if !subs.is_empty() => {
                send_all(home, &key, &subs, &payload.to_json(), now / 1000)
                    .iter()
                    .map(send::Outcome::log_word)
                    .collect::<Vec<_>>()
                    .join(", ")
            }
            (Ok(_), Ok(_)) => "belum-dipasangkan".to_string(),
            (Err(e), _) | (_, Err(e)) => format!("failed {e}"),
        };
        let marker = if chime.is_some() { " sound" } else { "" };
        store::append_log(home, &format!("{}{marker} {word}", decision.summary));
        if let Some(handle) = chime {
            let _ = handle.join();
        }
    });
}
