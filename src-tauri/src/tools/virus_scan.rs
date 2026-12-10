//! The Virus scan page: scans the Downloads or home folder with ClamAV (the
//! open source antivirus engine) and reads its answer back. It uses the
//! ClamAV daemon when it is running, which has the virus definitions loaded
//! already, and the stand-alone scanner otherwise. Scanning only reads; a
//! file it flags moves to the Trash only when asked, and only one the last
//! scan flagged. Scheduled scans and quarantine are ClamUI's, which the page
//! opens.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::logging::{config_dir, read_json, write_json};
use crate::programs;

/// Where ClamAV keeps its virus definitions on every distribution it ships on.
const DEFINITIONS: &str = "/var/lib/clamav";
/// The daemon's socket: Arch and Fedora's path, then Debian's.
const SOCKETS: [&str; 3] = ["/run/clamav/clamd.ctl", "/run/clamd.scan/clamd.sock", "/var/run/clamav/clamd.ctl"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    installed: bool,
    /// When the newest definitions were published, in Unix milliseconds.
    definitions: Option<u64>,
    /// Whether the daemon is running, so scans start at once.
    daemon: bool,
    /// Whether freshclam keeps the definitions up to date.
    updater: bool,
    clamui: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    path: String,
    /// ClamAV's name for what it found, such as "Win.Test.EICAR_HDB-1".
    name: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    /// Unix time in milliseconds.
    time: u64,
    /// "downloads" or "home".
    target: String,
    folder: String,
    seconds: u64,
    scanned: Option<u64>,
    found: Vec<Found>,
    /// Files that couldn't be read, such as ones only root may open.
    errors: u64,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    last: Option<Scan>,
}

/// The scan running now, so it can be stopped.
static RUNNING: Mutex<Option<Child>> = Mutex::new(None);

fn saved_file() -> PathBuf {
    config_dir().join("virus-scan.json")
}

#[tauri::command]
pub fn virus_last() -> Saved {
    read_json(&saved_file())
}

#[tauri::command]
pub fn virus_status() -> Status {
    let active = |unit: &str| {
        programs::run("systemctl", &["is-active", "--quiet", unit]).is_ok_and(|o| o.status.success())
    };
    Status {
        installed: programs::which("clamscan").is_some(),
        definitions: newest_definitions(Path::new(DEFINITIONS)),
        daemon: socket().is_some() && programs::which("clamdscan").is_some(),
        updater: active("clamav-freshclam.service") || active("clamav-freshclam-once.timer"),
        clamui: programs::which("clamui").is_some(),
    }
}

/// Scans a folder and returns what was found. Takes seconds for Downloads,
/// minutes to an hour for a whole home folder.
#[tauri::command]
pub async fn virus_scan(target: String) -> Result<Scan, String> {
    tauri::async_runtime::spawn_blocking(move || scan(&target)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn virus_cancel() {
    if let Some(child) = RUNNING.lock().unwrap().as_mut() {
        let _ = child.kill();
    }
}

/// Moves a file the last scan flagged to the Trash, where it can still be
/// restored from, and takes it off the list.
#[tauri::command]
pub fn virus_trash(path: String) -> Result<Saved, String> {
    let mut saved = virus_last();
    let Some(last) = saved.last.as_mut() else { return Err("There is no scan to act on.".into()) };
    if !last.found.iter().any(|f| f.path == path) {
        return Err("Only files the last scan flagged can be moved from here.".into());
    }
    if Path::new(&path).exists() {
        let out = programs::run("gio", &["trash", "--", &path])?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Could not move it to the Trash: {}", text.trim()));
        }
    }
    last.found.retain(|f| f.path != path);
    write_json(&saved_file(), &saved)?;
    Ok(saved)
}

/// Opens ClamUI, for scheduled scans, other folders and quarantine.
#[tauri::command]
pub fn virus_open_clamui() -> Result<(), String> {
    let Some(clamui) = programs::which("clamui") else { return Err(programs::missing("clamui")) };
    Command::new(clamui)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| drop(std::thread::spawn(move || child.wait())))
        .map_err(|e| format!("Could not open ClamUI: {e}"))
}

/// Turns on freshclam's service, which keeps the definitions up to date.
/// Polkit asks for the password.
#[tauri::command]
pub async fn virus_enable_updates() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        let out = programs::run("pkexec", &["systemctl", "enable", "--now", "clamav-freshclam.service"])?;
        match out.status.code() {
            Some(0) => Ok(()),
            Some(126) => Err("Cancelled.".into()),
            _ => Err(format!("Turning on updates didn't work: {}", String::from_utf8_lossy(&out.stderr).trim())),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// The Downloads folder, as the desktop names it in user-dirs.dirs.
fn downloads() -> PathBuf {
    let home = home();
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|t| download_dir(&t, &home))
        .unwrap_or_else(|| home.join("Downloads"))
}

fn download_dir(text: &str, home: &Path) -> Option<PathBuf> {
    let line = text.lines().find(|l| l.trim_start().starts_with("XDG_DOWNLOAD_DIR="))?;
    let value = line.split_once('=')?.1.trim().trim_matches('"');
    Some(match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    })
}

fn socket() -> Option<&'static str> {
    SOCKETS.into_iter().find(|s| Path::new(s).exists())
}

fn scan(target: &str) -> Result<Scan, String> {
    let folder = match target {
        "downloads" => downloads(),
        "home" => home(),
        _ => return Err("Unknown folder.".into()),
    };
    if !folder.is_dir() {
        return Err(format!("{} doesn't exist.", folder.display()));
    }
    let folder_s = folder.to_string_lossy().into_owned();
    // The scanners skip a folder that is a link, as Downloads is when it
    // lives on another drive, so they get the real places. A home scan takes
    // Downloads along when it lives outside home.
    let real = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut places = vec![real(&folder)];
    if target == "home" {
        let dl = real(&downloads());
        if dl.is_dir() && !dl.starts_with(&places[0]) {
            places.push(dl);
        }
    }
    let places: Vec<String> = places.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    // The daemon has the definitions loaded already; the stand-alone scanner
    // spends half a minute loading them first. With --fdpass the daemon
    // reads files through this user's own access, so it sees what they see.
    let (program, args): (&str, Vec<&str>) = if socket().is_some() && programs::which("clamdscan").is_some() {
        ("clamdscan", ["--fdpass", "--multiscan", "--infected", "--"].into_iter().chain(places.iter().map(String::as_str)).collect())
    } else if programs::which("clamscan").is_some() {
        ("clamscan", ["--recursive", "--infected", "--"].into_iter().chain(places.iter().map(String::as_str)).collect())
    } else {
        return Err(programs::missing("clamscan"));
    };
    let mut slot = RUNNING.lock().unwrap();
    if slot.is_some() {
        return Err("A scan is already running.".into());
    }
    let started = SystemTime::now();
    let mut child = Command::new(program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start {program}: {e}"))?;
    let stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    *slot = Some(child);
    drop(slot);
    let err_reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.read_to_string(&mut text);
        }
        text
    });
    let mut text = String::new();
    if let Some(out) = stdout {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            text.push_str(&line);
            text.push('\n');
        }
    }
    let status = RUNNING.lock().unwrap().take().map(|mut c| c.wait());
    let stderr = err_reader.join().unwrap_or_default();
    let Some(Ok(status)) = status else { return Err("Stopped.".into()) };
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if status.signal().is_some() {
            return Err("Stopped.".into());
        }
    }
    let mut result = parse(&text);
    // 0: nothing found, 1: something found, 2: errors, which a summary with
    // a file count still makes a finished scan.
    if status.code() == Some(2) && result.scanned.is_none() {
        let why = stderr.lines().chain(text.lines()).rev().find(|l| !l.trim().is_empty()).unwrap_or("no reason given");
        return Err(format!("The scan didn't finish: {why}"));
    }
    result.time = now_ms();
    result.target = target.into();
    result.folder = folder_s;
    result.seconds = started.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    let _ = write_json(&saved_file(), &Saved { last: Some(result.clone()) });
    Ok(result)
}

/// Reads clamscan's or clamdscan's output: "path: Name FOUND" for each
/// finding, "path: … ERROR" for files it couldn't read, then a summary.
fn parse(text: &str) -> Scan {
    let mut scan = Scan::default();
    let mut errors_listed = 0;
    for line in text.lines() {
        if let Some(rest) = line.strip_suffix(" FOUND") {
            if let Some((path, name)) = rest.rsplit_once(": ") {
                scan.found.push(Found { path: path.into(), name: name.into() });
            }
        } else if line.ends_with(" ERROR") {
            errors_listed += 1;
        } else if let Some(n) = line.strip_prefix("Scanned files: ") {
            scan.scanned = n.trim().parse().ok();
        } else if let Some(n) = line.strip_prefix("Total errors: ") {
            scan.errors = n.trim().parse().unwrap_or(0);
        }
    }
    scan.errors = scan.errors.max(errors_listed);
    scan
}

/// The publication time of the newest definitions file, from the header
/// every .cvd and .cld starts with: "ClamAV-VDB:10 Dec 2026 07-32 +0000:…".
fn newest_definitions(dir: &Path) -> Option<u64> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "cvd" || x == "cld"))
        .filter_map(|e| {
            let mut head = [0u8; 512];
            let n = fs::File::open(e.path()).and_then(|mut f| f.read(&mut head)).ok()?;
            header_time(&String::from_utf8_lossy(&head[..n]))
        })
        .max()
}

fn header_time(head: &str) -> Option<u64> {
    let date = head.strip_prefix("ClamAV-VDB:")?.split(':').next()?;
    let mut parts = date.split_whitespace();
    let day: u64 = parts.next()?.parse().ok()?;
    let name = parts.next()?.get(..3)?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter()
        .position(|m| *m == name)? as u64
        + 1;
    let year: u64 = parts.next()?.parse().ok()?;
    let (h, m) = parts.next()?.split_once('-')?;
    let (h, m): (u64, u64) = (h.parse().ok()?, m.parse().ok()?);
    let zone = parts.next().unwrap_or("+0000");
    let sign = if zone.starts_with('-') { -1i64 } else { 1 };
    let zone_min = zone.get(1..3)?.parse::<i64>().ok()? * 60 + zone.get(3..5)?.parse::<i64>().ok()?;
    let days = days_from_civil(year as i64, month as i64, day as i64);
    let secs = days * 86_400 + (h * 3600 + m * 60) as i64 - sign * zone_min * 60;
    u64::try_from(secs).ok().map(|s| s * 1000)
}

/// Days since 1970-01-01 for a date in the Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_scan_output() {
        let text = "/home/a/Downloads/eicar.com: Win.Test.EICAR_HDB-1 FOUND\n\
                    /home/a/Downloads/odd: name.zip: Eicar-Signature FOUND\n\
                    /home/a/secret: Can't open file or directory ERROR\n\n\
                    ----------- SCAN SUMMARY -----------\n\
                    Scanned files: 120\nInfected files: 2\nTotal errors: 1\nTime: 2.0 sec\n";
        let s = parse(text);
        assert_eq!(s.scanned, Some(120));
        assert_eq!(s.errors, 1);
        assert_eq!(
            s.found,
            vec![
                Found { path: "/home/a/Downloads/eicar.com".into(), name: "Win.Test.EICAR_HDB-1".into() },
                Found { path: "/home/a/Downloads/odd: name.zip".into(), name: "Eicar-Signature".into() },
            ]
        );
    }

    #[test]
    fn reads_definition_dates() {
        assert_eq!(header_time("ClamAV-VDB:01 Jan 1970 00-00 +0000:1:2:"), Some(0));
        assert_eq!(header_time("ClamAV-VDB:02 Jan 1970 01-30 +0100:27000:"), Some((86_400 + 1800) * 1000));
        assert_eq!(header_time("ClamAV-VDB:16 Sep 2021 08-32 -0400:62:"), Some(1_631_795_520_000));
        assert_eq!(header_time("not a header"), None);
    }

    #[test]
    fn finds_the_downloads_folder() {
        let home = Path::new("/home/a");
        let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Stuff/Downloads\"\n";
        assert_eq!(download_dir(text, home), Some(PathBuf::from("/home/a/Stuff/Downloads")));
        assert_eq!(download_dir("XDG_DOWNLOAD_DIR=\"/data/dl\"", home), Some(PathBuf::from("/data/dl")));
        assert_eq!(download_dir("", home), None);
    }
}
