//! Pins on the source of the panel: what the window's scripts, the style
//! sheet, the config and the Rust commands say. They only read text, so they
//! run on every platform.

// ---- The window's side of the panel, read from its source. White space
// is cut first, so line ends and the formatter do not matter.

fn packed(text: &str) -> String {
    text.split_whitespace().collect()
}

/// The names of the Rust commands that the panel's script names. It calls
/// Rust in six places only, and each takes the name as a quoted word.
fn commands(js: &str) -> Vec<&str> {
    assert_eq!(js.matches("invoke(").count(), 7);
    assert!(js.contains("hooks.invoke(\"doc_list\","));
    assert!(js.contains("hooks.invoke(\"doc_source\","));
    assert!(js.contains("hooks.invoke(\"doc_web\","));
    assert!(js.contains("hooks.invoke(\"doc_web_open\","));
    assert!(js.contains("hooks.invoke(command, args)"));
    assert!(js.contains("hooks.invoke(\"doc_stamp\","));
    assert!(js.contains("hooks.invoke(\"doc_pick\","));
    let mut names: Vec<&str> = js
        .split('"')
        .filter(|word| word.starts_with("doc_"))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

#[test]
fn html_enters_the_page_in_two_places_only() {
    // The text from Rust, into a holder whose nodes go into the panel.
    let doc = packed(include_str!("../../ui/doc.js"));
    assert_eq!(doc.matches("innerHTML").count(), 1);
    assert!(doc.contains("holder.innerHTML=view.html;"));
    // The SVG that Mermaid made, with its links cut right after.
    let diagram = packed(include_str!("../../ui/diagram.js"));
    assert_eq!(diagram.matches("innerHTML").count(), 1);
    assert!(diagram.contains(
        "figure.innerHTML=out.svg;unlink(figure);pre.parentNode.replaceChild(figure,pre);"
    ));
    let main = packed(include_str!("../../ui/main.js"));
    assert_eq!(main.matches("innerHTML").count(), 0);
    let paths = packed(include_str!("../../ui/paths.js"));
    assert_eq!(paths.matches("innerHTML").count(), 0);
    // clip.js reads a clean copy out as text, once, for the clipboard. It
    // puts no HTML into the page.
    let clip = packed(include_str!("../../ui/clip.js"));
    assert_eq!(clip.matches("innerHTML").count(), 1);
    assert!(clip.contains("functionmade(holder,text){return{html:holder.innerHTML,text:text};}"));
    // quote.js shows a quote as text and makes no HTML.
    let quote = packed(include_str!("../../ui/quote.js"));
    assert_eq!(quote.matches("innerHTML").count(), 0);
    // edit.js holds a file's text in a text box, as its value.
    let edit = packed(include_str!("../../ui/edit.js"));
    assert_eq!(edit.matches("innerHTML").count(), 0);
    // code.js hands that text to the code editor as text.
    let code = packed(include_str!("../../ui/code.js"));
    assert_eq!(code.matches("innerHTML").count(), 0);
    for js in [&doc, &diagram, &main, &paths, &clip, &quote, &edit, &code] {
        for word in [
            "insertAdjacentHTML",
            "outerHTML",
            "document.write",
            "eval(",
            "newFunction",
            "window.open",
            "location.",
            ".href",
            "srcdoc",
            "createContextualFragment",
            "DOMParser",
            "fetch(",
            "XMLHttpRequest",
            "https://",
        ] {
            assert!(!js.contains(word), "{word}");
        }
    }
    // Nothing in the panel navigates the window.
    assert!(doc.contains(
        "if(e.target&&e.target.closest&&e.target.closest(\".doca\"))e.preventDefault();"
    ));
}

#[test]
fn diagrams_are_drawn_in_strict_mode_from_the_bundled_file_only() {
    let raw = include_str!("../../ui/diagram.js");
    let js = packed(raw);
    // Strict, no HTML labels, no error picture, the size limit.
    for setting in [
        "startOnLoad:false,",
        "securityLevel:\"strict\",",
        "htmlLabels:false,flowchart:{htmlLabels:false},",
        "maxTextSize:MAX_TEXT,",
        "suppressErrorRendering:true,",
    ] {
        assert!(js.contains(setting), "{setting}");
    }
    assert_eq!(js.matches("mermaid.initialize(").count(), 1);
    assert!(js.contains("varMAX_DIAGRAMS=20;varMAX_TEXT=50000;"));
    assert!(js.contains("if(i>=MAX_DIAGRAMS){") && js.contains("pre.textContent.length>MAX_TEXT"));
    // The file comes from the app, by one fixed name, when a diagram needs it.
    assert!(js.contains("varSOURCE=\"vendor/mermaid.min.js\";"));
    assert_eq!(js.matches("createElement(\"script\")").count(), 1);
    assert!(js.contains("vars=document.createElement(\"script\");s.src=SOURCE;"));
    assert!(js.contains("if(blocks.length===0)returnPromise.resolve();"));
    // One call loads it, after the check that there is a diagram to draw.
    assert_eq!(js.matches("load()").count(), 2);
    assert!(js.contains("functionload(){if(loading)returnloading;"));
    assert!(js.contains("if(!alive())return;returnload().then("));
    // The only addresses in the script are the two XML names.
    let addresses: Vec<&str> = raw.split('"').filter(|word| word.contains("://")).collect();
    assert_eq!(
        addresses,
        ["http://www.w3.org/2000/svg", "http://www.w3.org/1999/xlink"]
    );
    // Every link and handler that Mermaid wrote is cut.
    assert!(js.contains(
        "if(n===\"href\"||n===\"xlink:href\"||n===\"target\"||n.indexOf(\"on\")===0)return;"
    ));
    assert!(js.contains("n.removeAttribute(\"href\");n.removeAttributeNS(XLINK,\"href\");"));
    // A note is plain text.
    assert!(js.contains("note.textContent=why;"));
    assert!(js.contains("more.textContent=String(detail).slice(0,NOTE_MAX);"));

    // The page does not load Mermaid at the start, and Mermaid got no right
    // in the page: no script is evaluated. (WebAssembly may compile, for the
    // pictures of a tab: pictures.rs holds the whole policy.)
    let page = packed(include_str!("../../ui/index.html"));
    assert!(!page.contains("mermaid"));
    assert!(page.contains(
        "<scriptsrc=\"diagram.js\"></script><scriptsrc=\"clip.js\"></script><scriptsrc=\"quote.js\"></script><scriptsrc=\"code.js\"></script><scriptsrc=\"edit.js\"></script><scriptsrc=\"changes.js\"></script><scriptsrc=\"doc.js\"></script><scriptsrc=\"paths.js\"></script><scriptsrc=\"main.js\"></script>"
    ));
    let conf = include_str!("../../tauri.conf.json");
    assert!(conf.contains("\"csp\": \"default-src 'self'; script-src 'self' "));
    assert!(conf.contains("; style-src 'self' 'unsafe-inline'\""));
    assert!(!conf.contains("'unsafe-eval'"));
    // The panel hands its text to the diagram code, in both ways of drawing.
    let doc = packed(include_str!("../../ui/doc.js"));
    assert!(doc.contains("window.DocDiagram.draw(holder,alive)"));
    assert!(doc.contains("window.DocDiagram.draw(doc.body,alive)"));
}

#[test]
fn the_panel_asks_rust_for_every_file() {
    let doc = include_str!("../../ui/doc.js");
    assert_eq!(
        commands(doc),
        [
            "doc_link",
            "doc_list",
            "doc_open",
            "doc_pick",
            "doc_source",
            "doc_stamp",
            "doc_web",
            "doc_web_open"
        ]
    );
    let doc = packed(doc);
    // A link sends its own text and the file it stands in. Rust decides.
    // By a click and by Enter: both go through `act`, which reads one
    // attribute for a file and one for a web address, and no other.
    assert!(doc.contains(
        "functionact(tab,a){if(a.classList.contains(\"web\"))askWeb(tab,a);elsefollow(tab,a.getAttribute(\"data-file\"));}"
    ));
    assert_eq!(doc.matches("act(tab,a);").count(), 2);
    // The third read is of a button that the page made on a drawn diagram:
    // which of its two copies it is.
    assert_eq!(doc.matches("getAttribute(").count(), 3);
    assert!(doc
        .contains("b.getAttribute(\"data-copy\")===\"svg\"?clip.svg(figure):clip.source(figure);"));
    assert_eq!(doc.matches("follow(tab,").count(), 2);
    assert!(doc.contains("{from:doc.view.path,target:String(target),folder:tab.folder||null}"));
    // The three commands exist under those names.
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "startup_info,doc_open,doc_link,doc_stamp,doc_paths,doc_pick,doc_web,doc_web_open,doc_list,doc_source,doc_quote,doc_edit_start,doc_edit_save,doc_edit_both,doc_unsaved,"
    ));
    assert!(main.contains("fndoc_open(mode:State<'_,broadcast::Broadcast>,path:String,base:Option<String>,)->Result<doc::View,String>"));
    assert!(main.contains(
        "fndoc_link(mode:State<'_,broadcast::Broadcast>,from:String,target:String,folder:Option<String>,)->Result<doc::View,String>"
    ));
    assert!(main.contains("fndoc_stamp(path:String)->Option<doc::Stamp>"));
}

#[test]
fn the_window_loads_the_panel_and_hears_the_launch() {
    let page = packed(include_str!("../../ui/index.html"));
    assert!(page.contains(
        "<scriptsrc=\"doc.js\"></script><scriptsrc=\"paths.js\"></script><scriptsrc=\"main.js\"></script>"
    ));
    let main = packed(include_str!("../../ui/main.js"));
    assert!(main.contains("window.DocPanel.attach(tab);"));
    assert!(main.contains("window.DocPanel.init({invoke:invoke,refit:refit,"));
    // `--md`: the file goes beside the tab that asked, the tab of the same
    // start, or the one in front. On air the front tab stays (`quiet.rs`).
    assert!(main.contains(
        "on(\"open-doc\",function(event){varp=event.payload;varmade=p.newTab&&startTab&&!startTab.closed?startTab:null;vartab=(typeofp.tab===\"number\"&&byId(p.tab))||made||active;if(!tab)return;if(tab!==active){if(!mayTakeFront(broadcast.on,false,active!==null)){holdDoc(tab,p.path);return;}activate(tab);}window.DocPanel.open(tab,p.path,null);});"
    ));
    assert!(main.contains("if(info.doc)window.DocPanel.open(first,info.doc.path,null);"));
    // The names of the event and of its fields, as Rust sends them.
    let rust = packed(include_str!("../main.rs"));
    assert!(rust.contains("windows::emit_window(app,to,\"open-doc\",asked);"));
}

#[test]
fn the_hide_key_and_the_widths_are_the_ones_in_the_notes() {
    let doc = packed(include_str!("../../ui/doc.js"));
    // Ctrl+Shift+M, taken before the shell sees it, and Ctrl+Shift+G for
    // the Changes view. The panel asks keys.js for the key's name; the whole
    // Windows table is here.
    assert!(doc.contains(
        "document.addEventListener(\"keydown\",function(e){varwhat=window.Keys.of(e);if(what!==\"panel\"&&what!==\"changes\")return;e.preventDefault();e.stopPropagation();"
    ));
    let keys = packed(include_str!("../../ui/keys.js"));
    assert!(keys.contains(
        "functionwindows(e){if(!isKey(e))returne.ctrlKey?\"open-path\":null;if(e.type!==\"keydown\")returnnull;vark=String(e.key).toLowerCase();if(e.ctrlKey&&!e.altKey){if(e.shiftKey&&k===\"t\")return\"new\";if(e.shiftKey&&k===\"w\")return\"close\";if(e.shiftKey&&k===\"n\"&&!e.metaKey)return\"window\";if(e.key===\"Tab\")returne.shiftKey?\"prev\":\"next\";if(!e.metaKey){if(k===\"c\")returne.shiftKey?\"copy\":\"copy-or-interrupt\";if(k===\"v\"&&!e.shiftKey)return\"paste\";if(k===\"m\"&&e.shiftKey)return\"panel\";if(k===\"b\"&&e.shiftKey)return\"broadcast\";if(k===\"s\"&&e.shiftKey)return\"stage\";if(k===\"s\"&&!e.shiftKey)return\"save\";if(k===\"a\"&&e.shiftKey)return\"needs\";if(k===\"g\"&&e.shiftKey)return\"changes\";if(k===\"e\"&&e.shiftKey)return\"agent\";if(k===\"d\"&&e.shiftKey)return\"desk\";}}if(e.altKey&&!e.ctrlKey&&!e.shiftKey){if(e.key===\"ArrowLeft\")return\"back\";if(e.key===\"ArrowRight\")return\"forward\";}returnnull;}"
    ));
    // Windows gets that table: Rust says the platform, and the Windows
    // table holds until it says macOS.
    assert!(keys.contains("returnplatform===\"macos\"?mac(e):windows(e);"));
    assert!(keys.contains(
        "platform:\"windows\",action:action,of:function(e){returnaction(e,keys.platform);},"
    ));
    assert!(keys.contains("if(word===\"macos\")keys.platform=word;"));
    // One write, and the one read that `isMac` compares.
    assert_eq!(keys.matches("keys.platform=").count(), 2);
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains("fnplatform()->&'staticstr{ifcfg!(windows){\"windows\"}else{\"macos\"}}"));
    // One least width, in the script and in the style sheet.
    assert!(doc.contains("varWIDTH_MIN=220;"));
    let css = packed(include_str!("../../ui/style.css"));
    assert!(css.contains("min-width:220px;max-width:calc(100%-226px);"));
    assert!(css.contains(".doc-divider{flex:006px;"));
    // The file is looked at once a second.
    assert!(doc.contains("varCHECK_MS=1000;") && doc.contains("setInterval(check,CHECK_MS);"));
}

#[test]
fn a_printed_path_opens_only_on_a_ctrl_click() {
    let raw = include_str!("../../ui/paths.js");
    let js = packed(raw);
    // Rust finds the paths; the script sends it the line and nothing else.
    assert_eq!(js.matches("invoke(").count(), 1);
    assert!(js.contains("hooks.invoke(\"doc_paths\",{line:got.text}).then("));
    // One place opens, and only with Ctrl held.
    assert_eq!(js.matches("hooks.open(").count(), 1);
    assert!(js.contains(
        "activate:function(event,text){if(!event||window.Keys.of(event)!==\"open-path\")return;hooks.open(tab,text);},"
    ));
    assert_eq!(js.matches("window.Keys.of(").count(), 1);
    // `open-path` is a click with Ctrl held on Windows (Cmd on macOS), and
    // no key press. `the_hide_key_and_the_widths...` pins the rest.
    let keys = packed(include_str!("../../ui/keys.js"));
    assert!(keys.contains(
        "functionisKey(e){returne.type===\"keydown\"||e.type===\"keyup\"||e.type===\"keypress\";}"
    ));
    assert!(keys.contains("functionwindows(e){if(!isKey(e))returne.ctrlKey?\"open-path\":null;"));
    assert!(keys.contains("functionmac(e){if(!isKey(e))returne.metaKey?\"open-path\":null;"));
    assert!(keys.contains("returnplatform===\"macos\"?mac(e):windows(e);"));
    assert_eq!(keys.matches("?\"open-path\":null").count(), 2);
    assert!(js.contains("text:String(f.text),"));
    // No address and no write to the shell in this script.
    assert!(!raw.contains("://"));
    for word in [
        "pty_write",
        "term.write",
        "term.paste",
        "term.input",
        "onData",
    ] {
        assert!(!js.contains(word), "{word}");
    }
    // Every tab gets the marker, and the open goes to the panel with the
    // tab's folder for a path that has no drive.
    let main = packed(include_str!("../../ui/main.js"));
    assert!(main.contains(
        "window.DocPaths.attach(tab,{invoke:invoke,open:function(t,path){window.DocPanel.open(t,path,t.folder||null);},});"
    ));
    assert_eq!(main.matches("window.DocPaths.attach(").count(), 1);
    // The command exists under that name, takes text and gives places.
    let rust = packed(include_str!("../main.rs"));
    assert!(rust.contains("fndoc_paths(line:String)->Vec<paths::Found>{paths::find(&line)}"));
}

#[test]
fn the_file_dialog_is_asked_for_by_the_person_only() {
    let doc = packed(include_str!("../../ui/doc.js"));
    // One call, with the tab's folder as the place to start. No path goes
    // from the window to the dialog.
    assert_eq!(doc.matches("\"doc_pick\"").count(), 1);
    assert!(doc.contains("hooks.invoke(\"doc_pick\",{folder:tab.folder||null}).then("));
    assert!(doc.contains("if(doc.picking)return;doc.picking=true;"));
    // Two things start it, both a click: the button in the empty panel and
    // the button in the tab bar.
    assert_eq!(doc.matches("pick(tab);").count(), 1);
    assert!(doc.contains("first.addEventListener(\"click\",function(){pick(tab);});"));
    let main = packed(include_str!("../../ui/main.js"));
    assert_eq!(main.matches("DocPanel.pick(").count(), 1);
    assert!(main.contains(
        "document.getElementById(\"open-doc\").addEventListener(\"click\",function(){if(active)window.DocPanel.pick(active);});"
    ));
    let page = include_str!("../../ui/index.html");
    assert!(page.contains(
        "<button type=\"button\" class=\"new-tab open-doc\" id=\"open-doc\" title=\"Open a Markdown file beside this tab\" aria-label=\"Open a Markdown file\">MD</button>"
    ));
    // The command: the dialog's answer goes through `doc::open`.
    let rust = packed(include_str!("../main.rs"));
    assert!(rust.contains("picked(pick::ask(owner,start.as_deref()))"));
    assert!(rust.contains(
        "doc::open(None,&path.to_string_lossy(),None).map(doc::view).map(Some).map_err(|r|r.message().to_owned())"
    ));
    let pick = packed(include_str!("../pick.rs"));
    assert!(pick.contains(
        "ofn.Flags=OFN_EXPLORER|OFN_FILEMUSTEXIST|OFN_PATHMUSTEXIST|OFN_NOCHANGEDIR|OFN_HIDEREADONLY|OFN_DONTADDTORECENT;"
    ));
}

#[test]
fn a_web_address_opens_only_from_the_confirm() {
    let doc = packed(include_str!("../../ui/doc.js"));
    // A click or Enter on a web link asks Rust to check the address. That
    // call has no effect: it brings up the confirm.
    assert_eq!(
        doc.matches("askWeb(tab,").count(),
        2,
        "its own line and `act`"
    );
    assert!(doc.contains(
        "hooks.invoke(\"doc_web\",{address:String(a.getAttribute(\"data-web\"))}).then(function(web){if(tab.closed||seq!==doc.webSeq)return;doc.web={address:web.address,host:web.host,from:a,at:Date.now()};paintWeb(doc);doc.confirm.hidden=false;"
    ));
    // The focus goes to Cancel, so a second Enter does not open the page.
    assert!(doc.contains("doc.confirm.hidden=false;//Cancelhasthefocus:asecondEnterdoesnotopenthepage.doc.webCancel.focus();"));
    // The browser is asked for in one place: `openWeb`, with the address
    // the confirm holds, and not in the first half second.
    assert_eq!(doc.matches("doc_web_open").count(), 1);
    assert!(doc.contains(
        "functionopenWeb(tab){vardoc=tab.doc;varweb=doc.web;if(!web||Date.now()-web.at<WEB_GUARD_MS)return;closeWeb(doc,true);hooks.invoke(\"doc_web_open\",{address:web.address})"
    ));
    assert!(doc.contains("varWEB_GUARD_MS=500;"));
    // `openWeb` runs from the Open button only.
    assert_eq!(
        doc.matches("openWeb(tab").count(),
        2,
        "its own line and the button"
    );
    assert!(doc.contains("webOpen.addEventListener(\"click\",function(){openWeb(tab);});"));
    assert!(doc.contains("webCancel.addEventListener(\"click\",function(){closeWeb(doc,true);});"));
    assert!(doc.contains(
        "if(e.key===\"Escape\"&&doc.web){e.preventDefault();closeWeb(doc,true);return;}"
    ));
    // Another file, Back, Forward and a hidden panel take the confirm away.
    assert!(doc.contains("if(!quiet)closeWeb(doc);"));
    assert!(doc.contains("if(!on)closeWeb(doc);"));
    // The confirm's words are fixed; the host and the address are text.
    assert!(doc
        .contains("varwebAsk=el(\"div\",\"doc-confirm-ask\",\"Openthisaddressinyourbrowser?\");"));
    assert!(doc.contains("varwebOpen=el(\"button\",\"doc-confirm-btndoc-confirm-open\",\"Open\");"));
    // The two commands: the check gives the address and the host, and the
    // open takes the address alone. Both go through `web.rs`.
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "fndoc_web(address:String)->Result<web::Web,String>{web::check(&address).ok_or_else(||web::REFUSED.to_owned())}"
    ));
    assert!(main.contains(
        "fndoc_web_open(address:String)->Result<(),String>{web::open(&address).map_err(str::to_owned)}"
    ));
    // The link itself goes nowhere: no `href` reaches the page, and a
    // click on any link in the panel is stopped.
    assert!(doc.contains(
        "if(e.target&&e.target.closest&&e.target.closest(\".doca\"))e.preventDefault();"
    ));
    let css = packed(include_str!("../../ui/style.css"));
    assert!(css.contains(".doc-confirm[hidden]{display:none;}"));
    assert!(css.contains(".doc-confirm-address{") && css.contains("word-break:break-all;"));
}

#[test]
fn the_file_list_holds_names_and_opens_through_the_file_rules() {
    let doc = packed(include_str!("../../ui/doc.js"));
    // Rust reads the names under the tab's own folder, each time the list
    // opens. The window sends that folder and nothing else.
    assert!(doc.contains("hooks.invoke(\"doc_list\",{folder:tab.folder})"));
    assert_eq!(
        doc.matches("doc_list").count(),
        2,
        "the note at the top and the call"
    );
    // A pick goes to `doc_open` with the list's real folder as the base:
    // every check runs there, as for any other path.
    assert!(doc.contains(
        "functionchoose(tab,i){vardoc=tab.doc;varpath=doc.listDrawn[i];if(!doc.listing||typeofpath!==\"string\")return;varbase=doc.listing.folder;//Inthelist`~`isafolder'sname.OnmacOSapaththatstartswith//`~/`isthehomefolder,sosuchanameisgivenas`./~`.if(base.charAt(0)===\"/\"&&path.charAt(0)===\"~\")path=\"./\"+path;hideList(doc);doc.body.focus();open(tab,path,base);}"
    ));
    assert_eq!(
        doc.matches("choose(tab,").count(),
        3,
        "itself, Enter and a click"
    );
    // A name is set as text: `el` uses textContent, and the page still
    // takes HTML in one place only (see the test above).
    assert!(doc.contains("row.appendChild(el(\"span\",\"doc-list-name\",path.slice(cut)));"));
    assert!(
        doc.contains("if(cut)row.appendChild(el(\"span\",\"doc-list-dir\",path.slice(0,cut)));")
    );
    assert!(doc.contains("if(text!==undefined)e.textContent=text;"));
    assert!(doc.contains("row.title=path;row.setAttribute(\"aria-label\",path);"));
    // At most 200 rows at once, and the count line says so.
    assert!(doc.contains("varLIST_ROWS=200;"));
    assert!(doc.contains("varshown=found.slice(0,LIST_ROWS);"));
    // Another file and a hidden panel take the list away; so does Esc.
    assert!(doc.contains("if(!quiet)hideList(doc);"));
    assert!(doc.contains("if(!on)hideList(doc);"));
    assert!(doc.contains(
        "elseif(e.key===\"Escape\"){e.preventDefault();e.stopPropagation();hideList(doc,true);}"
    ));
    // A late answer for a list that was closed is dropped.
    assert!(doc.contains("function(listing){if(tab.closed||seq!==doc.listSeq)return;doc.listing=listing;drawList(doc);}"));
    // The command gives what `browse.rs` gives, or one plain sentence.
    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "fndoc_list(folder:String)->Result<browse::Listing,String>{browse::list(&folder).map_err(|r|r.message().to_owned())}"
    ));
    let css = packed(include_str!("../../ui/style.css"));
    assert!(css.contains(".doc-list[hidden]{display:none;}"));
}

#[test]
fn a_copy_is_clean_text_and_the_source_comes_from_rust() {
    let clip = packed(include_str!("../../ui/clip.js"));
    // Every attribute goes, but for a short list by element.
    assert!(clip.contains(
        "varKEEP={A:[\"href\"],TD:[\"colspan\",\"rowspan\",\"align\"],TH:[\"colspan\",\"rowspan\",\"align\"],OL:[\"start\"],};"
    ));
    assert!(clip.contains(
        "list(holder.querySelectorAll(\"*\")).forEach(function(n){varkeep=KEEP[n.tagName]||[];list(n.attributes).forEach(function(at){if(keep.indexOf(at.name)<0)n.removeAttribute(at.name);});});"
    ));
    // A link is real only for a web address that Rust wrote; any other
    // link is its words.
    assert!(clip.contains("varWEB=/^https?:\\/\\/[^\\s\"<>]+$/i;"));
    assert!(clip.contains(
        "varweb=a.getAttribute(\"data-web\");if(web&&WEB.test(web))a.setAttribute(\"href\",web);elseunwrap(a);"
    ));
    assert_eq!(clip.matches("setAttribute(\"href\"").count(), 1);
    // The panel's controls, drawings and styles are not in the copy.
    assert!(clip.contains("list(holder.querySelectorAll(\"button,svg,style,script\")).forEach("));
    assert!(clip.contains("code.textContent=kept.textContent;"));
    // A selection that is not all inside the text is left to the web view.
    assert!(clip.contains("if(!at||!body.contains(at))returnnull;"));
    // The clipboard is all this script writes to.
    for word in [
        "invoke",
        "pty_write",
        "term.",
        "localStorage",
        "appendChild(document.createElement(\"script\")",
    ] {
        assert!(!clip.contains(word), "{word}");
    }

    let doc = packed(include_str!("../../ui/doc.js"));
    assert!(doc.contains(
        "body.addEventListener(\"copy\",function(e){vardata=window.DocClip.selection(body);if(data)window.DocClip.put(e,data);});"
    ));
    // The source is asked from Rust for the path that shows, and an answer
    // for another file is dropped. It goes out as plain text.
    assert!(doc.contains(
        "hooks.invoke(\"doc_source\",{path:path}).then(function(text){if(tab.closed||!doc.view||doc.view.path!==path)return;told(doc,window.DocClip.write({text:String(text)}));}"
    ));
    assert!(doc.contains("told(doc,window.DocClip.write(window.DocClip.all(doc.body)));"));
    // A diagram's buttons are the ones the page made, inside a drawing.
    assert!(doc.contains(
        "varb=e.target&&e.target.closest?e.target.closest(\"button.diagram-copy\"):null;if(b){copyDiagram(tab,b);return;}"
    ));
    assert!(doc.contains("varfigure=b.closest(\".diagram\");if(!figure)return;"));
    assert!(doc.contains("told(tab.doc,clip.write({text:text}));"));
    // Another file and a hidden panel take the Copy bar away.
    assert!(doc.contains("if(!quiet)hideCopy(doc);"));
    assert!(doc.contains("if(!on)hideCopy(doc);"));

    let diagram = packed(include_str!("../../ui/diagram.js"));
    assert!(diagram.contains("pre.parentNode.replaceChild(figure,pre);keep(figure,source);"));
    assert!(diagram.contains("kept.hidden=true;kept.textContent=source;"));
    assert!(diagram.contains("b.setAttribute(\"data-copy\",tool[0]);b.textContent=tool[1];"));

    let main = packed(include_str!("../main.rs"));
    assert!(main.contains(
        "fndoc_source(path:String)->Result<String,String>{doc::open(None,&path,None).map(|loaded|loaded.text).map_err(|r|r.message().to_owned())}"
    ));
    let css = packed(include_str!("../../ui/style.css"));
    assert!(css.contains(".doc-copybar[hidden]{display:none;}"));
    assert!(css.contains(".mdpre.diagram-source{display:none;}"));
}

#[test]
fn a_tab_is_told_its_number_before_its_shell_starts() {
    let pty = packed(include_str!("../pty.rs"));
    let at = |needle: &str| pty.find(needle).expect("in pty.rs");
    let set = at("letmutset=crate::mdv::env_here(id);set.extend_from_slice(env);");
    let start = at(
        "letcmd=tab_command(&shell,&dir,&args,&set,on_air);letchild=pair.slave.spawn_command(cmd)",
    );
    assert!(set < start);
    assert_eq!(pty.matches("mdv::env_here(").count(), 1);
    // The command's folder is the only file place the Terminal writes to.
    let mdv = packed(include_str!("../mdv.rs"));
    assert!(mdv.contains("constFOLDER:[&str;3]=[\".626labs\",\"terminal\",\"bin\"];"));
    assert!(mdv.contains("ifreal!=want{returnNone;}"));
    assert!(mdv.contains("if!parts.iter().any(|p|p==folder){parts.push(folder.to_path_buf());}"));
}

#[test]
fn a_quote_reaches_the_shell_through_rust_only() {
    let raw = include_str!("../../ui/quote.js");
    let js = packed(raw);
    // One call to Rust, with the pieces. The tab's own number, the folder
    // it started in, and what the terminal says about paste mode.
    assert_eq!(raw.matches("invoke(").count(), 1);
    assert_eq!(raw.matches("\"doc_").count(), 1);
    assert!(js.contains(
        "parts.invoke(\"doc_quote\",{id:tab.id,folder:tab.folder||null,bracketed:parts.bracketed(tab),quotes:pieces,}).then("
    ));
    assert!(
        js.contains("return{path:q.path,first:q.first,last:q.last,text:q.text,comment:q.comment};")
    );
    // The script writes to no shell and holds no key of its own: no paste
    // mark, no line end, no escape.
    for word in [
        "pty_write",
        "pty_paste",
        "term.",
        ".paste(",
        ".input(",
        "onData",
        "\\r",
        "\\n",
        "\\x",
        "\\u001",
        "\\t",
        "[200~",
        "[201~",
    ] {
        assert!(!raw.contains(word), "{word}");
    }
    // A piece is the plain text of a selection inside the file's text, and
    // it shows as text.
    assert!(js.contains(
        "vardata=window.DocClip.selection(parts.body);vartext=data?String(data.text):\"\";if(!text.trim())returnparts.say("
    ));
    assert!(js.contains("row.appendChild(el(\"div\",\"doc-quote-text\",q.text));"));
    assert!(js.contains("if(text!==undefined)e.textContent=text;"));
    // The one attribute it reads is the line that Rust wrote on a block.
    assert_eq!(js.matches("getAttribute(").count(), 1);
    assert!(js.contains("varn=parseInt(mark.getAttribute(\"data-line\"),10);if(!(n>=1))continue;"));
    // The limits are the ones Rust holds.
    assert!(js.contains("varMAX_QUOTES=20;varMAX_TEXT=2000;varMAX_COMMENT=500;"));
    assert_eq!(
        (
            crate::quote::MAX_QUOTES,
            crate::quote::MAX_TEXT,
            crate::quote::MAX_COMMENT
        ),
        (20, 2000, 500)
    );
    assert!(js.contains("comment.maxLength=MAX_COMMENT;"));
    // After the text is in, the list is empty and the keys go to the tab.
    assert!(js.contains("quotes=[];draw();parts.say("));
    assert!(js.contains(
        "form===\"line\"?\"Inthetab,asoneline.NothingissentuntilyoupressEnter.\":\"Inthetab.NothingissentuntilyoupressEnter.\",true);parts.focusShell(tab);"
    ));

    // The panel makes one list for a tab and gives it the selection of the
    // file on show. It names no command for it and writes to no shell.
    let doc = include_str!("../../ui/doc.js");
    assert!(!doc.contains("doc_quote") && !doc.contains("term.") && !doc.contains("pty_"));
    let doc = packed(doc);
    assert_eq!(doc.matches("window.DocQuote.make(").count(), 1);
    assert!(doc.contains(
        "varquotes=window.DocQuote.make(tab,{body:body,invoke:hooks.invoke,bracketed:hooks.bracketed,focusShell:hooks.focusShell,focus:function(){if(doc.changing)changes.focus();elsebody.focus();},say:function(text,ok){if(ok)note(doc,text);elsesetStatus(doc,text);},});panel.appendChild(quotes.el);"
    ));
    assert_eq!(doc.matches("quotes.add(").count(), 1);
    assert!(doc.contains(
        "quoteBtn.addEventListener(\"click\",function(){hideCopy(doc);hideList(doc);quotes.add(doc.view);});"
    ));
    assert!(doc.contains("doc.quoteBtn.disabled=!view||doc.editing||doc.changing;"));
    // Paste mode comes from the terminal's own state, as true or false.
    let main = include_str!("../../ui/main.js");
    assert!(!main.contains("doc_quote"));
    let main = packed(main);
    assert!(
        main.contains("bracketed:function(tab){returntab.term.modes.bracketedPasteMode===true;},")
    );
    // The list is under the text, and gives way to the file list.
    let css = packed(include_str!("../../ui/style.css"));
    assert!(css.contains(".doc-quotes[hidden],.doc-list:not([hidden])~.doc-quotes{display:none;}"));

    // Rust: the text is built first, the machine is asked (it marks the tab
    // as typed in, or refuses under a waiting bar), and then the bytes go to
    // the shell. Three places write what the window
    // asks for: the keys, this, and the one line of an agent tab
    // (`agent_tab.rs`). Resume writes its fixed line with
    // `send_line`, and so does a tab of the last run (`reopen.rs`).
    let rust = packed(include_str!("../main.rs"));
    assert!(rust.contains(
        "fndoc_quote(sessions:State<'_,Sessions>,approvals:State<'_,approval::Approvals>,id:u32,folder:Option<String>,bracketed:bool,quotes:Vec<quote::Quote>,)->Result<quote::Form,String>{letmade=quote::build(folder.as_deref(),&quotes,bracketed).map_err(|r|r.message().to_owned())?;letfree=approvals.0.lock().map_err(|_|\"approvalsareunavailable\")?.may_type(id);if!free{returnErr(approval::TYPING_HELD.to_owned());}sessions.write(id,made.text.as_bytes()).map_err(|_|\"Thattabhasnoshell.\".to_owned())?;Ok(made.form)}"
    ));
    assert_eq!(rust.matches("sessions.write(").count(), 3);
    assert_eq!(rust.matches("send_line(").count(), 2);
    assert_eq!(rust.matches("quote::build(").count(), 1);
}
