//! The tabs that need the person, in every window.
//!
//! A tab needs the person when it has a mark (`attention.rs`: it asks, or
//! it is done), or when an approval bar waits in it behind another tab.
//! Each window's page knows its own tabs (`ui/needs.js`) and goes to the
//! next one by a key (Ctrl+Shift+A, Cmd+Shift+A on macOS) or by a click on
//! the count in the title row. A tab that asks comes before a tab that is
//! done.
//!
//! This file is what one window knows of the others. A page says which of
//! its tabs need the person, so every other window can count them, and the
//! key can go on to another window when its own window has no such tab.
//!
//! Only the numbers of tabs are kept. No text of a tab comes here.

use std::collections::HashMap;
use std::sync::Mutex;

/// The most tabs of one kind that a window's report holds.
pub const MAX_TABS: usize = 64;

/// The most windows with a report: the first window and the side windows.
pub const MAX_WINDOWS: usize = crate::windows::MAX_SIDES + 1;

/// The event that gives a window the count of the other windows' tabs.
pub const ELSEWHERE: &str = "needs-elsewhere";

/// The event that sends a window to its next tab that needs the person.
pub const GO: &str = "needs-go";

/// The tabs of one window that need the person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    asks: Vec<u32>,
    done: Vec<u32>,
}

/// The report of each window that has a tab that needs the person.
#[derive(Default)]
pub struct Needs(Mutex<HashMap<String, Row>>);

/// A list as a page sent it: at most `MAX_TABS` are read, each tab is kept
/// once, and only a tab of that window that is not in `not`.
fn clean(list: &[u32], not: &[u32], owns: &impl Fn(u32) -> bool) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for tab in list.iter().take(MAX_TABS) {
        if !out.contains(tab) && !not.contains(tab) && owns(*tab) {
            out.push(*tab);
        }
    }
    out
}

impl Needs {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, Row>) -> T) -> T {
        let mut rows = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut rows)
    }

    /// A window's report: its tabs that ask, and its tabs that are done.
    /// `owns` says whether a tab is in that window; any other number is
    /// dropped, and a tab that asks is not also done. True when the report
    /// changed what is kept.
    pub fn report(
        &self,
        label: &str,
        asks: &[u32],
        done: &[u32],
        owns: impl Fn(u32) -> bool,
    ) -> bool {
        let asks = clean(asks, &[], &owns);
        let done = clean(done, &asks, &owns);
        let row = Row { asks, done };
        self.with(|rows| {
            if row == Row::default() {
                return rows.remove(label).is_some();
            }
            if rows.get(label) == Some(&row) {
                return false;
            }
            if !rows.contains_key(label) && rows.len() >= MAX_WINDOWS {
                return false;
            }
            rows.insert(label.to_owned(), row);
            true
        })
    }

    /// The window is gone. True when it had a report.
    pub fn gone(&self, label: &str) -> bool {
        self.with(|rows| rows.remove(label).is_some())
    }

    /// How many tabs need the person in the `open` windows other than
    /// `label`.
    pub fn elsewhere(&self, label: &str, open: &[String]) -> usize {
        self.with(|rows| {
            rows.iter()
                .filter(|(l, _)| l.as_str() != label && open.contains(l))
                .map(|(_, row)| row.asks.len() + row.done.len())
                .sum()
        })
    }

    /// Where the key goes from the window `from`: the first window of
    /// `order` (the one that the person used last comes first) with a tab
    /// that asks, and that tab. With none that asks, the first with a tab
    /// that is done. Never `from` itself.
    pub fn next(&self, from: &str, order: &[String]) -> Option<(String, u32)> {
        self.with(|rows| {
            let first = |pick: fn(&Row) -> &Vec<u32>| {
                order
                    .iter()
                    .filter(|l| l.as_str() != from)
                    .find_map(|l| Some((l.clone(), *pick(rows.get(l)?).first()?)))
            };
            first(|row| &row.asks).or_else(|| first(|row| &row.done))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(list: &[&str]) -> Vec<String> {
        list.iter().map(|l| (*l).to_owned()).collect()
    }

    /// Text with no white space.
    fn packed(text: &str) -> String {
        text.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// Text with no white space and no comment lines.
    fn code(text: &str) -> String {
        text.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(str::chars)
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    #[test]
    fn a_window_s_report_holds_its_own_tabs_once() {
        let needs = Needs::default();
        let all = |_: u32| true;
        let open = labels(&["main", "side-1"]);
        // Nothing to say changes nothing.
        assert!(!needs.report("main", &[], &[], all));
        assert_eq!(needs.elsewhere("side-1", &open), 0);
        // A tab twice counts once, and a tab that asks is not also done.
        assert!(needs.report("main", &[4, 4, 7], &[7, 9, 9], all));
        assert_eq!(needs.elsewhere("side-1", &open), 3);
        assert_eq!(
            needs.next("side-1", &labels(&["main"])),
            Some(("main".to_owned(), 4))
        );
        // The same report again is no change.
        assert!(!needs.report("main", &[4, 7], &[9], all));
        assert!(!needs.report("main", &[4, 7, 4], &[9, 7], all));
        // The order is the page's order: its next tab comes first.
        assert!(needs.report("main", &[7, 4], &[9], all));
        assert_eq!(
            needs.next("side-1", &labels(&["main"])),
            Some(("main".to_owned(), 7))
        );
        // A tab of another window is dropped.
        let mine = |tab: u32| tab != 7;
        assert!(needs.report("main", &[7, 4], &[7, 9], mine));
        assert_eq!(needs.elsewhere("side-1", &open), 2);
        assert_eq!(
            needs.next("side-1", &labels(&["main"])),
            Some(("main".to_owned(), 4))
        );
        // No tab of its own left: the window has no report.
        assert!(needs.report("main", &[7], &[7], mine));
        assert_eq!(needs.elsewhere("side-1", &open), 0);
        assert_eq!(needs.next("side-1", &labels(&["main"])), None);
        assert!(!needs.report("main", &[], &[], all));
        assert!(!needs.gone("main"));
    }

    #[test]
    fn a_report_has_a_size() {
        let needs = Needs::default();
        let all = |_: u32| true;
        let many: Vec<u32> = (0..500).collect();
        assert!(needs.report("main", &many, &many, all));
        let open = labels(&["main", "side-1"]);
        // 64 that ask. The tabs that are done are read from the first 64
        // too, and those all ask.
        assert_eq!(needs.elsewhere("side-1", &open), MAX_TABS);
        let late: Vec<u32> = (1000..1500).collect();
        assert!(needs.report("main", &many, &late, all));
        assert_eq!(needs.elsewhere("side-1", &open), 2 * MAX_TABS);
        assert_eq!(MAX_TABS, 64);
        // Eight windows at most, as there can be open.
        assert_eq!(MAX_WINDOWS, 8);
        let needs = Needs::default();
        for n in 0..MAX_WINDOWS {
            assert!(needs.report(&format!("side-{n}"), &[1], &[], all));
        }
        assert!(!needs.report("side-99", &[1], &[], all));
        assert_eq!(needs.next("main", &labels(&["side-99"])), None);
        // A window with a report can still change it, and a window that
        // goes makes room.
        assert!(needs.report("side-0", &[2], &[], all));
        assert!(needs.gone("side-3"));
        assert!(!needs.gone("side-3"));
        assert!(needs.report("side-99", &[1], &[], all));
    }

    #[test]
    fn the_count_is_of_the_other_open_windows() {
        let needs = Needs::default();
        let all = |_: u32| true;
        assert!(needs.report("main", &[1, 2], &[3], all));
        assert!(needs.report("side-1", &[], &[8], all));
        assert!(needs.report("side-2", &[5], &[], all));
        let open = labels(&["main", "side-1", "side-2"]);
        assert_eq!(needs.elsewhere("main", &open), 2);
        assert_eq!(needs.elsewhere("side-1", &open), 4);
        assert_eq!(needs.elsewhere("side-2", &open), 4);
        assert_eq!(needs.elsewhere("side-3", &open), 5);
        // A window that is not open is not counted.
        let fewer = labels(&["main", "side-2"]);
        assert_eq!(needs.elsewhere("main", &fewer), 1);
        assert_eq!(needs.elsewhere("side-2", &fewer), 3);
        assert_eq!(needs.elsewhere("main", &[]), 0);
        // A window that went.
        assert!(needs.gone("side-2"));
        assert_eq!(needs.elsewhere("main", &open), 1);
    }

    #[test]
    fn the_key_goes_to_a_tab_that_asks_before_one_that_is_done() {
        let needs = Needs::default();
        let all = |_: u32| true;
        assert!(needs.report("main", &[], &[3], all));
        assert!(needs.report("side-1", &[], &[8, 9], all));
        assert!(needs.report("side-2", &[5, 6], &[7], all));
        let at = |label: &str, tab: u32| Some((label.to_owned(), tab));
        // The window that asks wins over the one used last.
        let order = labels(&["side-1", "main", "side-2"]);
        assert_eq!(needs.next("side-3", &order), at("side-2", 5));
        // Never the window that the key came from.
        assert_eq!(needs.next("side-2", &order), at("side-1", 8));
        assert_eq!(needs.next("side-1", &order), at("side-2", 5));
        // With none that asks, the one used last that is done.
        assert!(needs.report("side-2", &[], &[7], all));
        assert_eq!(needs.next("side-3", &order), at("side-1", 8));
        assert_eq!(needs.next("side-1", &order), at("main", 3));
        let other = labels(&["side-2", "main", "side-1"]);
        assert_eq!(needs.next("side-3", &other), at("side-2", 7));
        // Two windows that ask: the one used last.
        assert!(needs.report("main", &[2], &[3], all));
        assert!(needs.report("side-1", &[9], &[8], all));
        assert_eq!(needs.next("side-3", &order), at("side-1", 9));
        assert_eq!(needs.next("side-3", &other), at("main", 2));
        // Only a window of the order.
        assert_eq!(needs.next("side-3", &labels(&["side-2"])), at("side-2", 7));
        assert_eq!(needs.next("side-3", &labels(&["side-4"])), None);
        assert_eq!(needs.next("side-3", &[]), None);
        assert_eq!(needs.next("main", &labels(&["main"])), None);
    }

    const RULE: &str = include_str!("../ui/needs.js");
    const PAGE: &str = include_str!("../ui/main.js");
    const KEYS: &str = include_str!("../ui/keys.js");
    const MAIN: &str = include_str!("main.rs");

    /// The rule of the page has no way out of the page.
    #[test]
    fn the_page_s_rule_is_pure() {
        let text = code(RULE);
        for word in [
            "invoke",
            "__TAURI__",
            "document",
            "addEventListener",
            "listen(",
            "setInterval",
            "setTimeout",
            "textContent",
            "innerHTML",
            "localStorage",
        ] {
            assert!(!text.contains(word), "{word}");
        }
        // Its one name in the window, and no other.
        assert_eq!(text.matches("window.").count(), 1);
        assert!(text.contains(
            "window.Needs={kind:kind,next:next,count:count,lists:lists,sent:sent,words:words};"
        ));
    }

    #[test]
    fn a_tab_that_asks_comes_first_and_the_front_tab_never() {
        let text = code(RULE);
        // A mark that asks, a bar that waits behind another tab, then a
        // mark that is done. A closed tab needs nothing.
        assert!(text.contains(
            "functionkind(tab,front){if(!tab||tab.closed)returnnull;if(tab.mark&&tab.mark.kind===\"asks\")return\"asks\";if(tab!==front&&tab.bar&&tab.bar.pending)return\"asks\";if(tab.mark&&tab.mark.kind===\"done\")return\"done\";returnnull;}"
        ));
        // Around the strip from the tab after the front one.
        assert!(text.contains(
            "functionnext(tabs,front){varn=tabs.length;varat=tabs.indexOf(front);vardone=null;for(vari=1;i<=n;i++){vartab=tabs[(at+i+n)%n];if(tab===front)continue;vark=kind(tab,front);if(k===\"asks\")returntab;if(k===\"done\"&&done===null)done=tab;}returndone;}"
        ));
        assert!(text.contains(
            "functioncount(tabs,front){varn=0;tabs.forEach(function(tab){if(kind(tab,front)!==null)n+=1;});returnn;}"
        ));
        // The report: the tab's number only, and as many as Rust reads.
        assert!(text.contains(&format!("varMAX={MAX_TABS};")));
        assert!(text.contains(
            "functionlists(tabs,front){varout={asks:[],done:[]};tabs.forEach(function(tab){vark=kind(tab,front);if(k===null||typeoftab.id!==\"number\")return;if(out[k].length<MAX)out[k].push(tab.id);});returnout;}"
        ));
        // A count from another window is a small whole number or nothing.
        assert!(text.contains(
            "functionsent(n){returntypeofn===\"number\"&&n>=0&&n<=999&&Math.floor(n)===n?n:0;}"
        ));
        assert!(text.contains("functionwords(n){returnn===1?\"1needsyou\":n+\"needyou\";}"));
    }

    #[test]
    fn one_key_goes_to_the_next_tab_and_no_shell_gets_it() {
        let keys = packed(KEYS);
        assert!(keys.contains("needs:\"Ctrl+Shift+A\","));
        assert!(keys.contains("needs:\"Cmd+Shift+A\","));
        assert!(keys.contains(
            "if(k===\"s\"&&!e.shiftKey)return\"save\";if(k===\"a\"&&e.shiftKey)return\"needs\";"
        ));
        assert!(keys.contains("if(k===\"s\")return\"stage\";if(k===\"a\")return\"needs\";"));
        assert_eq!(keys.matches("return\"needs\";").count(), 2);
        let smoke = packed(include_str!("../ui/smoke.js"));
        for row in [
            "\"keydowncsAneeds\"",
            "\"keydowncsaneeds\"",
            "\"keydownca-\"",
            "\"keydowncsaA-\"",
            "\"keydowncsmA-\"",
            "\"keydownmsaneeds\"",
            "\"keydownmsAneeds\"",
            "\"keydownma-\"",
            "\"keydowncsA-\"",
            "\"keydownmsca-\"",
            "\"keydownmsaa-\"",
        ] {
            assert_eq!(smoke.matches(row).count(), 1, "{row}");
        }
        let page = code(PAGE);
        // A window action: the key stops in the page.
        assert!(page.contains(
            "varTAB_ACTIONS=[\"new\",\"close\",\"next\",\"prev\",\"broadcast\",\"stage\",\"window\",\"needs\",\"agent\",\"desk\"];"
        ));
        assert!(page.contains("elseif(which===\"needs\")goNeeds();"));
        // This window first, then another. With no such tab, nothing.
        assert!(page.contains(
            "functiongoNeeds(){vartab=window.Needs.next(tabs,active);if(tab)activate(tab);elseinvoke(\"needs_next\").catch(function(){});}needsBtn.addEventListener(\"click\",goNeeds);"
        ));
        assert_eq!(page.matches("goNeeds").count(), 3);
        assert_eq!(page.matches("invoke(\"needs_next\")").count(), 1);
        // The key that came from another window goes to a tab of this one
        // and asks nothing more, so two windows cannot send each other on.
        assert!(page.contains(
            "on(\"needs-go\",function(){vartab=window.Needs.next(tabs,active);if(tab)activate(tab);});"
        ));
        assert_eq!(GO, "needs-go");
    }

    #[test]
    fn the_count_shows_only_while_a_tab_needs_the_person() {
        let page = code(PAGE);
        assert!(page.contains(
            "varNEEDS_LOOK_MS=250;functionneedsLook(){varsaid=window.Needs.lists(tabs,active);varkey=JSON.stringify(said);if(key!==needsSent){needsSent=key;invoke(\"tab_needs\",said).then(needsCame,function(){});}varn=window.Needs.count(tabs,active)+needsElsewhere;if(n===needsShown)return;needsShown=n;needsBtn.hidden=n===0;if(n>0)needsBtn.textContent=window.Needs.words(n);}functionneedsCame(n){needsElsewhere=window.Needs.sent(n);needsLook();}setInterval(needsLook,NEEDS_LOOK_MS);"
        ));
        assert_eq!(page.matches("invoke(\"tab_needs\"").count(), 1);
        assert!(
            page.contains("on(\"needs-elsewhere\",function(event){needsCame(event.payload);});")
        );
        assert_eq!(ELSEWHERE, "needs-elsewhere");
        // The button is the page's own words: hidden at the start, and its
        // key in the tooltip.
        let html = packed(include_str!("../ui/index.html"));
        assert!(html.contains(
            "<buttontype=\"button\"class=\"new-tabneeds\"id=\"needs\"title=\"Gotothenexttabthatneedsyou(Ctrl+Shift+A)\"hidden></button>"
        ));
        assert!(page.contains(
            "needsBtn.title=\"Gotothenexttabthatneedsyou(\"+window.Keys.hint(\"needs\")+\")\";"
        ));
        // The rule is loaded before the page that uses it.
        let keys = html.find("src=\"keys.js\"").expect("keys");
        let rule = html.find("src=\"needs.js\"").expect("the rule");
        let main = html.find("src=\"main.js\"").expect("the page");
        assert!(keys < rule && rule < main);
        let css = packed(include_str!("../ui/style.css"));
        assert!(css.contains(".needs{width:auto;padding:00.5rem;"));
        assert!(css.contains(".needs::before{content:\"\";"));
    }

    #[test]
    fn the_commands_keep_to_the_window_that_called() {
        let main = code(MAIN);
        // The window is the one that the framework names, and a report
        // holds only tabs of that window.
        assert!(main.contains(
            "fntab_needs(app:tauri::AppHandle,window:tauri::WebviewWindow,needs:State<'_,needs::Needs>,asks:Vec<u32>,done:Vec<u32>,)->usize{letlabel=window.label();if!windows::is_ours(label){return0;}letopen=windows::open(&app);letheld=app.state::<windows::Windows>();letowns=|tab:u32|held.of(tab,&open).as_deref()==Some(label);ifneeds.report(label,&asks,&done,owns){tell_needs(&app,&open);}needs.elsewhere(label,&open)}"
        ));
        // Each window gets its own count, by its label.
        assert!(main.contains(
            "fntell_needs(app:&tauri::AppHandle,open:&[String]){letneeds=app.state::<needs::Needs>();forlabelinopen{letn=needs.elsewhere(label,open);let_=windows::emit_window(app,label,needs::ELSEWHERE,n);}}"
        ));
        // The other window comes forward by the one rule (`front.rs`: on
        // air it only asks for attention), and only then goes to its tab.
        assert!(main.contains(
            "letSome((to,tab))=needs.next(window.label(),&order)else{returnfalse;};ifwindows::of(&app,tab).as_deref()!=Some(to.as_str()){returnfalse;}front::bring(&app,Some(tab),false);windows::emit_window(&app,&to,needs::GO,())}"
        ));
        // The other use is a click on a card of the desk (`desk.rs`).
        assert_eq!(
            main.matches("front::bring(&app,Some(tab),false);").count(),
            2
        );
        assert_eq!(main.matches("needs::GO").count(), 1);
        assert_eq!(main.matches("needs::ELSEWHERE").count(), 1);
        // A window that goes takes its report with it, and the others hear.
        assert!(main.contains(
            "ifapp.state::<needs::Needs>().gone(window.label()){tell_needs(app,&windows::open(app));}"
        ));
        assert!(main.contains(".manage(needs::Needs::default())"));
        assert!(main.contains("tab_attention,tab_needs,needs_next,tab_progress,"));
    }
}
