//! The program a Windows shortcut (`.lnk`) opens, read from the file itself: the Start
//! menu lists installed apps as shortcuts. The layout is Microsoft's Shell Link format
//! ([MS-SHLLINK] sections 2.1 to 2.3).

/// ShellLinkHeader's size, which every shortcut starts with.
const HEADER: usize = 0x4c;
/// LinkFlags bits.
const HAS_TARGET_ID_LIST: u32 = 0x01;
const HAS_LINK_INFO: u32 = 0x02;
/// The StringData strings, in the order they follow LinkInfo, each present by its flag.
const HAS_NAME: u32 = 0x04;
const HAS_RELATIVE_PATH: u32 = 0x08;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const IS_UNICODE: u32 = 0x80;
/// LinkInfoFlags: the target is on a local volume, with a base path.
const LOCAL_BASE_PATH: u32 = 0x01;
/// A LinkInfo header this long or longer carries the Unicode offsets too.
const UNICODE_HEADER: u32 = 0x24;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// A nul-ended string of single bytes, read as Latin-1: past ASCII, another code page's letters
/// come out wrong.
fn narrow_at(bytes: &[u8], at: usize) -> Option<String> {
    let text = bytes.get(at..)?;
    let end = text.iter().position(|byte| *byte == 0)?;
    Some(text[..end].iter().map(|byte| char::from(*byte)).collect())
}

/// A nul-ended UTF-16 string.
fn wide_at(bytes: &[u8], at: usize) -> Option<String> {
    let units: Vec<u16> = bytes
        .get(at..)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// What a shortcut opens: a local program and the words it passes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub target: String,
    pub arguments: Option<String>,
}

/// A StringData string: a count of characters, then the characters, wide or narrow.
fn counted(bytes: &[u8], at: usize, wide: bool) -> Option<(String, usize)> {
    let count = usize::from(u16_at(bytes, at)?);
    let start = at + 2;
    if wide {
        let units: Vec<u16> = bytes
            .get(start..start + count * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        Some((String::from_utf16_lossy(&units), start + count * 2))
    } else {
        let text = bytes.get(start..start + count)?;
        Some((
            text.iter().map(|byte| char::from(*byte)).collect(),
            start + count,
        ))
    }
}

/// What a shortcut opens, when it points at a file on this computer.
pub fn read(bytes: &[u8]) -> Option<Link> {
    if u32_at(bytes, 0)? != HEADER as u32 {
        return None;
    }
    let flags = u32_at(bytes, 0x14)?;
    let mut at = HEADER;
    if flags & HAS_TARGET_ID_LIST != 0 {
        at += 2 + usize::from(u16_at(bytes, at)?);
    }
    if flags & HAS_LINK_INFO == 0 {
        return None;
    }
    let info = at;
    let header = u32_at(bytes, info + 4)?;
    let info_flags = u32_at(bytes, info + 8)?;
    if info_flags & LOCAL_BASE_PATH == 0 {
        return None;
    }
    let (base, suffix) = if header >= UNICODE_HEADER {
        (
            wide_at(bytes, info + u32_at(bytes, info + 0x1c)? as usize)?,
            wide_at(bytes, info + u32_at(bytes, info + 0x20)? as usize).unwrap_or_default(),
        )
    } else {
        (
            narrow_at(bytes, info + u32_at(bytes, info + 0x10)? as usize)?,
            narrow_at(bytes, info + u32_at(bytes, info + 0x18)? as usize).unwrap_or_default(),
        )
    };
    let wide = flags & IS_UNICODE != 0;
    let mut at = info + u32_at(bytes, info)? as usize;
    let mut arguments = None;
    for flag in [HAS_NAME, HAS_RELATIVE_PATH, HAS_WORKING_DIR, HAS_ARGUMENTS] {
        if flags & flag == 0 {
            continue;
        }
        let Some((text, next)) = counted(bytes, at, wide) else {
            break;
        };
        if flag == HAS_ARGUMENTS {
            arguments = Some(text);
        }
        at = next;
    }
    Some(Link {
        target: base + &suffix,
        arguments,
    })
}

/// The program a launcher stub starts: Squirrel installs point their shortcuts at
/// `Update.exe --processStart <App>.exe`.
pub fn process_start(link: &Link) -> Option<String> {
    let stub = link
        .target
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|file| file.eq_ignore_ascii_case("update.exe"));
    if !stub {
        return None;
    }
    let arguments = link.arguments.as_deref()?;
    let after = arguments.split("--processStart").nth(1)?.trim_start();
    let program = match after.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => after.split_whitespace().next()?,
    };
    (!program.is_empty()).then(|| program.to_owned())
}

/// A Squirrel version folder's version, `app-1.0.9` as `[1, 0, 9]`, to find the newest.
pub fn app_version(folder: &str) -> Option<Vec<u32>> {
    folder
        .strip_prefix("app-")?
        .split('.')
        .map(|part| part.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shortcut with an item list to skip and a LinkInfo naming `path`, then a name and,
    /// when given, arguments, in UTF-16.
    fn shortcut_with(path: &str, arguments: Option<&str>) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER];
        bytes[0..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
        let mut flags = HAS_TARGET_ID_LIST | HAS_LINK_INFO | HAS_NAME | IS_UNICODE;
        if arguments.is_some() {
            flags |= HAS_ARGUMENTS;
        }
        bytes[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        bytes.extend_from_slice(&3u16.to_le_bytes());
        bytes.extend_from_slice(&[1, 2, 3]);
        let header = 0x1c_u32;
        let base = header;
        let suffix = base + path.len() as u32 + 1;
        let mut info = Vec::new();
        for field in [0, header, LOCAL_BASE_PATH, 0, base, 0, suffix] {
            info.extend_from_slice(&field.to_le_bytes());
        }
        info.extend_from_slice(path.as_bytes());
        info.push(0);
        info.push(0);
        let size = info.len() as u32;
        info[0..4].copy_from_slice(&size.to_le_bytes());
        bytes.extend_from_slice(&info);
        for text in std::iter::once("A shortcut").chain(arguments) {
            let units: Vec<u16> = text.encode_utf16().collect();
            bytes.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for unit in units {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
        }
        bytes
    }

    fn shortcut(path: &str) -> Vec<u8> {
        shortcut_with(path, None)
    }

    #[test]
    fn a_launchers_shortcut_gives_the_words_it_passes_too() {
        let link = read(&shortcut_with(
            r"C:\Users\me\AppData\Local\Discord\Update.exe",
            Some("--processStart Discord.exe"),
        ))
        .expect("a shortcut");
        assert_eq!(link.target, r"C:\Users\me\AppData\Local\Discord\Update.exe");
        assert_eq!(
            link.arguments.as_deref(),
            Some("--processStart Discord.exe")
        );
    }

    #[test]
    fn a_shortcut_gives_the_program_it_opens() {
        let path = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        assert_eq!(
            read(&shortcut(path)).map(|link| link.target).as_deref(),
            Some(path)
        );
    }

    #[test]
    fn a_launcher_stub_names_the_program_it_starts() {
        let stub = |arguments: &str| Link {
            target: r"C:\Users\me\AppData\Local\Slack\Update.exe".into(),
            arguments: Some(arguments.into()),
        };
        assert_eq!(
            process_start(&stub("--processStart slack.exe")).as_deref(),
            Some("slack.exe")
        );
        assert_eq!(
            process_start(&stub(
                r#"--processStart "GitHub Desktop.exe" --process-start-args x"#
            ))
            .as_deref(),
            Some("GitHub Desktop.exe")
        );
        let plain = Link {
            target: r"C:\Program Files\App\app.exe".into(),
            arguments: Some("--processStart other.exe".into()),
        };
        assert_eq!(process_start(&plain), None, "not a stub");
        assert_eq!(app_version("app-1.0.10"), Some(vec![1, 0, 10]));
        assert!(app_version("app-1.0.10") > app_version("app-1.0.9"));
        assert_eq!(app_version("packages"), None);
    }

    #[test]
    fn anything_else_gives_nothing() {
        assert_eq!(read(b"not a shortcut"), None);
        let mut cut = shortcut(r"C:\app.exe");
        cut.truncate(HEADER + 4);
        assert_eq!(read(&cut), None, "cut short");
    }
}
