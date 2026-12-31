//! Long exports in short parts. A video chip can give up (the computer slept, another program took
//! it), a drive can fall asleep: then only that part is made again, not the whole video. What was
//! made is kept if an export fails or the app is closed, and the same export goes on from there.
use crate::deliver::Deliver;
use crate::edit::{chip_ready, no_chip, picture_args, run_with_progress};
use crate::ffmpeg::{self, Tools};
use crate::Error;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// The longest a part is, in seconds.
pub const LONGEST: f64 = 40.0;

/// Wait a little; false = the export was stopped meanwhile.
fn pause(secs: f64, cancel: &AtomicBool) -> bool {
    let end = std::time::Instant::now() + Duration::from_secs_f64(secs);
    while std::time::Instant::now() < end {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}
/// How long to wait before each new try. Shorter in tests.
fn waits() -> [f64; 3] {
    if std::env::var_os("JOSHGRADE_QUICK").is_some() { [0.05, 0.1, 0.2] } else { [1.0, 5.0, 15.0] }
}

/// The picture's encoder for one export: the same for every part, so that they join as they are.
pub struct Encoder<'a> {
    tools: &'a Tools,
    d: Deliver,
    size: (u32, u32),
    fps: f64,
    args: Vec<String>,
    chip: bool,
}

impl<'a> Encoder<'a> {
    pub fn new(tools: &'a Tools, d: &Deliver, size: (u32, u32), fps: f64) -> Encoder<'a> {
        let args = picture_args(tools, d, size.0, size.1, fps);
        Encoder { tools, d: d.clone(), size, fps, chip: Self::is_chip(&args), args }
    }
    /// With settings of its own (a quick preview).
    pub fn with(tools: &'a Tools, args: Vec<String>) -> Encoder<'a> {
        Encoder { tools, d: Deliver::default(), size: (0, 0), fps: 0.0, args, chip: false }
    }
    fn is_chip(args: &[String]) -> bool {
        args.get(1).is_some_and(|a| ["videotoolbox", "nvenc", "amf", "qsv"].iter().any(|c| a.contains(c)))
    }
    pub fn args(&self) -> &[String] {
        &self.args
    }
    /// The processor's settings for the same choice.
    fn by_hand(&self) -> Vec<String> {
        no_chip(|| picture_args(self.tools, &Deliver { chip: self.d.chip, ..self.d.clone() }, self.size.0, self.size.1, self.fps))
    }

    /// Run `base` + the encoder's settings + `tail`. If it fails it is tried again after a moment;
    /// if the chip turns out to be gone, the processor takes over from this part on.
    pub fn run(&mut self, base: &Command, tail: &[String], secs: f64, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<(), Error> {
        let mut last = None;
        for wait in [0.0].into_iter().chain(waits()) {
            if wait > 0.0 && !pause(wait, cancel) {
                return Err(Error::Cancelled);
            }
            // the second failure in a row with the chip: is it still there?
            if last.is_some() && wait > waits()[0] && self.chip && !chip_ready(self.tools, &self.args, self.size, self.fps) {
                (self.args, self.chip) = (self.by_hand(), false);
            }
            let mut c = ffmpeg::command(&self.tools.ffmpeg);
            c.args(base.get_args());
            if let Some(d) = base.get_current_dir() {
                c.current_dir(d);
            }
            c.args(&self.args).args(tail);
            match run_with_progress(c, secs, cancel, progress) {
                Err(Error::Other(e)) if !e.contains("No space left") => last = Some(Error::Other(e)),
                r => return r,
            }
        }
        // a chip that passes its test and still can't do this part: the processor has the last word
        if self.chip {
            (self.args, self.chip) = (self.by_hand(), false);
            return self.run(base, tail, secs, cancel, progress);
        }
        Err(last.unwrap_or(Error::Cancelled))
    }
}

/// Anything without a picture (sound, joining): tried again after a moment, too.
pub fn again(cancel: &AtomicBool, mut f: impl FnMut() -> Result<(), Error>) -> Result<(), Error> {
    let mut last = f();
    for wait in waits() {
        match &last {
            Err(Error::Other(e)) if !e.contains("No space left") => {}
            Err(Error::Io(_)) => {}
            _ => return last,
        }
        if !pause(wait, cancel) {
            return Err(Error::Cancelled);
        }
        last = f();
    }
    last
}

// ------------------------------------------------------------------ the folder the parts are in

/// Folders that an export is working in right now.
static BUSY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// Where the app writes down which folders were kept (see `kept_in`).
static KEPT: Mutex<Option<PathBuf>> = Mutex::new(None);

pub struct Work {
    pub dir: PathBuf,
    keep: bool,
}
impl Work {
    /// Beside the result, not on a small system disk. The same export (`what` says everything
    /// about it) finds the parts it made before.
    pub fn open(beside: &Path, what: &str) -> std::io::Result<Work> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        what.hash(&mut h);
        env!("CARGO_PKG_VERSION").hash(&mut h);
        std::fs::create_dir_all(beside)?;
        sweep(beside);
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let dir = (0..).map(|n| beside.join(format!(".joshgrade-{:016x}{}", h.finish(), if n > 0 { format!("-{n}") } else { String::new() }))).find(|d| !busy.contains(d)).unwrap();
        std::fs::create_dir_all(&dir)?;
        busy.push(dir.clone());
        drop(busy);
        let w = Work { dir, keep: false };
        w.note();
        Ok(w)
    }
    /// The export failed: what was made stays for the next try.
    pub fn keep(&mut self) {
        self.keep = true;
    }
    /// Written down from the start: if the app is closed in the middle, the folder stays too.
    fn note(&self) {
        if let Some(f) = KEPT.lock().unwrap().as_ref() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::File::options().create(true).append(true).open(f) {
                let _ = writeln!(f, "{}", self.dir.display());
            }
        }
    }
    /// The encoder the next parts are made with. If others were made with another one (the chip was
    /// lost in between), they can't be joined as they are.
    pub fn encoder(&self, args: &[String]) -> std::io::Result<()> {
        let (f, now) = (self.dir.join("encoder"), args.join(" "));
        if std::fs::read_to_string(&f).is_ok_and(|was| was != now) {
            std::fs::write(self.dir.join("mixed"), "")?;
        }
        std::fs::write(f, now)
    }
    pub fn mixed(&self) -> bool {
        self.dir.join("mixed").exists()
    }
    /// A part that was finished before.
    pub fn has(&self, name: &str) -> bool {
        std::fs::metadata(self.dir.join(name)).is_ok_and(|m| m.len() > 0)
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
        BUSY.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| *d != self.dir);
    }
}
const DAYS: u64 = 2;
fn old(d: &Path) -> bool {
    std::fs::metadata(d).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > DAYS * 86400)
}
fn ours(d: &Path) -> bool {
    d.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".joshgrade-")) && d.is_dir()
}
/// Parts nobody came back for within two days.
fn sweep(beside: &Path) {
    let busy = BUSY.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for d in std::fs::read_dir(beside).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| ours(d) && old(d) && !busy.contains(d)) {
        let _ = std::fs::remove_dir_all(d);
    }
}
/// Once when the app starts: remember kept folders in this file, and remove the old ones.
pub fn kept_in(file: PathBuf) {
    let all = std::fs::read_to_string(&file).unwrap_or_default();
    let mut left: Vec<&str> = Vec::new();
    for l in all.lines() {
        let d = Path::new(l);
        if ours(d) && old(d) {
            let _ = std::fs::remove_dir_all(d);
        } else if d.is_dir() && !left.contains(&l) {
            left.push(l);
        }
    }
    let _ = if left.is_empty() { std::fs::remove_file(&file) } else { std::fs::write(&file, left.join("\n") + "\n") };
    *KEPT.lock().unwrap() = Some(file);
}

// ------------------------------------------------------------------ room, and reasons in plain words

/// Bytes free where this folder is.
pub fn free(dir: &Path) -> Option<u64> {
    let dir = dir.ancestors().find(|d| d.is_dir())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(dir: *const u16, mine: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        }
        let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut mine = 0u64;
        // SAFETY: a string that ends in 0 and a number to fill, both alive during the call
        return (unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut mine, std::ptr::null_mut(), std::ptr::null_mut()) } != 0).then_some(mine);
    }
    #[cfg(not(windows))]
    {
        let o = Command::new("df").args(["-Pk"]).arg(dir).output().ok()?;
        let t = String::from_utf8_lossy(&o.stdout).into_owned();
        // names of drives can have spaces: count from the column with the percentage
        let line: Vec<&str> = t.lines().last()?.split_whitespace().collect();
        let p = line.iter().position(|x| x.ends_with('%') && x.len() > 1)?;
        line.get(p.checked_sub(1)?)?.parse::<u64>().ok().map(|k| k * 1024)
    }
}

/// Why an export really failed, for the person who waited for it.
pub fn explain(e: Error, out: &Path, sources: &[&str], kept: bool) -> Error {
    let Error::Other(why) = e else { return e };
    let dir = out.parent().unwrap_or(Path::new("."));
    let gone = sources.iter().find(|s| !s.is_empty() && !Path::new(s).exists());
    let why = if why.contains("No space left") || free(dir).is_some_and(|f| f < 60_000_000) {
        "The drive you are saving to is full. Make room, or choose another drive.".to_string()
    } else if !dir.is_dir() {
        "The folder you are saving to can't be reached any more. Is its drive still plugged in?".into()
    } else if let Some(g) = gone {
        format!("“{}” can't be reached any more. Is its drive still plugged in?", ffmpeg::file_name(Path::new(g)))
    } else {
        why
    };
    Error::Other(if kept { format!("{why} What was made so far is kept for two days: export it again with the same settings and it goes on from there.") } else { why })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn free_room_is_known() {
        let f = free(&std::env::temp_dir().join("not/there/yet")).unwrap();
        assert!(f > 1_000_000 && f < 1 << 52, "{f}");
    }
    #[test]
    fn parts_are_found_again_and_old_ones_go() {
        let d = std::env::temp_dir().join(format!("jg-parts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let first = {
            let mut w = Work::open(&d, "a").unwrap();
            std::fs::write(w.dir.join("v0.mp4"), "x").unwrap();
            // the same one at the same time has its own folder
            assert_ne!(Work::open(&d, "a").unwrap().dir, w.dir);
            w.keep();
            w.dir.clone()
        };
        let w = Work::open(&d, "a").unwrap();
        assert!(w.dir == first && w.has("v0.mp4") && !w.has("v1.mp4"));
        assert!(!Work::open(&d, "b").unwrap().has("v0.mp4"));
        drop(w);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "finished: nothing is left");
        // written down, and removed when nobody comes back
        let list = d.join("kept.txt");
        kept_in(list.clone());
        let mut w = Work::open(&d, "c").unwrap();
        w.keep();
        let c = w.dir.clone();
        drop(w);
        assert!(std::fs::read_to_string(&list).unwrap().contains(".joshgrade-"));
        kept_in(list.clone());
        assert!(c.is_dir(), "not yet");
        #[cfg(unix)]
        {
            assert!(Command::new("touch").args(["-t", "202001010000"]).arg(&c).status().unwrap().success());
            kept_in(list.clone());
            assert!(!c.is_dir() && !list.exists());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
