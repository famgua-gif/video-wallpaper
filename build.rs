use std::env;
use std::fs;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.png");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let png = fs::read("assets/icon.png").expect("assets/icon.png");
    embedinator::ResourceBuilder::default()
        .set_file_version(embedinator::Version::new(0, 1, 0, 0))
        .set_product_version(embedinator::Version::new(0, 1, 0, 0))
        .add_string("ProductName", "Video Wallpaper")
        .add_string("FileDescription", "Video Wallpaper (Beta)")
        .add_string("ProductVersion", env!("CARGO_PKG_VERSION"))
        .add_string("FileVersion", env!("CARGO_PKG_VERSION"))
        .add_icon(1, embedinator::Icon::from_png_bytes(png))
        .finish();
}
