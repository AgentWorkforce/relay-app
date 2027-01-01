//! Stamps the app's executables with the build's version and Git revision
//! (`desktop-core/build_stamp.rs`), and their Windows file properties.

#[path = "../../desktop-core/build_stamp.rs"]
mod build_stamp;
#[path = "../../desktop-core/build_version.rs"]
mod build_version;
#[path = "../../desktop-core/windows_resources.rs"]
mod windows_resources;

use std::{env, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../desktop-core/build_stamp.rs");
    println!("cargo:rerun-if-changed=../../desktop-core/build_version.rs");
    println!("cargo:rerun-if-changed=../../desktop-core/windows_resources.rs");
    let repository = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let identity = build_stamp::identity(&repository);
    println!("cargo:rustc-env=RELAY_DESKTOP_VERSION={}", identity.version);
    println!(
        "cargo:rustc-env=RELAY_DESKTOP_REVISION={}",
        identity.revision
    );
    // Only Windows executables carry resources.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let product = windows_resources::product_name();
        windows_resources::embed(&identity.version, &product, &product);
    }
}
