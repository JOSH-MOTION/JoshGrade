fn main() {
    let f = std::env::args().nth(1).unwrap();
    let out = std::env::args().nth(2).unwrap();
    let p = std::path::Path::new(&f);
    println!("{:?}", grade_core::info::read(p));
    let s = grade_core::Settings { auto: true, ..Default::default() };
    let r = grade_core::save_graded(p, std::path::Path::new(&out), &s, grade_core::OutputFormat::Jpeg, 92, false).unwrap();
    println!("{:?}", r.notes);
}
