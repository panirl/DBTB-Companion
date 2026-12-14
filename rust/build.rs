//! Embeds the application icon into the Windows binaries (exe and the
//! `dbtb_core` cdylib). Icon embedding is cosmetic: any failure is a build
//! warning, never a build error, so the companion still compiles on machines
//! where the resource compiler cannot be located.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match winresource::WindowsResource::new().set_icon("assets/app.ico").compile() {
            Ok(()) => {}
            Err(e) => println!("cargo:warning=Could not embed the application icon: {e}"),
        }
    }
}
