//! What can be changed about a virus scan: every clamscan setting that
//! affects what is scanned or flagged. Left out are the ones for ClamAV's
//! developers, and those that delete or move files by themselves; the page
//! moves files to the Trash instead, one at a time, when asked.
//!
//! The lists here are the only settings that reach clamscan, whatever the
//! settings file or the window says.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::logging::{config_dir, read_json, write_json};

/// A setting that is on or off. `id` is clamscan's name for it, except for
/// the few that `args` handles itself.
#[derive(Serialize)]
pub struct Switch {
    id: &'static str,
    group: &'static str,
    label: &'static str,
    hint: &'static str,
    default: bool,
}

/// A setting that is a number, in the unit shown.
#[derive(Serialize)]
pub struct Limit {
    id: &'static str,
    group: &'static str,
    label: &'static str,
    hint: &'static str,
    unit: &'static str,
    default: u64,
    min: u64,
    max: u64,
}

const WHERE: &str = "What to scan";
const TYPES: &str = "Kinds of file to look inside";
const FLAG: &str = "What to flag";
const LIMITS: &str = "Limits";
const ENGINE: &str = "Engine details";

const fn on(id: &'static str, group: &'static str, label: &'static str, hint: &'static str) -> Switch {
    Switch { id, group, label, hint, default: true }
}

const fn off(id: &'static str, group: &'static str, label: &'static str, hint: &'static str) -> Switch {
    Switch { id, group, label, hint, default: false }
}

const USE_SERVICE: &str = "use-service";
const FOLLOW_LINKS: &str = "follow-links";
const SSN_FORMAT: &str = "structured-ssn-format";
const DIR_DEPTH: &str = "max-dir-recursion";
/// How deep clamscan goes into folders unless told otherwise. Anything
/// deeper is left out without a word, so the page's own default is higher.
const CLAMSCAN_DIR_DEPTH: u64 = 15;

const SWITCHES: &[Switch] = &[
    on("cross-fs", WHERE, "Other drives", "Go into drives mounted inside the folder being scanned."),
    off(FOLLOW_LINKS, WHERE, "Follow links", "Also scan what links to files and folders point to, wherever that is."),
    off(
        USE_SERVICE,
        WHERE,
        "Use the ClamAV service when it's running",
        "Starts at once, but follows the service's own settings in clamd.conf instead of the ones on this page.",
    ),
    on("scan-archive", TYPES, "Archives", "Zip, 7z, rar, tar, disk images and the like."),
    on("scan-pe", TYPES, "Windows programs", ""),
    on("scan-elf", TYPES, "Linux programs", ""),
    on("scan-pdf", TYPES, "PDF documents", ""),
    on("scan-ole2", TYPES, "Older Office documents", "Such as .doc and .xls, and Windows installers (.msi)."),
    on("scan-xmldocs", TYPES, "Newer Office documents", "Such as .docx and .xlsx."),
    on("scan-onenote", TYPES, "OneNote notebooks", ""),
    on("scan-hwp3", TYPES, "Hangul documents (HWP)", ""),
    on("scan-html", TYPES, "Web pages", ""),
    on("scan-mail", TYPES, "Saved email", ""),
    on("scan-swf", TYPES, "Flash files", ""),
    on("scan-image", TYPES, "Pictures", ""),
    on("scan-image-fuzzy-hash", TYPES, "Pictures that look like known bad ones", ""),
    on("heuristic-alerts", FLAG, "Suspicious patterns", "Catches some malware that has no exact match yet."),
    off(
        "detect-pua",
        FLAG,
        "Possibly unwanted programs",
        "Adware, password tools, miners and similar. Expect more false alarms.",
    ),
    on("phishing-sigs", FLAG, "Known phishing emails", ""),
    on("phishing-scan-urls", FLAG, "Phishing links in email", ""),
    off("alert-phishing-ssl", FLAG, "Email links with mismatched SSL", "May give false alarms."),
    off("alert-phishing-cloak", FLAG, "Email links that hide their address", "May give false alarms."),
    off("alert-macros", FLAG, "Office documents with macros", "Flags every one, harmful or not."),
    off("alert-encrypted-archive", FLAG, "Archives with a password", "ClamAV can't see inside them."),
    off("alert-encrypted-doc", FLAG, "Documents with a password", "ClamAV can't see inside them."),
    off("alert-broken", FLAG, "Damaged programs", ""),
    off("alert-broken-media", FLAG, "Damaged pictures", ""),
    off("alert-partition-intersection", FLAG, "Disk images with overlapping partitions", ""),
    off(
        "detect-structured",
        FLAG,
        "Card and US social security numbers",
        "Finds files holding private data, not malware.",
    ),
    off(SSN_FORMAT, FLAG, "Social security numbers without dashes too", "Needs the setting above."),
    off("allmatch", ENGINE, "Name every match", "Keep checking a file after the first thing found in it."),
    off(
        "heuristic-scan-precedence",
        ENGINE,
        "Stop at the first suspicious pattern",
        "Faster, but may name it less exactly.",
    ),
    on("bytecode", ENGINE, "Use bytecode signatures", "Small programs from ClamAV that find harder cases."),
    off("official-db-only", ENGINE, "Only ClamAV's own definitions", "Ignore any others you've added."),
    on("normalize", ENGINE, "Tidy up web pages and scripts before checking", ""),
    off("nocerts", ENGINE, "Don't check signatures on Windows programs", ""),
    off("disable-cache", ENGINE, "Check identical files again", "Slower; normally the first result is reused."),
];

#[allow(clippy::too_many_arguments)]
const fn limit(
    id: &'static str,
    group: &'static str,
    label: &'static str,
    hint: &'static str,
    unit: &'static str,
    default: u64,
    min: u64,
    max: u64,
) -> Limit {
    Limit { id, group, label, hint, unit, default, min, max }
}

const LIMIT_LIST: &[Limit] = &[
    limit(
        "max-filesize",
        LIMITS,
        "Largest file",
        "Larger files are skipped, and listed after the scan. ClamAV can't go past 2 GB.",
        "MB",
        100,
        1,
        2000,
    ),
    limit(
        "max-scansize",
        LIMITS,
        "Most data from one file",
        "Counts everything unpacked from an archive.",
        "MB",
        400,
        1,
        4000,
    ),
    limit("max-scantime", LIMITS, "Longest time on one file", "0 for no limit.", "s", 120, 0, 86_400),
    limit("max-files", LIMITS, "Most files in one archive", "", "", 10_000, 1, 1_000_000),
    limit("max-recursion", LIMITS, "Archives inside archives", "", "levels", 17, 1, 100),
    limit(
        DIR_DEPTH,
        LIMITS,
        "Folders inside folders",
        "ClamAV's own default, 15, silently misses deeper ones.",
        "levels",
        100,
        1,
        1000,
    ),
    limit("structured-cc-count", ENGINE, "Card numbers before a file is flagged", "", "", 3, 1, 10_000),
    limit("structured-ssn-count", ENGINE, "Social security numbers before a file is flagged", "", "", 3, 1, 10_000),
    limit("bytecode-timeout", ENGINE, "Longest time for a bytecode signature", "", "ms", 10_000, 1, 600_000),
    limit("max-embeddedpe", ENGINE, "Largest file searched for hidden programs", "", "MB", 40, 1, 2000),
    limit("max-htmlnormalize", ENGINE, "Largest web page to tidy up", "", "MB", 40, 1, 2000),
    limit("max-htmlnotags", ENGINE, "Largest tidied web page to scan", "", "MB", 8, 1, 2000),
    limit("max-scriptnormalize", ENGINE, "Largest script to tidy up", "", "MB", 20, 1, 2000),
    limit("max-ziptypercg", ENGINE, "Largest zip to identify again", "", "MB", 1, 1, 2000),
    limit("max-partitions", ENGINE, "Most partitions in a disk image", "", "", 50, 1, 10_000),
    limit("max-iconspe", ENGINE, "Most icons in a Windows program", "", "", 100, 1, 10_000),
    limit("max-rechwp3", ENGINE, "Nesting in Hangul documents", "", "levels", 16, 1, 100),
    limit("pcre-match-limit", ENGINE, "Effort per text pattern", "", "steps", 100_000, 1, 10_000_000),
    limit("pcre-recmatch-limit", ENGINE, "Nesting per text pattern", "", "steps", 2000, 1, 100_000),
    limit("pcre-max-filesize", ENGINE, "Largest file checked with text patterns", "", "MB", 100, 1, 2000),
];

/// What the user changed. Settings left at their default aren't kept, so a
/// better default in a later version reaches everyone who didn't choose.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    switches: BTreeMap<String, bool>,
    limits: BTreeMap<String, u64>,
    /// Files and folders to leave out: paths, names, or names with * and ?.
    skip: Vec<String>,
    /// The other folder to scan, as typed.
    folder: String,
}

/// The options and everything the page needs to show them.
#[derive(Serialize)]
pub struct OptionsPage {
    options: Options,
    groups: [&'static str; 5],
    switches: &'static [Switch],
    limits: &'static [Limit],
}

fn file() -> PathBuf {
    config_dir().join("virus-options.json")
}

impl Options {
    pub fn load() -> Self {
        read_json::<Self>(&file()).clean()
    }

    /// Only settings that exist, within their limits, and not at their default.
    fn clean(mut self) -> Self {
        self.switches.retain(|id, v| SWITCHES.iter().any(|s| s.id == id && s.default != *v));
        self.limits = LIMIT_LIST
            .iter()
            .filter_map(|l| self.limits.get(l.id).map(|v| (l, (*v).clamp(l.min, l.max))))
            .filter(|(l, v)| *v != l.default)
            .map(|(l, v)| (l.id.to_string(), v))
            .collect();
        self.skip = self.skip.iter().map(|s| s.trim().to_string()).filter(|s| valid_skip(s)).collect();
        self.folder = self.folder.trim().to_string();
        self
    }

    fn is_on(&self, id: &str) -> bool {
        self.switches.get(id).copied().unwrap_or_else(|| SWITCHES.iter().any(|s| s.id == id && s.default))
    }

    pub fn use_service(&self) -> bool {
        self.is_on(USE_SERVICE)
    }

    /// The other folder to scan, with ~ filled in.
    pub fn folder(&self, home: &Path) -> Option<PathBuf> {
        let path = expand(&self.folder, home);
        Path::new(&path).is_absolute().then(|| PathBuf::from(path))
    }

    /// clamscan's arguments for these options.
    pub fn args(&self, home: &Path) -> Vec<String> {
        // Files past a limit are skipped "and assumed clean"; have them listed.
        let mut args = vec!["--alert-exceeds-max=yes".to_string()];
        for (id, on) in &self.switches {
            match (id.as_str(), *on) {
                (USE_SERVICE, _) => {}
                (FOLLOW_LINKS, _) => {
                    args.extend(["--follow-dir-symlinks=2".into(), "--follow-file-symlinks=2".into()]);
                }
                (SSN_FORMAT, _) => args.push(format!("--{SSN_FORMAT}=2")),
                // Not every setting that starts off takes "=yes".
                (_, true) => args.push(format!("--{id}")),
                (_, false) => args.push(format!("--{id}=no")),
            }
        }
        for l in LIMIT_LIST {
            let value = self.limits.get(l.id).copied().unwrap_or(l.default);
            let standard = if l.id == DIR_DEPTH { CLAMSCAN_DIR_DEPTH } else { l.default };
            if value != standard {
                args.push(match l.unit {
                    "MB" => format!("--{}={value}M", l.id),
                    "s" => format!("--{}={}", l.id, value * 1000),
                    _ => format!("--{}={value}", l.id),
                });
            }
        }
        for s in &self.skip {
            let pattern = skip_pattern(&expand(s, home));
            args.push(format!("--exclude={pattern}"));
            args.push(format!("--exclude-dir={pattern}"));
        }
        args
    }
}

/// Something that names files, and not everything there is.
fn valid_skip(s: &str) -> bool {
    !s.contains(['\n', '\0']) && s.contains(|c: char| !"*?/~. ".contains(c))
}

fn expand(path: &str, home: &Path) -> String {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", home.display()),
        _ => path.to_string(),
    }
}

/// The regular expression clamscan matches paths against, for a path or name
/// in which * and ? stand for any characters.
fn skip_pattern(s: &str) -> String {
    let s = s.trim_end_matches('/');
    let mut out = String::from(if s.starts_with('/') { "^" } else { "(^|/)" });
    for c in s.chars() {
        match c {
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            c if r"\.^$|()[]{}+".contains(c) => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push_str("(/|$)");
    out
}

#[tauri::command]
pub fn virus_options() -> OptionsPage {
    OptionsPage {
        options: Options::load(),
        groups: [WHERE, FLAG, LIMITS, TYPES, ENGINE],
        switches: SWITCHES,
        limits: LIMIT_LIST,
    }
}

/// Saves the options and returns them as kept.
#[tauri::command]
pub fn virus_options_set(options: Options) -> Result<Options, String> {
    let options = options.clean();
    write_json(&file(), &options).map_err(|e| format!("Could not save the scan options: {e}"))?;
    Ok(options)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Every setting changed from its default, for the live check.
    pub fn everything_changed() -> Options {
        Options {
            switches: SWITCHES.iter().filter(|s| s.id != USE_SERVICE).map(|s| (s.id.to_string(), !s.default)).collect(),
            limits: LIMIT_LIST.iter().map(|l| (l.id.to_string(), l.max)).collect(),
            ..Options::default()
        }
        .clean()
    }

    pub fn skipping(skip: &[&str]) -> Options {
        Options { skip: skip.iter().map(ToString::to_string).collect(), ..Options::default() }.clean()
    }

    #[test]
    fn defaults_only_go_deeper_and_list_what_is_skipped() {
        let args = Options::default().args(Path::new("/home/a"));
        assert_eq!(args, ["--alert-exceeds-max=yes", "--max-dir-recursion=100"]);
    }

    #[test]
    fn keeps_only_known_settings() {
        let o = Options {
            switches: [("remove".into(), true), ("detect-pua".into(), true), ("scan-pdf".into(), true)].into(),
            limits: [("max-filesize".into(), 999_999), ("max-files".into(), 10_000), ("move".into(), 1)].into(),
            skip: vec!["  *.iso ".into(), "*".into(), "/".into(), "a\nb".into(), String::new()],
            folder: " /data ".into(),
        }
        .clean();
        assert_eq!(o.switches, [("detect-pua".to_string(), true)].into());
        assert_eq!(o.limits, [("max-filesize".to_string(), 2000)].into());
        assert_eq!(o.skip, ["*.iso"]);
        assert_eq!(
            o.args(Path::new("/home/a")),
            [
                "--alert-exceeds-max=yes",
                "--detect-pua",
                "--max-filesize=2000M",
                "--max-dir-recursion=100",
                r"--exclude=(^|/)[^/]*\.iso(/|$)",
                r"--exclude-dir=(^|/)[^/]*\.iso(/|$)",
            ]
        );
    }

    #[test]
    fn makes_patterns() {
        let home = Path::new("/home/a");
        assert_eq!(skip_pattern(&expand("~/Games (old)/", home)), r"^/home/a/Games \(old\)(/|$)");
        assert_eq!(skip_pattern("node_modules"), "(^|/)node_modules(/|$)");
        assert_eq!(expand("~other/x", home), "~other/x");
    }

    #[test]
    fn needs_a_full_path() {
        let folder = |f: &str| Options { folder: f.into(), ..Options::default() }.folder(Path::new("/home/a"));
        assert_eq!(folder("~/Music"), Some("/home/a/Music".into()));
        assert_eq!(folder("Music"), None);
        assert_eq!(folder(""), None);
    }
}
