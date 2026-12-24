//! Builds the app icon into `kitban.exe`.

fn main() {
    println!("cargo:rerun-if-changed=windows/kitban.rc");
    println!("cargo:rerun-if-changed=../../assets/icon/kitban.ico");
    // Does nothing unless the target is Windows.
    embed_resource::compile("windows/kitban.rc", embed_resource::NONE)
        .manifest_required()
        .expect("could not build the app icon into kitban.exe");
}
