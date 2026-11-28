//! Small, quiet feedback sounds, made in code (no sound files shipped):
//! a soft click for copy/save, a tick for a picked colour, and two short
//! tones for recording start/stop. Off with `look.sounds = false`.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Copy,
    Pick,
    RecStart,
    RecStop,
}

const RATE: u32 = 44_100;

/// (frequency Hz, length ms) notes, played back to back.
fn notes(s: Sound) -> &'static [(f32, u32)] {
    match s {
        // Two close, soft notes: reads as "done" without being a beep.
        Sound::Copy => &[(1046.5, 45), (1318.5, 70)],
        Sound::Pick => &[(1567.98, 35)],
        Sound::RecStart => &[(659.25, 70), (987.77, 90)],
        Sound::RecStop => &[(987.77, 70), (659.25, 110)],
    }
}

/// 16-bit mono WAV with soft attack and release so nothing clicks.
pub fn wav(s: Sound, volume: f32) -> Vec<u8> {
    let vol = volume.clamp(0.0, 1.0) * 0.5; // never full scale
    let mut samples: Vec<i16> = Vec::new();
    for &(freq, ms) in notes(s) {
        let n = (RATE * ms / 1000) as usize;
        let attack = (RATE as f32 * 0.006) as usize;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            // Fast fade in, exponential fade out: a plucked, rounded tone.
            let env = if i < attack {
                i as f32 / attack as f32
            } else {
                (-(((i - attack) as f32) / (n as f32 * 0.35))).exp()
            };
            // A touch of the octave makes it less "beepy".
            let v = (std::f32::consts::TAU * freq * t).sin() * 0.85
                + (std::f32::consts::TAU * freq * 2.0 * t).sin() * 0.15;
            samples.push((v * env * vol * i16::MAX as f32) as i16);
        }
    }
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Plays without waiting. Does nothing when sounds are off.
pub fn play(cfg: &crate::config::Config, s: Sound) {
    if !cfg.look.sounds || cfg.look.volume <= 0.0 {
        return;
    }
    platform_play(s, cfg.look.volume);
}

#[cfg(windows)]
fn platform_play(s: Sound, volume: f32) {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    // PlaySound reads the buffer while it plays asynchronously, so it has to
    // outlive the call. One cached buffer per sound (rebuilt if the volume changes).
    type Cached = Vec<(Sound, u32, &'static [u8])>;
    static CACHE: OnceLock<std::sync::Mutex<Cached>> = OnceLock::new();
    let key = (volume * 1000.0) as u32;
    let cache = CACHE.get_or_init(Default::default);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    let buf: &'static [u8] = match c.iter().find(|(x, v, _)| *x == s && *v == key) {
        Some((_, _, b)) => b,
        None => {
            let b: &'static [u8] = Box::leak(wav(s, volume).into_boxed_slice());
            c.push((s, key, b));
            b
        }
    };
    unsafe {
        PlaySoundW(
            buf.as_ptr() as _,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(not(windows))]
fn platform_play(s: Sound, volume: f32) {
    // pw-play (PipeWire), paplay (PulseAudio) or aplay (ALSA), whichever exists.
    let path =
        crate::config::data_dir().join(format!("sound-{s:?}-{}.wav", (volume * 100.0) as u32));
    if !path.exists() {
        let _ = std::fs::create_dir_all(crate::config::data_dir());
        if std::fs::write(&path, wav(s, volume)).is_err() {
            return;
        }
    }
    static PLAYER: OnceLock<Option<&'static str>> = OnceLock::new();
    let player = PLAYER.get_or_init(|| {
        ["pw-play", "paplay", "aplay"].into_iter().find(|p| {
            std::process::Command::new("sh")
                .args(["-c", &format!("command -v {p}")])
                .output()
                .is_ok_and(|o| o.status.success())
        })
    });
    if let Some(p) = player {
        let mut cmd = std::process::Command::new(p);
        if *p == "aplay" {
            cmd.arg("-q");
        }
        let _ = cmd
            .arg(&path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_is_valid_and_quiet() {
        let w = wav(Sound::Copy, 0.3);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        let peak = w[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap();
        assert!(peak < (i16::MAX as u16) / 5, "too loud: {peak}");
        assert!(wav(Sound::Pick, 0.0)[44..].iter().all(|b| *b == 0));
    }
}
