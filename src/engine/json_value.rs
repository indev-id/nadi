//! One value in a JSON answer, and whether it is what it should be.

use super::checks::truncate;
use serde_json::Value;

pub const RULES: &[&str] = &["equals", "not_equals", "contains", "greater", "at_least", "less", "at_most", "exists"];

/// Splits "data.items[0].ok" or "$.data['a.b']" into its steps. None when it can't be read.
pub fn steps(path: &str) -> Option<Vec<String>> {
    let mut rest = path.trim();
    rest = rest.strip_prefix('$').unwrap_or(rest);
    let mut out = vec![];
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            if let Some(quote) = r.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                let (key, after) = r[1..].split_once(quote)?;
                rest = after.strip_prefix(']')?;
                out.push(key.to_string());
            } else {
                let (n, after) = r.split_once(']')?;
                n.trim().parse::<usize>().ok()?;
                out.push(n.trim().to_string());
                rest = after;
            }
        } else {
            let r = rest.strip_prefix('.').unwrap_or(rest);
            let end = r.find(['.', '[']).unwrap_or(r.len());
            let key = r[..end].trim();
            // Anything else is a query language, which this isn't.
            if key.is_empty() || key.contains(['(', ')', '*', '?', '{', '}', '|', '&', '=', '<', '>', '"', '\'', '`', ',', ']']) {
                return None;
            }
            out.push(key.to_string());
            rest = &r[end..];
        }
    }
    Some(out)
}

fn find<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    steps(path)?.iter().try_fold(v, |v, step| match v {
        Value::Array(a) => a.get(step.parse::<usize>().ok()?),
        _ => v.get(step),
    })
}

/// Text as it is, everything else as JSON.
fn plain(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_string)
}

/// What to say when it is fine, or why it isn't.
pub fn judge(answer: &Value, path: &str, rule: &str, want: &str) -> Result<String, String> {
    let name = if steps(path).is_some_and(|s| s.is_empty()) { "The answer".to_string() } else { path.trim().trim_start_matches("$.").to_string() };
    let Some(found) = find(answer, path) else { return Err(format!("The answer has no {name}")) };
    let (got, want) = (plain(found), want.trim());
    let numbers = || Some((got.trim().parse::<f64>().ok()?, want.parse::<f64>().ok()?));
    let same = || got == want || numbers().is_some_and(|(a, b)| a == b);
    let compare = |fits: fn(&f64, &f64) -> bool| numbers().is_some_and(|(a, b)| fits(&a, &b));
    let (good, expected) = match rule {
        "exists" => (true, String::new()),
        "not_equals" => (!same(), format!("anything but {want}")),
        "contains" => {
            let inside = found.as_array().map_or_else(|| got.contains(want), |a| a.iter().any(|v| plain(v) == want));
            (inside, format!("something with {want}"))
        }
        "greater" => (compare(f64::gt), format!("more than {want}")),
        "at_least" => (compare(f64::ge), format!("at least {want}")),
        "less" => (compare(f64::lt), format!("less than {want}")),
        "at_most" => (compare(f64::le), format!("at most {want}")),
        _ => (same(), want.to_string()),
    };
    let got = truncate(&got, 100);
    if good {
        Ok(format!("{name} is {got}"))
    } else {
        Err(format!("{name} is {got} (expected {expected})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_and_compares() {
        let v = json!({ "status": "ok", "ready": true, "queue": { "size": 12, "names": ["a", "b"] }, "a.b": null, "items": [{ "id": 7 }] });
        let good = |path, rule, want| judge(&v, path, rule, want).is_ok();
        for (path, rule, want) in [
            ("status", "equals", "ok"), ("$.status", "equals", "ok"), ("ready", "equals", "true"), ("queue.size", "equals", "12.0"), ("queue.size", "less", "13"),
            ("queue.size", "at_least", "12"), ("queue.names", "contains", "b"), ("queue.names[1]", "equals", "b"), ("items.0.id", "greater", "6.5"), ("items[0].id", "at_most", "7"),
            ("['a.b']", "equals", "null"), ("status", "contains", "o"), ("status", "not_equals", "down"), ("queue", "exists", ""),
        ] {
            assert!(good(path, rule, want), "{path} {rule} {want}");
        }
        for (path, rule, want) in [("status", "equals", "OK"), ("status", "greater", "1"), ("queue.size", "less", "12"), ("missing", "not_equals", "x"), ("items[1]", "exists", ""), ("queue.names", "contains", "ab")] {
            assert!(!good(path, rule, want), "{path} {rule} {want}");
        }
        assert_eq!(judge(&json!("ok"), "", "equals", "ok").unwrap(), "The answer is ok");
        assert_eq!(judge(&v, "status", "equals", "up").unwrap_err(), "status is ok (expected up)");
        assert_eq!(judge(&v, "queue.age", "equals", "1").unwrap_err(), "The answer has no queue.age");
    }

    #[test]
    fn queries_are_not_paths() {
        for bad in ["$count(items)", "items[id=7]", "a..b", "items[", "a | b", "items[-1]"] {
            assert_eq!(steps(bad), None, "{bad}");
        }
        assert_eq!(steps("$").unwrap().len(), 0);
    }
}
