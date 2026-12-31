//! Projects: everything about one piece of work in one file (`Sunday service.joshgrade`), to save,
//! put away and open again. The videos and photos themselves stay where they are; a project only
//! says which ones, and what was done with them.
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Emitter, Manager};

pub const EXT: &str = "joshgrade";
/// Work left without saving is still kept, this many times.
const ASIDE: usize = 10;
/// The parts of the work that belong to a project. The rest (panel sizes) belongs to the app.
const PARTS: [&str; 6] = ["place", "video", "edit", "timeline", "trailer", "project"];

/// A project that was double-clicked or given on the command line, until the screen asks for it.
#[derive(Default)]
pub struct Asked(pub Mutex<Option<String>>);

pub fn is_project(p: &str) -> bool {
    Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT))
}

/// Someone opened a project from outside the app.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn ask(app: &AppHandle, path: String) {
    *app.state::<Asked>().0.lock().unwrap() = Some(path);
    let _ = app.emit("open-project", ());
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[tauri::command]
pub fn project_asked(app: AppHandle) -> Option<String> {
    app.state::<Asked>().0.lock().unwrap().take()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Write next to the file and swap, so a crash or a full disk never leaves half a project.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let r = std::fs::write(&tmp, text).and_then(|_| std::fs::File::open(&tmp)?.sync_all()).and_then(|_| std::fs::rename(&tmp, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Where projects go unless another folder is chosen: Documents, "JoshGrade Projects".
#[tauri::command]
pub async fn project_home(app: AppHandle) -> Result<String, String> {
    let d = app.path().document_dir().or_else(|_| app.path().home_dir()).map_err(|e| e.to_string())?.join("JoshGrade Projects");
    blocking(move || {
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d.to_string_lossy().into_owned())
    })
    .await
}

fn read(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("“{name}” isn't there any more. It was moved, renamed or deleted, or its drive isn't plugged in."),
        std::io::ErrorKind::InvalidData => format!("“{name}” isn't a JoshGrade project."),
        _ => format!("Couldn't open “{name}”: {e}"),
    })?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| format!("“{name}” is damaged or isn't a JoshGrade project."))?;
    if v["app"] != "JoshGrade" || !v["parts"].is_object() {
        return Err(format!("“{name}” isn't a JoshGrade project."));
    }
    if v["v"].as_u64().unwrap_or(0) > 1 {
        return Err(format!("“{name}” was made by a newer JoshGrade. Update the app to open it."));
    }
    Ok(text)
}

#[tauri::command]
pub async fn project_read(path: String) -> Result<String, String> {
    blocking(move || read(Path::new(&path))).await
}

#[tauri::command]
pub async fn project_write(path: String, json: String) -> Result<(), String> {
    blocking(move || write_whole(Path::new(&path), &json).map_err(|e| format!("Couldn't save the project: {e}"))).await
}

fn aside_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("not-saved"))
}

fn set_aside(d: &Path, name: &str, json: &str, stamp: u128) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).take(60).collect();
    write_whole(&d.join(format!("{stamp:013} {clean}.{EXT}")), json)?;
    let mut all: Vec<_> = std::fs::read_dir(d)?.flatten().map(|e| e.path()).filter(|p| is_project(&p.to_string_lossy())).collect();
    all.sort();
    for old in all.iter().rev().skip(ASIDE) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// "Don't save" was chosen: keep a copy anyway, for a change of mind.
#[tauri::command]
pub async fn project_aside(app: AppHandle, name: String, json: String) -> Result<(), String> {
    let d = aside_dir(&app)?;
    blocking(move || set_aside(&d, &name, &json, UNIX_EPOCH.elapsed().map(|t| t.as_millis()).unwrap_or(0)).map_err(|e| e.to_string())).await
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Entry {
    path: String,
    name: String,
    /// Last saved, milliseconds since 1970.
    when: u64,
    /// Left without saving.
    aside: bool,
}

fn entry(p: &Path, aside: bool) -> Option<Entry> {
    let when = std::fs::metadata(p).ok().filter(|m| m.is_file())?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    let name = if aside { stem.split_once(' ').map_or(stem.clone(), |x| x.1.to_string()) } else { stem };
    Some(Entry { path: p.to_string_lossy().into_owned(), name, when, aside })
}

/// Previous projects, newest first: those opened lately and the others beside them.
fn list(recent: &[String], aside: Option<&Path>) -> Vec<Entry> {
    let inside = |d: &Path| std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).filter(|p| is_project(&p.to_string_lossy()) && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect::<Vec<_>>()).unwrap_or_default();
    let mut paths: Vec<PathBuf> = recent.iter().map(PathBuf::from).collect();
    let mut folders: Vec<PathBuf> = paths.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
    folders.sort();
    folders.dedup();
    paths.extend(folders.iter().flat_map(|d| inside(d)));
    paths.sort();
    paths.dedup();
    let mut all: Vec<Entry> = paths.iter().filter_map(|p| entry(p, false)).collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.when));
    let mut left: Vec<Entry> = aside.map(inside).unwrap_or_default().iter().filter_map(|p| entry(p, true)).collect();
    left.sort_by_key(|e| std::cmp::Reverse(e.when));
    all.extend(left);
    all
}

#[tauri::command]
pub async fn project_list(app: AppHandle, recent: Vec<String>) -> Result<Vec<Entry>, String> {
    let d = aside_dir(&app).ok();
    blocking(move || Ok(list(&recent, d.as_deref()))).await
}

/// Put another project's work in place of the present one. All of it or nothing: the new folder is
/// made first and then takes the place of the old.
fn swap(work: &Path, parts: &HashMap<String, String>) -> std::io::Result<()> {
    let (new, old) = (work.with_file_name("work-new"), work.with_file_name("work-old"));
    let _ = std::fs::remove_dir_all(&new);
    std::fs::create_dir_all(&new)?;
    if let Ok(rd) = std::fs::read_dir(work) {
        for p in rd.flatten().map(|e| e.path()) {
            let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if p.extension().is_some_and(|x| x == "json") && !PARTS.contains(&stem.as_str()) {
                std::fs::copy(&p, new.join(p.file_name().unwrap_or_default()))?;
            }
        }
    }
    for (k, v) in parts.iter().filter(|(k, _)| PARTS.contains(&k.as_str())) {
        std::fs::write(new.join(format!("{k}.json")), v)?;
    }
    let _ = std::fs::remove_dir_all(&old);
    if work.exists() {
        std::fs::rename(work, &old)?;
    }
    if let Err(e) = std::fs::rename(&new, work) {
        let _ = std::fs::rename(&old, work);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// If the app was stopped in the middle of a swap, the work is still in the old folder.
pub fn mend(work: &Path) {
    let old = work.with_file_name("work-old");
    if !work.exists() && old.exists() {
        let _ = std::fs::rename(old, work);
    }
}

#[tauri::command]
pub async fn project_swap(app: AppHandle, parts: HashMap<String, String>) -> Result<(), String> {
    let d = crate::work_dir(&app)?;
    blocking(move || swap(&d, &parts).map_err(|e| format!("Couldn't open the project: {e}"))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("jg-project-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn swapping_leaves_nothing_of_the_old_project() {
        let d = dir("swap");
        let w = d.join("work");
        std::fs::create_dir_all(&w).unwrap();
        for k in ["timeline", "edit", "layout"] {
            std::fs::write(w.join(format!("{k}.json")), format!("old {k}")).unwrap();
        }
        swap(&w, &HashMap::from([("timeline".into(), "new".into()), ("../evil".into(), "x".into())])).unwrap();
        let read = |k: &str| std::fs::read_to_string(w.join(format!("{k}.json"))).ok();
        assert_eq!((read("timeline").as_deref(), read("edit"), read("layout").as_deref()), (Some("new"), None, Some("old layout")));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no other folder is left");
        // stopped half way: the old work comes back
        std::fs::rename(&w, d.join("work-old")).unwrap();
        mend(&w);
        assert_eq!(read("timeline").as_deref(), Some("new"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn previous_projects_and_work_not_saved() {
        let d = dir("list");
        let (docs, aside) = (d.join("docs"), d.join("not-saved"));
        std::fs::create_dir_all(&docs).unwrap();
        for n in ["Wedding.joshgrade", "Sunday service.joshgrade", "notes.txt", "._Wedding.joshgrade"] {
            std::fs::write(docs.join(n), "{}").unwrap();
        }
        for i in 0..14u128 {
            set_aside(&aside, "A/B: Ɔsɛe", "{}", i).unwrap();
        }
        let gone = docs.join("Gone.joshgrade").to_string_lossy().into_owned();
        let l = list(&[docs.join("Wedding.joshgrade").to_string_lossy().into_owned(), gone], Some(&aside));
        let mut names: Vec<_> = l.iter().filter(|e| !e.aside).map(|e| e.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Sunday service", "Wedding"]);
        let left: Vec<_> = l.iter().filter(|e| e.aside).collect();
        assert_eq!((left.len(), left[0].name.as_str()), (ASIDE, "A_B_ Ɔsɛe"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_projects_open() {
        let d = dir("read");
        let f = d.join("x.joshgrade");
        let with = |s: &str| {
            write_whole(&f, s).unwrap();
            read(&f)
        };
        assert!(with(r#"{"app":"JoshGrade","v":1,"parts":{}}"#).is_ok());
        assert!(with(r#"{"app":"JoshGrade","v":2,"parts":{}}"#).unwrap_err().contains("newer"));
        assert!(with(r#"{"app":"JoshGrade","v":1,"par"#).unwrap_err().contains("damaged"));
        assert!(with(r#"{"photos":[]}"#).unwrap_err().contains("isn't a JoshGrade project"));
        assert!(read(&d.join("no.joshgrade")).unwrap_err().contains("isn't there"));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
