//! Windows: which program runs in a terminal. Windows has no foreground process group, so the
//! program is the shell's newest descendant, from a snapshot of all processes (Toolhelp32).

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// A running process: id, parent's id, executable name (e.g. "vim.exe").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    pub pid: u32,
    pub parent: u32,
    pub exe: Box<str>,
}

/// A recent snapshot, shared: every tab asks for its program each second (tab titles), and a
/// snapshot lists every process on the system, so tabs asking at about the same time share one.
pub(crate) fn recent_snapshot() -> std::sync::Arc<Vec<Process>> {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    static CACHE: Mutex<Option<(Instant, Arc<Vec<Process>>)>> = Mutex::new(None);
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
pub(crate) fn snapshot() -> Vec<Process> {
    let mut processes = Vec::with_capacity(256);
    // SAFETY: the snapshot handle is checked, used only with the Process32 functions and closed;
    // the entry has its size set as the API requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return processes;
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
            let exe = if slice.iter().all(|&c| c < 128) {
                let mut s = String::with_capacity(end);
                for &c in slice {
                    s.push(c as u8 as char);
                }
                s.into_boxed_str()
            } else {
                String::from_utf16_lossy(slice).into_boxed_str()
            };
            processes.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe,
            });
            ok = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    processes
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
pub(crate) fn foreground(processes: &[Process], shell: u32) -> u32 {
    let mut current = shell;
    // Bounded, in case the system's parent ids form a loop (ids are reused).
    for _ in 0..64 {
        // The system lists newer processes later.
        let child = processes
            .iter()
            .rev()
            .find(|p| p.parent == current && p.pid != current && !is_console_helper(&p.exe));
        match child {
            Some(child) => current = child.pid,
            None => break,
        }
    }
    current
}

/// A process's name without ".exe" (case-insensitive), e.g. "vim".
pub(crate) fn name(processes: &[Process], pid: u32) -> Option<String> {
    let exe: &str = &processes.iter().find(|p| p.pid == pid)?.exe;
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

    fn process(pid: u32, parent: u32, exe: &str) -> Process {
        Process {
            pid,
            parent,
            exe: exe.into(),
        }
    }

    #[test]
    fn follows_the_newest_child() {
        let list = [
            process(10, 1, "pwsh.exe"),
            process(11, 10, "conhost.exe"),
            process(12, 10, "git.exe"),
            process(13, 10, "cmd.exe"),
            process(14, 13, "vim.Exe"),
        ];
        assert_eq!(foreground(&list, 10), 14);
        assert_eq!(name(&list, 14).as_deref(), Some("vim"));
        // At the prompt: only the console helper.
        assert_eq!(foreground(&list[..2], 10), 10);
        // WSL 2 spawns wslrelay.exe as a helper alongside wsl.exe.
        let wsl_list = [
            process(20, 1, "wsl.exe"),
            process(21, 20, "wslhost.exe"),
            process(22, 20, "wslrelay.exe"),
        ];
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
