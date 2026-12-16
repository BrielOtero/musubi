//! The report a person sends of a mouse button Musubi misses: this computer, the mice, and
//! what arrived while they pressed it. Plain English, for whoever fixes it; shown whole
//! before it goes anywhere, and sent only by the person.

use std::{fmt::Write as _, process::Command, time::Duration};

/// Enough presses to see the pattern, and few enough to read when a mouse never stops sending.
pub const MOST_LINES: usize = 60;
const NEW_ISSUE: &str = "https://github.com/musubi-industries/musubi/issues/new";
/// GitHub answers "URI too long" a little past 8,000 bytes.
const LONGEST_LINK: usize = 7_500;

/// What arrived, each with how long after the recording began.
pub type Heard = Vec<(Duration, String)>;

/// This computer and its mice. Blocks while the system answers: not on the thread that draws.
pub fn gather() -> String {
    format!(
        "- Musubi {} on {}\n\n## Mice\n\n{}",
        crate::update::running(),
        system(),
        musubi_devices::report::mice()
    )
}

/// The whole report: what `gather` said, what Musubi offers for the mouse, and what arrived.
pub fn text(gathered: &str, shown: &str, heard: &Heard) -> String {
    let mut text = format!(
        "## This computer\n\n{}\n\n## What Musubi offers\n\n{shown}\n\n## While pressing the button\n\n",
        gathered.trim_end()
    );
    if heard.is_empty() {
        text.push_str("Nothing arrived.\n");
    }
    for (at, line) in heard.iter().take(MOST_LINES) {
        let _ = writeln!(text, "- {:.1} s, {line}", at.as_secs_f32());
    }
    if heard.len() > MOST_LINES {
        let _ = writeln!(text, "- and {} more", heard.len() - MOST_LINES);
    }
    text
}

/// A new issue with the report filled in, or asking to paste it when it is too long for a
/// link: the window copies it first.
pub fn issue_link(report: &str) -> String {
    let title = encoded("A mouse button Musubi does not see");
    let link = |body: &str| format!("{NEW_ISSUE}?title={title}&body={}", encoded(body));
    let intro = "Which button, and what should it do?\n\n\n";
    let whole = link(&format!("{intro}{report}"));
    if whole.len() <= LONGEST_LINK {
        whole
    } else {
        link(&format!(
            "{intro}(Paste the report here: Musubi copied it.)\n"
        ))
    }
}

/// Percent-encoded for a link's query (RFC 3986, unreserved characters).
fn encoded(text: &str) -> String {
    let mut link = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            link.push(char::from(byte));
        } else {
            let _ = write!(link, "%{byte:02X}");
        }
    }
    link
}

fn system() -> String {
    let arch = std::env::consts::ARCH;
    let said = |program: &str, args: &[&str]| {
        let output = Command::new(program).args(args).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (!text.is_empty()).then_some(text)
    };
    let name = match std::env::consts::OS {
        "macos" => format!(
            "macOS {}",
            said("/usr/bin/sw_vers", &["-productVersion"]).unwrap_or_default()
        ),
        "linux" => {
            let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
            let var = |name| std::env::var(name).unwrap_or_else(|_| "unknown".into());
            format!(
                "{}, {} on {}",
                pretty_name(&release).unwrap_or("Linux"),
                var("XDG_CURRENT_DESKTOP"),
                var("XDG_SESSION_TYPE")
            )
        }
        other => other.to_owned(),
    };
    format!("{name} ({arch})")
}

fn pretty_name(os_release: &str) -> Option<&str> {
    os_release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|name| name.trim_matches('"'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_what_arrived_and_when_and_stops_at_its_most() {
        let heard = vec![(Duration::from_millis(1_240), "mouse button 9 down".into())];
        let report = text("- Musubi", "- Middle", &heard);
        assert!(
            report.contains("- 1.2 s, mouse button 9 down\n"),
            "{report}"
        );
        assert!(text("", "", &Vec::new()).contains("Nothing arrived."));
        let many = vec![(Duration::ZERO, "x".into()); MOST_LINES + 5];
        assert!(text("", "", &many).ends_with("- and 5 more\n"));
    }

    #[test]
    fn a_link_carries_the_report_until_it_is_too_long_to() {
        let short = issue_link("page ff00 & more");
        assert!(short.contains("page%20ff00%20%26%20more"), "{short}");
        let long = issue_link(&"é".repeat(5_000));
        assert!(long.len() <= LONGEST_LINK);
        assert!(long.contains("Paste%20the%20report%20here"), "{long}");
    }

    #[test]
    fn a_distribution_is_named_as_it_names_itself() {
        let fedora =
            "NAME=\"Fedora Linux\"\nPRETTY_NAME=\"Fedora Linux 44 (Workstation Edition)\"\n";
        assert_eq!(
            pretty_name(fedora),
            Some("Fedora Linux 44 (Workstation Edition)")
        );
        assert_eq!(pretty_name("ID=arch"), None);
    }
}
