//! Finding files again after their folder was moved, renamed, copied to another drive, or the
//! drive got another name or letter. Cameras use the same names over and over (C0001.MP4), so a
//! name alone is not enough: the folders above it must agree, or the size must.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Deserialize)]
pub struct Lost {
    pub path: String,
    /// Its size when the project was last saved, if that is known.
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Found {
    pub path: String,
    pub to: Option<String>,
    /// It is that file, as far as can be known. If not, `why` says what is in doubt.
    pub sure: bool,
    pub why: Option<&'static str>,
}
pub const OTHER_SIZE: &str = "size";
pub const SEVERAL: &str = "several";

/// The parts of a path, whichever computer it was written on.
fn parts(p: &str) -> Vec<&str> {
    p.split(['/', '\\']).filter(|x| !x.is_empty() && !(x.len() == 2 && x.ends_with(':'))).collect()
}
fn size(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len())
}
/// How many names agree, from the end.
fn agree(a: &[&str], b: &str) -> usize {
    parts(b).iter().rev().zip(a.iter().rev()).take_while(|(x, y)| x.to_lowercase() == y.to_lowercase()).count()
}

/// Every file below the places, by its name in small letters.
fn walk(places: &[PathBuf], depth: usize, most: usize, stop: &AtomicBool, seen: &mut dyn FnMut(usize)) -> HashMap<String, Vec<PathBuf>> {
    let mut m: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut n = 0;
    let mut todo: std::collections::VecDeque<(PathBuf, usize)> = places.iter().map(|p| (p.clone(), 0)).collect();
    while let Some((d, at)) = todo.pop_front() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if stop.load(Ordering::Relaxed) || n >= most {
                return m;
            }
            n += 1;
            if n % 500 == 0 {
                seen(n);
            }
            let name = e.file_name().to_string_lossy().into_owned();
            // hidden things, bins, and the system's own folders
            if name.starts_with(['.', '$']) || name == "System Volume Information" {
                continue;
            }
            // (links to folders are not followed: they can go round in circles)
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() && at < depth {
                todo.push_back((e.path(), at + 1));
            } else if t.is_file() || t.is_symlink() && e.path().is_file() {
                m.entry(name.to_lowercase()).or_default().push(e.path());
            }
        }
    }
    m
}

/// Look for `lost` in the places. `deep`: through all the folders in them; otherwise only where
/// the old folders would be. `seen` is told how many files were looked at.
pub fn find(lost: &[Lost], places: &[PathBuf], deep: bool, stop: &AtomicBool, seen: &mut dyn FnMut(usize)) -> Vec<Found> {
    // the folder above the chosen one counts too: one camera's folder was chosen, the other is beside it
    let mut roots: Vec<PathBuf> = Vec::new();
    for p in places {
        for a in p.ancestors().take(if deep { 3 } else { 1 }).filter(|a| a.parent().is_some() || a == p) {
            if !roots.iter().any(|r| r == a) {
                roots.push(a.to_path_buf());
            }
        }
    }
    let mut index: Option<HashMap<String, Vec<PathBuf>>> = None;
    let mut moved: HashMap<String, PathBuf> = HashMap::new(); // old folder -> where its files are now
    lost.iter()
        .map(|l| {
            let none = Found { path: l.path.clone(), to: None, sure: false, why: None };
            let v = parts(&l.path);
            let Some(name) = v.last() else { return none };
            let dir = l.path[..l.path.len() - name.len()].to_string();
            let yes = |p: &Path| Found { to: Some(p.to_string_lossy().into_owned()), sure: true, ..none.clone() };
            let same = |p: &Path| size(p).is_some_and(|s| l.size.is_none_or(|w| w == s));
            if let Some(p) = moved.get(&dir).map(|d| d.join(name)).filter(|p| same(p)) {
                return yes(&p);
            }
            for k in (1..=v.len()).rev() {
                // only the name agrees and the size isn't known: that says little outside the chosen folder
                if k == 1 && l.size.is_none() && !deep {
                    break;
                }
                let tail: PathBuf = v[v.len() - k..].iter().collect();
                for r in roots.iter().take(if k == 1 && l.size.is_none() { places.len() } else { usize::MAX }) {
                    let p = r.join(&tail);
                    if same(&p) && p != Path::new(&l.path) {
                        moved.insert(dir, p.parent().unwrap_or(r).to_path_buf());
                        return yes(&p);
                    }
                }
            }
            if !deep {
                return none;
            }
            let all = index.get_or_insert_with(|| walk(places, 14, 600_000, stop, seen));
            let Some(hits) = all.get(&name.to_lowercase()) else { return none };
            let best = |c: Vec<&PathBuf>| -> Option<(PathBuf, bool)> {
                let top = c.iter().map(|p| agree(&v, &p.to_string_lossy())).max()?;
                let t: Vec<_> = c.into_iter().filter(|p| agree(&v, &p.to_string_lossy()) == top).collect();
                Some((t[0].clone(), t.len() == 1))
            };
            if l.size.is_some() {
                // the same name and the same size: a copy is as good as the file itself
                if let Some((p, _)) = best(hits.iter().filter(|p| same(p)).collect()) {
                    moved.insert(dir, p.parent().map(Path::to_path_buf).unwrap_or_default());
                    return yes(&p);
                }
                return best(hits.iter().collect()).map_or(none.clone(), |(p, _)| Found { sure: false, why: Some(OTHER_SIZE), ..yes(&p) });
            }
            match best(hits.iter().collect()) {
                Some((p, true)) => {
                    moved.insert(dir, p.parent().map(Path::to_path_buf).unwrap_or_default());
                    yes(&p)
                }
                Some((p, false)) => Found { sure: false, why: Some(SEVERAL), ..yes(&p) },
                None => none,
            }
        })
        .collect()
}

/// Drives and cards that are plugged in now.
pub fn drives() -> Vec<PathBuf> {
    let inside = |d: &str| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    if cfg!(target_os = "macos") {
        inside("/Volumes")
    } else if cfg!(windows) {
        ('C'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).filter(|p| p.is_dir()).collect()
    } else {
        ["/media", "/run/media"].iter().flat_map(|d| inside(d)).flat_map(|p| inside(&p.to_string_lossy())).chain(inside("/mnt")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn dir(n: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("jg-find-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn put(d: &Path, p: &str, bytes: usize) -> String {
        let f = d.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, vec![7u8; bytes]).unwrap();
        f.to_string_lossy().into_owned()
    }
    fn go(l: &[(&str, Option<u64>)], places: &[&Path], deep: bool) -> Vec<Found> {
        let l: Vec<Lost> = l.iter().map(|(p, s)| Lost { path: p.to_string(), size: *s }).collect();
        find(&l, &places.iter().map(|p| p.to_path_buf()).collect::<Vec<_>>(), deep, &AtomicBool::new(false), &mut |_| {})
    }
    fn to(f: &Found) -> (Option<&str>, bool, Option<&str>) {
        (f.to.as_deref(), f.sure, f.why)
    }

    #[test]
    fn two_cameras_with_the_same_file_names() {
        let d = dir("cams");
        let a = put(&d.0, "New drive/Wedding/cam A/C0001.MP4", 10);
        let b = put(&d.0, "New drive/Wedding/cam B/C0001.MP4", 20);
        let old = ["/Volumes/Old/Wedding/cam A/C0001.MP4", "/Volumes/Old/Wedding/cam B/C0001.MP4"];
        for size in [false, true] {
            let l = [(old[0], size.then_some(10)), (old[1], size.then_some(20))];
            // the drive, the folder of the shoot, or only one camera's folder
            for at in ["New drive", "New drive/Wedding", "New drive/Wedding/cam B"] {
                let r = go(&l, &[&d.0.join(at)], true);
                assert_eq!((to(&r[0]), to(&r[1])), ((Some(&a[..]), true, None), (Some(&b[..]), true, None)), "{at}, sizes known: {size}");
            }
        }
    }

    #[test]
    fn a_renamed_folder_and_what_is_in_doubt() {
        let d = dir("names");
        let a = put(&d.0, "x/one/IMG_1.CR3", 10);
        put(&d.0, "x/two/IMG_1.CR3", 11);
        let c = put(&d.0, "x/deep/er/song.wav", 5);
        put(&d.0, "x/.hidden/gone.mov", 5);
        let r = go(&[("/old/IMG_1.CR3", Some(10)), ("/older/IMG_1.CR3", None), ("/old/IMG_1.CR3", Some(99)), ("C:\\Users\\me\\Song.WAV", None), ("/old/gone.mov", None)], &[&d.0.join("x")], true);
        assert_eq!(to(&r[0]), (Some(&a[..]), true, None), "the size says which");
        assert_eq!((r[1].sure, r[1].why), (false, Some(SEVERAL)));
        assert_eq!((r[2].sure, r[2].why), (false, Some(OTHER_SIZE)));
        assert_eq!(to(&r[3]), (Some(&c[..]), true, None), "from a Windows computer, other letters");
        assert_eq!(to(&r[4]), (None, false, None));
        // its neighbour was found in this folder, so it is there too
        assert!(go(&[("/old/IMG_1.CR3", Some(10)), ("/old/IMG_1.CR3", None)], &[&d.0.join("x")], true)[1].sure);
    }

    #[test]
    fn without_asking_only_what_is_certain() {
        let d = dir("quick");
        let a = put(&d.0, "Shoot/cam A/C0001.MP4", 10);
        put(&d.0, "C0002.MP4", 10);
        let r = go(&[("/Volumes/Card/Shoot/cam A/C0001.MP4", None), ("/Volumes/Card/Shoot/cam A/C0002.MP4", None), ("/Volumes/Card/Shoot/cam A/C0002.MP4", Some(10)), ("/Volumes/Card/Shoot/cam A/C0001.MP4", Some(11))], &[&d.0], false);
        assert_eq!(to(&r[0]), (Some(&a[..]), true, None));
        assert_eq!(r[1].to, None, "a name alone is not enough");
        assert!(r[2].sure);
        assert_eq!(r[3].to, None, "another size is another file");
    }

    #[test]
    fn it_stops() {
        let d = dir("stop");
        put(&d.0, "a/b.mov", 1);
        let r = find(&[Lost { path: "/q/zz/b.mov".into(), size: Some(9) }], &[d.0.clone()], true, &AtomicBool::new(true), &mut |_| {});
        assert_eq!(r[0].to, None);
    }
}
