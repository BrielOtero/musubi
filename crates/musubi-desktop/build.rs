//! Builds in every language in `locales/<tag>/musubi.ftl`, so a new language needs only its
//! folder, and makes a constant for each English message, so a message the code names but
//! English lacks does not compile.

use std::{
    collections::BTreeSet,
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn main() {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("set by Cargo")).join("locales");
    println!("cargo::rerun-if-changed={}", root.display());
    let mut tags: Vec<String> = fs::read_dir(&root)
        .expect("the locales folder")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("musubi.ftl").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    tags.sort();
    // English first: every other language falls back to it.
    tags.sort_by_key(|tag| tag != "en-US");
    assert_eq!(
        tags.first().map(String::as_str),
        Some("en-US"),
        "English is required"
    );
    let mut out = String::from(
        "/// Every language Musubi speaks, by tag, with its messages; English first.\n",
    );
    out.push_str("pub const LOCALES: &[(&str, &str)] = &[\n");
    for tag in &tags {
        let file = root.join(tag).join("musubi.ftl");
        println!("cargo::rerun-if-changed={}", file.display());
        writeln!(
            out,
            "    ({tag:?}, include_str!({:?})),",
            file.display().to_string()
        )
        .unwrap();
    }
    out.push_str("];\n\n/// Every English message, with its values' names in the order English uses them.\n#[allow(dead_code, reason = \"text from tables is looked up by its English at run time\")]\npub mod msg {\n    use super::Msg;\n");
    let english = fs::read_to_string(root.join("en-US/musubi.ftl")).expect("the English messages");
    for (id, args) in messages(&english) {
        let constant = id.to_uppercase().replace('-', "_");
        let args: Vec<String> = args.iter().map(|arg| format!("{arg:?}")).collect();
        writeln!(
            out,
            "    pub const {constant}: Msg = Msg {{ id: {id:?}, args: &[{}] }};",
            args.join(", ")
        )
        .unwrap();
    }
    out.push_str("}\n");
    let built = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo"));
    fs::write(built.join("locales.rs"), out).expect("written");
    fs::write(built.join("notes.md"), release_notes()).expect("written");
}

/// The notes `MUSUBI_NOTES` names (scripts/changelog.sh's output for this build), for What's
/// new to show with no network; none when it is unset or empty.
fn release_notes() -> String {
    println!("cargo::rerun-if-env-changed=MUSUBI_NOTES");
    let Some(path) = env::var_os("MUSUBI_NOTES").filter(|path| !path.is_empty()) else {
        return String::new();
    };
    let path = PathBuf::from(path);
    println!("cargo::rerun-if-changed={}", path.display());
    // Named but unreadable is a broken release step, not a build with nothing new.
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("MUSUBI_NOTES {}: {error}", path.display()))
}

/// Each message's id and the variables it uses, from a Fluent file: a message starts at a
/// line `id = ...` and runs over the indented lines after it.
fn messages(source: &str) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    for line in source.lines() {
        let starts = line
            .split_once('=')
            .map(|(id, _)| id.trim_end())
            .filter(|id| {
                !line.starts_with([' ', '#'])
                    && id.starts_with(|c: char| c.is_ascii_alphabetic())
                    && id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            });
        if let Some(id) = starts {
            found.push((id.to_owned(), Vec::new()));
        }
        let Some((_, args)) = found.last_mut() else {
            continue;
        };
        let mut seen: BTreeSet<String> = args.iter().cloned().collect();
        for (index, _) in line.match_indices('$') {
            let name: String = line[index + 1..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !name.is_empty() && seen.insert(name.clone()) {
                args.push(name);
            }
        }
    }
    found.retain(|(id, _)| id != "language-name");
    found
}
