//! Photos and videos that aren't where the project says: which ones, and where they are now.
use media_core::relink::{self, Found, Lost};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter};

static STOP: AtomicBool = AtomicBool::new(false);

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// The size of each file that is there.
#[tauri::command]
pub async fn media_sizes(paths: Vec<String>) -> Result<HashMap<String, u64>, String> {
    blocking(move || Ok(paths.into_iter().filter_map(|p| std::fs::metadata(&p).ok().filter(|m| m.is_file()).map(|m| (p, m.len()))).collect())).await
}

/// Look for lost files. With `folders`: everywhere in them. Without: beside the project and at the
/// same place on the drives that are plugged in, which takes no time.
#[tauri::command]
pub async fn media_find(app: AppHandle, lost: Vec<Lost>, folders: Vec<String>, project: Option<String>) -> Result<Vec<Found>, String> {
    STOP.store(false, Ordering::Relaxed);
    blocking(move || {
        let deep = !folders.is_empty();
        let mut places: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        if !deep {
            places.extend(project.as_deref().and_then(|p| Path::new(p).parent()).map(Path::to_path_buf));
            places.extend(relink::drives());
        }
        Ok(relink::find(&lost, &places, deep, &STOP, &mut |n| drop(app.emit("find-progress", n))))
    })
    .await
}

#[tauri::command]
pub fn media_find_stop() {
    STOP.store(true, Ordering::Relaxed);
}
