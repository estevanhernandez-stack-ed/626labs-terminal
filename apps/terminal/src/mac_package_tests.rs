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
        ("CFBundleName", "Terminal 626"),
        ("CFBundleDisplayName", "Terminal 626"),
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
        "if[\"$with_agent\"=1];thencodesign\"${sign_args[@]}\"\\--entitlementspackaging/mac/agent.entitlements",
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

const RELEASE: &str = include_str!("../../../.github/workflows/release.yml");
const DRY_RUN: &str = include_str!("../../../.github/workflows/release-mac-dry-run.yml");
const RELEASE_SCRIPT: &str = include_str!("../../../scripts/release-mac.sh");

/// A local build is signed ad hoc. A certificate signs a release build only,
/// and a package is signed with all four variables or with none.
#[test]
fn a_certificate_signs_only_when_the_release_job_asks() {
    let script = script();
    assert!(script.contains("identity=\"${SIGN_APP_IDENTITY:--}\""));
    assert!(script.contains("sign_args=(--force--sign\"$identity\"--optionsruntime)"));
    assert!(script.contains(
        "if[\"$identity\"!=-];then[\"$profile\"=release]||fail\"adebugbundleissignedadhoc:unsetSIGN_APP_IDENTITY.\""
    ));
    assert!(script.contains("if[\"$identity\"!=-];thensign_args+=(--timestamp)"));
    let pack = squeezed(include_str!("../../../scripts/pack-mac.sh"));
    assert!(pack
        .contains("fornameinSIGN_APP_IDENTITYSIGN_INSTALL_IDENTITYSIGN_KEYCHAINNOTARY_PROFILE;do"));
    assert!(pack.contains("case\"$set_count\"in0)signing=();;4)"));
    assert!(pack.contains("*)fail\"$set_countofthe4signingvariablesareset."));
    // vpk signs what it adds and the outer app. The helper keeps its own.
    assert!(
        pack.contains("--signEntitlementspackaging/mac/terminal.entitlements--signDisableDeep)")
    );
}

/// The pipe follows the signature. A certificate's team reaches the compiler,
/// an ad hoc build gets none whatever the environment holds, and each
/// finished program is asked which transport it has. The release stops when a
/// program does not hold its peer to the team.
#[test]
fn a_signed_bundle_has_the_xpc_pipe_and_an_ad_hoc_one_the_socket() {
    let script = script();
    // The team is read from the identity's name, before the build.
    let read = script
        .find("[[\"$identity\"=~\\(([A-Z0-9]{10})\\)$]]||fail")
        .unwrap();
    let named = script.find("team=\"${BASH_REMATCH[1]}\"").unwrap();
    let cleared = script
        .find("unsetT626_TEAM_ID[-z\"$team\"]||exportT626_TEAM_ID=\"$team\"cargobuild--locked")
        .unwrap();
    assert!(read < named && named < cleared);
    assert_eq!(script.matches("T626_TEAM_ID").count(), 2);
    // The two answers, and nothing else sets them.
    assert!(
        script.contains("team=pipe_trust=\"pipetrust:socket(noteam)\"if[\"$identity\"!=-];then")
    );
    assert!(script.contains("pipe_trust=\"pipetrust:xpc,team$team\"fi"));
    assert_eq!(script.matches("pipe_trust=").count(), 2);
    // Each program is asked, after it is signed.
    let signed = script.rfind("codesign\"${sign_args[@]}\"").unwrap();
    let asked = script
        .find("says_trust\"$app/Contents/MacOS/terminal\"[\"$with_agent\"=0]||says_trust\"$helper/Contents/MacOS/agent\"")
        .unwrap();
    assert!(signed < asked);

    // The words are the ones the programs say.
    let said = include_str!("../../../crates/pipe/src/unix.rs").replace('\r', "");
    assert!(said.contains(
        "Some(team) => format!(\"pipe trust: xpc, team {team}\"),\n        None => \"pipe trust: socket (no team)\".to_owned(),"
    ));

    let release = squeezed(RELEASE_SCRIPT);
    assert!(release.contains(
        "forcodein\"$packed/Contents/MacOS/terminal\"\"$helper/Contents/MacOS/agent\";dosaid=\"$(\"$code\"--pipe-trust</dev/null2>/dev/null)\"||fail"
    ));
    assert!(release.contains("[\"${said%%$'\\n'*}\"=\"pipetrust:xpc,team$APPLE_TEAM_ID\"]||fail"));
    // Each signed program meets its own rule, and nothing meets another's.
    assert!(release.contains("meets(){codesign--verify--strict-R=\"$2\"\"$1\"2>/dev/null}"));
    for line in [
        "meets\"$helper/Contents/MacOS/agent\"\"$agent_rule\"||fail",
        "meets\"$packed/Contents/MacOS/terminal\"\"$terminal_rule\"||fail",
        "!meets\"$packed/Contents/MacOS/terminal\"\"$agent_rule\"||fail",
        "!meets\"$helper/Contents/MacOS/agent\"\"$terminal_rule\"||fail",
        "!meets\"$updater\"\"$agent_rule\"||fail",
        "!meets\"$updater\"\"$terminal_rule\"||fail",
        "[-n\"$agent_rule\"]&&[-n\"$terminal_rule\"]||fail",
    ] {
        assert!(release.contains(line), "{line}");
    }
    // The build script reads the first line only.
    assert!(script.contains("said=\"${said%%$'\\n'*}\"[\"$said\"=\"$pipe_trust\"]||fail"));
}

/// The Apple secrets reach one step of two jobs. Both run on a GitHub-hosted
/// Mac in the release environment, and no pull request starts either.
#[test]
fn the_macos_release_job_keeps_its_secrets_in() {
    let secrets = [
        "APPLE_APP_CERT_P12_BASE64",
        "APPLE_INSTALLER_CERT_P12_BASE64",
        "APPLE_CERT_PASSWORD",
        "APPLE_NOTARY_KEY_P8_BASE64",
        "APPLE_NOTARY_KEY_ID",
        "APPLE_NOTARY_ISSUER_ID",
    ];
    let (windows, mac) = RELEASE
        .split_once("\n  release-mac:")
        .or_else(|| RELEASE.split_once("\r\n  release-mac:"))
        .expect("the job release-mac");
    assert!(!windows.contains("secrets.APPLE_"));
    for (name, job) in [("release.yml", mac), ("release-mac-dry-run.yml", DRY_RUN)] {
        for secret in secrets {
            let line = format!("{secret}: ${{{{ secrets.{secret} }}}}");
            assert_eq!(job.matches(&line).count(), 1, "{name}: {secret}");
        }
        assert_eq!(
            job.matches("secrets.APPLE_").count(),
            secrets.len(),
            "{name}"
        );
        assert_eq!(job.matches("runs-on: macos-latest").count(), 1, "{name}");
        assert_eq!(job.matches("runs-on:").count(), 1, "{name}");
        assert_eq!(job.matches("environment: release").count(), 1, "{name}");
        assert!(
            job.contains("run: bash scripts/release-mac.sh dist/release"),
            "{name}"
        );
        // The keychain goes even after a failure.
        assert!(job.contains("if: always()"), "{name}");
        assert!(job
            .contains("security delete-keychain \"$RUNNER_TEMP/release-mac.keychain-db\" || true"));
        assert!(job.contains("VPK_VERSION: 1.2.161"), "{name}");
    }
    for workflow in [RELEASE, DRY_RUN] {
        assert!(!workflow.contains("pull_request"));
        for line in workflow.lines().filter(|l| l.contains("runs-on:")) {
            assert!(
                line.ends_with("windows-latest") || line.ends_with("macos-latest"),
                "{line}"
            );
        }
    }
    // The release job waits for the Windows job's draft, and is off until
    // the owner turns it on.
    assert!(squeezed(mac).starts_with("needs:releaseif:vars.MAC_RELEASE=='on'runs-on:macos-latest"));
    // The dry run is started by hand, writes nothing to the repo and makes
    // no release.
    let dry = squeezed(DRY_RUN);
    assert!(dry.contains("on:workflow_dispatch:permissions:contents:readjobs:"));
    assert!(!DRY_RUN.contains("contents: write") && !DRY_RUN.contains("vpk upload"));
    assert!(!DRY_RUN.contains("tags:"));
}

/// The script runs in the job only, never traces, prints no secret, and
/// writes each secret to a file of the run or hands it to one tool.
#[test]
fn the_release_script_prints_no_secret() {
    let code: Vec<&str> = RELEASE_SCRIPT
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    let text = code.join("\n");
    let refusal = text
        .find("[ \"${GITHUB_ACTIONS:-}\" = true ] || fail")
        .expect("the refusal");
    assert!(refusal < text.find("security ").expect("a keychain step"));
    assert!(text.contains("set -euo pipefail"));
    for never in ["set -x", "xtrace", "set -o verbose", "set -v"] {
        assert!(!text.contains(never), "{never}");
    }
    for line in &code {
        if line.contains("echo") || line.contains("fail ") {
            for secret in [
                "_BASE64",
                "APPLE_CERT_PASSWORD",
                "NOTARY_KEY_ID",
                "NOTARY_ISSUER_ID",
                "keychain_password",
            ] {
                assert!(
                    !line.contains(&format!("${secret}"))
                        && !line.contains(&format!("$APPLE_{secret}")),
                    "{line}"
                );
            }
        }
        if line.contains("_BASE64\"") && !line.contains("for name in") {
            assert!(line.contains("| base64 --decode >\"$work/"), "{line}");
        }
    }
    assert_eq!(text.matches("$APPLE_CERT_PASSWORD").count(), 1);
    assert_eq!(text.matches("$APPLE_NOTARY_KEY_ID").count(), 1);
    assert_eq!(text.matches("$APPLE_NOTARY_ISSUER_ID").count(), 1);
    // The keychain and the files of the run go at the end, on every path.
    assert!(text.contains("trap cleanup EXIT"));
    assert!(text.contains(
        "security delete-keychain \"$keychain\" >/dev/null 2>&1 || true\n  rm -rf \"${work:?}\""
    ));
    // It uploads nothing.
    assert!(!text.contains("vpk upload") && !text.contains("gh release"));
}
