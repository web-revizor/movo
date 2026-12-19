//! Running processes of a program by its exe path: the roots of its process trees (a browser's sound plays in a
//! child process; recording the root's tree takes it in).

use std::path::Path;

/// One running process: (pid, parent pid, full exe path).
pub type Proc = (u32, u32, String);

/// Processes started from `exe` whose parent is not one of them, in the order given.
pub fn roots(procs: &[Proc], exe: &Path) -> Vec<u32> {
    let want = exe.to_string_lossy().to_lowercase();
    let mine: Vec<u32> = procs.iter().filter(|(_, _, p)| p.to_lowercase() == want).map(|&(pid, _, _)| pid).collect();
    procs.iter().filter(|(pid, parent, _)| mine.contains(pid) && !mine.contains(parent)).map(|&(pid, _, _)| pid).collect()
}

/// Every process this user can see, with its full path (processes it cannot open are left out).
pub fn list() -> Vec<Proc> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows::core::PWSTR;
    let mut out = vec![];
    // SAFETY: a snapshot walked and closed here; entries are plain structs
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                    out.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&buf[..len as usize])));
                }
                let _ = CloseHandle(h);
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";

    #[test]
    fn roots_skip_children_of_the_same_program_and_compare_without_case() {
        let procs: Vec<Proc> = vec![
            (10, 4, EDGE.into()),
            (11, 10, EDGE.into()),       // renderer
            (12, 11, EDGE.to_uppercase()), // audio service under it
            (20, 4, r"C:\Windows\explorer.exe".into()),
            (30, 20, EDGE.into()),       // a second window started from Explorer
        ];
        assert_eq!(roots(&procs, Path::new(&EDGE.to_lowercase())), [10, 30]);
        assert_eq!(roots(&procs, Path::new(r"C:\nope.exe")), Vec::<u32>::new());
    }

    #[test]
    fn this_test_process_is_listed_with_its_path() {
        // a build folder may be a junction: one exe, two paths
        let real = |p: &Path| std::fs::canonicalize(p).unwrap();
        let me = real(&std::env::current_exe().unwrap());
        let list = list();
        assert!(list.iter().any(|(pid, _, p)| *pid == std::process::id() && real(Path::new(p)) == me), "{} processes", list.len());
    }
}
