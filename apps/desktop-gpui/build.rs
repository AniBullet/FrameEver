#[path = "../../scripts/diagnostic-build.rs"]
mod diagnostic_build;

fn whats_new_media() {
    use std::{fmt::Write, fs, path::PathBuf};

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let changelog = manifest.join("../../CHANGELOG.md");
    println!("cargo:rerun-if-changed={}", changelog.display());
    let media = manifest.join("assets").join("whats-new");
    println!("cargo:rerun-if-changed={}", media.display());
    let clips_of = |version: &str| -> Vec<(u32, PathBuf)> {
        let mut clips: Vec<(u32, PathBuf)> = fs::read_dir(media.join(version))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let position = path.file_stem()?.to_str()?.parse::<u32>().ok()?;
                (path.extension()? == "webp").then_some((position, path))
            })
            .collect();
        clips.sort();
        clips
    };
    let (version, clips) = fs::read_to_string(&changelog)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("## ["))
        .filter_map(|rest| rest.split_once(']'))
        .map(|(version, _)| (version.to_string(), clips_of(version)))
        .find(|(_, clips)| !clips.is_empty())
        .unwrap_or_default();
    let mut source = String::new();
    writeln!(source, "pub(crate) const VERSION: &str = {version:?};").expect("write to a string");
    writeln!(source, "pub(crate) const CLIPS: &[&[u8]] = &[").expect("write to a string");
    for (_, path) in &clips {
        println!("cargo:rerun-if-changed={}", path.display());
        let path = path
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        writeln!(source, "    include_bytes!({path:?}),").expect("write to a string");
    }
    writeln!(source, "];").expect("write to a string");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("whats_new_media.rs");
    fs::write(out, source).expect("write whats_new_media.rs");
}

fn main() {
    diagnostic_build::emit();
    whats_new_media();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=native/exception_guard.m");
        cc::Build::new()
            .file("native/exception_guard.m")
            .flag("-fobjc-exceptions")
            .flag("-fno-objc-arc")
            .compile("frameever_exception_guard");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Export dispatch constructs media futures on the UI thread before Tokio can poll them.
        println!("cargo:rustc-link-arg-bin=frameever-gpui=/STACK:16777216");
    }

    let icon = "icons/icon.ico";
    let project_icon = "icons/project.ico";
    let storage_icon = "icons/storage.ico";
    println!("cargo:rerun-if-changed={icon}");
    println!("cargo:rerun-if-changed={project_icon}");
    println!("cargo:rerun-if-changed={storage_icon}");
    tauri_winres::WindowsResource::new()
        .set_icon_with_id(icon, "1")
        .set_icon_with_id(project_icon, "2")
        .set_icon_with_id(storage_icon, "3")
        .set("ProductName", "FrameEver")
        .set("FileDescription", "FrameEver")
        .set("CompanyName", "aniBullet")
        .set("OriginalFilename", "FrameEver.exe")
        .compile()
        .expect("failed to compile the Windows icon resource");
}
