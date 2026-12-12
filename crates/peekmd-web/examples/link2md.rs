//! Convert a saved API answer or page to Markdown, for checking the converter by hand:
//!   cargo run -p peekmd-web --example link2md -- <url> <downloaded-file>
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (url, file) = (&a[1], &a[2]);
    let body = peekmd_web::decode(&std::fs::read(file).expect("read file"));
    let doc = match peekmd_web::plan(url).expect("plan") {
        peekmd_web::Plan::X { .. } => peekmd_web::x_to_markdown(&body, &mut |_| None).expect("convert"),
        peekmd_web::Plan::Raw { url } => peekmd_web::body_to_markdown(&body, &url, true),
        peekmd_web::Plan::Page { url } => peekmd_web::body_to_markdown(&body, &url, false),
    };
    println!("TITLE: {}\n{}", doc.title, doc.markdown);
}
