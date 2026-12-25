//! Named recipes (build plan item 5): recipes.json in the Agent home.
//!
//! A recipe is a named command line for a folder, with typed parameters. It
//! is written on this machine only, from the Recipes window. The Lab and the
//! pipe can never create, change or delete a recipe: nothing outside
//! `recipes_save` calls [`save`], and `recipes_save` is a window command.
//!
//! `save` checks every recipe, then writes through a temp file and a rename.
//! `load` never writes. A damaged file loads as an empty list plus a flag,
//! and stays on disk until the person saves.
//!
//! [`render`] fills the parameters into the command in a single pass. A
//! choice value must be in the recipe's list (a list of characters that
//! need no quoting). A text value becomes a PowerShell single-quoted
//! literal. Because a quoted literal only stays literal where the template
//! put it, a text placeholder must stand alone: after a space (or at the
//! start) and outside any quotes. A text placeholder inside `'...'` would
//! close the quote early, and inside `"..."` PowerShell would expand `$()`.
//!
//! On macOS the command is typed into zsh or bash. There a text value is a
//! POSIX single-quoted literal and the template rules are stricter:
//! `recipes_unix.rs` has both. The rendered line must also pass
//! `pipe::text::runs_as_shown`. A recipe is written for the shell of its
//! machine.
//!
//! [`hash`] is the lowercase hex SHA-256 of `serde_json::to_string` of the
//! recipe. The field order is the declared order and is part of the format:
//! recipe (name, title, folder, command, params, admin, returnResult;
//! omitted when off), param (name, kind, choices; omitted when none).
//! Changing it changes every hash, so it is a version bump. returnResult
//! came later and is left out when off, so a recipe that does not use it
//! keeps its hash and its timed approvals. Turning it on changes the hash:
//! no approval given before covers sending output.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::actions::plain_path;
use crate::policy::{PathKind, Placed, Policy, Refusal};
#[cfg(unix)]
use crate::recipes_unix::{check_template, quote_text};

pub const RECIPES_FILE: &str = "recipes.json";
pub const RECIPES_VERSION: u32 = 1;
pub const MAX_RECIPES: usize = 50;
pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_COMMAND_CHARS: usize = 2000;
pub const MAX_PARAMS: usize = 10;
pub const MAX_CHOICES: usize = 20;
pub const MAX_TEXT_VALUE_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamKind {
    Choice,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Param {
    pub name: String,
    pub kind: ParamKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    pub title: String,
    pub folder: String,
    pub command: String,
    pub params: Vec<Param>,
    /// Marks a recipe whose approval is always "once".
    #[serde(default)]
    pub admin: bool,
    /// Sends the exit code and the last lines of the output back to the Lab.
    /// Off unless the person turns it on in the Recipes window.
    #[serde(default, skip_serializing_if = "is_off")]
    pub return_result: bool,
}

fn is_off(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecipeFile {
    version: u32,
    recipes: Vec<Recipe>,
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipesView {
    pub recipes: Vec<Recipe>,
    /// recipes.json exists but could not be read or failed the checks.
    pub damaged: bool,
}

/// Why a save was refused. Shown in the window, on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeError {
    pub recipe: String,
    pub field: &'static str,
    pub reason: String,
}

impl std::fmt::Display for RecipeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}: {}", self.recipe, self.field, self.reason)
    }
}

fn word_ok(s: &str, max: usize, allow: impl Fn(char) -> bool) -> bool {
    let n = s.chars().count();
    n >= 1 && n <= max && s.chars().all(allow)
}

pub(crate) fn recipe_name_ok(s: &str) -> bool {
    word_ok(s, 40, |c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
    })
}

fn param_name_ok(s: &str) -> bool {
    word_ok(s, 40, |c| {
        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
    })
}

/// A session id as `claude` takes it: 8-4-4-4-12 lowercase hex.
pub fn session_id_ok(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
        })
}

fn choice_ok(s: &str) -> bool {
    word_ok(s, 100, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | ':' | '-')
    })
}

/// Line breaks that `char::is_control` does not cover.
pub(crate) fn has_bad_char(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
}

/// A text value that the started program can read as something other than
/// one plain argument. Quoting does not cover these, because they act after
/// the shell. The first rule holds on every platform, the other two are
/// PowerShell's:
///
/// - A first character that is a hyphen makes the value an option of the
///   program (`claude '--settings=...'`). Leading spaces do not count. The
///   3 dashes that PowerShell itself reads as a hyphen are refused too, to
///   be safe: no program is known to read them as an option.
/// - Windows PowerShell 5.1 does not escape `"` for a native program, so a
///   value with one arrives as 2 or more arguments.
/// - Windows PowerShell 5.1 wraps a value with a space in `"`, so a `\` at
///   the end escapes the closing quote and takes in the arguments after it.
///
/// zsh and bash hand a single-quoted word to a program byte for byte, so a
/// Mac has no such rule for `"` or `\` (the real-shell tests in
/// `recipes_unix.rs` prove it).
pub(crate) fn changes_arguments(v: &str) -> bool {
    let first = v.trim_start().chars().next();
    let option = matches!(first, Some('-' | '\u{2013}'..='\u{2015}'));
    #[cfg(windows)]
    let changed = option || v.contains('"') || v.trim_end().ends_with('\\');
    #[cfg(unix)]
    let changed = option;
    changed
}

#[cfg(windows)]
fn is_single_quote(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}')
}

#[cfg(windows)]
fn is_double_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}')
}

/// Is the end of `prefix` inside a quoted string? A backtick escapes the
/// next character outside single quotes. A doubled quote toggles twice.
#[cfg(windows)]
fn in_quote(prefix: &str) -> bool {
    let mut state = 0u8; // 0 none, 1 single, 2 double
    let mut it = prefix.chars();
    while let Some(c) = it.next() {
        match state {
            0 => {
                if c == '`' {
                    it.next();
                } else if is_single_quote(c) {
                    state = 1;
                } else if is_double_quote(c) {
                    state = 2;
                }
            }
            1 => {
                if is_single_quote(c) {
                    state = 0;
                }
            }
            _ => {
                if c == '`' {
                    it.next();
                } else if is_double_quote(c) {
                    state = 0;
                }
            }
        }
    }
    state != 0
}

/// One piece of a command template.
pub(crate) enum Piece<'a> {
    Lit(&'a str),
    /// A `{name}` placeholder, with the template text before it.
    Slot {
        name: &'a str,
        before: &'a str,
    },
    /// The built-in `{session-id}` placeholder. It has no parameter: the
    /// Agent fills it, and no sender can.
    SessionId,
}

/// The built-in placeholder that the Agent fills with a new session id (a
/// random UUID) on each run. Its name has a hyphen, and a parameter name
/// cannot have one, so no parameter can take its place.
pub const SESSION_ID_SLOT: &str = "session-id";

/// Splits a template at `{name}` placeholders (`name` is 1 to 40 of
/// `[a-z0-9_]`) and at `{session-id}`. Any other brace is plain text.
pub(crate) fn pieces(cmd: &str) -> Vec<Piece<'_>> {
    let bytes = cmd.as_bytes();
    let mut out = Vec::new();
    let mut lit_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(rel) = cmd[i + 1..].find('}') {
                let name = &cmd[i + 1..i + 1 + rel];
                if name == SESSION_ID_SLOT {
                    if lit_start < i {
                        out.push(Piece::Lit(&cmd[lit_start..i]));
                    }
                    out.push(Piece::SessionId);
                    i += rel + 2;
                    lit_start = i;
                    continue;
                }
                if param_name_ok(name) {
                    if lit_start < i {
                        out.push(Piece::Lit(&cmd[lit_start..i]));
                    }
                    out.push(Piece::Slot {
                        name,
                        before: &cmd[..i],
                    });
                    i += rel + 2;
                    lit_start = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    if lit_start < cmd.len() {
        out.push(Piece::Lit(&cmd[lit_start..]));
    }
    out
}

/// A text placeholder must follow a space (or start the command) and sit
/// outside every quote.
#[cfg(windows)]
fn text_slot_position_ok(before: &str) -> bool {
    (before.is_empty() || before.ends_with(' ')) && !in_quote(before)
}

#[cfg(windows)]
const TEXT_SLOT_RULE: &str = "a text parameter must stand alone after a space, outside quotes";

/// Every check that needs no policy and no disk. Returns (field, reason).
fn check_shape(r: &Recipe) -> Result<(), (&'static str, String)> {
    let bad = |field: &'static str, reason: &str| Err((field, reason.to_owned()));
    if !recipe_name_ok(&r.name) {
        return bad("name", "1 to 40 of a-z, 0-9 and -");
    }
    let t = r.title.chars().count();
    if t == 0 || t > MAX_TITLE_CHARS || r.title.trim().is_empty() || has_bad_char(&r.title) {
        return bad("title", "1 to 80 characters of plain text on one line");
    }
    let c = r.command.chars().count();
    if c == 0 || c > MAX_COMMAND_CHARS || r.command.trim().is_empty() || has_bad_char(&r.command) {
        return bad("command", "1 to 2000 characters on one line");
    }
    if r.params.len() > MAX_PARAMS {
        return bad("params", "at most 10 parameters");
    }
    let mut seen = BTreeSet::new();
    for p in &r.params {
        if !param_name_ok(&p.name) {
            return bad("params", "a parameter name is 1 to 40 of a-z, 0-9 and _");
        }
        if !seen.insert(p.name.as_str()) {
            return bad("params", "a parameter name is used twice");
        }
        match (p.kind, &p.choices) {
            (ParamKind::Text, None) => {}
            (ParamKind::Text, Some(_)) => {
                return bad("params", "a text parameter has no choices");
            }
            (ParamKind::Choice, None) => {
                return bad("params", "a choice parameter needs 1 to 20 choices");
            }
            (ParamKind::Choice, Some(list)) => {
                if list.is_empty() || list.len() > MAX_CHOICES {
                    return bad("params", "a choice parameter needs 1 to 20 choices");
                }
                if !list.iter().all(|s| choice_ok(s)) {
                    return bad(
                        "params",
                        "a choice is 1 to 100 of A-Z, a-z, 0-9 and . _ / : -",
                    );
                }
            }
        }
    }
    let mut used = BTreeSet::new();
    for piece in pieces(&r.command) {
        if let Piece::Slot { name, before } = piece {
            let Some(p) = r.params.iter().find(|p| p.name == name) else {
                return bad("command", "a placeholder has no parameter");
            };
            #[cfg(windows)]
            if p.kind == ParamKind::Text && !text_slot_position_ok(before) {
                return bad("command", TEXT_SLOT_RULE);
            }
            #[cfg(unix)]
            let _ = (p, before);
            used.insert(name);
        }
    }
    if r.params.iter().any(|p| !used.contains(p.name.as_str())) {
        return bad("params", "a parameter is not used in the command");
    }
    #[cfg(unix)]
    if let Err(why) = check_template(&r.command, &r.params) {
        return bad("command", why);
    }
    Ok(())
}

/// The same check openTerminal makes on its folder: path text rules, then
/// the allowed folders, then the disk. Returns the resolved folder text.
/// It resolves both the folder and the allowed folders before comparing, so a
/// folder saved in resolved form still matches an allowed folder typed through
/// a short (8.3) name or a junction. Outside is refused: no prompt for recipes.
pub fn check_folder(policy: &Policy, raw: &str) -> Result<String, &'static str> {
    match policy.place_path(raw, PathKind::Folder) {
        Ok(Placed::Inside(p)) => Ok(plain_path(&p).display().to_string()),
        Ok(Placed::Outside(_)) => Err(Refusal::OutsideAllowedFolders.reason()),
        Err(r) => Err(r.reason()),
    }
}

/// Reads recipes.json. Never writes. A missing file is an empty list. A file
/// that cannot be read, parsed or checked is an empty list with `damaged`.
/// The folders are checked against the policy when saved and when used,
/// not here.
pub fn load(home: &Path) -> RecipesView {
    let empty = |damaged| RecipesView {
        recipes: Vec::new(),
        damaged,
    };
    let text = match fs::read_to_string(home.join(RECIPES_FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return empty(false),
        Err(_) => return empty(true),
    };
    let Ok(file) = serde_json::from_str::<RecipeFile>(&text) else {
        return empty(true);
    };
    let mut names = BTreeSet::new();
    let ok = file.version == RECIPES_VERSION
        && file.recipes.len() <= MAX_RECIPES
        && file
            .recipes
            .iter()
            .all(|r| check_shape(r).is_ok() && names.insert(r.name.clone()));
    if ok {
        RecipesView {
            recipes: file.recipes,
            damaged: false,
        }
    } else {
        empty(true)
    }
}

/// Checks the whole list and returns it with each folder in its resolved
/// form. Nothing is written.
pub fn checked(list: &[Recipe], policy: &Policy) -> Result<Vec<Recipe>, RecipeError> {
    if list.len() > MAX_RECIPES {
        return Err(RecipeError {
            recipe: "recipes".to_owned(),
            field: "list",
            reason: format!("at most {MAX_RECIPES} recipes"),
        });
    }
    let mut names = BTreeSet::new();
    let mut out = Vec::with_capacity(list.len());
    for (i, r) in list.iter().enumerate() {
        let label = if recipe_name_ok(&r.name) {
            r.name.clone()
        } else {
            format!("recipe {}", i + 1)
        };
        let fail = |field: &'static str, reason: String| RecipeError {
            recipe: label.clone(),
            field,
            reason,
        };
        check_shape(r).map_err(|(f, why)| fail(f, why))?;
        if !names.insert(r.name.as_str()) {
            return Err(fail("name", "another recipe has this name".to_owned()));
        }
        let folder = check_folder(policy, &r.folder)
            .map_err(|why| fail("folder", format!("{why} (allowed folders only)")))?;
        out.push(Recipe {
            folder,
            ..r.clone()
        });
    }
    Ok(out)
}

/// Checks everything, then writes through a temp file and a rename. Returns
/// the list as saved. Nothing is written on a failure.
pub fn save(home: &Path, list: &[Recipe], policy: &Policy) -> Result<Vec<Recipe>, String> {
    let recipes = checked(list, policy).map_err(|e| e.to_string())?;
    let file = RecipeFile {
        version: RECIPES_VERSION,
        recipes,
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    write_atomic(home, &text).map_err(|e| format!("recipes.json could not be saved: {e}"))?;
    Ok(file.recipes)
}

fn write_atomic(home: &Path, text: &str) -> io::Result<()> {
    crate::files::make_dir(home)?;
    let tmp = home.join("recipes.json.tmp");
    crate::files::write(&tmp, text)?;
    fs::rename(&tmp, home.join(RECIPES_FILE))
}

/// Why a recipe would not render. Fixed words only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderRefusal {
    MissingParam,
    ExtraParam,
    NotAChoice,
    TextTooLong,
    TextBadCharacter,
    TextArgument,
    /// On a Mac the template scanner refuses the position, as `BadRecipe`.
    #[cfg_attr(unix, allow(dead_code))]
    TextPosition,
    BadRecipe,
    HiddenCharacter,
    ResultTooLong,
    NoSessionId,
    /// zsh or bash would not run the line as the approval bar shows it.
    #[cfg(unix)]
    Shell(pipe::text::ShellChange),
}

impl RenderRefusal {
    pub fn words(self) -> &'static str {
        match self {
            Self::MissingParam => "a parameter is missing",
            Self::ExtraParam => "a parameter is not in the recipe",
            Self::NotAChoice => "a value is not one of the choices",
            Self::TextTooLong => "a text value is over 200 characters",
            Self::TextBadCharacter => {
                "a text value has a control, invisible or text-direction character"
            }
            #[cfg(windows)]
            Self::TextArgument => {
                "a text value starts with a hyphen, has a double quote or ends with a backslash"
            }
            #[cfg(unix)]
            Self::TextArgument => "a text value starts with a hyphen",
            Self::TextPosition => "a text parameter is not standing alone outside quotes",
            Self::BadRecipe => "the recipe is not valid",
            Self::HiddenCharacter => {
                "the recipe's command has an invisible or text-direction character"
            }
            Self::ResultTooLong => "the command is over 2000 characters",
            Self::NoSessionId => "this machine could not make a session id",
            #[cfg(unix)]
            Self::Shell(why) => why.words(),
        }
    }
}

/// A text value as a PowerShell single-quoted literal. Every single-quote
/// character is doubled, the typographic ones too (U+2018, U+2019, U+201A
/// and U+201B), because PowerShell reads them all as single quotes.
#[cfg(windows)]
fn quote_text(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 2);
    out.push('\'');
    for c in v.chars() {
        out.push(c);
        if is_single_quote(c) {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// A new session id: a random UUID (version 4) in lowercase, the form that
/// `claude --session-id` takes. `None` when the system gives no random bytes.
pub fn new_session_id() -> Option<String> {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).ok()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// Fills the parameters into the command, in one pass over the template: a
/// value is never scanned for placeholders. The recipe is not trusted to
/// have been through [`save`]: the template rules are checked again.
/// `{session-id}` becomes a new session id, the same one at each place.
pub fn render(recipe: &Recipe, params: &BTreeMap<String, String>) -> Result<String, RenderRefusal> {
    render_with(recipe, params, &mut new_session_id)
}

/// [`render`] with the maker of the session id given, so a test can fix it.
/// The maker runs at most once, and only if the command has `{session-id}`.
fn render_with(
    recipe: &Recipe,
    params: &BTreeMap<String, String>,
    make_id: &mut dyn FnMut() -> Option<String>,
) -> Result<String, RenderRefusal> {
    if check_shape(recipe).is_err() {
        return Err(RenderRefusal::BadRecipe);
    }
    for p in &recipe.params {
        if !params.contains_key(&p.name) {
            return Err(RenderRefusal::MissingParam);
        }
    }
    if params
        .keys()
        .any(|k| !recipe.params.iter().any(|p| &p.name == k))
    {
        return Err(RenderRefusal::ExtraParam);
    }
    let mut out = String::new();
    let mut session_id: Option<String> = None;
    for piece in pieces(&recipe.command) {
        match piece {
            Piece::Lit(s) => out.push_str(s),
            Piece::SessionId => {
                if session_id.is_none() {
                    let id = make_id().ok_or(RenderRefusal::NoSessionId)?;
                    // The maker is ours, but the text goes into a command.
                    if !session_id_ok(&id) {
                        return Err(RenderRefusal::NoSessionId);
                    }
                    session_id = Some(id);
                }
                out.push_str(session_id.as_deref().unwrap_or_default());
            }
            Piece::Slot { name, before } => {
                let p = recipe
                    .params
                    .iter()
                    .find(|p| p.name == name)
                    .ok_or(RenderRefusal::BadRecipe)?;
                let value = &params[name];
                match p.kind {
                    ParamKind::Choice => {
                        let listed = p.choices.as_ref().is_some_and(|l| l.contains(value));
                        if !listed {
                            return Err(RenderRefusal::NotAChoice);
                        }
                        out.push_str(value);
                    }
                    ParamKind::Text => {
                        if value.chars().count() > MAX_TEXT_VALUE_CHARS {
                            return Err(RenderRefusal::TextTooLong);
                        }
                        if has_bad_char(value) || pipe::text::has_hidden(value) {
                            return Err(RenderRefusal::TextBadCharacter);
                        }
                        if changes_arguments(value) {
                            return Err(RenderRefusal::TextArgument);
                        }
                        #[cfg(windows)]
                        if !text_slot_position_ok(before) {
                            return Err(RenderRefusal::TextPosition);
                        }
                        #[cfg(unix)]
                        let _ = before;
                        out.push_str(&quote_text(value));
                    }
                }
            }
        }
    }
    if out.chars().count() > MAX_COMMAND_CHARS {
        return Err(RenderRefusal::ResultTooLong);
    }
    // Checked here and not in `check_shape`: there, one old recipe with such
    // a character would make the whole file damaged.
    if pipe::text::has_hidden(&out) {
        return Err(RenderRefusal::HiddenCharacter);
    }
    if has_bad_char(&out) {
        return Err(RenderRefusal::BadRecipe);
    }
    #[cfg(unix)]
    pipe::text::runs_as_shown(&out).map_err(RenderRefusal::Shell)?;
    Ok(out)
}

/// Lowercase hex SHA-256 of the recipe's canonical JSON (see the module
/// comment). It changes when any field changes.
pub fn hash(recipe: &Recipe) -> String {
    let canonical = serde_json::to_string(recipe).unwrap_or_default();
    let digest = Sha256::digest(canonical.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the window gets.
pub fn view(home: &Path) -> RecipesView {
    load(home)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("626labs-recipes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn policy_for(root: &Path) -> Policy {
        Policy {
            allowed_folders: vec![root.to_path_buf()],
            ..Policy::default_for(Path::new(r"C:\Users\someone"))
        }
    }

    fn text_param(name: &str) -> Param {
        Param {
            name: name.to_owned(),
            kind: ParamKind::Text,
            choices: None,
        }
    }

    fn choice_param(name: &str, choices: &[&str]) -> Param {
        Param {
            name: name.to_owned(),
            kind: ParamKind::Choice,
            choices: Some(choices.iter().map(|s| (*s).to_owned()).collect()),
        }
    }

    fn recipe(folder: &str, command: &str, params: Vec<Param>) -> Recipe {
        Recipe {
            name: "build".to_owned(),
            title: "Build it".to_owned(),
            folder: folder.to_owned(),
            command: command.to_owned(),
            params,
            admin: false,
            return_result: false,
        }
    }

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn shape(r: &Recipe) -> Result<(), &'static str> {
        check_shape(r).map_err(|(f, _)| f)
    }

    fn rendered(msg: &str) -> Result<String, RenderRefusal> {
        let r = recipe(r"C:\x", "Write-Host {msg}", vec![text_param("msg")]);
        render(&r, &map(&[("msg", msg)]))
    }

    // Validation, accepted and refused.

    #[test]
    fn a_good_recipe_passes() {
        let r = recipe(
            r"C:\x",
            "cargo build --{mode} -p {pkg}",
            vec![
                choice_param("mode", &["release", "debug"]),
                choice_param("pkg", &["agent", "pipe"]),
            ],
        );
        assert_eq!(shape(&r), Ok(()));
    }

    #[test]
    fn name_rules() {
        for ok in ["a", "build-2", &"a".repeat(40)] {
            let mut r = recipe(r"C:\x", "ls", vec![]);
            r.name = ok.to_owned();
            assert_eq!(shape(&r), Ok(()), "{ok}");
        }
        for bad in [
            "",
            "Build",
            "has space",
            "under_score",
            &"a".repeat(41),
            "é",
        ] {
            let mut r = recipe(r"C:\x", "ls", vec![]);
            r.name = bad.to_owned();
            assert_eq!(shape(&r), Err("name"), "{bad}");
        }
    }

    #[test]
    fn title_rules() {
        for bad in ["", "   ", "two\nlines", "tab\there", &"t".repeat(81)] {
            let mut r = recipe(r"C:\x", "ls", vec![]);
            r.title = bad.to_owned();
            assert_eq!(shape(&r), Err("title"), "{bad:?}");
        }
        let mut r = recipe(r"C:\x", "ls", vec![]);
        r.title = "t".repeat(80);
        assert_eq!(shape(&r), Ok(()));
    }

    #[test]
    fn command_rules() {
        for bad in ["", "  ", "a\nb", "a\rb", "a\u{7}b", "a\u{2028}b"] {
            let r = recipe(r"C:\x", bad, vec![]);
            assert_eq!(shape(&r), Err("command"), "{bad:?}");
        }
        assert_eq!(
            shape(&recipe(r"C:\x", &"c".repeat(2001), vec![])),
            Err("command")
        );
        assert_eq!(shape(&recipe(r"C:\x", &"c".repeat(2000), vec![])), Ok(()));
    }

    #[test]
    fn param_rules() {
        let cmd = |names: &[&str]| {
            names
                .iter()
                .map(|n| format!("{{{n}}}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        // More than 10.
        let names: Vec<String> = (0..11).map(|i| format!("p{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let params: Vec<Param> = refs.iter().map(|n| choice_param(n, &["a"])).collect();
        assert_eq!(shape(&recipe(r"C:\x", &cmd(&refs), params)), Err("params"));
        // Exactly 10.
        let params: Vec<Param> = refs[..10].iter().map(|n| choice_param(n, &["a"])).collect();
        assert_eq!(shape(&recipe(r"C:\x", &cmd(&refs[..10]), params)), Ok(()));
        // Bad name.
        for bad in ["", "Up", "a-b", &"a".repeat(41)] {
            let r = recipe(
                r"C:\x",
                &format!("x {{{bad}}}"),
                vec![choice_param(bad, &["a"])],
            );
            assert!(shape(&r).is_err(), "{bad}");
        }
        // Duplicate name.
        let r = recipe(
            r"C:\x",
            "{a}",
            vec![choice_param("a", &["x"]), choice_param("a", &["y"])],
        );
        assert_eq!(shape(&r), Err("params"));
    }

    #[test]
    fn placeholders_and_params_must_match() {
        // Undeclared placeholder.
        assert_eq!(shape(&recipe(r"C:\x", "ls {a}", vec![])), Err("command"));
        // Declared but unused.
        let r = recipe(r"C:\x", "ls", vec![choice_param("a", &["x"])]);
        assert_eq!(shape(&r), Err("params"));
        // Other braces are plain text.
        assert_eq!(
            shape(&recipe(r"C:\x", "% { $_ } {Up} {a b} {}", vec![])),
            Ok(())
        );
    }

    #[test]
    fn choice_rules() {
        let with =
            |choices: Vec<&str>| recipe(r"C:\x", "ls {a}", vec![choice_param("a", &choices)]);
        assert_eq!(shape(&with(vec!["a.b_c/d:e-f", "X9"])), Ok(()));
        assert_eq!(shape(&with(vec![])), Err("params"));
        let twenty: Vec<String> = (0..20).map(|i| format!("c{i}")).collect();
        let twenty_refs: Vec<&str> = twenty.iter().map(String::as_str).collect();
        assert_eq!(shape(&with(twenty_refs.clone())), Ok(()));
        let mut twenty_one = twenty_refs;
        twenty_one.push("extra");
        assert_eq!(shape(&with(twenty_one)), Err("params"));
        for bad in [
            "",
            "has space",
            "a;b",
            "a'b",
            "a$b",
            "a|b",
            "a\"b",
            &"a".repeat(101),
        ] {
            assert_eq!(shape(&with(vec![bad])), Err("params"), "{bad}");
        }
        assert_eq!(shape(&with(vec![&"a".repeat(100)])), Ok(()));
        // A choice param with no list.
        let r = recipe(
            r"C:\x",
            "ls {a}",
            vec![Param {
                name: "a".to_owned(),
                kind: ParamKind::Choice,
                choices: None,
            }],
        );
        assert_eq!(shape(&r), Err("params"));
    }

    #[test]
    fn a_text_param_has_no_choices() {
        let r = recipe(
            r"C:\x",
            "ls {a}",
            vec![Param {
                name: "a".to_owned(),
                kind: ParamKind::Text,
                choices: Some(vec!["x".to_owned()]),
            }],
        );
        assert_eq!(shape(&r), Err("params"));
    }

    #[cfg(windows)]
    #[test]
    fn a_text_placeholder_must_stand_alone_outside_quotes() {
        let t = |cmd: &str| shape(&recipe(r"C:\x", cmd, vec![text_param("a")]));
        assert_eq!(t("{a}"), Ok(()));
        assert_eq!(t("echo {a} done"), Ok(()));
        assert_eq!(t("echo 'x' {a}"), Ok(()));
        assert_eq!(t("echo \"x\" {a}"), Ok(()));
        assert_eq!(t("echo '{a}'"), Err("command"));
        assert_eq!(t("echo \"{a}\""), Err("command"));
        assert_eq!(t("echo \u{2018}{a}\u{2019}"), Err("command"));
        assert_eq!(t("echo \u{201C}{a}\u{201D}"), Err("command"));
        assert_eq!(t("echo `{a}"), Err("command"));
        assert_eq!(t("echo x{a}"), Err("command"));
        assert_eq!(t("echo $in{a}"), Err("command"));
        assert_eq!(t("echo -Path:{a}"), Err("command"));
        // A choice placeholder may sit in quotes: its characters are safe.
        let r = recipe(
            r"C:\x",
            "echo '{a}' \"{a}\"",
            vec![choice_param("a", &["x"])],
        );
        assert_eq!(shape(&r), Ok(()));
    }

    #[cfg(windows)]
    #[test]
    fn folder_must_pass_the_policy_checks() {
        let root = temp("folder");
        let inside = root.join("repo");
        fs::create_dir_all(&inside).unwrap();
        let outside = temp("folder-outside");
        let policy = policy_for(&root);
        let good = recipe(&inside.display().to_string(), "ls", vec![]);
        assert!(checked(&[good], &policy).is_ok());
        for (raw, field) in [
            (outside.display().to_string(), "folder"),
            (r"\\server\share\x".to_owned(), "folder"),
            (r"\\?\C:\x".to_owned(), "folder"),
            (inside.join("missing").display().to_string(), "folder"),
            (String::new(), "folder"),
            ("relative\\path".to_owned(), "folder"),
        ] {
            let r = recipe(&raw, "ls", vec![]);
            let err = checked(&[r], &policy).unwrap_err();
            assert_eq!(err.field, field, "{raw}");
        }
        // A file is not a folder.
        let file = root.join("f.txt");
        fs::write(&file, "x").unwrap();
        let r = recipe(&file.display().to_string(), "ls", vec![]);
        assert!(checked(&[r], &policy).is_err());
        // A damaged (deny-all) policy refuses every folder.
        let r = recipe(&inside.display().to_string(), "ls", vec![]);
        assert!(checked(&[r], &Policy::deny_all()).is_err());
    }

    #[test]
    fn names_must_be_unique_and_the_list_is_capped() {
        let root = temp("unique");
        let policy = policy_for(&root);
        let a = recipe(&root.display().to_string(), "ls", vec![]);
        let err = checked(&[a.clone(), a.clone()], &policy).unwrap_err();
        assert_eq!(err.field, "name");
        let many: Vec<Recipe> = (0..=MAX_RECIPES)
            .map(|i| Recipe {
                name: format!("r{i}"),
                ..a.clone()
            })
            .collect();
        assert!(checked(&many, &policy).is_err());
        assert!(checked(&many[..MAX_RECIPES], &policy).is_ok());
    }

    #[test]
    fn a_refused_save_writes_nothing() {
        let root = temp("nowrite");
        let home = temp("nowrite-home");
        let policy = policy_for(&root);
        let mut bad = recipe(&root.display().to_string(), "ls", vec![]);
        bad.name = "BAD".to_owned();
        assert!(save(&home, &[bad], &policy).is_err());
        assert!(!home.join(RECIPES_FILE).exists());
        assert!(!home.join("recipes.json.tmp").exists());
    }

    // Rendering.

    #[test]
    fn choice_values_go_in_as_is() {
        let r = recipe(
            r"C:\x",
            "cargo build --{mode}",
            vec![choice_param("mode", &["release", "debug"])],
        );
        assert_eq!(
            render(&r, &map(&[("mode", "release")])).unwrap(),
            "cargo build --release"
        );
        assert_eq!(
            render(&r, &map(&[("mode", "other")])),
            Err(RenderRefusal::NotAChoice)
        );
        assert_eq!(
            render(&r, &map(&[("mode", "release;calc")])),
            Err(RenderRefusal::NotAChoice)
        );
        assert_eq!(
            render(&r, &map(&[("mode", "")])),
            Err(RenderRefusal::NotAChoice)
        );
    }

    #[cfg(windows)]
    #[test]
    fn text_values_stay_literal() {
        let cases = [
            ("hello world", "'hello world'"),
            ("it's", "'it''s'"),
            ("'", "''''"),
            ("''", "''''''"),
            ("';", "''';'"),
            ("'; Remove-Item x; '", "'''; Remove-Item x; '''"),
            ("$()", "'$()'"),
            ("$(Remove-Item x)", "'$(Remove-Item x)'"),
            ("$env:USERNAME", "'$env:USERNAME'"),
            ("a`b", "'a`b'"),
            ("`", "'`'"),
            ("a|b", "'a|b'"),
            ("a;b", "'a;b'"),
            ("a&b", "'a&b'"),
            ("a&&b", "'a&&b'"),
            ("it\u{2019}s", "'it\u{2019}\u{2019}s'"),
            ("\u{2018}", "'\u{2018}\u{2018}'"),
            ("\u{201A}", "'\u{201A}\u{201A}'"),
            ("\u{201B}", "'\u{201B}\u{201B}'"),
            ("'\u{2019}", "'''\u{2019}\u{2019}'"),
            (
                "\u{2019}; calc \u{2019}",
                "'\u{2019}\u{2019}; calc \u{2019}\u{2019}'",
            ),
            ("", "''"),
        ];
        for (value, quoted) in cases {
            assert_eq!(
                rendered(value).unwrap(),
                format!("Write-Host {quoted}"),
                "{value:?}"
            );
        }
    }

    /// The task recipe of docs/guide.md: options after the text slot stay
    /// options, and the task stays one quoted argument before them.
    #[cfg(windows)]
    #[test]
    fn a_task_recipe_keeps_its_options_after_the_text() {
        let r = recipe(
            r"C:\x",
            "claude {task} --worktree --permission-mode auto",
            vec![text_param("task")],
        );
        assert!(check_shape(&r).is_ok());
        assert_eq!(
            render(&r, &map(&[("task", "fix the build, then open a PR")])).unwrap(),
            "claude 'fix the build, then open a PR' --worktree --permission-mode auto"
        );
        for bad in ["--permission-mode plan", "x\"", "x y\\"] {
            assert_eq!(
                render(&r, &map(&[("task", bad)])),
                Err(RenderRefusal::TextArgument),
                "{bad:?}"
            );
        }
    }

    /// A value must stay one plain argument of the started program, in
    /// Windows PowerShell 5.1 too.
    #[cfg(windows)]
    #[test]
    fn a_text_value_cannot_become_an_option_or_split() {
        for bad in [
            "-",
            "--version",
            "-p",
            "--settings={}",
            "--dangerously-skip-permissions",
            " --version",
            "\u{2013}version",
            "\u{2014}version",
            "\u{2015}v",
            "say \"hi there\" now",
            "\"",
            "a\" --version \"b",
            "ends with a backslash\\",
            "ends with a backslash\\ ",
            "\\",
        ] {
            assert_eq!(rendered(bad), Err(RenderRefusal::TextArgument), "{bad:?}");
        }
        for good in [
            "fix the build - then open a PR",
            "a-b",
            "use the --worktree flag in the docs",
            "C:\\Users\\me\\file.txt",
            "a \\ b",
            "it's 5 o'clock",
            "\u{201C}curly\u{201D} quotes",
        ] {
            assert!(rendered(good).is_ok(), "{good:?}");
        }
    }

    #[test]
    fn text_value_limits() {
        assert!(rendered(&"a".repeat(200)).is_ok());
        assert_eq!(rendered(&"a".repeat(201)), Err(RenderRefusal::TextTooLong));
        for bad in [
            "a\nb",
            "a\rb",
            "a\tb",
            "a\u{0}b",
            "a\u{1b}b",
            "a\u{7f}b",
            "a\u{2028}b",
            "a\u{202E}b",
            "a\u{200B}b",
        ] {
            assert_eq!(
                rendered(bad),
                Err(RenderRefusal::TextBadCharacter),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_recipe_with_a_hidden_character_is_not_damaged_but_never_runs() {
        let r = recipe(r"C:\x", "git status \u{202E}x", vec![]);
        assert!(check_shape(&r).is_ok());
        assert_eq!(
            render(&r, &BTreeMap::new()),
            Err(RenderRefusal::HiddenCharacter)
        );
    }

    #[test]
    fn substitution_is_a_single_pass() {
        let r = recipe(
            r"C:\x",
            "run {a} {b}",
            vec![text_param("a"), choice_param("b", &["b1"])],
        );
        let out = render(&r, &map(&[("a", "{b}"), ("b", "b1")])).unwrap();
        assert_eq!(out, "run '{b}' b1");
        let r = recipe(
            r"C:\x",
            "run {a} {b}",
            vec![text_param("a"), text_param("b")],
        );
        let out = render(&r, &map(&[("a", "{b}{a}"), ("b", "x")])).unwrap();
        assert_eq!(out, "run '{b}{a}' 'x'");
    }

    #[test]
    fn missing_extra_and_bad_params() {
        let r = recipe(r"C:\x", "run {a}", vec![text_param("a")]);
        assert_eq!(render(&r, &map(&[])), Err(RenderRefusal::MissingParam));
        assert_eq!(
            render(&r, &map(&[("a", "x"), ("b", "y")])),
            Err(RenderRefusal::ExtraParam)
        );
        assert_eq!(
            render(&r, &map(&[("b", "y")])),
            Err(RenderRefusal::MissingParam)
        );
        let none = recipe(r"C:\x", "run", vec![]);
        assert_eq!(render(&none, &map(&[])).unwrap(), "run");
        assert_eq!(
            render(&none, &map(&[("a", "x")])),
            Err(RenderRefusal::ExtraParam)
        );
    }

    #[test]
    fn render_checks_the_template_again() {
        // Built by hand, never through save.
        let quoted = recipe(r"C:\x", "echo '{a}'", vec![text_param("a")]);
        assert_eq!(
            render(&quoted, &map(&[("a", "x")])),
            Err(RenderRefusal::BadRecipe)
        );
        let undeclared = recipe(r"C:\x", "echo {a}", vec![]);
        assert_eq!(
            render(&undeclared, &map(&[])),
            Err(RenderRefusal::BadRecipe)
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_result_stays_within_2000_characters() {
        let filler = "x".repeat(1900);
        let r = recipe(r"C:\x", &format!("{filler} {{a}}"), vec![text_param("a")]);
        assert!(render(&r, &map(&[("a", &"b".repeat(50))])).is_ok());
        // 1900 + space + 200 quotes (doubled) + 2 > 2000.
        assert_eq!(
            render(&r, &map(&[("a", &"'".repeat(150))])),
            Err(RenderRefusal::ResultTooLong)
        );
    }

    #[test]
    fn refusal_words_are_fixed() {
        for r in [
            RenderRefusal::MissingParam,
            RenderRefusal::ExtraParam,
            RenderRefusal::NotAChoice,
            RenderRefusal::TextTooLong,
            RenderRefusal::TextBadCharacter,
            RenderRefusal::TextArgument,
            RenderRefusal::TextPosition,
            RenderRefusal::BadRecipe,
            RenderRefusal::HiddenCharacter,
            RenderRefusal::ResultTooLong,
            RenderRefusal::NoSessionId,
        ] {
            assert!(!r.words().is_empty());
        }
    }

    // The session id placeholder.

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    fn with_id(command: &str, params: Vec<Param>, values: &[(&str, &str)]) -> (String, u32) {
        let r = recipe(r"C:\x", command, params);
        let mut calls = 0;
        let out = render_with(&r, &map(values), &mut || {
            calls += 1;
            Some(ID.to_owned())
        })
        .unwrap();
        (out, calls)
    }

    #[test]
    fn the_session_id_placeholder_needs_no_parameter() {
        let r = recipe(r"C:\x", "claude --session-id {session-id}", vec![]);
        assert_eq!(shape(&r), Ok(()));
        let (out, calls) = with_id("claude --session-id {session-id}", vec![], &[]);
        assert_eq!(out, format!("claude --session-id {ID}"));
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_task_recipe_gets_its_session_id_after_the_text() {
        let (out, _) = with_id(
            "claude {task} --worktree --permission-mode auto --session-id {session-id}",
            vec![text_param("task")],
            &[("task", "fix the build")],
        );
        assert_eq!(
            out,
            format!("claude 'fix the build' --worktree --permission-mode auto --session-id {ID}")
        );
    }

    #[test]
    fn one_run_has_one_session_id() {
        let (out, calls) = with_id("a {session-id} b {session-id}", vec![], &[]);
        assert_eq!(out, format!("a {ID} b {ID}"));
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_command_with_no_placeholder_makes_no_session_id() {
        let (out, calls) = with_id("claude --resume", vec![], &[]);
        assert_eq!(out, "claude --resume");
        assert_eq!(calls, 0);
    }

    #[test]
    fn a_sender_cannot_fill_or_fake_the_session_id() {
        // No parameter can have the placeholder's name.
        assert!(!param_name_ok(SESSION_ID_SLOT));
        let r = recipe(r"C:\x", "claude {session-id}", vec![]);
        assert_eq!(
            render(&r, &map(&[("session-id", ID)])),
            Err(RenderRefusal::ExtraParam)
        );
        // A text value with the placeholder in it stays text: one pass.
        let (out, calls) = with_id(
            "claude {task} --session-id {session-id}",
            vec![text_param("task")],
            &[("task", "say {session-id}")],
        );
        assert_eq!(
            out,
            format!("claude 'say {{session-id}}' --session-id {ID}")
        );
        assert_eq!(calls, 1);
        // A parameter with a near name is an ordinary parameter.
        let (out, calls) = with_id(
            "run {session_id}",
            vec![choice_param("session_id", &["a"])],
            &[("session_id", "a")],
        );
        assert_eq!(out, "run a");
        assert_eq!(calls, 0);
    }

    #[test]
    fn no_session_id_means_no_command() {
        let r = recipe(r"C:\x", "claude --session-id {session-id}", vec![]);
        assert_eq!(
            render_with(&r, &map(&[]), &mut || None),
            Err(RenderRefusal::NoSessionId)
        );
        for bad in [
            "",
            "not-an-id",
            "0F8FAD5B-D9CB-469F-A165-70867728950E",
            "0f8fad5b-d9cb-469f-a165-70867728950e ",
            "0f8fad5b-d9cb-469f-a165-70867728950e; calc",
            "0f8fad5bd9cb469fa16570867728950e",
            "0f8fad5b-d9cb-469f-a165-70867728950g",
            "0f8fad5bad9cb-469f-a165-70867728950e",
            "0f8fad5b-d9cb-469f-a165a70867728950e",
        ] {
            assert!(!session_id_ok(bad), "{bad:?}");
            assert_eq!(
                render_with(&r, &map(&[]), &mut || Some(bad.to_owned())),
                Err(RenderRefusal::NoSessionId),
                "{bad:?}"
            );
        }
        assert!(session_id_ok(ID));
    }

    #[test]
    fn a_new_session_id_is_a_random_version_4_uuid() {
        let a = new_session_id().unwrap();
        let b = new_session_id().unwrap();
        assert_ne!(a, b);
        for id in [&a, &b] {
            assert!(session_id_ok(id), "{id}");
            assert_eq!(id.as_bytes()[14], b'4', "{id}");
            assert!(
                matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'),
                "{id}"
            );
        }
    }

    #[test]
    fn the_real_render_fills_a_real_session_id() {
        let r = recipe(r"C:\x", "claude --session-id {session-id}", vec![]);
        let out = render(&r, &map(&[])).unwrap();
        let id = out.strip_prefix("claude --session-id ").unwrap();
        assert!(session_id_ok(id), "{out}");
        assert_ne!(render(&r, &map(&[])).unwrap(), out);
    }

    // Hash.

    #[test]
    fn the_hash_changes_with_each_field() {
        let base = recipe(
            r"C:\x",
            "go {a} {b}",
            vec![choice_param("a", &["1", "2"]), text_param("b")],
        );
        let h = hash(&base);
        assert_eq!(h.len(), 64);
        assert!(h
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert_eq!(h, hash(&base.clone()));
        let mut seen = BTreeSet::from([h]);
        let mut variants: Vec<Recipe> = Vec::new();
        let mut v = base.clone();
        v.name.push('x');
        variants.push(v);
        let mut v = base.clone();
        v.title.push('x');
        variants.push(v);
        let mut v = base.clone();
        v.folder.push('x');
        variants.push(v);
        let mut v = base.clone();
        v.command.push('x');
        variants.push(v);
        let mut v = base.clone();
        v.admin = true;
        variants.push(v);
        let mut v = base.clone();
        v.return_result = true;
        variants.push(v);
        let mut v = base.clone();
        v.params[0].name = "z".to_owned();
        variants.push(v);
        let mut v = base.clone();
        v.params[0].choices = Some(vec!["1".to_owned(), "3".to_owned()]);
        variants.push(v);
        let mut v = base.clone();
        v.params[1].kind = ParamKind::Choice;
        v.params[1].choices = Some(vec![]);
        variants.push(v);
        let mut v = base.clone();
        v.params.reverse();
        variants.push(v);
        for v in &variants {
            assert!(seen.insert(hash(v)), "a field change kept the hash");
        }
    }

    #[test]
    fn return_result_is_off_by_default_and_then_not_in_the_hash() {
        // A recipe as an earlier version wrote it, in the hash's form.
        let old =
            r#"{"name":"t","title":"T","folder":"C:\\x","command":"ls","params":[],"admin":false}"#;
        let r: Recipe = serde_json::from_str(old).unwrap();
        assert!(!r.return_result);
        // Byte for byte the same text, so the same hash as before.
        assert_eq!(serde_json::to_string(&r).unwrap(), old);
        let on = Recipe {
            return_result: true,
            ..r.clone()
        };
        assert_ne!(hash(&on), hash(&r));
        let text = serde_json::to_string(&on).unwrap();
        assert!(text.ends_with(r#","returnResult":true}"#), "{text}");
        assert_eq!(serde_json::from_str::<Recipe>(&text).unwrap(), on);
    }

    #[test]
    fn an_old_recipes_file_loads_with_return_result_off() {
        let home = temp("old-file-home");
        fs::write(
            home.join(RECIPES_FILE),
            r#"{"version":1,"recipes":[{"name":"t","title":"T","folder":"C:\\x","command":"ls","params":[],"admin":true}]}"#,
        )
        .unwrap();
        let v = load(&home);
        assert!(!v.damaged);
        assert!(v.recipes[0].admin && !v.recipes[0].return_result);
    }

    #[test]
    fn the_hash_is_stable_across_a_round_trip() {
        let root = temp("roundtrip");
        let home = temp("roundtrip-home");
        let policy = policy_for(&root);
        let list = vec![
            recipe(
                &root.display().to_string(),
                "go {a} {b}",
                vec![choice_param("a", &["1", "2"]), text_param("b")],
            ),
            Recipe {
                name: "second".to_owned(),
                admin: true,
                ..recipe(&root.display().to_string(), "ls", vec![])
            },
        ];
        let saved = save(&home, &list, &policy).unwrap();
        let loaded = load(&home);
        assert!(!loaded.damaged);
        assert_eq!(loaded.recipes, saved);
        let before: Vec<String> = saved.iter().map(hash).collect();
        assert_eq!(before, loaded.recipes.iter().map(hash).collect::<Vec<_>>());
        // Save what was loaded: the same hashes again.
        let again = save(&home, &loaded.recipes, &policy).unwrap();
        let reloaded = load(&home);
        assert_eq!(before, again.iter().map(hash).collect::<Vec<_>>());
        assert_eq!(
            before,
            reloaded.recipes.iter().map(hash).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_file_is_camel_case_with_a_version() {
        let root = temp("shape");
        let home = temp("shape-home");
        let policy = policy_for(&root);
        let list = vec![recipe(
            &root.display().to_string(),
            "go {a}",
            vec![text_param("a")],
        )];
        save(&home, &list, &policy).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(home.join(RECIPES_FILE)).unwrap()).unwrap();
        assert_eq!(v["version"], 1);
        let r = &v["recipes"][0];
        for key in ["name", "title", "folder", "command", "params", "admin"] {
            assert!(r.get(key).is_some(), "{key}");
        }
        assert_eq!(r["params"][0]["kind"], "text");
        assert!(r["params"][0].get("choices").is_none());
    }

    // Load.

    #[test]
    fn a_missing_file_is_an_empty_list() {
        let home = temp("missing");
        let v = load(&home);
        assert_eq!(
            v,
            RecipesView {
                recipes: vec![],
                damaged: false
            }
        );
        assert!(!home.join(RECIPES_FILE).exists());
    }

    #[test]
    fn a_damaged_file_is_flagged_and_never_rewritten() {
        let home = temp("damaged");
        let file = home.join(RECIPES_FILE);
        let wrong_version = r#"{"version":2,"recipes":[]}"#;
        let bad_recipe = r#"{"version":1,"recipes":[{"name":"BAD","title":"t","folder":"C:\\x","command":"ls","params":[],"admin":false}]}"#;
        let unknown_field = r#"{"version":1,"recipes":[],"extra":1}"#;
        let duplicate = r#"{"version":1,"recipes":[
            {"name":"a","title":"t","folder":"C:\\x","command":"ls","params":[]},
            {"name":"a","title":"t","folder":"C:\\x","command":"ls","params":[]}]}"#;
        for text in [
            "not json",
            "",
            "{",
            wrong_version,
            bad_recipe,
            unknown_field,
            duplicate,
        ] {
            fs::write(&file, text).unwrap();
            let v = load(&home);
            assert!(v.damaged, "{text}");
            assert!(v.recipes.is_empty());
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
            assert!(!home.join("recipes.json.tmp").exists());
        }
    }

    #[test]
    fn admin_defaults_to_false() {
        let home = temp("admin");
        fs::write(
            home.join(RECIPES_FILE),
            r#"{"version":1,"recipes":[{"name":"a","title":"t","folder":"C:\\x","command":"ls","params":[]}]}"#,
        )
        .unwrap();
        let v = load(&home);
        assert!(!v.damaged);
        assert!(!v.recipes[0].admin);
    }

    #[test]
    fn saving_replaces_a_damaged_file() {
        let root = temp("replace");
        let home = temp("replace-home");
        fs::write(home.join(RECIPES_FILE), "junk").unwrap();
        assert!(load(&home).damaged);
        let policy = policy_for(&root);
        save(&home, &[], &policy).unwrap();
        assert!(!load(&home).damaged);
    }
}
