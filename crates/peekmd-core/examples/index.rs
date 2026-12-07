//! Time the background line index of a memory-mapped file:
//! `cargo run --release -p peekmd-core --example index -- FILE`
fn main() {
    let p = std::path::PathBuf::from(std::env::args().nth(1).expect("file"));
    let t = std::time::Instant::now();
    let f = peekmd_core::mapped::MappedFile::open(&p).unwrap();
    let opened = t.elapsed();
    while !f.is_indexed() {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    println!(
        "{} bytes: mapped in {:.2} ms, fully indexed in {:.0} ms, {} lines",
        f.len(),
        opened.as_secs_f64() * 1000.0,
        t.elapsed().as_secs_f64() * 1000.0,
        f.line_count()
    );
}
