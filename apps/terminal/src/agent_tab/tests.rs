//! No test here starts a program. The folders are ones that the test made.

use super::*;

fn folder_for(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("terminal-agent-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder for the test");
    // The folder as the disk names it, as `doc::real` gives it.
    doc::real(&dir).expect("the folder is real")
}

fn packed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn code(text: &str) -> String {
    let lines = text.lines().filter(|l| !l.trim_start().starts_with("//"));
    packed(&lines.collect::<Vec<_>>().join("\n"))
}

#[test]
fn a_name_is_one_plain_word() {
    let long = "a".repeat(MAX_NAME);
    for good in [
        "a",
        "7",
        "fix-login",
        "fix_login",
        "Fix-Login-2",
        "a-",
        "0_0",
        long.as_str(),
    ] {
        assert!(name_ok(good), "{good}");
    }
    assert_eq!(MAX_NAME, 40);
    let too_long = "a".repeat(MAX_NAME + 1);
    for bad in [
        "",
        " ",
        "-a",
        "_a",
        "--help",
        "-",
        ".",
        "..",
        ".a",
        "a.b",
        "a b",
        " a",
        "a ",
        "a/b",
        "a\\b",
        "a:b",
        "a;b",
        "a&b",
        "a|b",
        "a$b",
        "a`b",
        "a'b",
        "a\"b",
        "a(b",
        "a%b",
        "a^b",
        "a*b",
        "a?b",
        "a~b",
        "a#b",
        "a=b",
        "a,b",
        "a\tb",
        "a\nb",
        "a\rb",
        "a\u{1b}b",
        "a\u{0}b",
        "caf\u{e9}",
        "a\u{202e}b",
        "\u{ff41}",
        too_long.as_str(),
    ] {
        assert!(!name_ok(bad), "{bad:?}");
    }
}

#[test]
fn the_one_line_is_fixed_text_and_the_name_with_no_line_end() {
    assert_eq!(
        line("fix-login").as_deref(),
        Some("claude --worktree fix-login")
    );
    assert_eq!(line("a").as_deref(), Some("claude --worktree a"));
    for bad in ["", "-a", "a b", "a\r", "a\n", "a;b", "a\rclaude"] {
        assert_eq!(line(bad), None, "{bad:?}");
    }
    // Every line that can be made is the fixed start and a checked name:
    // no control character, and so no Enter.
    let made = line(&"Z".repeat(MAX_NAME)).expect("a line");
    assert!(made.starts_with(LINE) && !made.chars().any(|c| c.is_control()));
    assert_eq!(LINE, "claude --worktree ");
    let here = code(include_str!("../agent_tab.rs"));
    assert!(here.contains(
        "pubfnline(name:&str)->Option<String>{name_ok(name).then(||format!(\"{LINE}{name}\"))}"
    ));
    // Nothing here writes to a shell, starts a program or reads a hook.
    for no in ["Command", ".write(", "spawn", "send_line", "stage", "hook"] {
        assert!(!here.contains(no), "{no}");
    }
}

#[test]
fn an_agent_tab_opens_at_the_top_of_the_tab_s_repository() {
    let top = folder_for("place");
    let deep = top.join("src").join("ui");
    std::fs::create_dir_all(&deep).unwrap();
    let text = |p: &Path| p.to_string_lossy().into_owned();
    // No repository yet.
    assert_eq!(place(Some(&text(&deep)), "a"), Err(Refusal::NoRepo));
    std::fs::create_dir_all(top.join(".git")).unwrap();
    assert_eq!(place(Some(&text(&deep)), "a").as_deref(), Ok(top.as_path()));
    assert_eq!(place(Some(&text(&top)), "a").as_deref(), Ok(top.as_path()));
    // The name is checked before any folder is looked at.
    assert_eq!(place(Some(&text(&deep)), "a b"), Err(Refusal::Name));
    assert_eq!(place(None, "a b"), Err(Refusal::Name));
    assert_eq!(place(Some("\\\\server\\share"), "-a"), Err(Refusal::Name));
    assert_eq!(place(None, "a"), Err(Refusal::NoFolder));
    let gone = top.join("not-there");
    for bad in ["", "relative", "\\\\server\\share\\x", "//server/share/x"] {
        assert_eq!(place(Some(bad), "a"), Err(Refusal::Folder), "{bad}");
    }
    assert_eq!(place(Some(&text(&gone)), "a"), Err(Refusal::Folder));
    let here = code(include_str!("../agent_tab.rs"));
    assert!(here.contains(
        "if!name_ok(name){returnErr(Refusal::Name);}letraw=folder.ok_or(Refusal::NoFolder)?;\
         letasked=folder::check_folder(raw).map_err(|_|Refusal::Folder)?;\
         letreal=doc::real(&asked).map_err(|_|Refusal::Folder)?;\
         changes::root_of(&real).ok_or(Refusal::NoRepo)"
    ));
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn the_worktree_s_folder_comes_from_the_name_alone() {
    let root = Path::new(if cfg!(windows) {
        "C:\\work\\show"
    } else {
        "/work/show"
    });
    let at = worktree(root, "fix-login").expect("a folder");
    assert_eq!(at, root.join(".claude").join("worktrees").join("fix-login"));
    assert_eq!(WORKTREES, [".claude", "worktrees"]);
    for bad in ["", "..", "a/b", "a\\b", ".", "-a", "a b"] {
        assert_eq!(worktree(root, bad), None, "{bad:?}");
    }
}

/// A repository in a folder of the test, with one worktree as Claude Code
/// makes it: a folder that holds a file `.git`.
fn repo_with(tag: &str, name: &str) -> (PathBuf, PathBuf) {
    let top = folder_for(tag);
    std::fs::create_dir_all(top.join(".git")).unwrap();
    std::fs::create_dir_all(top.join("src")).unwrap();
    let tree = top.join(".claude").join("worktrees").join(name);
    std::fs::create_dir_all(tree.join("src")).unwrap();
    std::fs::write(tree.join(".git"), b"gitdir: elsewhere\n").unwrap();
    (top, tree)
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[test]
fn the_changes_view_of_an_agent_tab_reads_its_worktree() {
    let (top, tree) = repo_with("seat", "fix-login");
    // From the repository's top and from a folder inside it.
    for from in [top.clone(), top.join("src")] {
        assert_eq!(
            worktree_of(Some(&text(&from)), "fix-login").as_deref(),
            Ok(tree.as_path()),
            "{}",
            from.display()
        );
    }
    // A tab whose shell went into its own worktree still reads it.
    for from in [tree.clone(), tree.join("src")] {
        assert_eq!(
            worktree_of(Some(&text(&from)), "fix-login").as_deref(),
            Ok(tree.as_path())
        );
    }
    assert_eq!(
        seat(Some(text(&top)), Some("fix-login")),
        Ok(Some(text(&tree)))
    );
    // A tab that is no agent tab keeps its folder as it is, unread.
    assert_eq!(
        seat(Some("anything".to_owned()), None),
        Ok(Some("anything".to_owned()))
    );
    assert_eq!(seat(None, None), Ok(None));
    let _ = std::fs::remove_dir_all(&top);
}

#[test]
fn a_worktree_that_is_not_there_or_is_no_worktree_is_refused() {
    let (top, tree) = repo_with("refused", "fix-login");
    let from = text(&top);
    // No folder of that name.
    assert_eq!(worktree_of(Some(&from), "other"), Err(Refusal::NoWorktree));
    // A folder with no `.git`: git would read the repository above it.
    let bare = top.join(".claude").join("worktrees").join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    assert_eq!(worktree_of(Some(&from), "bare"), Err(Refusal::NoWorktree));
    // A file of that name.
    std::fs::write(top.join(".claude").join("worktrees").join("a-file"), b"x").unwrap();
    assert_eq!(worktree_of(Some(&from), "a-file"), Err(Refusal::NoWorktree));
    // The name is checked first, and then the tab's folder.
    assert_eq!(worktree_of(Some(&from), "../fix-login"), Err(Refusal::Name));
    assert_eq!(worktree_of(Some(&from), ""), Err(Refusal::Name));
    assert_eq!(worktree_of(None, "fix-login"), Err(Refusal::NoFolder));
    assert_eq!(seat(None, Some("fix-login")), Err(Refusal::NoFolder));
    assert_eq!(seat(Some(from.clone()), Some("a b")), Err(Refusal::Name));
    let outside = folder_for("refused-outside");
    assert_eq!(
        worktree_of(Some(&text(&outside)), "fix-login"),
        Err(Refusal::NoRepo)
    );
    // The worktree goes away when its session ends with no change.
    std::fs::remove_dir_all(&tree).unwrap();
    assert_eq!(
        worktree_of(Some(&from), "fix-login"),
        Err(Refusal::NoWorktree)
    );
    let _ = std::fs::remove_dir_all(&top);
    let _ = std::fs::remove_dir_all(&outside);
}

/// A link in the place of the worktree, or above it, leads nowhere: the
/// folder that is read is one of the repository's own folder of worktrees.
#[cfg(unix)]
#[test]
fn a_link_does_not_lead_the_view_out_of_the_repository() {
    use std::os::unix::fs::symlink;
    let (top, _tree) = repo_with("links", "fix-login");
    let from = text(&top);
    let away = folder_for("links-away");
    std::fs::write(away.join(".git"), b"gitdir: elsewhere\n").unwrap();
    symlink(&away, top.join(".claude").join("worktrees").join("away")).unwrap();
    assert_eq!(worktree_of(Some(&from), "away"), Err(Refusal::NoWorktree));
    // The folder of worktrees itself is a link.
    let (second, _) = repo_with("links-second", "x");
    std::fs::remove_dir_all(second.join(".claude")).unwrap();
    std::fs::create_dir_all(away.join("worktrees").join("fix-login")).unwrap();
    std::fs::write(
        away.join("worktrees").join("fix-login").join(".git"),
        b"gitdir: elsewhere\n",
    )
    .unwrap();
    symlink(&away, second.join(".claude")).unwrap();
    assert_eq!(
        worktree_of(Some(&text(&second)), "fix-login"),
        Err(Refusal::NoWorktree)
    );
    // A link to another worktree of the same folder is that worktree.
    symlink(
        top.join(".claude").join("worktrees").join("fix-login"),
        top.join(".claude").join("worktrees").join("same"),
    )
    .unwrap();
    assert_eq!(
        worktree_of(Some(&from), "same").as_deref(),
        Ok(top
            .join(".claude")
            .join("worktrees")
            .join("fix-login")
            .as_path())
    );
    for dir in [&top, &away, &second] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A junction needs no admin rights, unlike a symlink. False when the
/// machine refuses to make one. The helper of `doc/tests.rs`.
#[cfg(windows)]
fn junction(link: &Path, target: &Path) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// The same on Windows, with junctions.
#[cfg(windows)]
#[test]
fn a_junction_does_not_lead_the_view_out_of_the_repository() {
    let (top, tree) = repo_with("junctions", "fix-login");
    let from = text(&top);
    let away = folder_for("junctions-away");
    std::fs::write(away.join(".git"), b"gitdir: elsewhere\n").unwrap();
    let trees = top.join(".claude").join("worktrees");
    if junction(&trees.join("away"), &away) {
        assert_eq!(worktree_of(Some(&from), "away"), Err(Refusal::NoWorktree));
    }
    // A junction to another worktree of the same folder is that worktree.
    if junction(&trees.join("same"), &tree) {
        assert_eq!(
            worktree_of(Some(&from), "same").as_deref(),
            Ok(tree.as_path())
        );
    }
    // The folder `.claude` itself is a junction.
    let (second, _) = repo_with("junctions-second", "x");
    std::fs::remove_dir_all(second.join(".claude")).unwrap();
    let far = away.join("worktrees").join("fix-login");
    std::fs::create_dir_all(&far).unwrap();
    std::fs::write(far.join(".git"), b"gitdir: elsewhere\n").unwrap();
    if junction(&second.join(".claude"), &away) {
        assert_eq!(
            worktree_of(Some(&text(&second)), "fix-login"),
            Err(Refusal::NoWorktree)
        );
    }
    for dir in [&top, &second, &away] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn the_worktree_is_found_by_fixed_steps() {
    let here = code(include_str!("../agent_tab.rs"));
    assert!(here.contains(
        "pubfnworktree_of(folder:Option<&str>,name:&str)->Result<PathBuf,Refusal>{\
         letroot=place(folder,name)?;ifis_worktree(&root,name){returnOk(root);}\
         letasked=worktree(&root,name).ok_or(Refusal::Name)?;\
         letreal=doc::real(&asked).map_err(|_|Refusal::NoWorktree)?;\
         letown=real.parent()==asked.parent();\
         if!own||real.join(\".git\").symlink_metadata().is_err(){returnErr(Refusal::NoWorktree);}\
         Ok(real)}"
    ));
    assert!(here.contains(
        "letSome(name)=agentelse{returnOk(folder);};letat=worktree_of(folder.as_deref(),name)?;"
    ));
    // The three names above a worktree, and the name itself.
    let root = Path::new(if cfg!(windows) { "C:\\r" } else { "/r" });
    let tree = root.join(".claude").join("worktrees").join("a");
    assert!(is_worktree(&tree, "a"));
    for (path, name) in [
        (tree.clone(), "b"),
        (tree.join("src"), "a"),
        (root.join("worktrees").join("a"), "a"),
        (root.join(".claude").join("a"), "a"),
        (root.join(".claude").join("other").join("a"), "a"),
        (root.join("x").join("worktrees").join("a"), "a"),
        (root.to_path_buf(), "r"),
    ] {
        assert!(!is_worktree(&path, name), "{}", path.display());
    }
    assert!(!is_worktree(
        &root.join(".claude").join("worktrees").join(".."),
        ".."
    ));
}

#[test]
fn a_refusal_s_text_holds_no_path_and_no_name() {
    for r in [
        Refusal::Name,
        Refusal::NoFolder,
        Refusal::Folder,
        Refusal::NoRepo,
        Refusal::NoWorktree,
    ] {
        let text = r.message();
        assert!(!text.is_empty() && text.ends_with('.'), "{text}");
        assert!(
            !text.contains('\\') && !text.contains('/') && !text.contains('{'),
            "{text}"
        );
    }
    assert_eq!(
        Refusal::Name.message(),
        "A name has 1 to 40 letters, digits, - or _, and starts with a letter or a digit."
    );
}

const MAIN: &str = include_str!("../main.rs");
const PAGE: &str = include_str!("../../ui/main.js");

#[test]
fn rust_checks_the_name_and_writes_one_line_with_no_line_end() {
    let main = code(MAIN);
    assert!(main.contains(
        "fnagent_place(folder:Option<String>,name:String)->Result<String,String>{\
         agent_tab::place(folder.as_deref(),&name).map(|top|top.to_string_lossy().into_owned())\
         .map_err(|r|r.message().to_owned())}"
    ));
    // The line is made from the name by `line` and by nothing else. The
    // machine is asked first, as for a quote, and the bytes are the line's
    // own: no line end is put after them.
    assert!(main.contains(
        "fnagent_line(sessions:State<'_,Sessions>,approvals:State<'_,approval::Approvals>,id:u32,name:String,)\
         ->Result<(),String>{letline=agent_tab::line(&name).ok_or(agent_tab::Refusal::Name.message())?;\
         letfree=approvals.0.lock().map_err(|_|\"approvalsareunavailable\")?.may_type(id);\
         if!free{returnErr(approval::TYPING_HELD.to_owned());}\
         sessions.write(id,line.as_bytes()).map_err(|_|\"Thattabhasnoshell.\".to_owned())}"
    ));
    assert_eq!(main.matches("agent_tab::line(").count(), 1);
    assert_eq!(main.matches("agent_tab::place(").count(), 1);
    // The writer that adds a line end is not used for it.
    let at = main.find("fnagent_line(").expect("the command");
    let body = &main[at..at
        + main[at..]
            .find("#[tauri::command")
            .expect("the next command")];
    assert!(!body.contains("send_line") && !body.contains("\\r") && !body.contains("\\n"));
    // The Changes view of an agent tab reads its worktree, in both commands.
    let seat =
        "letfolder=agent_tab::seat(folder,agent.as_deref()).map_err(|r|r.message().to_owned())?;";
    assert_eq!(main.matches(seat).count(), 2);
    assert_eq!(main.matches("agent_tab::seat(").count(), 2);
    assert!(main.contains("changes_file,agent_place,agent_line,"));
    assert!(main.contains("modagent_tab;"));
    // Nothing of it is in the pipe, the Lab's link or the hook.
    for other in [
        include_str!("../agent_link.rs"),
        include_str!("../stage_hook.rs"),
        include_str!("../tab_state.rs"),
        include_str!("../pty.rs"),
    ] {
        let other = other.split("#[cfg(test)]").next().unwrap_or(other);
        assert!(!other.contains("agent_tab") && !other.contains("--worktree"));
    }
}

#[test]
fn the_page_asks_for_a_name_and_rust_does_the_rest() {
    let js = code(PAGE);
    // One field at a time, for the tab in front.
    assert!(js.contains("functionagentTab(){if(agentAsk){agentAsk.focus();return;}varfolder=active&&active.folder?active.folder:null;"));
    assert!(
        js.contains("field.maxLength=40;field.spellcheck=false;field.placeholder=\"Agentname\";")
    );
    assert!(js
        .contains("strip.insertBefore(slot,document.getElementById(\"new-tab\"));agentAsk=field;"));
    // The text of the field goes to Rust as it is. An empty field opens
    // nothing, and a refusal shows Rust's words and keeps the field.
    assert!(js.contains(
        "vartake=function(){varname=field.value;if(asked)return;if(!name){back();return;}\
         varsame=tabs.filter(function(t){return!t.closed&&t.agent===name;})[0];\
         if(same){end();activate(same);showNotice(AGENT_OPEN);return;}asked=true;\
         invoke(\"agent_place\",{folder:folder,name:name}).then(function(place){if(agentAsk!==field)return;\
         end();newTab(String(place),{agent:name});},function(err){asked=false;if(agentAsk!==field)return;\
         showNotice(String(err));field.focus();field.select();});};"
    ));
    assert!(js.contains(
        "field.addEventListener(\"keydown\",function(e){if(e.key===\"Enter\")take();\
         elseif(e.key===\"Escape\")back();elsereturn;e.preventDefault();e.stopPropagation();});\
         field.addEventListener(\"blur\",function(){if(!asked)end();});field.focus();}"
    ));
    assert!(js.contains("varAGENT_OPEN=\"Anagenttabwiththatnameisopen.Itisinfrontnow.\";"));
    // The tab has the name at once. The line is asked for when the shell
    // is there, with the tab's number and the name: the page makes no text
    // for the shell.
    assert!(js.contains(
        "varagent=opts&&typeofopts.agent===\"string\"?opts.agent:null;\
         if(agent!==null){tab.agent=agent;tab.name=agent;nameTab(tab,agent,false);}"
    ));
    assert!(js.contains(
        "showFolder(tab,res.folder);if(agent!==null){invoke(\"agent_line\",{id:tab.id,name:agent})\
         .then(function(){},function(err){showNotice(String(err));});}"
    ));
    assert_eq!(js.matches("\"agent_line\"").count(), 1);
    assert_eq!(js.matches("\"agent_place\"").count(), 1);
    assert!(!js.contains("--worktree") && !js.contains("claude--"));
    // A tab that moves to another window is an agent tab there too.
    assert_eq!(js.matches("tab.agent=").count(), 2);
    assert!(js.contains("touch(tab);if(carry.agent)tab.agent=String(carry.agent);"));
    let carry = code(include_str!("../../ui/carry.js"));
    assert!(carry.contains("name:tab.name||null,agent:tab.agent||null,});"));
    // The key, the tab's menu and the menu of the + button.
    assert!(js.contains("elseif(which===\"needs\")goNeeds();elseif(which===\"agent\")agentTab();elseif(which===\"desk\")toggleDesk();}"));
    assert_eq!(js.matches("agentTab").count(), 4);
    let keys = code(include_str!("../../ui/keys.js"));
    assert!(keys.contains("agent:\"Ctrl+Shift+E\","));
    assert!(keys.contains("agent:\"Cmd+Shift+E\","));
    assert!(keys.contains(
        "if(k===\"g\"&&e.shiftKey)return\"changes\";if(k===\"e\"&&e.shiftKey)return\"agent\";if(k===\"d\"&&e.shiftKey)return\"desk\";}}"
    ));
    assert!(keys.contains("if(k===\"g\")return\"changes\";if(k===\"e\")return\"agent\";"));
    assert_eq!(keys.matches("return\"agent\";").count(), 2);
    // The Changes view says which tab it is for, in both calls.
    let view = code(include_str!("../../ui/changes.js"));
    assert_eq!(view.matches("agent:tab.agent||null").count(), 2);
    assert!(view.contains("{folder:tab.folder||null,agent:tab.agent||null,scope:scope}"));
    assert!(view.contains("{folder:tab.folder||null,agent:tab.agent||null,path:f.path,"));
    let css = packed(include_str!("../../ui/style.css"));
    assert!(
        css.contains(".agent-ask{align-self:center;flex:00auto;width:150px;margin-left:0.25rem;}")
    );
    assert!(css.contains(".agent-askinput{box-sizing:border-box;width:100%;height:22px;"));
}
