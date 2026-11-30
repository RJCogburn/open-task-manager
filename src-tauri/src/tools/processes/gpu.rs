//! Which processes use a graphics card, how hard, and how much of its memory.
//!
//! AMD, Intel and other cards with a kernel DRM driver report each open
//! render/card file in /proc/<pid>/fdinfo (the kernel's "drm-usage-stats"
//! keys): busy time per engine and memory per region. NVIDIA's own driver does
//! not, so its cards come from `nvidia-smi pmon`, one quick sample per call.
//! Only processes this user may inspect show up for DRM cards; nvidia-smi
//! sees all of them.

use std::collections::HashMap;
use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use rayon::prelude::*;
use serde::Serialize;

use crate::programs;

/// One process's use of one card.
#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct CardUse {
    /// The card's id, the same as in the live sample's `gpus` (nvidia0, card1…).
    pub id: String,
    /// Busiest engine's share of the last interval, 0–100. None when the
    /// driver does not report busy time.
    pub util: Option<f32>,
    /// The card's own memory (VRAM) in use, in bytes.
    pub memory: u64,
    /// System memory the card maps for this process (GTT), in bytes.
    pub shared: u64,
}

/// A DRM client: one open card for one process. Several file descriptors can
/// share a client, so it is counted once.
type ClientKey = (u32, String, u64);

struct Client {
    card: String,
    engines: HashMap<String, (u64, u64)>, // name → (busy ns, capacity)
    memory: u64,
    shared: u64,
}

/// Busy time per client from the previous call, to turn into a share.
struct Previous {
    at: Instant,
    busy: HashMap<ClientKey, HashMap<String, u64>>,
}

static PREVIOUS: Mutex<Option<Previous>> = Mutex::new(None);

/// GPU use by process id. Processes that use no card are left out.
pub fn per_process() -> HashMap<u32, Vec<CardUse>> {
    let mut out: HashMap<u32, Vec<CardUse>> = HashMap::new();
    for (pid, card) in drm_use().into_iter().chain(nvidia_use()) {
        let cards = out.entry(pid).or_default();
        match cards.iter_mut().find(|c| c.id == card.id) {
            Some(c) => {
                c.util = match (c.util, card.util) {
                    (Some(a), Some(b)) => Some((a + b).min(100.0)),
                    (a, b) => a.or(b),
                };
                c.memory += card.memory;
                c.shared += card.shared;
            }
            None => cards.push(card),
        }
    }
    out
}

fn drm_use() -> Vec<(u32, CardUse)> {
    let pids: Vec<u32> = fs::read_dir("/proc")
        .map(|d| d.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect())
        .unwrap_or_default();
    let clients: HashMap<ClientKey, Client> = pids.par_iter().flat_map_iter(|&pid| clients_of(pid)).collect();

    let now = Instant::now();
    let mut previous = PREVIOUS.lock().unwrap();
    let elapsed_ns = previous.as_ref().map(|p| now.duration_since(p.at).as_nanos() as f64).filter(|&ns| ns > 0.0);

    // Per process and card.
    #[derive(Default)]
    struct Tally {
        /// Engine → busy share, summed over the process's clients.
        engines: HashMap<String, f64>,
        memory: u64,
        shared: u64,
        has_engines: bool,
    }
    let mut per: HashMap<(u32, String), Tally> = HashMap::new();
    for (key, c) in &clients {
        let entry = per.entry((key.0, c.card.clone())).or_default();
        entry.memory += c.memory;
        entry.shared += c.shared;
        if c.engines.is_empty() {
            continue;
        }
        entry.has_engines = true;
        let before = previous.as_ref().and_then(|p| p.busy.get(key));
        for (engine, &(busy, capacity)) in &c.engines {
            let share = match (elapsed_ns, before.and_then(|b| b.get(engine))) {
                (Some(ns), Some(&was)) => busy.saturating_sub(was) as f64 / (ns * capacity.max(1) as f64),
                _ => 0.0,
            };
            *entry.engines.entry(engine.clone()).or_default() += share;
        }
    }

    *previous = Some(Previous {
        at: now,
        busy: clients
            .iter()
            .map(|(k, c)| (k.clone(), c.engines.iter().map(|(e, &(busy, _))| (e.clone(), busy)).collect()))
            .collect(),
    });

    per.into_iter()
        .filter(|(_, t)| t.has_engines || t.memory > 0 || t.shared > 0)
        .map(|((pid, id), t)| {
            let busiest = t.engines.values().fold(0.0_f64, |a, &b| a.max(b));
            let util = t.has_engines.then(|| (busiest * 100.0).min(100.0) as f32);
            (pid, CardUse { id, util, memory: t.memory, shared: t.shared })
        })
        .collect()
}

/// The DRM clients a process holds open, read from its fdinfo.
fn clients_of(pid: u32) -> Vec<(ClientKey, Client)> {
    let dir = format!("/proc/{pid}/fd");
    let Ok(fds) = fs::read_dir(&dir) else { return Vec::new() };
    let mut out: HashMap<ClientKey, Client> = HashMap::new();
    for fd in fds.flatten() {
        // Only files under /dev/dri are cards; reading every fdinfo would cost more.
        let Ok(target) = fs::read_link(fd.path()) else { continue };
        if !target.starts_with("/dev/dri") {
            continue;
        }
        let Ok(info) = fs::read_to_string(format!("/proc/{pid}/fdinfo/{}", fd.file_name().to_string_lossy())) else {
            continue;
        };
        if let Some((key, client)) = parse_fdinfo(pid, &info) {
            out.entry(key).or_insert(client);
        }
    }
    out.into_iter().collect()
}

fn parse_fdinfo(pid: u32, info: &str) -> Option<(ClientKey, Client)> {
    let mut driver = None;
    let mut client_id = None;
    let mut pdev = None;
    let mut busy: HashMap<String, u64> = HashMap::new();
    let mut capacity: HashMap<String, u64> = HashMap::new();
    let mut resident: HashMap<String, u64> = HashMap::new();
    let mut legacy: HashMap<String, u64> = HashMap::new();
    for line in info.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        if let Some(name) = key.strip_prefix("drm-engine-capacity-") {
            if let Ok(n) = value.parse() {
                capacity.insert(name.into(), n);
            }
        } else if let Some(name) = key.strip_prefix("drm-engine-") {
            if let Some(ns) = value.split_whitespace().next().and_then(|n| n.parse().ok()) {
                busy.insert(name.into(), ns);
            }
        } else if let Some(name) = key.strip_prefix("drm-resident-") {
            resident.insert(name.into(), size(value));
        } else if let Some(name) = key.strip_prefix("drm-memory-") {
            legacy.insert(name.into(), size(value));
        } else {
            match key {
                "drm-driver" => driver = Some(value),
                "drm-client-id" => client_id = value.parse().ok(),
                "drm-pdev" => pdev = Some(value),
                _ => {}
            }
        }
    }
    // NVIDIA's cards are counted from nvidia-smi.
    if driver?.starts_with("nvidia") {
        return None;
    }
    let pdev = pdev.unwrap_or("").to_string();
    let regions = if resident.is_empty() { legacy } else { resident };
    let mut memory = 0;
    let mut shared = 0;
    for (region, bytes) in regions {
        if region == "vram" || region.starts_with("local") {
            memory += bytes;
        } else if region == "gtt" || region.starts_with("system") {
            shared += bytes;
        }
    }
    let engines =
        busy.into_iter().map(|(name, ns)| (name.clone(), (ns, capacity.get(&name).copied().unwrap_or(1)))).collect();
    let card = card_for(&pdev);
    Some(((pid, pdev, client_id?), Client { card, engines, memory, shared }))
}

/// "12 KiB", "2 MiB" or plain bytes.
fn size(value: &str) -> u64 {
    let mut parts = value.split_whitespace();
    let n: u64 = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    match parts.next() {
        Some("KiB") => n << 10,
        Some("MiB") => n << 20,
        Some("GiB") => n << 30,
        _ => n,
    }
}

/// The /sys/class/drm card name (card1…) for a PCI address, as the GPU page uses.
fn card_for(pdev: &str) -> String {
    static CARDS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let cards = CARDS.get_or_init(|| {
        let Ok(entries) = fs::read_dir("/sys/class/drm") else { return HashMap::new() };
        entries
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().to_string_lossy().into_owned();
                if !id.starts_with("card") || id.contains('-') {
                    return None;
                }
                let device = fs::canonicalize(e.path().join("device")).ok()?;
                Some((device.file_name()?.to_string_lossy().into_owned(), id))
            })
            .collect()
    });
    cards.get(pdev).cloned().unwrap_or_else(|| pdev.to_string())
}

fn nvidia_use() -> Vec<(u32, CardUse)> {
    static HAS_SMI: OnceLock<bool> = OnceLock::new();
    if !*HAS_SMI.get_or_init(|| programs::which("nvidia-smi").is_some()) {
        return Vec::new();
    }
    match programs::run("nvidia-smi", &["pmon", "-c", "1", "-s", "um"]) {
        Ok(out) if out.status.success() => parse_pmon(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// `nvidia-smi pmon` prints a header naming its columns (they vary by
/// driver), then a row per process and card; "-" means no reading.
fn parse_pmon(text: &str) -> Vec<(u32, CardUse)> {
    let mut columns: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(header) = line.strip_prefix('#') {
            if columns.is_empty() {
                columns = header.split_whitespace().collect();
            }
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let get = |name: &str| columns.iter().position(|c| *c == name).and_then(|i| fields.get(i).copied());
        let Some(pid) = get("pid").and_then(|p| p.parse().ok()) else { continue };
        let Some(gpu) = get("gpu") else { continue };
        let num = |name: &str| get(name).and_then(|v| v.parse::<f32>().ok());
        let fb = num("fb").unwrap_or(0.0) as u64;
        out.push((
            pid,
            CardUse {
                id: format!("nvidia{gpu}"),
                // A listed process without a reading did no work in the sample.
                util: Some(num("sm").unwrap_or(0.0)),
                memory: fb << 20,
                shared: 0,
            },
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pmon() {
        let text = "# gpu         pid   type     sm    mem    enc    dec    jpg    ofa     fb   ccpm    command \n\
                    # Idx           #    C/G      %      %      %      %      %      %     MB     MB    name \n\
                    \x20   0     412292     C     99     67      -      -      -      -  10574      0    python \n\
                    \x20   0     263753     G      -      -      -      -      -      -     13      0    Xwayland \n";
        let rows = parse_pmon(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, 412292);
        assert_eq!(rows[0].1.util, Some(99.0));
        assert_eq!(rows[0].1.memory, 10574 << 20);
        assert_eq!(rows[1].1.util, Some(0.0));
        assert_eq!(rows[1].1.id, "nvidia0");
    }

    #[test]
    fn reads_amdgpu_fdinfo() {
        let info = "pos:\t0\ndrm-driver:\tamdgpu\ndrm-client-id:\t1199\ndrm-pdev:\t0000:7a:00.0\n\
                    drm-engine-gfx:\t5000 ns\ndrm-resident-gtt:\t2 MiB\ndrm-resident-vram:\t12 KiB\n\
                    drm-resident-cpu:\t0\ndrm-memory-vram:\t12 KiB\n";
        let ((pid, _, client), c) = parse_fdinfo(7, info).unwrap();
        assert_eq!((pid, client), (7, 1199));
        assert_eq!(c.memory, 12 << 10);
        assert_eq!(c.shared, 2 << 20);
        assert_eq!(c.engines["gfx"], (5000, 1));
    }

    #[test]
    fn skips_nvidia_drm() {
        assert!(parse_fdinfo(1, "drm-driver:\tnvidia-drm\ndrm-client-id:\t3\n").is_none());
    }
}
