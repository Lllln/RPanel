use serde_json::Value;

use crate::pipeline::SourceFormat;

/// Result of attempting to parse JSON / JSON5 / Python literals, including whether
/// hard-wrapped newlines had to be stripped to recover valid syntax.
#[derive(Debug, Clone, PartialEq)]
pub struct LooseParseResult {
    pub source_format: SourceFormat,
    pub value: Value,
    pub repaired_newlines: bool,
}

/// Parse standard JSON or loose JSON5 (single quotes, trailing commas, unquoted keys, comments).
/// Also unwraps a JSON-encoded string whose inner text is itself a JSON object or array, and
/// falls back to stripping hard-wrapped newlines when strict/loose parsing fails.
pub fn try_parse(input: &str) -> Option<(SourceFormat, Value)> {
    try_parse_detailed(input).map(|res| (res.source_format, res.value))
}

/// Detailed variant of [`try_parse`] that also reports whether broken newlines were repaired.
pub fn try_parse_detailed(input: &str) -> Option<LooseParseResult> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(result) = try_parse_direct(trimmed, true) {
        return Some(result);
    }

    if !contains_newline(trimmed) || !looks_repairable_json(trimmed) {
        return None;
    }

    // Tier 1: strip raw CR/LF only inside quoted string literals (and after split backslashes),
    // preserving outer formatting and comments.
    let strings_repaired = strip_newlines(trimmed, false);
    if strings_repaired != trimmed
        && let Some(mut result) = try_parse_direct(&strings_repaired, true)
    {
        result.repaired_newlines = true;
        return Some(result);
    }

    // Tier 2: also strip hard-wrapped CR/LF outside strings to recover tokens split across lines
    // (e.g. `tr\nue`, `123\n456`, or split unquoted JSON5 keys).
    let all_repaired = strip_newlines(trimmed, true);
    if all_repaired != trimmed
        && all_repaired != strings_repaired
        && let Some(mut result) = try_parse_direct(&all_repaired, true)
    {
        result.repaired_newlines = true;
        return Some(result);
    }

    None
}

fn try_parse_direct(trimmed: &str, allow_inner_repair: bool) -> Option<LooseParseResult> {
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        match value {
            Value::Object(_) | Value::Array(_) => {
                return Some(LooseParseResult {
                    source_format: SourceFormat::Json,
                    value,
                    repaired_newlines: false,
                });
            }
            Value::String(inner) => {
                if let Some(result) = try_parse_unwrapped_string(&inner, allow_inner_repair) {
                    return Some(result);
                }
            }
            _ => {}
        }
    }

    // Only attempt JSON5 on structured containers (objects/arrays) or commented JSON blocks
    // to prevent bare words or numbers from falsely matching JSON5.
    if looks_structured(trimmed) {
        if let Ok(value) = json5::from_str::<Value>(trimmed)
            && matches!(value, Value::Object(_) | Value::Array(_))
        {
            return Some(LooseParseResult {
                source_format: SourceFormat::Json5,
                value,
                repaired_newlines: false,
            });
        }

        // Also support Python dict/list literals using True/False/None outside string literals.
        let normalized = normalize_python_literals(trimmed);
        if normalized != trimmed
            && let Ok(value) = json5::from_str::<Value>(&normalized)
            && matches!(value, Value::Object(_) | Value::Array(_))
        {
            return Some(LooseParseResult {
                source_format: SourceFormat::Json5,
                value,
                repaired_newlines: false,
            });
        }
    }

    None
}

fn try_parse_unwrapped_string(inner: &str, allow_repair: bool) -> Option<LooseParseResult> {
    let inner_trimmed = inner.trim();
    if inner_trimmed.is_empty() {
        return None;
    }

    if let Ok(inner_val) = serde_json::from_str::<Value>(inner_trimmed)
        && matches!(inner_val, Value::Object(_) | Value::Array(_))
    {
        return Some(LooseParseResult {
            source_format: SourceFormat::Json,
            value: inner_val,
            repaired_newlines: false,
        });
    }
    if looks_structured(inner_trimmed)
        && let Ok(inner_val) = json5::from_str::<Value>(inner_trimmed)
        && matches!(inner_val, Value::Object(_) | Value::Array(_))
    {
        return Some(LooseParseResult {
            source_format: SourceFormat::Json5,
            value: inner_val,
            repaired_newlines: false,
        });
    }

    if allow_repair && contains_newline(inner_trimmed) && looks_structured(inner_trimmed) {
        let strings_repaired = strip_newlines(inner_trimmed, false);
        if strings_repaired != inner_trimmed
            && let Some(mut result) = try_parse_direct(&strings_repaired, false)
        {
            result.repaired_newlines = true;
            return Some(result);
        }

        let all_repaired = strip_newlines(inner_trimmed, true);
        if all_repaired != inner_trimmed
            && all_repaired != strings_repaired
            && let Some(mut result) = try_parse_direct(&all_repaired, false)
        {
            result.repaired_newlines = true;
            return Some(result);
        }
    }

    None
}

fn looks_structured(trimmed: &str) -> bool {
    trimmed.starts_with('{')
        || trimmed.starts_with('[')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
}

fn looks_repairable_json(trimmed: &str) -> bool {
    looks_structured(trimmed) || trimmed.starts_with('"')
}

fn contains_newline(s: &str) -> bool {
    s.contains('\n') || s.contains('\r')
}

/// Remove raw `\r` / `\n` characters to repair hard-wrapped JSON text.
///
/// - When `outside_strings` is `false`, only line breaks inside quoted string literals
///   (including line breaks that split a backslash escape sequence) are removed.
/// - When `outside_strings` is `true`, line breaks outside strings are also removed, while
///   preserving the terminating newline of `//` line comments so subsequent content is not
///   swallowed by the comment.
fn strip_newlines(input: &str, outside_strings: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_quote: Option<char> = None;

    while i < chars.len() {
        let ch = chars[i];

        if let Some(q) = in_quote {
            if ch == '\\' {
                out.push(ch);
                i += 1;
                // Skip hard-wrapped line breaks immediately after a backslash so split
                // escape sequences (e.g. `\` + `\r\n` + `"`) rejoin into `\"`.
                while i < chars.len() && matches!(chars[i], '\r' | '\n') {
                    i += 1;
                }
                if i < chars.len() {
                    out.push(chars[i]);
                    i += 1;
                }
                continue;
            }
            if matches!(ch, '\r' | '\n') {
                i += 1;
                continue;
            }
            out.push(ch);
            if ch == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }

        // Handle JSON5 line comments outside quotes so quotes inside comments do not
        // corrupt string tracking and removing line breaks never comments out JSON tokens.
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && !matches!(chars[i], '\r' | '\n') {
                out.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                if chars[i] == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                    if outside_strings {
                        out.push('\n');
                    } else {
                        out.push('\r');
                        out.push('\n');
                    }
                    i += 2;
                } else {
                    out.push(if outside_strings { '\n' } else { chars[i] });
                    i += 1;
                }
            }
            continue;
        }

        // Handle JSON5 block comments outside quotes so quotes inside comments do not
        // corrupt string tracking.
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            out.push('/');
            out.push('*');
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    out.push('*');
                    out.push('/');
                    i += 2;
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }

        if outside_strings && matches!(ch, '\r' | '\n') {
            i += 1;
            continue;
        }

        if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
        }
        out.push(ch);
        i += 1;
    }

    out
}

fn normalize_python_literals(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_quote: Option<char> = None;

    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_quote {
            out.push(ch);
            if ch == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if ch == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }

        if ch == '\'' || ch == '"' {
            in_quote = Some(ch);
            out.push(ch);
            i += 1;
            continue;
        }

        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            match ident.as_str() {
                "True" => out.push_str("true"),
                "False" => out.push_str("false"),
                "None" => out.push_str("null"),
                _ => out.push_str(&ident),
            }
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}
