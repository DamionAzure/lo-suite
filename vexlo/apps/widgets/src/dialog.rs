//! The system's own "open" window, for choosing music. Each system is asked in its own way, on another thread, so
//! the widget keeps running; the answer comes back on a channel (empty if it was cancelled).
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Files,
    Folder,
}

/// Open the window. `None` if this system has nothing to open it with (files can still be dropped on the widget).
pub fn open(pick: Pick) -> Option<Receiver<Vec<PathBuf>>> {
    let choose = chooser(pick)?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(choose());
    });
    Some(rx)
}

type Chooser = Box<dyn FnOnce() -> Vec<PathBuf> + Send>;

#[cfg(not(windows))]
fn run(mut command: std::process::Command) -> Vec<PathBuf> {
    match command.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output() {
        Ok(out) if out.status.success() => lines(&out.stdout),
        _ => vec![],
    }
}

/// One path on each line.
#[cfg(not(windows))]
fn lines(bytes: &[u8]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()).map(|l| PathBuf::from(std::ffi::OsStr::from_bytes(l))).collect()
}

/// Is there a program of this name to run?
#[cfg(all(unix, not(target_os = "macos")))]
fn installed(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(name).is_file()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn chooser(pick: Pick) -> Option<Chooser> {
    use std::process::Command;
    let mut c;
    if installed("zenity") {
        c = Command::new("zenity");
        c.args(["--file-selection", "--title=Choose music"]);
        match pick {
            Pick::Files => c.args(["--multiple", "--separator=\n"]),
            Pick::Folder => c.arg("--directory"),
        };
    } else if installed("kdialog") {
        c = Command::new("kdialog");
        let start = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
        match pick {
            Pick::Files => c.args(["--multiple", "--separate-output", "--getopenfilename"]).arg(start),
            Pick::Folder => c.arg("--getexistingdirectory").arg(start),
        };
    } else {
        return None;
    }
    Some(Box::new(move || run(c)))
}

#[cfg(target_os = "macos")]
fn chooser(pick: Pick) -> Option<Chooser> {
    let script = match pick {
        Pick::Files => {
            "set chosen to choose file with prompt \"Choose music\" with multiple selections allowed\n\
             set out to \"\"\n\
             repeat with f in chosen\n\
             set out to out & POSIX path of f & linefeed\n\
             end repeat\n\
             return out"
        }
        Pick::Folder => "return POSIX path of (choose folder with prompt \"Choose a folder of music\")",
    };
    let mut c = std::process::Command::new("osascript");
    c.args(["-e", script]);
    Some(Box::new(move || run(c)))
}

#[cfg(windows)]
fn chooser(pick: Pick) -> Option<Chooser> {
    Some(match pick {
        Pick::Files => Box::new(windows::files),
        Pick::Folder => Box::new(windows::folder),
    })
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
    use windows_sys::Win32::UI::Shell::{BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, SHBrowseForFolderW, SHGetPathFromIDListW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn path(units: &[u16]) -> PathBuf {
        PathBuf::from(OsString::from_wide(units))
    }

    pub fn files() -> Vec<PathBuf> {
        let patterns: Vec<String> = cstlo_audio::stream::EXTENSIONS.iter().map(|e| format!("*.{e}")).chain(["*.m3u".into(), "*.m3u8".into()]).collect();
        // name and pattern pairs, each ended by a zero, and one more zero at the end
        let filter: Vec<u16> = wide("Music").into_iter().chain(wide(&patterns.join(";"))).chain(wide("All files")).chain(wide("*.*")).chain([0]).collect();
        let title = wide("Choose music");
        let mut answer = vec![0u16; 1 << 16];
        // SAFETY: every pointer is to a buffer that outlives the call, with its true length given
        unsafe {
            let mut ask: OPENFILENAMEW = std::mem::zeroed();
            ask.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ask.lpstrFilter = filter.as_ptr();
            ask.lpstrTitle = title.as_ptr();
            ask.lpstrFile = answer.as_mut_ptr();
            ask.nMaxFile = answer.len() as u32;
            ask.Flags = OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
            if GetOpenFileNameW(&mut ask) == 0 {
                return vec![];
            }
        }
        // one file comes as its path; several as the folder, then each name, separated by zeros
        let parts: Vec<&[u16]> = answer.split(|&u| u == 0).take_while(|p| !p.is_empty()).collect();
        match parts.split_first() {
            Some((only, [])) => vec![path(only)],
            Some((folder, names)) => names.iter().map(|n| path(folder).join(path(n))).collect(),
            None => vec![],
        }
    }

    pub fn folder() -> Vec<PathBuf> {
        let title = wide("Choose a folder of music");
        let mut name = [0u16; 260];
        let mut chosen = vec![0u16; 32768];
        // SAFETY: the buffers outlive the calls and are as large as each call is documented to need; the id list the
        // shell hands back is freed with the allocator it came from
        unsafe {
            let started = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
            let mut ask: BROWSEINFOW = std::mem::zeroed();
            ask.pszDisplayName = name.as_mut_ptr();
            ask.lpszTitle = title.as_ptr();
            ask.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
            let list = SHBrowseForFolderW(&ask);
            let ok = !list.is_null() && SHGetPathFromIDListW(list, chosen.as_mut_ptr()) != 0;
            if !list.is_null() {
                CoTaskMemFree(list as _);
            }
            if started {
                CoUninitialize();
            }
            if !ok {
                return vec![];
            }
        }
        let end = chosen.iter().position(|&u| u == 0).unwrap_or(chosen.len());
        vec![path(&chosen[..end])]
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn answers_are_one_path_a_line_and_a_cancel_is_nothing() {
        assert_eq!(lines(b"/a b/c.mp3\n/d.flac\n"), [PathBuf::from("/a b/c.mp3"), PathBuf::from("/d.flac")]);
        let mut said = std::process::Command::new("printf");
        said.arg("/x.mp3\n");
        assert_eq!(run(said), [PathBuf::from("/x.mp3")]);
        assert!(run(std::process::Command::new("false")).is_empty());
        assert!(run(std::process::Command::new("no-such-program-here")).is_empty());
    }
}
