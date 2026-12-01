//! The laptop chime: a short sound played straight through Windows, so it is heard over a game
//! even when Windows hides notification popups (Focus Assist).

use crate::hook::Kind;
use std::path::Path;

const DONE: &[u8] = include_bytes!("../assets/done.wav");
const ATTENTION: &[u8] = include_bytes!("../assets/attention.wav");
const OFF_FLAG: &str = "sound-off";

/// "Claude selesai" (and the test) get the rising chime, everything that needs the user the other.
pub fn for_kind(kind: Kind) -> &'static [u8] {
    match kind {
        Kind::Done | Kind::Test => DONE,
        Kind::Wait | Kind::Error => ATTENTION,
    }
}

pub fn both() -> [&'static [u8]; 2] {
    [DONE, ATTENTION]
}

pub fn is_on(home: &Path) -> bool {
    !home.join(OFF_FLAG).exists()
}

pub fn set_on(home: &Path, on: bool) -> Result<(), String> {
    let flag = home.join(OFF_FLAG);
    let result = if on {
        match std::fs::remove_file(&flag) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    } else {
        std::fs::create_dir_all(home).and_then(|()| std::fs::write(&flag, b""))
    };
    result.map_err(|e| format!("Gagal mengubah pengaturan bunyi di {}: {e}", home.display()))
}

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u16, module: *mut std::ffi::c_void, flags: u32) -> i32;
}

/// Plays the WAV and returns when it has finished. `KABAR_NO_AUDIO` turns playback off (tests).
pub fn play(wav: &'static [u8]) {
    if std::env::var_os("KABAR_NO_AUDIO").is_some() {
        return;
    }
    #[cfg(windows)]
    {
        const SND_SYNC_MEMORY_NODEFAULT: u32 = 0x0004 | 0x0002;
        // SAFETY: with SND_MEMORY the first argument points at a complete in-memory WAV, which
        // lives for the whole program, and SND_SYNC returns only after playback ends.
        unsafe {
            PlaySoundW(
                wav.as_ptr().cast(),
                std::ptr::null_mut(),
                SND_SYNC_MEMORY_NODEFAULT,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = wav;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kabar-sound-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn done_and_test_use_the_done_chime_others_the_attention_chime() {
        assert_eq!(for_kind(Kind::Done), DONE);
        assert_eq!(for_kind(Kind::Test), DONE);
        assert_eq!(for_kind(Kind::Wait), ATTENTION);
        assert_eq!(for_kind(Kind::Error), ATTENTION);
        assert_ne!(DONE, ATTENTION);
    }

    #[test]
    fn chimes_are_short_pcm_wav_files() {
        for wav in [DONE, ATTENTION] {
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(&wav[12..16], b"fmt ");
            assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1, "PCM");
            assert!(wav.len() < 64 * 1024, "{} bytes", wav.len());
        }
    }

    #[test]
    fn sound_is_on_by_default_and_toggles_with_a_flag_file() {
        let home = temp_home("toggle");
        assert!(is_on(&home));
        set_on(&home, false).unwrap();
        assert!(!is_on(&home));
        assert!(home.join("sound-off").exists());
        set_on(&home, false).unwrap();
        set_on(&home, true).unwrap();
        assert!(is_on(&home));
        set_on(&home, true).unwrap();
        assert!(is_on(&home));
        let _ = std::fs::remove_dir_all(&home);
    }
}
