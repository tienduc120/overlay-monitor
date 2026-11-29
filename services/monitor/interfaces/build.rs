//! Gives this crate's test binaries version 6 of the common controls, which the app's exe asks for in its manifest, so
//! the window tests see the controls the app shows: themed, and sized as it sizes them. A library is not linked, so
//! nothing else changes.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' \
         version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
    );
}
