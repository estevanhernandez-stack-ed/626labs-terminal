//! Pins on the source of the save and the editor. They only read text, so
//! they run on every platform.

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The source of a Rust file with its tests cut off.
fn above_tests(src: &str) -> &str {
    src.split("#[cfg(all(test, windows))]").next().unwrap()
}

#[test]
fn one_place_writes_a_file_and_it_checks_first() {
    let raw = above_tests(include_str!("../edit.rs"));
    let src = packed(raw);
    // One way to make the new file, and it cannot open one that is there.
    assert_eq!(src.matches("OpenOptions").count(), 1);
    assert!(src.contains("std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)"));
    for word in [
        "fs::write(",
        "File::create(",
        ".truncate(",
        ".append(",
        ".create(true)",
        "fs::copy(",
        "remove_dir",
        "Command::",
    ] {
        assert!(!src.contains(word), "{word}");
    }
    // One rename, of a file that is in the folder of the real one. What
    // is removed is that new file and nothing else.
    assert_eq!(src.matches("fs::rename(").count(), 1);
    assert_eq!(src.matches("fs::remove_file(").count(), 1);
    assert!(src.contains(
        "letplaced=written&&doc::real(&temp).ok().is_some_and(|real|real.parent()==Some(dir));ifplaced&&std::fs::rename(&temp,target).is_ok(){returnOk(());}let_=std::fs::remove_file(&temp);returnErr(Refusal::Failed);"
    ));
    // The save: the text, then every check of opening, then the hash, and
    // only then the write.
    assert!(src.contains(
        "fnsave_seeded(path:&str,text:&str,base:&str,seed:u64)->Result<Answer,Refusal>{//Thetextfirst,beforethedisk.iftext.contains('\\0'){returnErr(Refusal::NotText);}iftext.len()asu64>doc::MAX_BYTES{returnErr(Refusal::TooLarge);}letraw=doc::read(None,path,None)"
    ));
    assert!(src.contains(
        "ifnow!=base{returnOk(Answer::Changed{text:plain(&disk),base:now,});}ifraw.read_only{returnErr(Refusal::ReadOnly);}letbytes=encode(text,shape(&disk,bom));ifbytes.len()asu64>doc::MAX_BYTES{returnErr(Refusal::TooLarge);}write_through(&raw.path,&bytes,seed)?;Ok(Answer::Saved{base:hash(&bytes)})}"
    ));
    // The write is called from the save and from nowhere else.
    assert_eq!(src.matches("write_through(").count(), 2);
    assert_eq!(src.matches("save_seeded(").count(), 2);

    // No other file of the Terminal's own code writes a file of the
    // person: the panel's rules read, and the commands hand over.
    let doc_rs = packed(above_tests(include_str!("../doc.rs")));
    for word in [
        "fs::write(",
        "File::create(",
        "fs::rename(",
        "fs::remove",
        ".write(true)",
        ".append(",
        ".truncate(",
        "create_new",
        ".create(true)",
    ] {
        assert!(!doc_rs.contains(word), "{word}");
    }
    // The Unix part opens with options, to read and never to follow a link.
    // The two names are its import and that one call, so the Windows part
    // has no `OpenOptions`.
    assert!(doc_rs.contains(
        "#[cfg(unix)]pub(crate)fnopen_file(path:&Path)->Result<std::fs::File,Refusal>{usestd::os::unix::fs::OpenOptionsExt;"
    ));
    assert!(doc_rs.contains(
        "letfile=std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK|libc::O_NOFOLLOW|libc::O_NOCTTY).open(path)"
    ));
    assert_eq!(doc_rs.matches("OpenOptions").count(), 2);
    assert!(doc_rs.contains(
        "#[cfg(windows)]letfile=std::fs::File::open(&path).map_err(|_|Refusal::Path(folder::Refusal::NotFound))?;#[cfg(unix)]letfile=open_file(&path)?;"
    ));
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "fndoc_edit_start(mode:State<'_,broadcast::Broadcast>,path:String,)->Result<edit::Draft,String>{"
    ));
    // Broadcast mode turns the editor off: it shows the file's own text.
    assert!(main.contains(
        "ifmode.is_on(){returnErr(\"Editingisoffwhilebroadcastmodeison.\".to_owned());}edit::start(&path).map_err(|r|r.message().to_owned())}"
    ));
    assert!(main.contains(
        "fndoc_edit_save(path:String,text:String,base:String)->Result<edit::Answer,String>{edit::save(&path,&text,&base).map_err(|r|r.message().to_owned())}"
    ));
    assert!(main.contains(
        "fndoc_edit_both(mine:String,theirs:String)->Result<String,String>{edit::both(&mine,&theirs).map_err(|r|r.message().to_owned())}"
    ));
    assert_eq!(main.matches("edit::save(").count(), 1);
    assert_eq!(main.matches("edit::start(").count(), 1);
}

#[test]
fn the_window_holds_the_text_and_rust_does_the_rest() {
    let raw = include_str!("../../ui/edit.js");
    // Three calls to Rust: read, save, and the two texts as one.
    assert_eq!(raw.matches("invoke(").count(), 3);
    assert!(raw.contains("parts.invoke(\"doc_edit_start\", { path: view.path })"));
    assert!(raw.contains("parts.invoke(\"doc_edit_save\", { path: path, text: text, base: base })"));
    assert!(
        raw.contains("parts.invoke(\"doc_edit_both\", { mine: code.get(), theirs: answer.text })")
    );
    let js = packed(raw);
    // The text is in the box of code.js. It goes nowhere else: no shell,
    // no clipboard, no storage, no log.
    assert!(js.contains("varcode=window.DocCode.make({changed:typed,"));
    assert_eq!(js.matches("code.set(").count(), 4);
    assert_eq!(js.matches("code.get()").count(), 3);
    // The only text box is the one of code.js.
    assert!(!js.contains("createElement(\"textarea\")"));
    // At the end of an edit the box is emptied and its undo steps go too,
    // so the text of one file cannot come back in the next.
    assert!(js.contains("wrap.hidden=true;code.set(\"\",true);"));
    // No key goes into the box while an ask shows.
    assert!(js.contains("ask.hidden=false;code.lock(true);"));
    // Four uses of `window`: the editor's box, the key's name, the key's
    // words and the name this script gives itself.
    assert_eq!(js.matches("window.").count(), 4);
    assert_eq!(js.matches("window.DocCode.make(").count(), 1);
    assert_eq!(js.matches("window.Keys.of(e)===\"save\"").count(), 1);
    assert_eq!(js.matches("window.Keys.hint(\"save\")").count(), 1);
    assert_eq!(js.matches("window.DocEdit=").count(), 1);
    for word in [
        "pty_write",
        "doc_quote",
        "term.",
        "clipboard",
        "localStorage",
        "sessionStorage",
        "console.",
        "document.cookie",
        "execCommand",
        "\\r",
        "FileReader",
        "showSaveFilePicker",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // The path of a save is the one that Rust gave at the start.
    assert!(js.contains(
        "on=true;path=draft.path;base=draft.base;saved=String(draft.text);wrap.hidden=false;parts.mode(true);code.set(saved,true);"
    ));
    // A save that wrote; any other answer is a file that changed on disk.
    assert!(js.contains(
        "if(answer&&answer.kind===\"saved\"){base=answer.base;saved=text;warning=\"\";update();say(\"Saved.\",true);if(then)then();return;}conflict(answer);"
    ));
    assert!(js.contains("functionsave(then){if(!on||busy||theirs!==null)return;busy=true;"));
    // The three choices. "Keep mine" saves again from the file as it is
    // now; the other two write nothing.
    assert!(js.contains(
        "[{label:\"Keepmine\",run:keepMine},{label:\"Taketheirs\",run:takeTheirs},{label:\"Showboth\",run:showBoth},]"
    ));
    assert!(js.contains("functionkeepMine(){base=theirs.base;theirs=null;closeAsk();save(null);}"));
    assert!(js.contains(
        "functiontakeTheirs(){code.set(theirs.text,false);saved=theirs.text;base=theirs.base;theirs=null;closeAsk();update();"
    ));
    assert!(js.contains(
        "code.set(String(text),false);saved=answer.text;base=answer.base;theirs=null;closeAsk();update();"
    ));
    assert_eq!(js.matches("save(null)").count(), 3);
    // Unsaved text: the box is not the text on disk.
    assert!(js.contains("functionunsaved(){returnon&&code.get()!==saved;}"));
    assert!(js.contains("if(ask.hidden&&unsaved())save(null);"));
    // To leave asks first. Only Save (after it wrote) and Discard go on.
    assert!(js.contains(
        "functionleave(then,stay){if(!on){then();return;}if(!unsaved()){stop();then();return;}goOn();theirs=null;leaving={then:then,stay:stay||null};"
    ));
    assert!(js.contains(
        "label:\"Save\",cls:\"doc-edit-save\",run:function(){varl=leaving;closeAsk();//Nokeygoesintotheboxbetweenthesaveandtheleave.code.lock(true);save(function(){leaving=null;stop();if(l)l.then();});},"
    ));
    assert!(js.contains(
        "label:\"Discard\",run:function(){varl=leaving;leaving=null;stop();if(l)l.then();},"
    ));
    assert!(js.contains("label:\"Cancel\",run:function(){closeAsk();goOn();code.focus();},"));
    assert_eq!(js.matches("l.then()").count(), 2);
    assert_eq!(js.matches("then();").count(), 5);
    // A save that failed, or found a changed file, keeps the edit.
    assert!(js.contains("busy=false;update();say(String(err));goOn();"));
    assert!(js.contains("functionconflict(answer){theirs=answer;goOn();update();"));

    // The panel: Edit is a switch, and what would put another file in the
    // panel goes through the ask.
    let doc = packed(include_str!("../../ui/doc.js"));
    assert!(doc.contains(
        "functionleave(tab,then,stay){vardoc=tab.doc;if(!doc.edit.active()){then();return;}setShown(tab,true);doc.edit.leave(then,stay);}"
    ));
    assert!(doc.contains("functionunsaved(tab){return!!tab.doc&&tab.doc.edit.unsaved();}"));
    // The fourth is the Changes view, which takes the place of the text.
    assert_eq!(doc.matches("leave(tab,function(){").count(), 4);
    assert!(doc.contains(
        "functionopen(tab,path,base){leave(tab,function(){ask(tab,\"doc_open\",{path:String(path),base:base||null},function(view){arrive(tab,view);});});}"
    ));
    assert!(doc.contains("if(doc.picking)return;leave(tab,function(){picked(tab);});}"));
    assert!(doc
        .contains("if(to<0||to>=doc.history.length)return;leave(tab,function(){keepScroll(doc);"));
    assert!(doc.contains(
        "editBtn.addEventListener(\"click\",function(){if(edit.active())edit.leave(done);elseedit.start(doc.view);});"
    ));
    assert!(doc.contains("changed:function(on){dot.hidden=!on;hooks.unsaved(tab,on);},"));
    assert!(doc.contains(
        "doc.copyBtn.disabled=!view||doc.editing||doc.changing;doc.quoteBtn.disabled=!view||doc.editing||doc.changing;doc.editBtn.disabled=!view||doc.changing;"
    ));
    assert!(doc.contains("panel.appendChild(quotes.el);"));
    assert!(doc.contains("panel.insertBefore(edit.el,quotes.el);"));

    let css = include_str!("../../ui/style.css");
    assert!(css.contains(".doc.editing .doc-body, .doc.editing .doc-quotes { display: none; }"));
    assert!(css.contains(".doc-edit[hidden] { display: none; }"));
    assert!(css.contains(".doc-edit-ask[hidden] { display: none; }"));
    assert!(css.contains(".doc-dot[hidden] { display: none; }"));
    // A narrow panel: the word buttons become signs, so the file's name
    // keeps its room. The rule comes after the one it must win over.
    assert!(css.contains(".doc { container: doc / inline-size; }"));
    assert!(css.contains("@container doc (max-width: 380px) {"));
    assert!(css.contains(".doc-btn.doc-edit-on::before { content: \"\\270e\"; }"));
    let narrow = css.find("@container doc").expect("the narrow rule");
    let wide = css
        .find(".doc-btn.doc-edit-on {")
        .expect("the Edit button's rule");
    assert!(wide < narrow);
}

/// The code editor is the bundled one, it gets text and gives text, and it
/// does nothing else.
#[test]
fn the_code_editor_is_the_bundled_one_and_gets_text_only() {
    let raw = include_str!("../../ui/code.js");
    // Two scripts, both bundled, loaded when a file is first edited.
    assert!(raw
        .contains("var SOURCES = [\"vendor/codemirror.js\", \"vendor/codemirror-markdown.js\"];"));
    let js = packed(raw);
    assert_eq!(js.matches("createElement(\"script\")").count(), 1);
    assert!(js.contains("vars=document.createElement(\"script\");s.src=SOURCES[i];"));
    assert_eq!(js.matches(".src=").count(), 1);
    let page = packed(include_str!("../../ui/index.html"));
    assert!(page.contains("<linkrel=\"stylesheet\"href=\"vendor/codemirror.css\"/>"));
    assert!(!page.contains("codemirror.js"));
    assert!(!page.contains("codemirror-markdown"));
    // The text goes in and comes out as text, in one place each.
    assert_eq!(js.matches("cm.setValue(value);").count(), 1);
    assert_eq!(js.matches("cm.getValue()").count(), 1);
    assert_eq!(js.matches("cm.setValue(").count(), 2);
    assert_eq!(js.matches("box.value").count(), 2);
    // A text that the code put in is not a key of the person.
    assert!(js.contains("quiet=true;cm.setValue(value);quiet=false;held=null;"));
    assert!(js.contains("cm.on(\"changes\",function(){held=null;if(!quiet)parts.changed();});"));
    // Another file's text: no undo step leads back to the file before.
    assert!(js.contains("if(fresh){cm.clearHistory();cm.setCursor(0,0);cm.scrollTo(0,0);}"));
    // It opens no file that is dropped on it, and it loads no mode for a
    // language inside a code block.
    assert!(js.contains("dragDrop:false,"));
    assert!(js.contains("fencedCodeBlockHighlighting:false,xml:false,"));
    assert!(js.contains("inputStyle:\"contenteditable\","));
    // The panel's keys stay the panel's. Tab indents, and Esc is the way out.
    assert!(js.contains(
        "varextraKeys=window.Keys.isMac()?{\"Cmd-S\":false,\"Cmd-[\":false,\"Cmd-]\":false}:{\"Ctrl-S\":false,\"Alt-Left\":false,\"Alt-Right\":false};"
    ));
    assert!(js.contains("extraKeys.Esc=function(){parts.out();};"));
    // That set, Tab, Shift+Tab and Esc are what the editor gets.
    assert!(js.contains("extraKeys:extraKeys,});"));
    assert_eq!(js.matches("extraKeys").count(), 6);
    let keys = packed(include_str!("../../ui/keys.js"));
    assert!(keys.contains("isMac:function(){returnkeys.platform===\"macos\";},"));
    assert!(js.contains("screenReaderLabel:LABEL+\".\"+KEYS,"));
    // The colours follow the name's ending and nothing else of the file.
    assert!(js.contains("if(/\\.(md|markdown)$/i.test(String(name))){"));
    assert_eq!(js.matches("setOption(\"mode\",modeFor(name))").count(), 1);
    // A screen reader gets a text field of several lines.
    assert!(js.contains(
        "field.setAttribute(\"role\",\"textbox\");field.setAttribute(\"aria-multiline\",\"true\");"
    ));
    // A text that a tool set in the field itself: only text and line
    // breaks count, and nothing is taken in while an ask shows.
    assert!(js.contains(
        "for(;n;n=n.nextSibling){if(n.nodeType===3)text+=n.nodeValue;elseif(n.nodeName===\"BR\")text+=\"\\n\";elsereturn;}if(cm.getOption(\"readOnly\"))cm.refresh();elsecm.setValue(text);},FOREIGN_MS);"
    ));
    assert!(js.contains("}).observe(field,{childList:true});"));
    // Not while an input method composes.
    assert!(js.contains("if(!n||composing)return;"));
    assert!(js.contains(
        "field.addEventListener(\"compositionstart\",function(){composing=true;});field.addEventListener(\"compositionend\",function(){composing=false;});"
    ));
    // When it does not load, the plain box does the work.
    assert!(js.contains("s.onerror=function(){done(false);};"));
    assert!(js.contains("if(ok&&!cm)build();"));
    assert!(js.contains("then(cm!==null);"));
    for word in [
        "invoke(",
        "__TAURI__",
        "pty_write",
        "clipboard",
        "localStorage",
        "sessionStorage",
        "console.",
        "document.cookie",
        "document.execCommand",
        "FileReader",
        "fetch(",
        "XMLHttpRequest",
        "http",
        "innerHTML",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // The editor fills its place and scrolls inside it.
    let css = include_str!("../../ui/style.css");
    assert!(
        css.contains(".doc-edit-code .CodeMirror { position: absolute; inset: 0; height: auto; }")
    );
    assert!(css.contains(".doc-edit-code.locked .CodeMirror { opacity: 0.6; }"));
    // Git keeps the bundled files byte for byte, so the pins hold on Windows.
    let attrs = include_str!("../../../../.gitattributes");
    for name in ["codemirror.js", "codemirror.css", "codemirror-markdown.js"] {
        assert!(attrs.contains(&format!("apps/terminal/ui/vendor/{name} -text")));
    }
}

#[test]
fn a_tab_and_the_window_ask_before_they_close_on_unsaved_text() {
    let main = packed(include_str!("../../ui/main.js"));
    // A tab closes through one function, which asks first.
    assert!(main.contains(
        "functioncloseTab(tab){if(tab.closed)return;if(!window.DocPanel.unsaved(tab)){endTab(tab);return;}activate(tab);window.DocPanel.leave(tab,function(){endTab(tab);});}"
    ));
    // And one more for a tab that moved to another window (`move_page.rs`),
    // and one for a tab of the last run that could not come back
    // (`reopen.rs`): it has no shell and no panel yet.
    assert_eq!(main.matches("endTab(").count(), 5);
    assert_eq!(main.matches("tab.closed=true").count(), 1);
    // The tab shows a dot, does not close by itself, and Rust is told.
    assert!(main.contains(
        "unsaved:function(tab,on){tab.unsaved=on;tab.tabEl.classList.toggle(\"unsaved\",on);if(on)touch(tab);invoke(\"doc_unsaved\",{unsaved:tabs.some(function(t){returnt.unsaved===true;}),});},"
    ));
    // The window's close button: each tab with unsaved text asks in turn.
    assert!(main.contains(
        "functionclosing(){vartab=tabs.filter(function(t){returnwindow.DocPanel.unsaved(t);})[0];if(!tab){invoke(\"close_decided\",{close:true});return;}activate(tab);window.DocPanel.leave(tab,closing,function(){invoke(\"close_decided\",{close:false});});}"
    ));
    assert!(main.contains("on(\"close-asked\",function(){invoke(\"close_seen\");closing();});"));
    assert_eq!(main.matches("close_decided").count(), 2);

    let rust = packed(include_str!("../main.rs"));
    assert!(rust.contains(
        "tauri::WindowEvent::CloseRequested{api,..}=>{letapp=window.app_handle();ifapp.state::<edit::Closings>().of(window.label()).hold(){api.prevent_close();let_=app.emit_to(window.label(),\"close-asked\",());}}"
    ));
    assert_eq!(rust.matches("prevent_close").count(), 1);
    // Each window has its own state: another window's text does not hold
    // this one, and the ask goes to the window that is closing.
    assert!(rust.contains(".manage(edit::Closings::default())"));
    assert!(!rust.contains("edit::Closing>"));
    assert_eq!(rust.matches("closing.of(window.label())").count(), 4);
    assert!(rust.contains(
        "fnclose_decided(window:tauri::WebviewWindow,closing:State<'_,edit::Closings>,close:bool){closing.of(window.label()).decided(close);ifclose{let_=window.close();}}"
    ));
    assert!(rust.contains(
        "fnclose_window(window:tauri::WebviewWindow,closing:State<'_,edit::Closings>){closing.of(window.label()).decided(true);let_=window.close();}"
    ));
    assert!(rust.contains(
        "fndoc_unsaved(window:tauri::WebviewWindow,closing:State<'_,edit::Closings>,unsaved:bool){closing.of(window.label()).set_unsaved(unsaved);}"
    ));
    assert!(rust.contains(
        "fnclose_seen(window:tauri::WebviewWindow,closing:State<'_,edit::Closings>){closing.of(window.label()).seen();}"
    ));
    assert!(rust.contains("close_window,close_seen,close_decided,window_new,"));
    let css = include_str!("../../ui/style.css");
    assert!(css.contains(".tab.unsaved .tab-close::before { content: \"\\25cf\";"));
}
