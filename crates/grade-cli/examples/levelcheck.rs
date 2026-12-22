//! Auto-straighten angle for each photo, and for a copy rotated by a known amount.
use grade_core::*;
fn main() {
    for f in std::env::args().skip(1) {
        let (p, _) = decode::load_preview(std::path::Path::new(&f), 1200).unwrap();
        let a = lens::auto_level(&p);
        let mut l = lens::Lens::default();
        l.rotate = 3.0;
        let r = lens::apply(&p, &l);
        let b = lens::auto_level(&r);
        println!("{}: as shot {:?}, after tilting 3° {:?}", std::path::Path::new(&f).file_name().unwrap().to_string_lossy(), a, b);
    }
}
