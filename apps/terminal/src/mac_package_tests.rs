//! Pins on the files of the macOS bundle: the two `Info.plist` templates and
//! the entitlements in `packaging/mac/`, and the layout that
//! `scripts/build-mac.sh` makes. They only read files, so they run on every
//! platform. The script checks the finished bundle.
//!
//! The rules: the identifier is the app's, the Terminal never becomes the
//! default app for a folder or for Markdown (rank Alternate on both), no
//! Services entry, no usage text, and no entitlement. An entitlement is
//! added only for a step that fails without it.

const PLIST: &str = include_str!("../../../packaging/mac/Terminal.Info.plist");
const ENTITLEMENTS: &str = include_str!("../../../packaging/mac/terminal.entitlements");

/// The text with no white space, so a line end of any kind is the same.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect()
}

/// A key and its string value, as the squeezed template holds them.
fn pair(key: &str, value: &str) -> String {
    squeezed(&format!("<key>{key}</key><string>{value}</string>"))
}

#[test]
fn the_template_names_the_app_and_its_oldest_system() {
    let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let identifier = conf["identifier"].as_str().unwrap();
    let plist = squeezed(PLIST);
    for (key, value) in [
        ("CFBundleIdentifier", identifier),
        ("CFBundleName", "626 Labs Terminal"),
        ("CFBundleDisplayName", "626 Labs Terminal"),
        ("CFBundleExecutable", "terminal"),
        ("CFBundleIconFile", "terminal.icns"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", "__VERSION__"),
        ("CFBundleVersion", "__VERSION__"),
        ("LSMinimumSystemVersion", "13.0"),
        ("NSPrincipalClass", "NSApplication"),
        (
            "LSApplicationCategoryType",
            "public.app-category.developer-tools",
        ),
        ("NSHumanReadableCopyright", "Copyright (c) 2026 626Labs LLC"),
    ] {
        assert_eq!(plist.matches(&pair(key, value)).count(), 1, "{key}");
    }
    assert!(plist.contains("<key>NSHighResolutionCapable</key><true/>"));
    assert!(!plist.contains("NSServices"));
    assert!(!plist.contains("UsageDescription"));
}

#[test]
fn a_folder_and_markdown_are_the_two_types_and_neither_is_a_default() {
    let folder = format!(
        "<dict>{}{}{}<key>LSItemContentTypes</key><array><string>public.folder</string></array></dict>",
        pair("CFBundleTypeName", "Folder"),
        pair("CFBundleTypeRole", "Viewer"),
        pair("LSHandlerRank", "Alternate"),
    );
    // Extensions alone: with a content type in the entry, macOS does not
    // read the extensions, and `.mmd` has no type of its own.
    let markdown = format!(
        "<dict>{}{}{}<key>CFBundleTypeExtensions</key><array><string>md</string><string>markdown</string><string>mmd</string></array></dict>",
        pair("CFBundleTypeName", "Markdowndocument"),
        pair("CFBundleTypeRole", "Editor"),
        pair("LSHandlerRank", "Alternate"),
    );
    let types = format!("<key>CFBundleDocumentTypes</key><array>{folder}{markdown}</array>");
    assert!(squeezed(PLIST).contains(&types));
}

#[test]
fn the_signature_asks_for_no_entitlement() {
    assert_eq!(
        squeezed(ENTITLEMENTS),
        squeezed(concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "#,
            r#""http://www.apple.com/DTDs/PropertyList-1.0.dtd">"#,
            r#"<plist version="1.0"><dict/></plist>"#,
        ))
    );
}

const AGENT_PLIST: &str = include_str!("../../../packaging/mac/Agent.Info.plist");

#[test]
fn the_helper_is_a_menu_bar_app_with_its_own_identifier() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../../agent/tauri.conf.json")).unwrap();
    let plist = squeezed(AGENT_PLIST);
    for (key, value) in [
        ("CFBundleIdentifier", conf["identifier"].as_str().unwrap()),
        ("CFBundleName", "626 Labs Agent"),
        ("CFBundleDisplayName", "626 Labs Agent"),
        ("CFBundleExecutable", "agent"),
        ("CFBundleIconFile", "agent.icns"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", "__VERSION__"),
        ("CFBundleVersion", "__VERSION__"),
        ("LSMinimumSystemVersion", "13.0"),
    ] {
        assert_eq!(plist.matches(&pair(key, value)).count(), 1, "{key}");
    }
    assert!(plist.contains("<key>LSUIElement</key><true/>"));
    // The Terminal is in the Dock.
    assert!(!PLIST.contains("LSUIElement"));
    for absent in [
        "NSAppTransportSecurity",
        "NSServices",
        "UsageDescription",
        "CFBundleDocumentTypes",
        "CFBundleURLTypes",
    ] {
        assert!(!AGENT_PLIST.contains(absent), "{absent}");
    }
    assert!(!PLIST.contains("NSAppTransportSecurity"));
    assert_eq!(
        squeezed(include_str!("../../../packaging/mac/agent.entitlements")),
        squeezed(ENTITLEMENTS)
    );
}

/// One version for both programs and both plists, and the helper where the
/// pipe's layout rule looks for it.
#[test]
fn the_script_puts_both_programs_where_the_layout_rule_looks() {
    let version = |toml: &str| {
        toml.lines()
            .find_map(|line| line.strip_prefix("version = "))
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        version(include_str!("../Cargo.toml")),
        version(include_str!("../../agent/Cargo.toml"))
    );
    let script = include_str!("../../../scripts/build-mac.sh");
    for text in [
        "helper=\"$app/Contents/Helpers/626 Labs Agent.app\"",
        "bin=\"$app/Contents/MacOS/terminal\"",
        "agent_bin=\"$helper/Contents/MacOS/agent\"",
    ] {
        assert!(script.contains(text), "{text}");
    }
    let layout = include_str!("../../../crates/pipe/src/unix.rs");
    assert!(layout.contains("const AGENT_HELPER: &str = \"626 Labs Agent.app\";"));
}

const SCRIPT: &str = include_str!("../../../scripts/build-mac.sh");

/// The script with no comment lines and no white space.
fn script() -> String {
    SCRIPT
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .flat_map(str::split_whitespace)
        .collect()
}

/// The Terminal-only package is the full one without the Agent: every step
/// that makes or signs a part of the helper is behind the one switch, the
/// outer plist is written by one line for both, and the list of files that
/// the finished bundle may hold has no helper and nothing named `agent`.
#[test]
fn the_terminal_only_bundle_has_no_agent_and_the_same_plist() {
    let script = script();
    for guarded in [
        "if[\"$with_agent\"=1];thenmkdir-p\"$helper/Contents/MacOS\"",
        "if[\"$with_agent\"=1];thenmake_iconapps/agent/icons/icon.png",
        "if[\"$with_agent\"=1];thencodesign--force--sign---optionsruntime\\--entitlementspackaging/mac/agent.entitlements",
        "[\"$with_agent\"=0]||packages+=(-pagent)",
        "agent_files=()if[\"$with_agent\"=1];thenagent_files=(\"$h/Info.plist\"",
        "[!-e\"$app/Contents/Helpers\"]||fail",
    ] {
        assert!(script.contains(guarded), "{guarded}");
    }
    assert_eq!(
        script.matches("packaging/mac/Terminal.Info.plist").count(),
        1
    );
    assert_eq!(script.matches("mkdir-p\"$helper").count(), 1);
    let own = &script[script.find("own_files=(").unwrap()..];
    let own = &own[..own.find(')').unwrap()];
    assert!(!own.contains("Helpers") && !own.contains("$h") && !own.contains("agent"));
}

/// Four builds, four folders, and no argument but the two.
#[test]
fn the_two_packages_cannot_be_confused() {
    let script = script();
    assert!(script.contains(
        "kind=package-mac[\"$with_agent\"=1]||kind=\"$kind-terminal-only\"\
         [\"$profile\"=release]||kind=\"$kind-debug\""
    ));
    assert!(script.contains("--terminal-only)[\"$with_agent\"=1]||refusewith_agent=0;;*)refuse;;"));
    assert!(script.contains("--debug)[\"$profile\"=release]||refuse"));
    // The release package script makes the full one.
    let pack = include_str!("../../../scripts/pack-mac.sh");
    assert!(!pack.contains("--terminal-only"));
}
