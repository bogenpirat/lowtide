//! Embeds the Windows resources and bakes the version into the exe.
//!
//! The version comes from `LOWTIDE_VERSION`, set by the release workflows:
//! `x.y.z` for a release, `x.y.z+<sha>` for a latest-build. Local builds
//! without it are `0.0.0-dev`. It reaches the code as `env!("LOWTIDE_VERSION")`
//! and the version resource through `$OUT_DIR/version.rh`.

#[allow(dead_code)]
#[path = "src/version.rs"]
mod version;

const DEV_VERSION: &str = "0.0.0-dev";

fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=src/version.rs");
    println!("cargo:rerun-if-env-changed=LOWTIDE_VERSION");

    let text = std::env::var("LOWTIDE_VERSION").ok().filter(|v| !v.trim().is_empty());
    let text = text.as_deref().map(str::trim).unwrap_or(DEV_VERSION);
    let Some(v) = version::Version::parse(text).filter(|_| !text.starts_with('v')) else {
        panic!("LOWTIDE_VERSION={text:?} is not a semantic version like 1.2.3");
    };
    println!("cargo:rustc-env=LOWTIDE_VERSION={text}");

    // The resource compiler only takes 16-bit parts; the string keeps the full version.
    let part = |n: u64| n.min(u64::from(u16::MAX));
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let header = format!(
        "#define LT_VER_MAJOR {}\n#define LT_VER_MINOR {}\n#define LT_VER_PATCH {}\n#define LT_VER_STR \"{text}\"\n",
        part(v.major),
        part(v.minor),
        part(v.patch),
    );
    std::fs::write(std::path::Path::new(&out_dir).join("version.rh"), header).expect("write version.rh");

    // embed-resource puts $OUT_DIR on the include path, so app.rc finds version.rh.
    embed_resource::compile("res/app.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
