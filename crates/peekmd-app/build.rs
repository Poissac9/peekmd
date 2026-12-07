fn main() {
    println!("cargo:rerun-if-changed=peekmd.rc");
    println!("cargo:rerun-if-changed=../../assets/peekmd.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("peekmd.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
