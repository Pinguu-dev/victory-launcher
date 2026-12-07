pub struct Line<'a> {
    pub content: &'a str,
    pub ending: &'a str,
}

pub fn lines(text: &str) -> Vec<Line<'_>> {
    text.split_inclusive('\n')
        .map(|piece| {
            let body = piece.strip_suffix('\n').unwrap_or(piece);
            let content = body.strip_suffix('\r').unwrap_or(body);
            Line { content, ending: &piece[content.len()..] }
        })
        .collect()
}

pub fn line_ending(text: &str) -> &'static str {
    if text.contains("\r\n") || !text.contains('\n') { "\r\n" } else { "\n" }
}

fn leading(content: &str) -> &str {
    content.trim_start_matches(['\u{feff}', ' ', '\t'])
}

pub fn is_comment(content: &str) -> bool {
    let rest = leading(content);
    rest.starts_with(';') || rest.starts_with('#')
}

pub fn comment_text(content: &str) -> Option<&str> {
    let rest = leading(content);
    let text = rest.strip_prefix(';').or_else(|| rest.strip_prefix('#'))?;
    Some(text.strip_prefix(' ').unwrap_or(text).trim_end())
}

pub fn section(content: &str) -> Option<&str> {
    let rest = leading(content).trim_end();
    let inner = rest.strip_prefix('[')?;
    let end = inner.find(']')?;
    Some(inner[..end].trim())
}

pub fn is_blank(content: &str) -> bool {
    leading(content).trim().is_empty()
}

#[derive(Debug, PartialEq, Eq)]
pub struct KeyLine<'a> {
    pub key: &'a str,
    pub value: &'a str,
    value_start: usize,
    value_end: usize,
}

pub fn key_line(content: &str) -> Option<KeyLine<'_>> {
    if is_comment(content) || section(content).is_some() {
        return None;
    }
    let equals = content.find('=')?;
    let key = leading(&content[..equals]).trim();
    if key.is_empty() {
        return None;
    }
    let after = &content[equals + 1..];
    let value_start = equals + 1 + (after.len() - after.trim_start_matches([' ', '\t']).len());
    let tail = &content[value_start..];
    let comment = tail.find(';').unwrap_or(tail.len());
    let value_end = value_start + tail[..comment].trim_end().len();
    Some(KeyLine { key, value: &content[value_start..value_end], value_start, value_end })
}

pub fn with_value(content: &str, line: &KeyLine, value: &str) -> String {
    let head = &content[..line.value_start];
    let spacer = if line.value_start == line.value_end && !head.ends_with([' ', '\t']) { " " } else { "" };
    format!("{head}{spacer}{value}{}", &content[line.value_end..])
}

pub fn set_value(text: &str, section_name: Option<&str>, key: &str, value: &str) -> Option<String> {
    let mut current = String::new();
    let mut found = false;
    let mut out = String::with_capacity(text.len() + value.len());
    for line in lines(text) {
        if let Some(name) = section(line.content) {
            current = name.to_owned();
        }
        let in_section = section_name.is_none_or(|wanted| wanted.eq_ignore_ascii_case(&current));
        match key_line(line.content) {
            Some(parsed) if in_section && parsed.key.eq_ignore_ascii_case(key) => {
                found = true;
                out.push_str(&with_value(line.content, &parsed, value));
            }
            _ => out.push_str(line.content),
        }
        out.push_str(line.ending);
    }
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_line_finds_value_and_inline_comment() {
        let line = key_line("frame_rate = 60 ; the cap").unwrap();
        assert_eq!((line.key, line.value), ("frame_rate", "60"));
        assert_eq!(with_value("frame_rate = 60 ; the cap", &line, "40"), "frame_rate = 40 ; the cap");
    }

    #[test]
    fn empty_value_gets_a_space() {
        let line = key_line("game_dir =").unwrap();
        assert_eq!(line.value, "");
        assert_eq!(with_value("game_dir =", &line, "E:\\x"), "game_dir = E:\\x");
    }

    #[test]
    fn comments_and_sections_are_not_keys() {
        assert!(key_line("; a = b").is_none());
        assert!(key_line("[picture]").is_none());
        assert!(key_line("\u{feff}; header").is_none());
        assert_eq!(section("[untested]"), Some("untested"));
    }

    #[test]
    fn set_value_keeps_every_other_byte() {
        let text = "\u{feff}; c = d\r\n[a]\r\nx = 1\r\n\r\n[b]\r\nx = 2\r\ny=3";
        let out = set_value(text, Some("b"), "x", "9").unwrap();
        assert_eq!(out, "\u{feff}; c = d\r\n[a]\r\nx = 1\r\n\r\n[b]\r\nx = 9\r\ny=3");
        let out = set_value(text, Some("b"), "Y", "4").unwrap();
        assert!(out.ends_with("y=4"));
        assert!(set_value(text, Some("a"), "y", "1").is_none());
    }
}
