//! Updates: which of two versions is newer, the feed each channel publishes, the check that
//! reads it, and What's new from the release notes built in. The version scheme, the feed and
//! the notes' shape are shared with scripts/release-feed.sh and cliff.toml: change them together.

use std::{cmp::Ordering, collections::BTreeMap, fmt, sync::OnceLock};

use anyhow::Context as _;
use gpui::SharedString;
use serde::{Deserialize, Deserializer, Serialize};

/// This build's own version: `0.2.0`, or `0.2.0-dev.57` for a dev build.
const BUILT: &str = env!("CARGO_PKG_VERSION");

/// Where every release is listed, for a feed that names no notes of its own.
const RELEASES: &str = "https://github.com/BrielOtero/musubi/releases";
/// curl gives up after this many seconds, so a stalled network never leaves "Checking…" up.
const TIMEOUT_SECONDS: u32 = 15;
/// A feed is about a kilobyte; anything past this is not one.
const MOST_FEED_BYTES: u64 = 1_048_576;
/// What's new lists this many highlights at most, so it fits a short window.
pub const MOST_HIGHLIGHTS: usize = 4;

/// This build's release notes (build.rs, `MUSUBI_NOTES`), for What's new about the version
/// running; empty in a build made without them.
const NOTES: &str = include_str!(concat!(env!("OUT_DIR"), "/notes.md"));

/// Stand-ins for trying updates without a real one (README, Trying updates locally), read once
/// at start. Release builds read them too, so a packaged build can be tried.
struct Simulated {
    /// `MUSUBI_UPDATE_FEED`: a feed read instead of the channel's.
    feed: Option<String>,
    /// `MUSUBI_VERSION`: the version to pretend is running.
    version: Option<String>,
    /// `MUSUBI_UPDATED_FROM`: the version to pretend last opened.
    updated_from: Option<String>,
}

fn simulated() -> &'static Simulated {
    static SIMULATED: OnceLock<Simulated> = OnceLock::new();
    SIMULATED.get_or_init(|| {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let a_version = |name: &str| {
            read(name).filter(|version| {
                let readable = Version::parse(version).is_some();
                if !readable {
                    tracing::warn!(name, version, "not a version Musubi reads; ignored");
                }
                readable
            })
        };
        let simulated = Simulated {
            feed: read("MUSUBI_UPDATE_FEED").map(|feed| feed_location(&feed)),
            version: a_version("MUSUBI_VERSION"),
            updated_from: a_version("MUSUBI_UPDATED_FROM"),
        };
        if let Some(feed) = &simulated.feed {
            tracing::info!(
                feed,
                "simulated update: reading this feed instead of the channel's"
            );
        }
        if let Some(version) = &simulated.version {
            tracing::info!(version, "simulated update: pretending this version runs");
        }
        if let Some(version) = &simulated.updated_from {
            tracing::info!(
                version,
                "simulated update: pretending this version opened last"
            );
        }
        simulated
    })
}

/// Reads the stand-ins now, so a simulated run says so at the top of its log.
pub fn read_stand_ins() {
    simulated();
}

/// The version running, or the one `MUSUBI_VERSION` pretends.
pub fn running() -> &'static str {
    simulated().version.as_deref().unwrap_or(BUILT)
}

/// Whether the running version is pretended, and so must not be kept as the last to open.
pub fn version_pretended() -> bool {
    simulated().version.is_some()
}

/// The version `MUSUBI_UPDATED_FROM` pretends opened last.
pub fn pretended_last_version() -> Option<&'static str> {
    simulated().updated_from.as_deref()
}

/// Has the Musubi an update opens say the version it really is, after the one pretended here.
#[cfg(any(target_os = "macos", windows))]
pub fn stop_pretending(opened: &mut std::process::Command) {
    if let Some(version) = &simulated().version {
        opened
            .env_remove("MUSUBI_VERSION")
            .env("MUSUBI_UPDATED_FROM", version);
    }
}

/// A feed given as a path becomes a `file://` URL, which curl reads.
fn feed_location(feed: &str) -> String {
    if feed.contains("://") {
        return feed.to_owned();
    }
    let path = std::path::absolute(feed)
        .map_or_else(|_| feed.to_owned(), |path| path.display().to_string());
    let path = path.replace('\\', "/").replace(' ', "%20");
    // A Windows path starts with its drive, `C:/`, which a URL puts after a third slash.
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channel {
    /// The tagged releases.
    #[default]
    Stable,
    /// Builds of `dev`, started by hand between releases.
    Dev,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Stable, Channel::Dev];

    pub fn feed_url(self) -> &'static str {
        match self {
            Channel::Stable => {
                "https://github.com/BrielOtero/musubi/releases/latest/download/stable.json"
            }
            // `dev-build`, not `dev`: a tag named like the branch would clash with it.
            Channel::Dev => {
                "https://github.com/BrielOtero/musubi/releases/download/dev-build/dev.json"
            }
        }
    }
}

/// A version as Musubi numbers them. A dev build sorts before the release it leads to, and
/// dev builds by their number: `0.2.0-dev.7 < 0.2.0-dev.10 < 0.2.0 < 0.2.1-dev.1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    dev: Option<u64>,
}

impl Version {
    /// `None` for anything but `X.Y.Z` or `X.Y.Z-dev.N`, with or without a leading `v`: a
    /// version Musubi cannot order is never offered.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (core, dev) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(number(pre.strip_prefix("dev.")?)?)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let version = Self {
            major: number(parts.next()?)?,
            minor: number(parts.next()?)?,
            patch: number(parts.next()?)?,
            dev,
        };
        parts.next().is_none().then_some(version)
    }

    pub fn is_dev(self) -> bool {
        self.dev.is_some()
    }
}

/// Digits only: `str::parse` would also take a sign.
fn number(text: &str) -> Option<u64> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then(match (self.dev, other.dev) {
                (None, None) => Ordering::Equal,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(mine), Some(theirs)) => mine.cmp(&theirs),
            })
    }
}

/// A feed's version is read once, as it arrives; one Musubi cannot order makes the feed
/// unreadable, so it is never offered.
impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Version::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format!("{text:?} is not a version Musubi reads"))
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match self.dev {
            Some(build) => write!(f, "-dev.{build}"),
            None => Ok(()),
        }
    }
}

/// A channel's newest build, as its feed says. Fields Musubi does not know are skipped, so
/// the feed can grow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub version: Version,
    #[serde(default)]
    pub notes_url: String,
    #[serde(default)]
    pub highlights: Vec<String>,
    /// By platform key (`platform_key`).
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub url: String,
    /// In hexadecimal.
    #[serde(default)]
    pub sha256: String,
}

impl Release {
    /// The release's notes, or every release when the feed names none.
    pub fn notes(&self) -> &str {
        web_page(&self.notes_url).unwrap_or(RELEASES)
    }

    /// Where to get this release for the system Musubi runs on: its download, or its notes
    /// when none is built for this system.
    pub fn download_url(&self) -> &str {
        self.download_for(platform())
    }

    /// The build for the system Musubi runs on.
    pub fn asset(&self) -> Option<&Asset> {
        self.assets.get(platform()?)
    }

    fn download_for(&self, platform: Option<&str>) -> &str {
        platform
            .and_then(|key| self.assets.get(key))
            .and_then(|asset| web_page(&asset.url))
            .unwrap_or_else(|| self.notes())
    }
}

/// Only web pages are opened from the feed: any other kind of link would open whatever the
/// system ties it to.
fn web_page(url: &str) -> Option<&str> {
    url.starts_with("https://").then_some(url)
}

/// This build's key among a feed's assets; `None` where no build is published.
pub fn platform() -> Option<&'static str> {
    platform_key(std::env::consts::OS, std::env::consts::ARCH)
}

fn platform_key(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("macos", "aarch64") => "macos-arm64",
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => return None,
    })
}

/// The channel's release when it is newer than the one running, else `None`. Blocks until
/// curl answers or gives up: run it off the thread that draws.
pub fn check(channel: Channel) -> anyhow::Result<Option<Release>> {
    let feed = simulated()
        .feed
        .as_deref()
        .unwrap_or_else(|| channel.feed_url());
    check_feed(feed, running())
}

fn check_feed(url: &str, running: &str) -> anyhow::Result<Option<Release>> {
    let feed = fetch(url)?;
    let release = serde_json::from_str(&feed).context("the feed is not a release")?;
    newer(release, running)
}

fn newer(release: Release, running: &str) -> anyhow::Result<Option<Release>> {
    let running = Version::parse(running).context("this build's version")?;
    Ok((release.version > running).then_some(release))
}

fn fetch(url: &str) -> anyhow::Result<String> {
    let feed = crate::curl::get(url, TIMEOUT_SECONDS, MOST_FEED_BYTES)?;
    String::from_utf8(feed).context("the feed is not text")
}

/// The version Musubi was updated from, when `running` is newer than the version that last
/// opened. A fresh install keeps none, and a downgrade or a version it cannot read has
/// nothing to tell.
pub fn updated_from(last: &str, running: &str) -> Option<String> {
    let before = Version::parse(last)?;
    (Version::parse(running)? > before).then(|| last.to_owned())
}

/// One line of What's new: a change, and the line under it that says more, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub title: SharedString,
    pub detail: Option<SharedString>,
}

/// What's new in the version running, from the release notes built in.
pub fn running_highlights() -> Vec<Highlight> {
    highlights(NOTES, running())
}

/// A feed's highlights, which have titles only.
pub fn feed_highlights(release: &Release) -> Vec<Highlight> {
    release
        .highlights
        .iter()
        .take(MOST_HIGHLIGHTS)
        .map(|title| Highlight {
            title: plain(title).into(),
            detail: None,
        })
        .collect()
}

/// The New items of `version`'s section, each with its first sub-bullet as the detail. A dev
/// build without a section of its own reads Unreleased, where its changes wait.
pub fn highlights(notes: &str, version: &str) -> Vec<Highlight> {
    let dev = Version::parse(version).is_some_and(Version::is_dev);
    let Some(section) =
        section(notes, version).or_else(|| dev.then(|| section(notes, "Unreleased")).flatten())
    else {
        return Vec::new();
    };
    /// Where an indented line with no bullet of its own belongs: a long line wraps.
    #[derive(PartialEq)]
    enum Continues {
        Title,
        Detail,
        Nothing,
    }
    let mut found: Vec<Highlight> = Vec::new();
    let mut continues = Continues::Nothing;
    let mut in_new = false;
    for line in section {
        if let Some(group) = line.strip_prefix("### ") {
            in_new = group.trim() == "New";
            continues = Continues::Nothing;
            continue;
        }
        if !in_new || line.trim().is_empty() {
            continue;
        }
        let indented = line.starts_with([' ', '\t']);
        let bullet = line.trim_start().strip_prefix("- ");
        match (indented, bullet) {
            (false, Some(title)) => {
                found.push(Highlight {
                    title: plain(title).into(),
                    detail: None,
                });
                continues = Continues::Title;
            }
            (true, Some(sub)) => {
                continues = match found.last_mut() {
                    Some(last) if last.detail.is_none() => {
                        last.detail = Some(plain(sub).into());
                        Continues::Detail
                    }
                    _ => Continues::Nothing,
                };
            }
            (true, None) => {
                let more = plain(line);
                match (found.last_mut(), &continues) {
                    (Some(last), Continues::Title) => {
                        last.title = format!("{} {more}", last.title).into();
                    }
                    (Some(last), Continues::Detail) => {
                        if let Some(detail) = &mut last.detail {
                            *detail = format!("{detail} {more}").into();
                        }
                    }
                    _ => {}
                }
            }
            (false, None) => continues = Continues::Nothing,
        }
    }
    found.truncate(MOST_HIGHLIGHTS);
    found
}

/// The lines under `## <name>`, up to the next version's heading.
fn section<'a>(notes: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let mut lines = notes.lines();
    lines.find(|line| {
        line.strip_prefix("## ")
            .and_then(|heading| heading.trim().strip_prefix(name))
            .is_some_and(|after| after.is_empty() || after.starts_with(' '))
    })?;
    Some(lines.take_while(|line| !line.starts_with("## ")).collect())
}

/// Markdown as plain text: a link's words without its address, and no code or emphasis marks.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.trim();
    while let Some(open) = rest.find('[') {
        let link = rest[open + 1..]
            .split_once("](")
            .and_then(|(words, after)| {
                let (_, tail) = after.split_once(')')?;
                Some((words, tail))
            });
        match link {
            Some((words, tail)) => {
                out.push_str(&rest[..open]);
                out.push_str(words);
                rest = tail;
            }
            None => break,
        }
    }
    out.push_str(rest);
    out.replace(['`', '*'], "").replace("__", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("{text} parses"))
    }

    #[test]
    fn versions_sort_dev_builds_before_their_release_and_by_their_number() {
        let ordered = [
            "0.1.0",
            "0.2.0-dev.7",
            "0.2.0-dev.10",
            "0.2.0",
            "0.2.1-dev.1",
            "0.10.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("v0.2.0"), v("0.2.0"), "a tag's v");
        assert_eq!(v("0.2.0-dev.57").to_string(), "0.2.0-dev.57");
        assert!(v("0.2.0-dev.57").is_dev() && !v("0.2.0").is_dev());
    }

    #[test]
    fn a_version_musubi_cannot_order_does_not_parse() {
        for text in [
            "",
            "0.2",
            "0.2.0.1",
            "0.2.x",
            "0.2.0-rc.1",
            "0.2.0-dev",
            "0.2.0-dev.",
            "+1.2.3",
            "0.2.0-dev.+5",
            "0.2.0+build",
        ] {
            assert_eq!(Version::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_feed_reads_with_fields_it_does_not_know_and_without_optional_ones() {
        let feed = r#"{
            "version": "0.2.0",
            "channel": "stable",
            "published": "2030-01-02T10:00:00Z",
            "notes_url": "https://github.com/BrielOtero/musubi/releases/tag/v0.2.0",
            "highlights": ["A Home for every mouse", "Tell which buttons any mouse has"],
            "assets": {
                "macos-arm64": { "url": "https://example.org/Musubi-0.2.0-macos-arm64.dmg", "sha256": "ab" },
                "linux-x86_64": { "url": "https://example.org/musubi.tar.zst", "sha256": "cd", "size": 3 }
            },
            "something_new": { "nested": true }
        }"#;
        let release: Release = serde_json::from_str(feed).unwrap();
        assert_eq!(
            release.version,
            v("0.2.0"),
            "read once, as the feed arrives"
        );
        assert_eq!(release.highlights.len(), 2);
        assert_eq!(
            release.download_for(Some("macos-arm64")),
            "https://example.org/Musubi-0.2.0-macos-arm64.dmg"
        );
        let bare: Release = serde_json::from_str(r#"{"version": "0.2.1"}"#).unwrap();
        assert!(bare.highlights.is_empty() && bare.assets.is_empty());
        assert_eq!(
            bare.notes(),
            RELEASES,
            "every release when it names no notes"
        );
    }

    #[test]
    fn a_system_with_no_build_gets_the_notes_and_only_web_pages_open() {
        let release = Release {
            version: v("0.2.0"),
            notes_url: "https://example.org/notes".into(),
            highlights: Vec::new(),
            assets: [
                (
                    "windows-x64".to_owned(),
                    Asset {
                        url: "file:///etc/passwd".into(),
                        ..Asset::default()
                    },
                ),
                (
                    "linux-x86_64".to_owned(),
                    Asset {
                        url: "https://example.org/linux".into(),
                        ..Asset::default()
                    },
                ),
            ]
            .into(),
        };
        assert_eq!(
            release.download_for(Some("macos-arm64")),
            "https://example.org/notes"
        );
        assert_eq!(release.download_for(None), "https://example.org/notes");
        assert_eq!(
            release.download_for(Some("windows-x64")),
            "https://example.org/notes",
            "not a web page"
        );
        assert_eq!(
            release.download_for(Some("linux-x86_64")),
            "https://example.org/linux"
        );
        let odd = Release {
            notes_url: "javascript:alert(1)".into(),
            ..release
        };
        assert_eq!(odd.notes(), RELEASES);
    }

    #[test]
    fn each_published_build_has_its_platform_key() {
        assert_eq!(platform_key("macos", "aarch64"), Some("macos-arm64"));
        assert_eq!(platform_key("windows", "x86_64"), Some("windows-x64"));
        assert_eq!(platform_key("windows", "aarch64"), Some("windows-arm64"));
        assert_eq!(platform_key("linux", "x86_64"), Some("linux-x86_64"));
        assert_eq!(platform_key("linux", "aarch64"), Some("linux-aarch64"));
        assert_eq!(platform_key("macos", "x86_64"), None, "no Intel build");
        assert_eq!(platform_key("freebsd", "x86_64"), None);
    }

    #[test]
    fn only_a_newer_version_is_offered() {
        let release = |version: &str| Release {
            version: v(version),
            ..Release::default()
        };
        assert_eq!(
            newer(release("0.2.0"), "0.1.0").unwrap(),
            Some(release("0.2.0"))
        );
        assert_eq!(newer(release("0.2.0"), "0.2.0").unwrap(), None, "the same");
        assert_eq!(newer(release("0.1.0"), "0.2.0").unwrap(), None, "older");
        assert_eq!(
            newer(release("0.2.0"), "0.2.0-dev.57").unwrap(),
            Some(release("0.2.0")),
            "the release a dev build led to"
        );
        assert_eq!(
            newer(release("0.2.0-dev.58"), "0.2.0-dev.57").unwrap(),
            Some(release("0.2.0-dev.58"))
        );
        assert!(
            newer(release("0.2.0"), "soon").is_err(),
            "a running version it cannot read"
        );
    }

    #[test]
    fn a_feed_whose_version_musubi_cannot_order_does_not_read() {
        for feed in [r#"{"version": "soon"}"#, r#"{"version": 2}"#, "{}"] {
            assert!(serde_json::from_str::<Release>(feed).is_err(), "{feed}");
        }
    }

    /// Through the real curl, as the app reads a feed tried locally.
    #[test]
    fn a_feed_on_disk_is_read_through_curl() {
        if std::process::Command::new("curl")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("skipped: no curl on this machine");
            return;
        }
        let dir = std::env::temp_dir().join(format!("musubi feed {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stable.json");
        let url = feed_location(file.to_str().unwrap());
        let offer = |version: &str| {
            let feed = serde_json::json!({
                "version": version,
                "notes_url": "https://example.org/notes",
                "highlights": ["Something new"],
                "assets": { "plan9-mips": { "url": "https://example.org/build", "sha256": "00" } },
                "published": "2030-01-02T10:00:00Z",
            });
            std::fs::write(&file, feed.to_string()).unwrap();
            check_feed(&url, "0.2.0")
        };
        let newer = offer("0.3.0").unwrap().expect("a newer version is offered");
        assert_eq!(newer.highlights, ["Something new"]);
        assert_eq!(
            newer.download_url(),
            "https://example.org/notes",
            "no build for this system: its notes"
        );
        assert_eq!(offer("0.2.0").unwrap(), None, "the same");
        assert_eq!(offer("0.1.0").unwrap(), None, "older");
        std::fs::write(&file, "{ not a feed").unwrap();
        assert!(check_feed(&url, "0.2.0").is_err(), "unreadable");
        let missing = feed_location(dir.join("missing.json").to_str().unwrap());
        assert!(check_feed(&missing, "0.2.0").is_err(), "missing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_feed_given_as_a_path_becomes_a_file_url() {
        assert_eq!(
            feed_location("http://localhost:8000/dev.json"),
            "http://localhost:8000/dev.json"
        );
        let rooted = feed_location("/tmp/my feed.json");
        if cfg!(windows) {
            // Windows puts a path without a drive on the current one.
            assert!(rooted.starts_with("file:///"), "{rooted}");
            assert!(rooted.ends_with(":/tmp/my%20feed.json"), "{rooted}");
            assert_eq!(
                feed_location(r"C:\feeds\dev.json"),
                "file:///C:/feeds/dev.json"
            );
        } else {
            assert_eq!(rooted, "file:///tmp/my%20feed.json");
        }
    }

    #[test]
    fn each_channel_reads_its_own_feed() {
        assert!(
            Channel::Stable
                .feed_url()
                .ends_with("/releases/latest/download/stable.json")
        );
        assert!(
            Channel::Dev
                .feed_url()
                .ends_with("/releases/download/dev-build/dev.json")
        );
        assert_eq!(serde_json::to_string(&Channel::Dev).unwrap(), "\"dev\"");
    }

    #[test]
    fn the_first_launch_after_an_update_names_the_version_it_came_from() {
        assert_eq!(updated_from("", "0.2.0"), None, "a fresh install");
        assert_eq!(updated_from("0.2.0", "0.2.0"), None, "the same version");
        assert_eq!(updated_from("0.1.0", "0.2.0"), Some("0.1.0".into()));
        assert_eq!(
            updated_from("0.2.0-dev.7", "0.2.0-dev.10"),
            Some("0.2.0-dev.7".into())
        );
        assert_eq!(updated_from("0.3.0", "0.2.0"), None, "an older version");
        assert_eq!(updated_from("garbage", "0.2.0"), None);
    }

    const CHANGES: &str = "# Changelog

## Unreleased

### New

- Something on its way

## 0.2.0 (2030-01-02)

A short paragraph written before tagging.

### New

- A Home for every mouse, a quieter Buttons page and an onigiri that moves
  - Home opens first: every mouse, with threads tying its set buttons to
    what they do.
  - Every change can be undone.
- Tell which buttons any mouse has on Windows and Linux
- Use `Cmd+Z` to undo, see [the guide](https://example.org/guide)
- A long line that the file
  wraps onto a second
- A fifth, past what fits

### Fixed

- No doubled window controls

## 0.1.0 (2030-01-01)

### New

- Add the menu-bar app and its window
";

    #[test]
    fn what_s_new_reads_a_version_s_new_items_with_their_first_detail() {
        let found = highlights(CHANGES, "0.2.0");
        assert_eq!(found.len(), MOST_HIGHLIGHTS, "at most four");
        assert_eq!(
            found[0],
            Highlight {
                title: "A Home for every mouse, a quieter Buttons page and an onigiri that moves".into(),
                detail: Some(
                    "Home opens first: every mouse, with threads tying its set buttons to what they do."
                        .into()
                ),
            }
        );
        assert_eq!(found[1].detail, None);
        assert_eq!(
            found[2].title, "Use Cmd+Z to undo, see the guide",
            "plain text"
        );
        assert_eq!(
            found[3].title,
            "A long line that the file wraps onto a second"
        );
        assert!(
            found
                .iter()
                .all(|item| item.title != "No doubled window controls"),
            "New only"
        );
    }

    #[test]
    fn what_s_new_finds_only_the_exact_version() {
        assert_eq!(
            highlights(CHANGES, "0.1.0")[0].title,
            "Add the menu-bar app and its window"
        );
        assert!(highlights(CHANGES, "0.1").is_empty(), "0.1 is not 0.1.0");
        assert!(highlights(CHANGES, "0.3.0").is_empty());
        assert_eq!(
            highlights(CHANGES, "0.3.0-dev.4")[0].title,
            "Something on its way",
            "a dev build reads Unreleased"
        );
        assert!(highlights("", "0.2.0").is_empty());
    }

    #[test]
    fn the_feed_s_highlights_are_titles() {
        let release = Release {
            highlights: (1..=6).map(|n| format!("Change `{n}`")).collect(),
            ..Release::default()
        };
        let found = feed_highlights(&release);
        assert_eq!(found.len(), MOST_HIGHLIGHTS);
        assert_eq!(
            found[0],
            Highlight {
                title: "Change 1".into(),
                detail: None
            }
        );
    }
}
