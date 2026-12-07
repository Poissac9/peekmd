//! Time `peekmd_md::parse` on a file: `cargo run --release -p peekmd-md --example parse -- FILE`
fn main() {
    let p = std::env::args().nth(1).expect("file");
    let s = std::fs::read_to_string(&p).unwrap();
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let d = peekmd_md::parse(&s);
        println!("{} bytes -> {} blocks, {} toc entries in {:.1} ms", s.len(), d.blocks.len(), d.toc.len(), t.elapsed().as_secs_f64() * 1000.0);
    }
}
