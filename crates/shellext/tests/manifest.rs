//! The package manifest and the DLL must name the same things. Windows reads
//! the manifest (`packaging/menu/AppxManifest.xml`); nothing at build time
//! ties it to the DLL, so these tests do.

const MANIFEST: &str = include_str!("../../../packaging/menu/AppxManifest.xml");

/// The manifest without its XML comments, so words in a comment cannot
/// satisfy or fail a rule.
fn manifest() -> String {
    let mut rest = MANIFEST;
    let mut out = String::new();
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let end = rest[start..].find("-->").expect("a comment that ends");
        rest = &rest[start + end + 3..];
    }
    out.push_str(rest);
    out
}

/// Every value of `attribute="..."` in the manifest, in order.
fn values(attribute: &str) -> Vec<String> {
    let text = manifest();
    let needle = format!("{attribute}=\"");
    let mut found = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(&needle) {
        // Only a whole attribute name: `Id=` must not match `Clsid=`.
        let whole = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace());
        let after = &rest[at + needle.len()..];
        let end = after.find('"').expect("a closed quote");
        if whole {
            found.push(after[..end].to_owned());
        }
        rest = &after[end + 1..];
    }
    found
}

#[test]
fn the_manifest_names_the_dlls_classes() {
    let (folder, file) = (shellext::class_id_text(), shellext::doc_class_id_text());
    assert_ne!(folder, file);
    assert_eq!(
        values("Clsid"),
        [
            folder.as_str(),
            folder.as_str(),
            file.as_str(),
            file.as_str(),
            file.as_str()
        ],
        "two entries for a folder, then three for a file"
    );
    let text = manifest();
    assert_eq!(text.matches("<com:Class ").count(), 2);
    for id in [&folder, &file] {
        assert!(
            text.contains(&format!(
                r#"<com:Class Id="{id}" Path="shellext.dll" ThreadingModel="STA" />"#
            )),
            "the class is this DLL, called on one thread"
        );
    }
}

/// The entry types, each with the class its verb names. The type decides
/// the class, and the class decides what the DLL takes the item for: a file
/// type with the folder's class would open a file as a folder.
#[test]
fn a_folder_gets_the_folder_class_and_a_markdown_file_the_file_class() {
    assert_eq!(
        values("Type"),
        [
            "Directory",
            r"Directory\Background",
            ".md",
            ".markdown",
            ".mmd"
        ]
    );
    let (folder, file) = (shellext::class_id_text(), shellext::doc_class_id_text());
    let text: String = manifest().split_whitespace().collect();
    for (kind, verb, id) in [
        ("Directory", "Open626Terminal", &folder),
        (r"Directory\Background", "Open626Terminal", &folder),
        (".md", "Open626TerminalFile", &file),
        (".markdown", "Open626TerminalFile", &file),
        (".mmd", "Open626TerminalFile", &file),
    ] {
        let entry = format!(
            r#"<desktop5:ItemTypeType="{kind}"><desktop5:VerbId="{verb}"Clsid="{id}"/></desktop5:ItemType>"#
        );
        assert_eq!(text.matches(&entry).count(), 1, "{kind}");
    }
    assert_eq!(text.matches("<desktop5:ItemType").count(), 5);
    assert_eq!(text.matches("<desktop5:Verb").count(), 5);
}

/// The file types in the menu are the ones the Terminal's panel opens, no
/// more and no fewer.
#[test]
fn the_file_types_are_the_terminals() {
    let terminal: String = include_str!("../../../apps/terminal/src/doc.rs")
        .split_whitespace()
        .collect();
    assert!(terminal.contains(
        r#"constTYPES:[(&str,Kind);3]=[(".md",Kind::Markdown),(".markdown",Kind::Markdown),(".mmd",Kind::Diagram),];"#
    ));
    let types = values("Type");
    assert_eq!(types[2..], [".md", ".markdown", ".mmd"]);
}

#[test]
fn windows_loads_the_dll_in_its_own_host_never_in_explorer() {
    let text = manifest();
    assert_eq!(text.matches("<com:SurrogateServer").count(), 1);
    for other in [
        "<com:ExeServer",
        "<com:InProcessServer",
        "<com:TreatAsClass",
    ] {
        assert!(!text.contains(other), "{other}");
    }
}

#[test]
fn the_package_starts_the_terminal_and_nothing_else() {
    assert_eq!(values("Executable"), ["terminal.exe"]);
    assert_eq!(shellext::TERMINAL_EXE, "terminal.exe");
}

#[test]
fn the_programs_keep_their_own_files_and_registry() {
    let text = manifest();
    for line in [
        "<uap10:AllowExternalContent>true</uap10:AllowExternalContent>",
        "<desktop6:RegistryWriteVirtualization>disabled</desktop6:RegistryWriteVirtualization>",
        "<desktop6:FileSystemWriteVirtualization>disabled</desktop6:FileSystemWriteVirtualization>",
    ] {
        assert_eq!(text.matches(line).count(), 1, "{line}");
    }
}

#[test]
fn the_package_asks_for_two_capabilities_and_no_more() {
    let text = manifest();
    assert_eq!(text.matches("Capability ").count(), 2);
    assert!(text.contains(r#"<rescap:Capability Name="runFullTrust" />"#));
    assert!(text.contains(r#"<rescap:Capability Name="unvirtualizedResources" />"#));
}

#[test]
fn the_identity_is_the_frozen_name_and_the_signers_subject() {
    assert_eq!(manifest().matches(r#" Name="626Labs.Agent""#).count(), 1);
    assert_eq!(values("Name")[0], "626Labs.Agent", "the Identity's name");
    assert_eq!(
        values("Publisher"),
        ["CN=626Labs LLC, O=626Labs LLC, L=FORT WORTH, S=Texas, C=US"]
    );
    assert_eq!(values("ProcessorArchitecture"), ["x64"]);
    // scripts/pack-menu.ps1 replaces this placeholder, and needs it once in
    // the whole file, comments included.
    assert_eq!(values("Version"), ["0.0.0.0"]);
    assert_eq!(MANIFEST.matches(r#"Version="0.0.0.0""#).count(), 1);
}

#[test]
fn the_menu_shows_no_start_menu_entry() {
    assert_eq!(values("AppListEntry"), ["none"]);
}
