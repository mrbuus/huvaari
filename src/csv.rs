//! A small CSV reader and writer. Reads what spreadsheet programs save: a
//! byte order mark, `,` `;` or tab as separator, quoted fields. Remembers line
//! numbers for error messages.

use crate::lang::Text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub line: usize,
    pub cells: Vec<String>,
}

/// Decode a file, explaining the usual encoding mistakes.
pub fn decode(bytes: &[u8]) -> Result<String, Text> {
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8(body.to_vec()).map_err(|_| {
        Text::new(
            "the file is not in UTF-8. In Excel choose Save As > \"CSV UTF-8 (Comma delimited)\"",
            "файл UTF-8 кодчилолтой биш байна. Excel дээр Save As > \"CSV UTF-8 (Comma delimited)\" гэж хадгална уу",
        )
    })
}

/// Split into rows. Blank lines and lines starting with `#` are skipped.
pub fn parse(text: &str) -> Result<Vec<Row>, (usize, Text)> {
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .unwrap_or("");
    let count = |c: char| first.matches(c).count();
    let sep = [',', ';', '\t'].into_iter().rev().max_by_key(|&c| count(c)).unwrap_or(',');

    let mut rows = Vec::new();
    let mut chars = text.chars().peekable();
    let mut line = 1;
    while chars.peek().is_some() {
        let start = line;
        let mut cells = vec![];
        let mut cell = String::new();
        let mut quoted = false;
        let mut was_quoted = false;
        if chars.peek() == Some(&'#') {
            for c in chars.by_ref() {
                if c == '\n' {
                    break;
                }
            }
            line += 1;
            continue;
        }
        loop {
            match chars.next() {
                None if quoted => {
                    return Err((
                        start,
                        Text::new("a quoted field is never closed", "хашилт хаагдаагүй байна"),
                    ))
                }
                None => break,
                Some('"') if quoted => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        cell.push('"');
                    } else {
                        quoted = false;
                    }
                }
                Some('"') if cell.trim().is_empty() && !was_quoted => {
                    cell.clear();
                    quoted = true;
                    was_quoted = true;
                }
                Some('\n') => {
                    line += 1;
                    if !quoted {
                        break;
                    }
                    cell.push('\n');
                }
                Some('\r') if !quoted => {}
                Some(c) if c == sep && !quoted => {
                    cells.push(std::mem::take(&mut cell).trim().to_string());
                    was_quoted = false;
                }
                Some(c) => cell.push(c),
            }
        }
        cells.push(cell.trim().to_string());
        if cells.iter().any(|c| !c.is_empty()) {
            rows.push(Row { line: start, cells });
        }
    }
    Ok(rows)
}

/// Write rows with a byte order mark, so Excel shows Cyrillic correctly.
pub fn write(rows: &[Vec<String>]) -> String {
    let mut out = String::from("\u{FEFF}");
    for r in rows {
        let cells: Vec<String> = r
            .iter()
            .map(|c| {
                if c.contains([',', ';', '\t', '"', '\n', '\r']) || c.starts_with('#') {
                    format!("\"{}\"", c.replace('"', "\"\""))
                } else {
                    c.clone()
                }
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(t: &str) -> Vec<Vec<String>> {
        parse(t).unwrap().into_iter().map(|r| r.cells).collect()
    }

    #[test]
    fn separators_quotes_and_lines() {
        assert_eq!(cells("a,b\r\n1,\"x, \"\"y\"\"\"\r\n"), [["a", "b"], ["1", "x, \"y\""]]);
        assert_eq!(cells("a;b\n1;\"Mon;Tue\"\n"), [["a", "b"], ["1", "Mon;Tue"]]);
        assert_eq!(cells("a\tb\n1\t2"), [["a", "b"], ["1", "2"]]);
        let r = parse("# note\n\na,b\n\"x\ny\",2\n3,4\n").unwrap();
        assert_eq!(r.iter().map(|r| r.line).collect::<Vec<_>>(), [3, 4, 6]);
        assert_eq!(parse("a\n\"b\n").unwrap_err().0, 2);
    }

    #[test]
    fn round_trip() {
        let rows = vec![vec!["ө,ү".to_string(), "\"q\"".into()], vec!["#x".into(), "a\nb".into()]];
        let text = write(&rows);
        assert_eq!(cells(&decode(text.as_bytes()).unwrap()), rows);
        assert!(decode(&[0xC0, 0xE1]).is_err());
    }
}
