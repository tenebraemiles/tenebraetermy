//! Windows: which program runs in a terminal. Windows has no foreground process group, so the
//! program is the shell's newest descendant, from a snapshot of all processes (Toolhelp32).

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProcessEntry {
    pid: u32,
    parent: u32,
    name_start: u32,
    name_len: u16,
}

/// Contiguous snapshot of all running processes (two heap allocations total instead of one
/// `Box<str>` per process).
#[derive(Clone, Debug, Default)]
pub(crate) struct ProcessSnapshot {
    entries: Vec<ProcessEntry>,
    names: String,
}

impl ProcessSnapshot {
    #[inline]
    fn exe(&self, entry: &ProcessEntry) -> &str {
        let start = entry.name_start as usize;
        let end = start + entry.name_len as usize;
        &self.names[start..end]
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// A recent snapshot, shared: every tab asks for its program each second (tab titles), and a
/// snapshot lists every process on the system, so tabs asking at about the same time share one.
pub(crate) fn recent_snapshot() -> std::sync::Arc<ProcessSnapshot> {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    static CACHE: Mutex<Option<(Instant, Arc<ProcessSnapshot>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match &*cache {
        Some((taken, list)) if taken.elapsed() < Duration::from_millis(250) => list.clone(),
        _ => {
            let list = Arc::new(snapshot());
            *cache = Some((Instant::now(), list.clone()));
            list
        }
    }
}

/// All running processes, in the order the system lists them.
pub(crate) fn snapshot() -> ProcessSnapshot {
    let mut entries = Vec::with_capacity(384);
    let mut names = String::with_capacity(384 * 20);
    // SAFETY: the snapshot handle is checked, used only with the Process32 functions and closed;
    // the entry has its size set as the API requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return ProcessSnapshot { entries, names };
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snapshot, &mut entry) != 0;
        while ok {
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let slice = &entry.szExeFile[..end];
            let name_start = names.len();
            if slice.iter().all(|&c| c < 128) {
                names.reserve(end);
                for &c in slice {
                    names.push(c as u8 as char);
                }
            } else {
                for decoded in char::decode_utf16(slice.iter().copied()) {
                    names.push(decoded.unwrap_or(char::REPLACEMENT_CHARACTER));
                }
            }
            let name_len = (names.len() - name_start).min(u16::MAX as usize) as u16;
            entries.push(ProcessEntry {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name_start: name_start as u32,
                name_len,
            });
            ok = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    ProcessSnapshot { entries, names }
}

/// Helpers that run next to console programs and aren't what the user started (`wslhost.exe` and
/// `wslrelay.exe`: next to `wsl.exe`, whose Linux programs Windows can't see).
fn is_console_helper(exe: &str) -> bool {
    ["conhost.exe", "OpenConsole.exe", "wslhost.exe", "wslrelay.exe"]
        .iter()
        .any(|helper| exe.eq_ignore_ascii_case(helper))
}

/// The program `shell` is running: following the newest child down to the last one (e.g.
/// pwsh → cmd → vim gives vim). `shell` itself if it runs nothing.
pub(crate) fn foreground(snapshot: &ProcessSnapshot, shell: u32) -> u32 {
    let mut current = shell;
    // Bounded, in case the system's parent ids form a loop (ids are reused).
    for _ in 0..64 {
        // The system lists newer processes later.
        let child = snapshot.entries.iter().rev().find(|p| {
            p.parent == current && p.pid != current && !is_console_helper(snapshot.exe(p))
        });
        match child {
            Some(child) => current = child.pid,
            None => break,
        }
    }
    current
}

/// A process's name without ".exe" (case-insensitive), e.g. "vim".
pub(crate) fn name(snapshot: &ProcessSnapshot, pid: u32) -> Option<String> {
    let entry = snapshot.entries.iter().find(|p| p.pid == pid)?;
    let exe = snapshot.exe(entry);
    let stem = if exe.len() >= 4
        && exe.is_char_boundary(exe.len() - 4)
        && exe[exe.len() - 4..].eq_ignore_ascii_case(".exe")
    {
        &exe[..exe.len() - 4]
    } else {
        exe
    };
    Some(stem.to_owned()).filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_snapshot(items: &[(u32, u32, &str)]) -> ProcessSnapshot {
        let mut entries = Vec::with_capacity(items.len());
        let mut names = String::new();
        for &(pid, parent, exe) in items {
            let start = names.len() as u32;
            names.push_str(exe);
            entries.push(ProcessEntry {
                pid,
                parent,
                name_start: start,
                name_len: exe.len() as u16,
            });
        }
        ProcessSnapshot { entries, names }
    }

    #[test]
    fn follows_the_newest_child() {
        let list = make_snapshot(&[
            (10, 1, "pwsh.exe"),
            (11, 10, "conhost.exe"),
            (12, 10, "git.exe"),
            (13, 10, "cmd.exe"),
            (14, 13, "vim.Exe"),
        ]);
        assert_eq!(foreground(&list, 10), 14);
        assert_eq!(name(&list, 14).as_deref(), Some("vim"));
        // At the prompt: only the console helper.
        let idle = make_snapshot(&[(10, 1, "pwsh.exe"), (11, 10, "conhost.exe")]);
        assert_eq!(foreground(&idle, 10), 10);
        // WSL 2 spawns wslrelay.exe as a helper alongside wsl.exe.
        let wsl_list = make_snapshot(&[
            (20, 1, "wsl.exe"),
            (21, 20, "wslhost.exe"),
            (22, 20, "wslrelay.exe"),
        ]);
        assert_eq!(foreground(&wsl_list, 20), 20);
    }

    #[test]
    #[ignore = "benchmark: cargo test --release -- --ignored --nocapture bench"]
    fn bench_snapshot() {
        let start = std::time::Instant::now();
        let mut count = 0;
        for _ in 0..20 {
            count = snapshot().len();
        }
        println!(
            "process snapshot: {:.2} ms ({count} processes)",
            start.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
    }

    #[test]
    fn lists_this_process() {
        let list = snapshot();
        let me = std::process::id();
        assert!(name(&list, me).is_some_and(|n| n.starts_with("tenebraetermy")));
    }
}
