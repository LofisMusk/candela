//! A small, forgiving CSV reader (RFC 4180 plus other delimiters).

/// One record with the 1-based line it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Record {
    pub line: u32,
    pub fields: Vec<String>,
}

/// Delimiters tried for the header line.
pub(super) const DELIMITERS: [char; 3] = [',', ';', '\t'];

/// Splits `text` into records. Quoted fields may contain delimiters, doubled
/// quotes and line breaks. Blank lines are left out. A quote that never closes
/// ends at the end of its line, so that one bad line cannot swallow the rest
/// of the file.
pub(super) fn records(text: &str, delimiter: char) -> Vec<Record> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut line = 1;
    while !rest.is_empty() {
        let (record, used, lines) = record(rest, delimiter, line, true)
            .or_else(|| record(rest, delimiter, line, false))
            .unwrap_or_else(|| {
                (
                    Record {
                        line,
                        fields: Vec::new(),
                    },
                    rest.len(),
                    1,
                )
            });
        rest = &rest[used..];
        line += lines;
        if record.fields.iter().any(|f| !f.trim().is_empty()) {
            out.push(record);
        }
    }
    out
}

/// Longest quoted field, in line breaks, before the quote counts as unclosed.
const MAX_FIELD_LINES: u32 = 20;

/// Reads the record at the start of `text`: the record, the bytes used and the
/// line breaks passed. With `quotes`, `None` means that a quote never closes.
fn record(text: &str, delimiter: char, line: u32, quotes: bool) -> Option<(Record, usize, u32)> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut breaks = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek().is_some_and(|(_, n)| *n == '"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                _ => {
                    if c == '\n' {
                        breaks += 1;
                        if breaks > MAX_FIELD_LINES {
                            return None;
                        }
                    }
                    field.push(c);
                }
            }
            continue;
        }
        match c {
            '"' if quotes && field.trim().is_empty() => {
                field.clear();
                quoted = true;
            }
            '\n' | '\r' => {
                let mut end = i + 1;
                if c == '\r' && chars.peek().is_some_and(|(_, n)| *n == '\n') {
                    end += 1;
                }
                fields.push(field);
                return Some((Record { line, fields }, end, breaks + 1));
            }
            c if c == delimiter => fields.push(std::mem::take(&mut field)),
            c => field.push(c),
        }
    }
    if quoted {
        return None;
    }
    fields.push(field);
    Some((Record { line, fields }, text.len(), breaks + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(u32, Vec<String>)> {
        records(text, ',')
            .into_iter()
            .map(|r| (r.line, r.fields))
            .collect()
    }

    fn row(line: u32, fields: &[&str]) -> (u32, Vec<String>) {
        (line, fields.iter().map(|f| (*f).to_owned()).collect())
    }

    #[test]
    fn quotes_line_breaks_and_blank_lines() {
        assert_eq!(
            read("a,b\r\n\r\n\"1,5\",\"say \"\"hi\"\"\"\n\"two\nlines\",x\n,,\nlast,"),
            vec![
                row(1, &["a", "b"]),
                row(3, &["1,5", "say \"hi\""]),
                row(4, &["two\nlines", "x"]),
                row(7, &["last", ""]),
            ]
        );
        assert!(read("").is_empty());
        assert!(read("\n\n").is_empty());
    }

    #[test]
    fn an_unclosed_quote_costs_one_line() {
        assert_eq!(
            read("a,\"b\nc,d\ne,f"),
            vec![
                row(1, &["a", "\"b"]),
                row(2, &["c", "d"]),
                row(3, &["e", "f"]),
            ]
        );
    }
}
