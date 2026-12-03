//! Starting Isobar with the computer: a `Run` entry in the registry on
//! Windows, an autostart file on Linux desktops. The entry runs this program
//! with `--start-delay N` to wait N seconds first, so the computer can
//! finish starting up.
//!
//! The entry itself is the setting (it belongs to this computer, and the
//! settings file may be shared with another), so nothing is kept in
//! `settings.json`.

use std::path::PathBuf;

/// The choices of delay, in seconds.
pub const DELAYS: [u32; 5] = [0, 30, 60, 120, 300];

/// The longest wait `--start-delay` will honour.
const MAX_DELAY: u32 = 900;

/// Whether Isobar starts with the computer, and after how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Start {
    pub on: bool,
    pub delay: u32,
}

/// What the option is called here.
pub fn label() -> &'static str {
    if cfg!(windows) {
        "Start with Windows"
    } else {
        "Start when I log in"
    }
}

/// The delay asked for on the command line, if any.
pub fn delay_arg() -> Option<u32> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == "--start-delay")
        .and_then(|k| args.get(k + 1))
        .and_then(|n| n.parse::<u32>().ok())
        .map(|n| n.min(MAX_DELAY))
}

/// The command the entry runs: this program, with the delay.
fn command(delay: u32) -> Result<String, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("couldn't find Isobar's program file: {e}"))?;
    let mut c = format!("\"{}\"", exe.display());
    if delay > 0 {
        c.push_str(&format!(" --start-delay {delay}"));
    }
    Ok(c)
}

/// The delay written in an entry's command.
fn delay_in(command: &str) -> u32 {
    let mut words = command.split_whitespace();
    while let Some(w) = words.next() {
        if w == "--start-delay" {
            return words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        }
    }
    0
}

/// Whether Isobar is set to start with the computer.
pub fn get() -> Start {
    match imp::read() {
        Some(c) => Start {
            on: true,
            delay: delay_in(&c),
        },
        None => Start::default(),
    }
}

/// Turn starting with the computer on or off.
pub fn set(start: Start) -> Result<(), String> {
    if start.on {
        imp::write(&command(start.delay)?)
    } else {
        imp::remove()
    }
}

/// Point an existing entry at this copy of the program, so a new version
/// saved somewhere else still starts. Called at each start.
pub fn refresh() {
    let now = get();
    if !now.on {
        return;
    }
    if let Ok(c) = command(now.delay) {
        if imp::read().as_deref() != Some(c.as_str()) {
            let _ = imp::write(&c);
        }
    }
}

/// Holds a lock while Isobar runs, so a delayed start can tell that Isobar
/// is already open (started by hand while it waited) and step aside.
pub struct Running(#[allow(dead_code)] Option<std::fs::File>);

fn lock_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("app.isobar.desktop").join("running.lock"))
}

/// Take the lock. Returns None if another Isobar holds it.
pub fn running() -> Option<Running> {
    let Some(path) = lock_file() else {
        return Some(Running(None));
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
    else {
        return Some(Running(None));
    };
    match file.try_lock() {
        Ok(()) => Some(Running(Some(file))),
        Err(std::fs::TryLockError::WouldBlock) => None,
        // A file system without locks: carry on.
        Err(_) => Some(Running(None)),
    }
}

#[cfg(all(windows, not(test)))]
mod imp {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Isobar";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read() -> Option<String> {
        let (key, name) = (wide(KEY), wide(NAME));
        let mut size: u32 = 0;
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if r != ERROR_SUCCESS || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    pub fn write(command: &str) -> Result<(), String> {
        let (key, name, value) = (wide(KEY), wide(NAME), wide(command));
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "Windows wouldn't add Isobar to the start-up list (error {r})"
            ))
        }
    }

    pub fn remove() -> Result<(), String> {
        let (key, name) = (wide(KEY), wide(NAME));
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        // Error 2: it wasn't there.
        if r == ERROR_SUCCESS || r == 2 {
            Ok(())
        } else {
            Err(format!(
                "Windows wouldn't take Isobar off the start-up list (error {r})"
            ))
        }
    }
}

#[cfg(all(not(windows), not(test)))]
mod imp {
    //! An XDG autostart file, which GNOME, KDE, Xfce, Cinnamon and the rest
    //! run at login.
    use std::path::PathBuf;

    fn file() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("autostart").join("isobar.desktop"))
    }

    pub fn read() -> Option<String> {
        let text = std::fs::read_to_string(file()?).ok()?;
        // A desktop that turned the entry off leaves the file in place.
        if text.lines().any(|l| l.trim() == "Hidden=true") {
            return None;
        }
        text.lines()
            .find_map(|l| l.strip_prefix("Exec="))
            .map(str::to_string)
    }

    pub fn write(command: &str) -> Result<(), String> {
        let path = file().ok_or("no settings folder to put the start-up entry in")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
        }
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=Isobar\nComment=Weather station companion for Cumulus MX\nExec={command}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
        );
        std::fs::write(&path, text).map_err(|e| format!("couldn't write {}: {e}", path.display()))
    }

    pub fn remove() -> Result<(), String> {
        let Some(path) = file() else { return Ok(()) };
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("couldn't remove {}: {e}", path.display())),
        }
    }
}

// Tests never touch the real start-up list.
#[cfg(test)]
mod imp {
    use std::cell::RefCell;
    thread_local! { static ENTRY: RefCell<Option<String>> = const { RefCell::new(None) }; }
    pub fn read() -> Option<String> {
        ENTRY.with(|e| e.borrow().clone())
    }
    pub fn write(command: &str) -> Result<(), String> {
        ENTRY.with(|e| *e.borrow_mut() = Some(command.to_string()));
        Ok(())
    }
    pub fn remove() -> Result<(), String> {
        ENTRY.with(|e| *e.borrow_mut() = None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_entry() {
        assert_eq!(get(), Start::default());
        set(Start {
            on: true,
            delay: 60,
        })
        .unwrap();
        assert_eq!(
            get(),
            Start {
                on: true,
                delay: 60
            }
        );
        assert!(imp::read().unwrap().ends_with(" --start-delay 60"));
        set(Start { on: true, delay: 0 }).unwrap();
        assert_eq!(get(), Start { on: true, delay: 0 });
        assert!(!imp::read().unwrap().contains("--start-delay"));
        set(Start {
            on: false,
            delay: 300,
        })
        .unwrap();
        assert_eq!(get(), Start::default());
        assert_eq!(
            delay_in("\"C:\\Program Files\\isobar.exe\" --start-delay 300"),
            300
        );
    }
}
