use std::{env, path::PathBuf};

fn main() {
    if let Err(error) = run() {
        println!("cargo:warning={error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    embed_build_identity()?;
    println!("cargo:rerun-if-env-changed=SNIPTALE_RENDER_ENGINE");
    println!("cargo:rustc-check-cfg=cfg(sniptale_render_engine)");
    println!("cargo:rerun-if-env-changed=SNIPTALE_WINDOWS_RESOURCES");
    println!("cargo:rustc-check-cfg=cfg(sniptale_check_only)");
    for path in [
        "ui/dist",
        "tauri.conf.json",
        "capabilities",
        "resources/windows/sniptale.rc",
        "resources/windows/sniptale-native-agent.manifest",
        "resources/windows/icons/sniptale.ico",
        "resources/windows/icons/sniptale-recording.ico",
        "resources/windows/icons/sniptale-paused.ico",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    prepare_compositor()?;
    match env::var("SNIPTALE_WINDOWS_RESOURCES").as_deref() {
        Ok("check-skip") => {
            println!("cargo:rustc-cfg=sniptale_check_only");
            Ok(())
        }
        Ok("require") => prepare_tauri(),
        _ => Err("Windows artifacts require SNIPTALE_WINDOWS_RESOURCES=require".to_owned()),
    }
}

fn git(args: &[&str]) -> Option<String> {
    let result = std::process::Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn source_identity() -> Result<(String, String), String> {
    let (sha, state) = if std::path::Path::new(".git").exists() {
        // Cargo can reuse target/ across checkouts. Watch both detached and symbolic HEAD.
        for path in [
            ".git/HEAD",
            ".git/index",
            ".git/refs/heads",
            "src",
            "ui/src",
        ] {
            println!("cargo:rerun-if-changed={path}");
        }
        // Edits outside the Rust module graph also affect the local dirty marker.
        if let Some(paths) = git(&["ls-files", "-z"]) {
            for path in paths.split_terminator('\0') {
                if !path.chars().any(char::is_control)
                    && !path.starts_with("src/")
                    && !path.starts_with("ui/src/")
                {
                    println!("cargo:rerun-if-changed={path}");
                }
            }
        }
        let Some(sha) = git(&["rev-parse", "HEAD"]) else {
            return Ok((String::new(), "unknown".into()));
        };
        let state = match git(&["status", "--porcelain"]) {
            None => "unknown",
            Some(status) if status.is_empty() => "clean",
            Some(_) => "dirty",
        };
        (sha, state.to_owned())
    } else {
        // An isolated source export need not contain the Git database.
        match (
            env::var("SNIPTALE_SOURCE_SHA"),
            env::var("SNIPTALE_SOURCE_STATE"),
        ) {
            (Ok(sha), Ok(state)) if matches!(state.as_str(), "clean" | "dirty") => (sha, state),
            (Err(env::VarError::NotPresent), Err(env::VarError::NotPresent)) => {
                return Ok((String::new(), "unknown".into()));
            }
            _ => return Err("Invalid exported source identity".into()),
        }
    };
    if sha.len() != 40
        || !sha
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err("Invalid source revision".into());
    }
    Ok((sha, state))
}

fn positive(value: &str) -> bool {
    !value.starts_with('0')
        && value.len() <= 20
        && !value.is_empty()
        && value.bytes().all(|c| c.is_ascii_digit())
}

fn embed_build_identity() -> Result<(), String> {
    for key in [
        "SNIPTALE_SOURCE_SHA",
        "SNIPTALE_SOURCE_STATE",
        "SNIPTALE_RELEASE_FLAVOR",
        "SNIPTALE_BUILD_TAG",
        "GITHUB_ACTIONS",
        "GITHUB_SHA",
        "GITHUB_RUN_ID",
        "GITHUB_RUN_NUMBER",
        "GITHUB_RUN_ATTEMPT",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let (sha, state) = source_identity()?;
    let version = env!("CARGO_PKG_VERSION");
    let tag = env::var("SNIPTALE_BUILD_TAG").unwrap_or_default();
    let release_stage = match env::var("SNIPTALE_RELEASE_FLAVOR").as_deref() {
        Ok("alpha") => {
            let suffix = tag
                .strip_prefix(&format!("v{version}-alpha."))
                .filter(|v| positive(v))
                .ok_or("Alpha build tag must match the package version")?;
            format!("alpha.{suffix}")
        }
        Ok("release") if tag.is_empty() => "release".into(),
        Err(env::VarError::NotPresent) if tag.is_empty() => "development".into(),
        _ => return Err("Invalid release flavor or build tag".into()),
    };
    let ci = env::var("GITHUB_ACTIONS").as_deref() == Ok("true");
    let mut origin = String::from("local");
    if ci {
        if state != "clean" || env::var("GITHUB_SHA").as_deref() != Ok(sha.as_str()) {
            return Err("CI checkout differs from the requested commit".into());
        }
        let field = |key| {
            env::var(key)
                .ok()
                .filter(|v| positive(v))
                .ok_or("Invalid Actions run identity")
        };
        let id = field("GITHUB_RUN_ID")?;
        let number = field("GITHUB_RUN_NUMBER")?;
        let attempt = field("GITHUB_RUN_ATTEMPT")?;
        println!("cargo:rustc-env=DESKTOP_RUN_ID={id}");
        println!("cargo:rustc-env=DESKTOP_RUN_NUMBER={number}");
        println!("cargo:rustc-env=DESKTOP_RUN_ATTEMPT={attempt}");
        origin = format!("#{number}.{attempt}");
    } else {
        for key in [
            "DESKTOP_RUN_ID",
            "DESKTOP_RUN_NUMBER",
            "DESKTOP_RUN_ATTEMPT",
        ] {
            println!("cargo:rustc-env={key}=");
        }
        if state != "clean" {
            origin = format!("local {state}");
        }
    }
    let revision = sha
        .get(..10)
        .map(|short| format!(" · {short}"))
        .unwrap_or_default();
    let release = if tag.is_empty() { version } else { &tag[1..] };
    println!("cargo:rustc-env=DESKTOP_BUILD_LABEL={release} · {origin}{revision}");
    println!("cargo:rustc-env=DESKTOP_SOURCE_SHA={sha}");
    println!("cargo:rustc-env=DESKTOP_SOURCE_STATE={state}");
    println!("cargo:rustc-env=DESKTOP_RELEASE_STAGE={release_stage}");
    Ok(())
}

/// Native artifacts generate the complete context, ACLs, and Windows resources.
fn prepare_tauri() -> Result<(), String> {
    const COMMANDS: &[&str] = &[
        "desktop_capture_snapshot",
        "desktop_pending_count",
        "desktop_capture_command",
        "desktop_preferences_snapshot",
        "desktop_preferences_save",
        "desktop_settings_command",
        "desktop_close_settings",
        "desktop_open_settings",
        "desktop_panel_frame",
        "desktop_close_panel",
        "desktop_drag_panel",
        "desktop_prompt_snapshot",
        "desktop_prompt_reply",
        "desktop_prompt_dismiss",
        "desktop_open_results",
        "desktop_result_snapshot",
        "desktop_result_preview",
        "desktop_result_copy",
        "desktop_result_action",
        "desktop_result_close",
        "desktop_result_expand",
    ];
    if env::var_os("TAURI_CONFIG").is_some() {
        return Err("Packaged builds require the canonical Tauri configuration".to_owned());
    }
    let root = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| "Cargo manifest path is missing".to_owned())?,
    );
    let icons = root
        .join("resources/windows/icons")
        .to_string_lossy()
        .replace('\\', "/");
    let extra_resources = include_str!("resources/windows/sniptale.rc")
        .replace("\"icons/", &format!("\"{icons}/"))
        // The helper embeds the canonical manifest once through WindowsAttributes.
        .replace("1 RT_MANIFEST \"sniptale-native-agent.manifest\"", "");
    let windows = tauri_build::WindowsAttributes::new()
        .app_manifest(include_str!(
            "resources/windows/sniptale-native-agent.manifest"
        ))
        .append_rc_content(extra_resources);
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))
        .windows_attributes(windows)
        .codegen(tauri_build::CodegenContext::new());
    tauri_build::try_build(attributes)
        .map_err(|error| format!("Tauri build preparation failed: {error:#}"))
}

/// Only the release input from the shared compositor can supply code to a render surface.
/// A normal capture-only build does not depend on the editor checkout.
fn prepare_compositor() -> Result<(), String> {
    use sha2::{Digest, Sha256};
    const INPUTS: [(&str, &str, usize); 3] = [
        (
            "manifest.json",
            "de8b5d5a723496a4f01c4a1af46f63062f8caf50f49b44d1f71098020773b782",
            104_985,
        ),
        (
            "index.html",
            "c0273a559e3ee18d72bd2ce8eec51a0d66f4d0792a5633bbe1932043d20f9bd9",
            113,
        ),
        (
            "engine.js",
            "7f3b423af0f78f5974ca0c0a66574937e2d3e3ad4656110f5035d6a42c793101",
            2_318_158,
        ),
    ];
    let Some(directory) = env::var_os("SNIPTALE_RENDER_ENGINE") else {
        return Ok(());
    };
    let root = PathBuf::from(directory);
    if !root.is_absolute()
        || root
            .to_str()
            .is_none_or(|name| name.chars().any(char::is_control))
    {
        return Err("SNIPTALE_RENDER_ENGINE must specify an absolute directory".to_owned());
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").ok_or("Missing build directory")?);
    for (name, expected, size) in INPUTS {
        let path = root.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let mismatch = || format!("The Sniptale compositor input failed verification: {name}");
        let entry = std::fs::symlink_metadata(&path).map_err(|_| mismatch())?;
        if !entry.is_file() || entry.len() != size as u64 {
            return Err(mismatch());
        }
        let bytes = std::fs::read(path).map_err(|_| mismatch())?;
        if bytes.len() != size || format!("{:x}", Sha256::digest(&bytes)) != expected {
            return Err(mismatch());
        }
        if name != "manifest.json" {
            std::fs::write(output.join(name), bytes)
                .map_err(|_| "Cannot stage the verified Sniptale compositor".to_owned())?;
        }
    }
    println!("cargo:rustc-cfg=sniptale_render_engine");
    Ok(())
}
