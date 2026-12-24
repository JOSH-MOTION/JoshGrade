//! Process versions: which version of the photo engine renders a photo.
//!
//! 1 — the engine before December 2026's colour work (rawler colour, HSV mixer, plain S-curve
//!     contrast, tanh highlight shoulder). Kept so edits made with it look exactly the same.
//! 2 — unclipped RAW develop with highlight reconstruction, camera profiles, skin protection,
//!     OKLCh mixer, midtone contrast, even highlight shoulder, face-aware Auto.
//!
//! Decoding and Auto analysis read the version from [`with_process`] (set by whoever starts the
//! work); grading reads it from the photo's Settings.

use std::cell::Cell;

pub const CURRENT: u8 = 2;

/// Version for edits saved before process versions existed.
pub fn legacy() -> u8 {
    1
}

thread_local! {
    static PV: Cell<u8> = const { Cell::new(CURRENT) };
}

/// Run `f` with decoding/analysis using process version `pv`.
pub fn with_process<T>(pv: u8, f: impl FnOnce() -> T) -> T {
    let old = PV.with(|c| c.replace(pv.clamp(1, CURRENT)));
    let r = f();
    PV.with(|c| c.set(old));
    r
}

/// The process version decoding and analysis should use on this thread.
pub fn current() -> u8 {
    PV.with(|c| c.get())
}

/// Colour profiles for RAW files (process version 2).
/// * `standard` — JoshGrade Standard: fixed, colorimetric, the same for every photo.
/// * `camera` — Camera Match: follows each photo's own in-camera JPEG (Picture Style, Auto
///   Lighting Optimizer and all), learned per photo.
pub const PROFILES: [&str; 2] = ["standard", "camera"];

/// Profile for edits saved before profiles existed (they were rendered with Camera Match).
pub fn legacy_profile() -> String {
    "camera".into()
}

thread_local! {
    static CAMERA: Cell<bool> = const { Cell::new(true) };
}

/// Run `f` decoding RAW files with the given profile.
pub fn with_profile<T>(profile: &str, f: impl FnOnce() -> T) -> T {
    let old = CAMERA.with(|c| c.replace(profile == "camera"));
    let r = f();
    CAMERA.with(|c| c.set(old));
    r
}

/// True when RAW files should follow the in-camera JPEG (Camera Match).
pub fn camera_match() -> bool {
    CAMERA.with(|c| c.get())
}

#[cfg(test)]
mod tests {
    use crate::Settings;
    #[test]
    fn old_saved_edits_keep_version_1_and_new_photos_get_the_current_engine() {
        // an edit saved before process versions existed
        let old: Settings = serde_json::from_str(r#"{"auto":true,"look":"warm","strength":1.0}"#).unwrap();
        assert_eq!(old.process, 1);
        assert_eq!(old.profile, "camera");
        assert_eq!(old.look, "warm");
        let new = Settings::default();
        assert_eq!(new.process, super::CURRENT);
        // round trip keeps whatever was chosen
        let back: Settings = serde_json::from_str(&serde_json::to_string(&Settings { process: 1, ..new.clone() }).unwrap()).unwrap();
        assert_eq!(back.process, 1);
    }
}
