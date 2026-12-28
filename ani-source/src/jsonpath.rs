//! 最小 JSONPath 实现，覆盖 Kazumi 规则 API 配置用到的路径形态。
//!
//! 支持 `$`、`.key`、`['key']`、`['a','b']`（多键并集）、`[*]` 与 `[0]`；
//! 不支持过滤器与递归下降。

use serde_json::Value;

/// 返回所有命中的节点（按文档顺序）。
pub fn select<'a>(root: &'a Value, path: &str) -> Vec<&'a Value> {
    let Some(rest) = path.trim().strip_prefix('$') else {
        return Vec::new();
    };
    let mut current = vec![root];
    let mut rest = rest;
    while !rest.is_empty() {
        let (step, next) = parse_step(rest);
        if next.len() == rest.len() {
            return Vec::new();
        }
        let mut next_values = Vec::new();
        for value in current {
            apply_step(value, &step, &mut next_values);
        }
        current = next_values;
        if current.is_empty() {
            return Vec::new();
        }
        rest = next;
    }
    current
}

/// 返回第一个命中节点转换成的字符串（对象 / 数组返回 `None`）。
pub fn select_string(root: &Value, path: &str) -> Option<String> {
    select(root, path).into_iter().find_map(value_to_string)
}

pub fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

#[derive(Debug, Clone)]
enum Step {
    Key(String),
    Keys(Vec<String>),
    Index(usize),
    Wildcard,
}

fn apply_step<'a>(value: &'a Value, step: &Step, out: &mut Vec<&'a Value>) {
    match step {
        Step::Key(key) => {
            if let Some(found) = value.get(key) {
                out.push(found);
            }
        }
        Step::Keys(keys) => {
            for key in keys {
                if let Some(found) = value.get(key) {
                    out.push(found);
                }
            }
        }
        Step::Index(index) => {
            if let Some(found) = value.get(*index) {
                out.push(found);
            }
        }
        Step::Wildcard => match value {
            Value::Array(items) => out.extend(items.iter()),
            Value::Object(map) => out.extend(map.values()),
            _ => {}
        },
    }
}

/// 切出一步（如 `.name`、`['a','b']`、`[*]`、`[2]`）并返回剩余路径。
fn parse_step(input: &str) -> (Step, &str) {
    if let Some(rest) = input.strip_prefix('.') {
        let end = rest
            .find(|character: char| {
                !(character.is_ascii_alphanumeric()
                    || matches!(character, '_' | '-' | '$'))
            })
            .unwrap_or(rest.len());
        let key = &rest[..end];
        if key.is_empty() {
            return (Step::Keys(Vec::new()), rest);
        }
        return (Step::Key(key.to_owned()), &rest[end..]);
    }
    if let Some(after) = input.strip_prefix('[') {
        if let Some(rest) = after.strip_prefix('*') {
            if let Some(rest) = rest.strip_prefix(']') {
                return (Step::Wildcard, rest);
            }
        }
        if let Some((inside, rest)) = split_bracket(after) {
            let inside = inside.trim();
            if let Ok(index) = inside.parse::<usize>() {
                return (Step::Index(index), rest);
            }
            let keys = parse_keys(inside);
            if keys.len() == 1 {
                return (Step::Key(keys[0].clone()), rest);
            }
            return (Step::Keys(keys), rest);
        }
    }
    (Step::Keys(Vec::new()), input)
}

fn split_bracket(input: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if quote.is_some() {
            if character == '\\' {
                escaped = true;
            } else if quote == Some(character) {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            ']' => return Some((&input[..index], &input[index + 1..])),
            _ => {}
        }
    }
    None
}

fn parse_keys(inside: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut chars = inside.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\'' || character == '"' {
            let quote = character;
            let mut key = String::new();
            let mut escaped = false;
            for next in chars.by_ref() {
                if escaped {
                    key.push(next);
                    escaped = false;
                } else if next == '\\' {
                    escaped = true;
                } else if next == quote {
                    break;
                } else {
                    key.push(next);
                }
            }
            keys.push(key);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn selects_nested_fields_and_wildcards() {
        let root = json!({"list": [{"id": 1}, {"id": 2}]});
        let ids: Vec<_> = select(&root, "$.list[*].id")
            .into_iter()
            .filter_map(value_to_string)
            .collect();
        assert_eq!(ids, vec!["1", "2"]);
    }

    #[test]
    fn selects_union_of_keys() {
        let root = json!([{"url": "a"}, {"link": "b"}]);
        let urls: Vec<_> = select(&root, "$[*]['url','link']")
            .into_iter()
            .filter_map(value_to_string)
            .collect();
        assert_eq!(urls, vec!["a", "b"]);
    }

    #[test]
    fn selects_keys_with_hyphen_dollar_and_escaped_quotes() {
        let root = json!({
            "display-name": "Synthetic",
            "price$": 12,
            "it's": true
        });
        assert_eq!(
            select_string(&root, "$.display-name").as_deref(),
            Some("Synthetic")
        );
        assert_eq!(select_string(&root, "$.price$").as_deref(), Some("12"));
        assert_eq!(
            select_string(&root, "$['it\\'s']").as_deref(),
            Some("true")
        );
    }
}
