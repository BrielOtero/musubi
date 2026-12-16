//! Downloads through curl, which ships with macOS, Windows 10 and later, and Linux desktops,
//! so Musubi carries no HTTPS stack of its own.

use std::{path::Path, process::Command};

use anyhow::{Context as _, bail};

// A build with no console of its own would open one for every command.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The system's own curl: started by bare name, Windows would look in Musubi's folder first.
fn program() -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        return std::path::Path::new(&root).join(r"System32\curl.exe");
    }
    "curl".into()
}

/// The file at `url`, refused past `most_bytes` or after `seconds`. Blocks until curl answers
/// or gives up: run it off the thread that draws.
pub fn get(url: &str, seconds: u32, most_bytes: u64) -> anyhow::Result<Vec<u8>> {
    run(command(url, most_bytes).args(["--max-time", &seconds.to_string()]))
}

/// Writes the file at `url` to `path`, however long it takes while it keeps coming.
pub fn download(url: &str, most_bytes: u64, path: &Path) -> anyhow::Result<()> {
    // Given up once it stays under 1000 bytes a second for 30 seconds.
    run(command(url, most_bytes)
        .args(["--connect-timeout", "30"])
        .args(["--speed-limit", "1000", "--speed-time", "30", "--output"])
        .arg(path))
    .map(drop)
}

/// Keeps Windows from opening a console for a command Musubi runs.
pub fn without_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn command(url: &str, most_bytes: u64) -> Command {
    // Musubi's own addresses are HTTPS; a feed tried locally may be a file or a local server.
    let protocols = if url.starts_with("https://") {
        "=https"
    } else {
        "=https,http,file"
    };
    let mut command = Command::new(program());
    command.args([
        "--silent",
        "--show-error",
        "--fail",
        "--location",
        "--proto",
        protocols,
        "--proto-redir",
        "=https",
        "--max-filesize",
        &most_bytes.to_string(),
        "--user-agent",
        concat!("Musubi/", env!("CARGO_PKG_VERSION")),
        url,
    ]);
    command
}

fn run(command: &mut Command) -> anyhow::Result<Vec<u8>> {
    let output = without_console(command)
        .output()
        .context("could not run curl")?;
    if !output.status.success() {
        bail!("curl: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(output.stdout)
}
