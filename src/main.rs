mod hook;
mod send;
mod sound;
mod store;
mod webpush;

use hook::Payload;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str =
    "Kabar memberi tahu Anda saat Claude Code berhenti, lewat HP dan bunyi di laptop.

Pemakaian:
  kabar init           Membuat kunci laptop dan mencetak kunci publiknya.
  kabar pair [kode]    Memasang kode dari HP (lewat argumen atau stdin), lalu mengirim tes.
  kabar test           Mengirim notifikasi tes ke HP.
  kabar sound on|off   Menyalakan atau mematikan bunyi di laptop.
  kabar sound test     Memutar kedua bunyi: selesai, lalu butuh Anda.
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
    let sub = store::Subscription::parse(&text)?;
    if store::load_key(home)?.is_none() {
        return Err("Kunci laptop belum dibuat. Jalankan kabar init dulu.".to_string());
    }
    store::save_subscription(home, &sub)?;
    println!("Kode tersimpan.");
    test(home)
}

fn test(home: &Path) -> Result<(), String> {
    let (Some(key), Some(sub)) = (store::load_key(home)?, store::load_subscription(home)?) else {
        return Err(NOT_PAIRED.to_string());
    };
    let now = now_ms();
    let outcome = send::send(&sub, &key, &Payload::test(now).to_json(), now / 1000);
    if outcome.is_ok() {
        println!("{}", outcome.message());
        Ok(())
    } else {
        Err(outcome.message())
    }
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

/// Never writes to stdout and never fails: Claude Code forwards async hook stdout to Claude.
fn hook(home: &Path) {
    let _ = std::panic::catch_unwind(|| {
        let input = std::io::read_to_string(std::io::stdin()).unwrap_or_default();
        let now = now_ms();
        let decision = hook::decide(&input, now);
        let Some(payload) = decision.payload else {
            store::append_log(home, &format!("{} skip", decision.summary));
            return;
        };
        // The chime plays while the phone message is on its way, so neither waits for the other.
        let chime = sound::is_on(home).then(|| {
            let wav = sound::for_kind(payload.kind);
            std::thread::spawn(move || sound::play(wav))
        });
        let word = match (store::load_key(home), store::load_subscription(home)) {
            (Ok(Some(key)), Ok(Some(sub))) => {
                send::send(&sub, &key, &payload.to_json(), now / 1000).log_word()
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
