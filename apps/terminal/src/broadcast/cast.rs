//! The names of the cast: what the person calls each role of the Stage.
//!
//! The person writes them by hand in `broadcast.json`, beside the aliases:
//!
//! ```json
//! {"cast": {"host": ["Howie", "Aristotle"], "driver": ["Max"]}}
//! ```
//!
//! A card of a tab with that role then carries the name in place of the
//! role's own word. The Host can have two names: one Host tab then speaks
//! with two voices, and a line of its message that starts with one of the
//! two names and a colon is that host's line (`ui/stage.js`). No other text
//! of an agent chooses a name, and a name on a card is always one that the
//! person wrote here.
//!
//! A name is 1 to 16 characters: ASCII letters, digits and single spaces,
//! with a letter or a digit first and last. So a name holds no markup, no
//! path, no address and no mark that turns the direction of text. A `cast`
//! of any other shape gives no name at all, and the window says so when the
//! mode goes on. The rest of the file still counts: a wrong name must not
//! cost the person the aliases of the mask.

use serde::Serialize;
use serde_json::{Map, Value};

/// The roles of the Stage's fixed list (`ROLES` in `ui/stage.js`).
pub const ROLES: [&str; 3] = ["host", "driver", "builder"];
/// The role that can have two names.
pub const TWO_VOICES: &str = "host";
/// The longest name, in characters.
pub const MAX_NAME: usize = 16;

/// What the window says when the names were not used.
pub const NOT_USED: &str = "The names under \"cast\" in broadcast.json were not used. A name has 1 to 16 letters, digits and spaces, and only the host can have two.";

/// The names for each role. A role with no name is left out.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Cast {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub host: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub driver: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub builder: Vec<String>,
}

/// True for a name that a card can carry.
pub fn name_ok(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.chars().count())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
        && !name.starts_with(' ')
        && !name.ends_with(' ')
        && !name.contains("  ")
}

/// The names of one role: 1 to `most`, each good, no name twice.
fn names(value: &Value, most: usize) -> Option<Vec<String>> {
    let Value::Array(list) = value else {
        return None;
    };
    if list.is_empty() || list.len() > most {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let name = item.as_str().filter(|s| name_ok(s))?;
        // Two voices need two names that a line can tell apart.
        if out.iter().any(|have| have.eq_ignore_ascii_case(name)) {
            return None;
        }
        out.push(name.to_owned());
    }
    Some(out)
}

/// The cast of a file's fields. With no `cast` there is no name. `None`
/// when `cast` is there with a wrong shape: then no name of it is used.
pub fn read(fields: &Map<String, Value>) -> Option<Cast> {
    let mut cast = Cast::default();
    match fields.get("cast") {
        None | Some(Value::Null) => Some(cast),
        Some(Value::Object(roles)) => {
            // A role that is not of the list makes the whole cast wrong.
            if roles.keys().any(|role| !ROLES.contains(&role.as_str())) {
                return None;
            }
            for (role, value) in roles {
                let most = if role == TWO_VOICES { 2 } else { 1 };
                let slot = match role.as_str() {
                    "host" => &mut cast.host,
                    "driver" => &mut cast.driver,
                    _ => &mut cast.builder,
                };
                *slot = names(value, most)?;
            }
            Some(cast)
        }
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => panic!("an object"),
        }
    }

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_name_is_short_plain_words() {
        for good in [
            "Howie",
            "Aristotle",
            "A",
            "R2 D2",
            "Host 2",
            "abcdefghijklmnop",
        ] {
            assert!(name_ok(good), "{good}");
        }
        let bidi = "Ho\u{202e}wie";
        let wide = "Howi\u{00e9}";
        for bad in [
            "",
            " ",
            " Howie",
            "Howie ",
            "How  ie",
            "abcdefghijklmnopq",
            "Howie:",
            "<b>",
            "a/b",
            "a\\b",
            "a.b",
            "a@b",
            "Howie\n",
            "Ho\twie",
            "**Howie**",
            "Howie-2",
            bidi,
            wide,
        ] {
            assert!(!name_ok(bad), "{bad:?}");
        }
        assert_eq!(MAX_NAME, 16);
    }

    #[test]
    fn the_person_names_the_roles_and_only_the_host_has_two() {
        // No cast: no name.
        assert_eq!(read(&fields(json!({"on": true}))), Some(Cast::default()));
        assert_eq!(read(&fields(json!({"cast": null}))), Some(Cast::default()));
        assert_eq!(read(&fields(json!({"cast": {}}))), Some(Cast::default()));
        let cast = read(&fields(json!({
            "cast": {"host": ["Howie", "Aristotle"], "driver": ["Max"]}
        })))
        .expect("a good cast");
        assert_eq!(cast.host, list(&["Howie", "Aristotle"]));
        assert_eq!(cast.driver, list(&["Max"]));
        assert!(cast.builder.is_empty());
        let one = read(&fields(json!({"cast": {"host": ["Howie"]}}))).expect("one host");
        assert_eq!(one.host, list(&["Howie"]));
        // A wrong shape gives no name at all, also for the roles that
        // were right.
        for bad in [
            json!({"cast": []}),
            json!({"cast": "Howie"}),
            json!({"cast": {"host": "Howie"}}),
            json!({"cast": {"host": []}}),
            json!({"cast": {"host": ["Howie", "Aristotle", "Zed"]}}),
            json!({"cast": {"driver": ["Max", "Sam"]}}),
            json!({"cast": {"builder": ["Bo", "Cy"]}}),
            json!({"cast": {"host": ["Howie", "howie"]}}),
            json!({"cast": {"host": ["Howie", 2]}}),
            json!({"cast": {"host": ["Howie", "<b>x</b>"]}}),
            json!({"cast": {"host": ["Howie"], "guest": ["Zed"]}}),
            json!({"cast": {"Host": ["Howie"]}}),
            json!({"cast": {"host": ["Howie"], "driver": [""]}}),
        ] {
            assert_eq!(read(&fields(bad.clone())), None, "{bad}");
        }
    }

    #[test]
    fn the_window_gets_only_the_roles_that_have_a_name() {
        let cast = Cast {
            host: list(&["Howie", "Aristotle"]),
            driver: Vec::new(),
            builder: list(&["Bo"]),
        };
        assert_eq!(
            serde_json::to_value(&cast).unwrap(),
            json!({"host": ["Howie", "Aristotle"], "builder": ["Bo"]})
        );
        assert_eq!(serde_json::to_value(Cast::default()).unwrap(), json!({}));
        // The struct has the roles of the list, and the page has the same.
        let full = Cast {
            host: list(&["A"]),
            driver: list(&["B"]),
            builder: list(&["C"]),
        };
        let keys: Vec<String> = fields(serde_json::to_value(&full).unwrap())
            .keys()
            .cloned()
            .collect();
        let mut want: Vec<String> = ROLES.iter().map(|r| (*r).to_owned()).collect();
        want.sort();
        assert_eq!(keys, want);
        let page: String = include_str!("../../ui/stage.js")
            .split_whitespace()
            .collect();
        assert!(page.contains("varROLES={host:\"Host\",driver:\"Driver\",builder:\"Builder\",};"));
        assert_eq!(TWO_VOICES, ROLES[0]);
        // The message holds no value of the file.
        assert!(NOT_USED.is_ascii());
    }
}
