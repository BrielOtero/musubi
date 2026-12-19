//! The opening's music, made here rather than shipped (`music`). Each system's own player
//! plays it, so Musubi needs no audio library; where there is none, the opening is silent.

mod music;
mod synth;

/// The opening's sound as a WAV file.
fn opening() -> Vec<u8> {
    let data: Vec<u8> = music::samples()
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
    file.extend(synth::RATE.to_le_bytes());
    file.extend((synth::RATE * 4).to_le_bytes());
    file.extend(4u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    file.extend(data);
    file
}

/// Slow enough to stall a frame: ask off the thread that draws.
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
        // The user's own runtime folder where there is one; in a shared temporary folder a
        // name known ahead could be a link planted to have Musubi write elsewhere, so the file
        // is always made new, never followed.
        let folder = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let file = folder.join(format!("musubi-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
            .ok()?;
        std::io::Write::write_all(&mut written, &self.file).ok()?;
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
