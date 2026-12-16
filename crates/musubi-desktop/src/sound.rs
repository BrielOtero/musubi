//! The opening's sound, made here rather than shipped: plucked strings on a Japanese scale, a
//! low drum and rice being poured. Each system's own player plays it, so Musubi needs no audio
//! library; where there is none, the opening is silent.

use std::f32::consts::TAU;

use crate::rice::Dice;

const RATE: u32 = 32_000;
/// Seconds: it dies away as the opening turns into Musubi's window.
const LASTS: f32 = 10.6;
/// Two octaves and a half of the in scale on D, in Hz.
const NOTES: [f32; 14] = [
    146.8, 155.6, 196.0, 220.0, 261.6, 293.7, 311.1, 392.0, 440.0, 523.3, 587.3, 622.3, 784.0,
    880.0,
];

/// Each string plucked: when, in seconds, which note, how hard. Beside `opening`'s moments.
const PLUCKS: [(f32, usize, f32); 22] = [
    (1.15, 5, 0.9),
    (2.0, 7, 0.4),
    (2.6, 8, 0.4),
    (3.1, 10, 0.4),
    (4.5, 3, 0.26),
    (4.63, 4, 0.26),
    (4.76, 5, 0.26),
    (4.89, 6, 0.26),
    (5.02, 7, 0.26),
    (5.15, 8, 0.26),
    (5.28, 9, 0.26),
    (5.41, 10, 0.26),
    (5.54, 11, 0.26),
    (6.2, 5, 0.6),
    (6.7, 8, 0.4),
    (6.86, 9, 0.4),
    (7.02, 10, 0.5),
    (7.4, 12, 0.6),
    (7.56, 13, 0.4),
    (8.55, 3, 0.7),
    (9.7, 7, 0.35),
    (9.84, 10, 0.35),
];
/// Held notes under them: when, for how long, which.
const PADS: [(f32, f32, &[usize]); 3] = [
    (1.4, 5.5, &[0, 3]),
    (4.5, 4.0, &[2, 4, 7]),
    (6.2, 3.6, &[0, 4, 7]),
];
/// How loud the pouring rice is at each moment, straight between them.
const POUR: [(f32, f32); 7] = [
    (1.3, 0.0),
    (2.0, 1.0),
    (3.6, 1.0),
    (3.8, 0.0),
    (8.5, 0.0),
    (8.9, 0.9),
    (9.9, 0.0),
];

fn between(points: &[(f32, f32)], t: f32) -> f32 {
    points
        .windows(2)
        .find(|pair| (pair[0].0..pair[1].0).contains(&t))
        .map_or(0.0, |pair| {
            let share = (t - pair[0].0) / (pair[1].0 - pair[0].0);
            pair[0].1 + (pair[1].1 - pair[0].1) * share
        })
}

/// The dry sound, then the room around it: four echoes a side whose lengths share no beat.
fn samples() -> Vec<[f32; 2]> {
    let count = (LASTS * RATE as f32) as usize;
    let rate = RATE as f32;
    let mut dry = vec![0.0_f32; count];
    let mut add = |from: f32, lasts: f32, voice: &dyn Fn(f32) -> f32| {
        let start = (from * rate) as usize;
        let end = (start + (lasts * rate) as usize).min(count);
        for (i, sample) in dry.iter_mut().enumerate().take(end).skip(start) {
            *sample += voice((i - start) as f32 / rate);
        }
    };
    for (at, note, strength) in PLUCKS {
        let f = NOTES[note];
        add(at, 2.2, &|t| {
            // A string starts a touch sharp and settles.
            let f = f * (1.0 + 0.012 * (-t * 60.0).exp());
            let part = |times: f32, loud: f32, fades: f32| {
                (TAU * f * times * t).sin() * loud * (-t * fades).exp()
            };
            let rise = (t * 250.0).min(1.0);
            strength
                * 0.3
                * rise
                * (part(1.0, 1.0, 2.6) + part(2.0, 0.4, 5.0) + part(3.01, 0.18, 10.0))
        });
    }
    for (at, lasts, notes) in PADS {
        for note in notes {
            let f = NOTES[*note] / 2.0;
            add(at, lasts, &|t| {
                let swell = (t / lasts * std::f32::consts::PI).sin();
                let partials = (1u8..=5)
                    .map(f32::from)
                    .map(|n| ((TAU * f * n * t).sin() + (TAU * f * 1.004 * n * t).sin()) / (n * n));
                0.035 * swell * partials.sum::<f32>()
            });
        }
    }
    add(1.15, 1.2, &|t| {
        // Its pitch falls from 120 to 36 Hz in half a second.
        let turns = 36.0 * t + 84.0 / 6.0 * (1.0 - (-6.0 * t).exp());
        0.42 * (TAU * turns).sin() * (-3.6 * t).exp()
    });
    let mut dice = Dice::new(41);
    let mut last = 0.0;
    for (i, sample) in dry.iter_mut().enumerate() {
        let loud = between(&POUR, i as f32 / rate);
        if loud == 0.0 {
            continue;
        }
        let grain = if dice.roll() < 0.03 {
            dice.roll() * 2.0 - 1.0
        } else {
            (dice.roll() - 0.5) * 0.05
        };
        *sample += (grain - last) * loud * 0.09;
        last = grain;
    }
    let side = |lengths: [usize; 4]| {
        let mut wet = vec![0.0_f32; count];
        for length in lengths {
            let mut echo = vec![0.0_f32; length];
            for i in 0..count {
                let heard = echo[i % length];
                wet[i] += heard * 0.16;
                echo[i % length] = dry[i] + heard * 0.8;
            }
        }
        wet
    };
    let (left, right) = (
        side([1187, 1423, 1627, 1861]),
        side([1249, 1487, 1693, 1933]),
    );
    (0..count)
        .map(|i| {
            let ends = ((LASTS - i as f32 / rate) / 0.7).min(1.0);
            [left[i], right[i]].map(|wet| (dry[i] * 0.8 + wet).tanh() * ends * 0.8)
        })
        .collect()
}

/// The opening's sound as a WAV file.
fn opening() -> Vec<u8> {
    let data: Vec<u8> = samples()
        .iter()
        .flatten()
        .flat_map(|sample| ((sample * f32::from(i16::MAX)) as i16).to_le_bytes())
        .collect();
    let length = data.len() as u32;
    let mut file = Vec::with_capacity(data.len() + 44);
    file.extend(b"RIFF");
    file.extend((length + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    // Plain samples, two sides, 16 bits each.
    file.extend(1u16.to_le_bytes());
    file.extend(2u16.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 4).to_le_bytes());
    file.extend(4u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    file.extend(data);
    file
}

/// Made in some hundredths of a second: ask off the thread that draws.
pub fn make() -> Sound {
    Sound { file: opening() }
}

pub struct Sound {
    file: Vec<u8>,
}

/// A sound under way; it stops when dropped.
pub struct Playing {
    #[cfg(target_os = "macos")]
    sound: objc2::rc::Retained<objc2_app_kit::NSSound>,
    /// The system plays from these bytes, so they stay where they are until it stops.
    #[cfg(windows)]
    _file: Vec<u8>,
    #[cfg(target_os = "linux")]
    player: std::process::Child,
    #[cfg(target_os = "linux")]
    file: std::path::PathBuf,
}

#[cfg(target_os = "macos")]
impl Sound {
    pub fn play(self) -> Option<Playing> {
        use objc2::AnyThread as _;
        let data = objc2_foundation::NSData::with_bytes(&self.file);
        let sound = objc2_app_kit::NSSound::initWithData(objc2_app_kit::NSSound::alloc(), &data)?;
        sound.play().then_some(Playing { sound })
    }
}

#[cfg(target_os = "macos")]
impl Drop for Playing {
    fn drop(&mut self) {
        self.sound.stop();
    }
}

#[cfg(windows)]
impl Sound {
    pub fn play(self) -> Option<Playing> {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        // SAFETY: with SND_MEMORY the pointer is to a whole WAV file, which `Playing` keeps in
        // place until it has stopped the sound.
        let playing = unsafe {
            PlaySoundW(
                self.file.as_ptr().cast(),
                std::ptr::null_mut(),
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            )
        };
        (playing != 0).then_some(Playing { _file: self.file })
    }
}

#[cfg(windows)]
impl Drop for Playing {
    fn drop(&mut self) {
        // SAFETY: no sound and no flags: it stops what this program plays, and waits for it.
        unsafe {
            windows_sys::Win32::Media::Audio::PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
        }
    }
}

/// PipeWire's player, PulseAudio's, then ALSA's: a desktop has at least one.
#[cfg(target_os = "linux")]
const PLAYERS: [&str; 3] = ["pw-play", "paplay", "aplay"];

#[cfg(target_os = "linux")]
impl Sound {
    pub fn play(self) -> Option<Playing> {
        let file = std::env::temp_dir().join(format!("musubi-{}.wav", std::process::id()));
        std::fs::write(&file, &self.file).ok()?;
        let player = PLAYERS.iter().find_map(|player| {
            std::process::Command::new(player)
                .arg(&file)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()
        });
        let Some(player) = player else {
            let _ = std::fs::remove_file(&file);
            return None;
        };
        Some(Playing { player, file })
    }
}

#[cfg(target_os = "linux")]
impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.player.kill();
        let _ = self.player.wait();
        let _ = std::fs::remove_file(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_opening_sounds_never_clips_and_dies_away() {
        let samples = samples();
        let loudest = |from: f32, to: f32| {
            samples[(from * RATE as f32) as usize..(to * RATE as f32) as usize]
                .iter()
                .flatten()
                .fold(0.0_f32, |most, sample| most.max(sample.abs()))
        };
        assert!(loudest(0.0, 1.1) < 1e-3, "silent until the grain lands");
        assert!(loudest(1.15, 2.0) > 0.1, "then it rings");
        assert!(loudest(0.0, LASTS) < 0.8);
        assert!(
            loudest(LASTS - 0.05, LASTS - 0.001) < 0.05,
            "gone by the end"
        );
    }

    #[test]
    fn the_file_says_how_long_it_is() {
        let file = opening();
        let data = u32::from_le_bytes(file[40..44].try_into().unwrap());
        assert_eq!(file.len(), data as usize + 44);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(data / (RATE * 4), LASTS as u32);
    }
}
