//! What Musubi may download, from where, and the sha256 each file must have:
//! `assets/renders.txt`, which `scripts/sync-assets.sh` reads as well.

const MANIFEST: &str = include_str!("../../assets/renders.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub folder: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

/// Every file of a device's folder.
pub fn of(folder: &str) -> impl Iterator<Item = Entry> {
    parse(MANIFEST).filter(move |entry| entry.folder == folder)
}

/// One file a line, `folder file url sha256`; blank lines and `#` comments skipped, and a
/// line of any other shape too.
fn parse(text: &'static str) -> impl Iterator<Item = Entry> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let entry = Entry {
                folder: fields.next()?,
                file: fields.next()?,
                url: fields.next()?,
                sha256: fields.next()?,
            };
            fields.next().is_none().then_some(entry)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_a_file_and_comments_are_skipped() {
        let entries: Vec<Entry> = parse(
            "# folder file url sha256\n\nmx_master_3s side_core.png https://example.org/a.png ab12\nbroken line\n",
        )
        .collect();
        assert_eq!(
            entries,
            [Entry {
                folder: "mx_master_3s",
                file: "side_core.png",
                url: "https://example.org/a.png",
                sha256: "ab12",
            }]
        );
    }

    #[test]
    fn every_pin_is_a_sha256_of_a_file_fetched_over_https() {
        let entries: Vec<Entry> = parse(MANIFEST).collect();
        assert!(entries.len() >= 3, "the ProArt's views at least");
        for entry in entries {
            assert!(entry.url.starts_with("https://"), "{entry:?}");
            assert!(
                entry.sha256.len() == 64
                    && entry
                        .sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "{entry:?}"
            );
            assert!(
                !entry.file.contains(['/', '\\']) && !entry.folder.contains(['/', '\\', '.']),
                "{entry:?} stays in its folder"
            );
        }
    }

    #[test]
    fn a_device_s_files_are_found_by_its_folder() {
        let proart: Vec<&str> = of("asus_proart_md301").map(|entry| entry.file).collect();
        assert_eq!(proart, ["top.png", "angled.png", "side.png"]);
        assert_eq!(of("no_such_mouse").count(), 0);
    }
}
