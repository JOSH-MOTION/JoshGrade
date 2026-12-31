//! The computer stays awake while something is being exported: when it falls asleep the video chip
//! and external drives go away under the work. (Closing a laptop's lid still puts it to sleep.)
use std::sync::Mutex;

static HELD: Mutex<(usize, Option<Holder>)> = Mutex::new((0, None));

/// Awake until this is dropped.
pub struct Awake;
impl Awake {
    pub fn hold() -> Awake {
        let mut h = HELD.lock().unwrap_or_else(|e| e.into_inner());
        h.0 += 1;
        if h.1.is_none() {
            h.1 = Holder::start();
        }
        Awake
    }
}
impl Drop for Awake {
    fn drop(&mut self) {
        let mut h = HELD.lock().unwrap_or_else(|e| e.into_inner());
        h.0 -= 1;
        if h.0 == 0 {
            if let Some(x) = h.1.take() {
                x.stop();
            }
        }
    }
}

#[cfg(target_os = "macos")]
struct Holder(std::process::Child);
#[cfg(target_os = "macos")]
impl Holder {
    /// Apple's own tool. It ends with this app, whatever happens to the app.
    fn start() -> Option<Holder> {
        std::process::Command::new("/usr/bin/caffeinate").args(["-i", "-m", "-s", "-w", &std::process::id().to_string()]).spawn().ok().map(Holder)
    }
    fn stop(mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
struct Holder(std::sync::mpsc::Sender<()>);
#[cfg(windows)]
impl Holder {
    /// Windows asks each thread, for as long as the thread lives.
    fn start() -> Option<Holder> {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        const CONTINUOUS: u32 = 0x8000_0000;
        const SYSTEM_REQUIRED: u32 = 1;
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            // SAFETY: takes a number and changes nothing in this program
            unsafe { SetThreadExecutionState(CONTINUOUS | SYSTEM_REQUIRED) };
            let _ = rx.recv(); // until `stop`, or the sender is gone
            unsafe { SetThreadExecutionState(CONTINUOUS) };
        });
        Some(Holder(tx))
    }
    fn stop(self) {
        let _ = self.0.send(());
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
struct Holder;
#[cfg(not(any(windows, target_os = "macos")))]
impl Holder {
    fn start() -> Option<Holder> {
        None
    }
    fn stop(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn held_as_long_as_somebody_works() {
        let a = Awake::hold();
        let b = Awake::hold();
        drop(a);
        assert_eq!(HELD.lock().unwrap().0, 1);
        #[cfg(target_os = "macos")]
        {
            let pid = HELD.lock().unwrap().1.as_ref().unwrap().0.id().to_string();
            let said = || String::from_utf8_lossy(&std::process::Command::new("pmset").args(["-g", "assertions"]).output().unwrap().stdout).contains(&format!("pid {pid}(caffeinate)"));
            std::thread::sleep(std::time::Duration::from_millis(700));
            assert!(said(), "the Mac knows about it");
            drop(b);
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(!said());
            return;
        }
        #[allow(unreachable_code)]
        {
            drop(b);
            assert!(HELD.lock().unwrap().1.is_none());
        }
    }
}
