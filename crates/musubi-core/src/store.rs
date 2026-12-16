//! Where Musubi keeps its assignments on each system.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use crate::config::Config;
use anyhow::Context as _;

pub fn default_path() -> anyhow::Result<PathBuf> {
    Ok(config_dir()?.join("Musubi").join("config.json"))
}

/// Where a mouse's own memory is backed up before Musubi first changes it.
pub fn backup_dir() -> anyhow::Result<PathBuf> {
    Ok(config_dir()?.join("Musubi").join("backups"))
}

/// The assignments and where they came from: "file", or "empty" on the first run.
pub fn load(path: &Path) -> anyhow::Result<(Config, &'static str)> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let config = Config {
                version: 1,
                ..Config::default()
            };
            return Ok((config, "empty"));
        }
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", path.display()));
        }
    };
    let config =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok((config, "file"))
}

/// Writes through a temporary file, so a crash mid-write never leaves half a config.
pub fn save(path: &Path, config: &Config) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_string_pretty(config)? + "\n")
        .with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("replacing {}", path.display()))
}

/// Moves a settings file that could not be read out of the way of the next save, beside it
/// under a name nothing has yet, and returns that name; `None` when it is gone already.
pub fn set_aside(path: &Path) -> anyhow::Result<Option<String>> {
    let kept = (1..)
        .map(|number| match number {
            1 => path.with_extension("broken.json"),
            _ => path.with_extension(format!("broken-{number}.json")),
        })
        .find(|kept| !kept.exists())
        .context("no name left to keep it under")?;
    match fs::rename(path, &kept) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("keeping {}", path.display())),
    }
    let name = kept.file_name().unwrap_or_default();
    Ok(Some(name.to_string_lossy().into_owned()))
}

fn config_dir() -> anyhow::Result<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let dir = if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA")
    } else {
        xdg_config(var("XDG_CONFIG_HOME"), var("HOME"))
    };
    dir.context("no home folder to keep the settings in")
}

/// The XDG specification has an empty or relative `XDG_CONFIG_HOME` ignored: it would put the
/// settings wherever Musubi was started from.
fn xdg_config(config: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    config
        .filter(|dir| dir.is_absolute())
        .or_else(|| Some(home?.join(".config")))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::{Action, Binding};

    /// A fresh folder under the system's temporary one, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "musubi-store-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            Self(std::env::temp_dir().join(name))
        }

        fn config(&self) -> PathBuf {
            self.0.join("Musubi").join("config.json")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample() -> Config {
        let mut config = Config {
            version: 1,
            ..Config::default()
        };
        config.set_binding(
            "ASUS:ProArt Mouse MD301",
            32,
            Some(&Binding::Hold(Action::Media(0xcd))),
        );
        config.scrolling.feel.gain = 4.0;
        config.scrolling.feel.smooth_vertical = true;
        config
    }

    #[test]
    fn a_saved_config_loads_back_the_same() {
        let scratch = Scratch::new();
        save(&scratch.config(), &sample()).unwrap();
        let (loaded, origin) = load(&scratch.config()).unwrap();
        assert_eq!((loaded, origin), (sample(), "file"));
    }

    #[test]
    fn saving_creates_the_folder_and_leaves_no_temporary_file() {
        let scratch = Scratch::new();
        save(&scratch.config(), &sample()).unwrap();
        save(&scratch.config(), &sample()).unwrap();
        let names: Vec<_> = fs::read_dir(scratch.config().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["config.json"]);
    }

    #[test]
    fn untouched_scrolling_is_left_out_of_the_file() {
        let scratch = Scratch::new();
        save(&scratch.config(), &Config::default()).unwrap();
        let text = fs::read_to_string(scratch.config()).unwrap();
        assert!(!text.contains("scrolling"), "{text}");
    }

    #[test]
    fn a_file_from_before_scrolling_settings_still_loads() {
        let scratch = Scratch::new();
        fs::create_dir_all(scratch.config().parent().unwrap()).unwrap();
        fs::write(
            scratch.config(),
            r#"{"version": 1, "devices": {"ASUS:ProArt Mouse MD301": {"32": {"consumer": 205}}}}"#,
        )
        .unwrap();
        let (loaded, _) = load(&scratch.config()).unwrap();
        assert_eq!(loaded.scrolling, crate::Scrolling::default());
        assert_eq!(loaded.bindings("ASUS:ProArt Mouse MD301").len(), 1);
    }

    #[test]
    fn a_broken_file_is_an_error_and_is_left_alone() {
        let scratch = Scratch::new();
        fs::create_dir_all(scratch.config().parent().unwrap()).unwrap();
        fs::write(scratch.config(), "{ not json").unwrap();
        assert!(load(&scratch.config()).is_err());
        assert_eq!(
            fs::read_to_string(scratch.config()).unwrap(),
            "{ not json",
            "never replaced"
        );
    }

    #[test]
    fn a_broken_file_set_aside_survives_the_next_save_and_a_second_break() {
        let scratch = Scratch::new();
        fs::create_dir_all(scratch.config().parent().unwrap()).unwrap();
        for (broken, name) in [
            ("{ first", "config.broken.json"),
            ("{ second", "config.broken-2.json"),
        ] {
            fs::write(scratch.config(), broken).unwrap();
            assert_eq!(set_aside(&scratch.config()).unwrap().as_deref(), Some(name));
            save(&scratch.config(), &sample()).unwrap();
            let kept = scratch.config().with_file_name(name);
            assert_eq!(fs::read_to_string(kept).unwrap(), broken);
        }
        assert_eq!(load(&scratch.config()).unwrap().0, sample());
    }

    #[test]
    fn a_broken_file_already_gone_needs_no_setting_aside() {
        let scratch = Scratch::new();
        assert_eq!(set_aside(&scratch.config()).unwrap(), None);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_taken_for_a_first_run() {
        let scratch = Scratch::new();
        // A folder in its place: there, and no settings to read.
        fs::create_dir_all(scratch.config()).unwrap();
        assert!(load(&scratch.config()).is_err());
    }

    #[test]
    fn only_an_absolute_config_home_is_used() {
        let home = std::env::temp_dir();
        let own = home.join("own");
        let fallback = Some(home.join(".config"));
        let used = |config: Option<PathBuf>| xdg_config(config, Some(home.clone()));
        assert_eq!(used(Some(own.clone())), Some(own));
        for ignored in [Some("".into()), Some("here".into()), None] {
            assert_eq!(used(ignored), fallback);
        }
    }

    #[test]
    fn the_first_run_starts_empty_and_writes_nothing() {
        let scratch = Scratch::new();
        let (config, origin) = load(&scratch.config()).unwrap();
        assert_eq!(origin, "empty");
        assert_eq!(config.version, 1);
        assert!(config.devices.is_empty());
        assert!(!scratch.config().exists());
    }
}
