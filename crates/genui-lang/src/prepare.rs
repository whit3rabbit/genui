//! Spec section 1.2: turn a model reply into program text. Marker lines, fence
//! extraction, comment stripping, trimming, in that order.

const MARKER: &str = "]]>openui:";

/// Prepare raw reply text for lexing.
pub fn prepare(text: &str) -> String {
    let content = content_section(text);
    let program = extract_fences(&content);
    strip_comments(&program).trim().to_string()
}

/// Prompt.md section 7: the text of the last `content` section, or all of it without markers.
fn content_section(text: &str) -> String {
    if !text.contains(MARKER) {
        return text.to_string();
    }
    // A content marker in the middle of a line is first moved onto its own line.
    let needle = format!("{MARKER}content");
    let mut normalized = String::with_capacity(text.len() + 8);
    for line in text.split('\n') {
        if let Some(pos) = line.find(&needle) {
            if pos > 0 {
                normalized.push_str(&line[..pos]);
                normalized.push('\n');
                normalized.push_str(&line[pos..]);
                normalized.push('\n');
                continue;
            }
        }
        normalized.push_str(line);
        normalized.push('\n');
    }
    let mut sections: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    let mut saw_marker = false;
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix(MARKER) {
            saw_marker = true;
            if let Some(c) = current.take() {
                sections.push(c);
            }
            if rest.starts_with("content") {
                current = Some(String::new());
            }
            continue;
        }
        if let Some(c) = current.as_mut() {
            c.push_str(line);
            c.push('\n');
        }
    }
    if let Some(c) = current.take() {
        sections.push(c);
    }
    if !saw_marker {
        return text.to_string();
    }
    sections.pop().unwrap_or_default()
}

/// The tag of a block that never holds a program.
pub(crate) const JS_TAG: &str = "openui-js";

struct Block {
    tag: String,
    lines: Vec<String>,
}

/// Fence extraction (section 1.2, step 1).
fn extract_fences(text: &str) -> String {
    let mut blocks: Vec<Block> = Vec::new();
    let mut outside: Vec<String> = Vec::new();
    let mut open: Option<Block> = None;
    // Only double-quoted strings shield a fence line.
    let mut in_string = false;

    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if in_string {
            in_string = scan_double_quotes(line, true);
            match open.as_mut() {
                Some(b) => b.lines.push(line.to_string()),
                None => outside.push(line.to_string()),
            }
            continue;
        }
        if let Some(rest) = fence_rest(line) {
            match open.take() {
                Some(b) => blocks.push(b),
                None => {
                    let tag = fence_tag(rest).to_string();
                    let code = rest[tag.len()..].trim_start();
                    let mut b = Block {
                        tag,
                        lines: Vec::new(),
                    };
                    if !code.is_empty() {
                        in_string = scan_double_quotes(code, false);
                        b.lines.push(code.to_string());
                    }
                    open = Some(b);
                }
            }
            continue;
        }
        match open.as_mut() {
            Some(b) => {
                in_string = scan_double_quotes(line, false);
                b.lines.push(line.to_string());
            }
            None => {
                if starts_statement(line) {
                    in_string = scan_double_quotes(line, false);
                }
                outside.push(line.to_string());
            }
        }
    }
    if let Some(b) = open.take() {
        blocks.push(b);
    }

    let program_blocks: Vec<&Block> = blocks.iter().filter(|b| b.tag != JS_TAG).collect();
    if program_blocks.is_empty() && blocks.is_empty() {
        return outside.join("\n");
    }
    let block_is_program = program_blocks.iter().any(|b| {
        b.lines
            .iter()
            .map(|l| l.trim())
            .find(|l| !l.is_empty() && !l.starts_with("//") && !l.starts_with('#'))
            .is_some_and(starts_statement)
    });
    if block_is_program {
        return program_blocks
            .iter()
            .map(|b| b.lines.join("\n"))
            .collect::<Vec<_>>()
            .join("\n");
    }
    if outside.iter().any(|l| starts_statement(l)) {
        return outside.join("\n");
    }
    program_blocks
        .iter()
        .map(|b| b.lines.join("\n"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text after the backticks when `line` is a fence line. Three backticks that close
/// again on the same line are inline code, not a fence.
pub(crate) fn fence_rest(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if !t.starts_with("```") {
        return None;
    }
    let rest = t.trim_start_matches('`');
    if rest.contains("```") {
        return None;
    }
    Some(rest)
}

/// The block's name at the start of what `fence_rest` returns. The rest of that line is code.
pub(crate) fn fence_tag(rest: &str) -> &str {
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Whether a double-quoted string is still open at the end of `line`.
fn scan_double_quotes(line: &str, mut open: bool) -> bool {
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if open => {
                chars.next();
            }
            '"' => open = !open,
            _ => {}
        }
    }
    open
}

/// `^\s*\$?[A-Za-z_]\w*\s*=(?!=)`
pub fn starts_statement(line: &str) -> bool {
    let t = line.trim_start();
    let t = t.strip_prefix('$').unwrap_or(t);
    let mut chars = t.char_indices().peekable();
    match chars.next() {
        Some((_, c)) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    let mut end = t.len();
    for (i, c) in chars {
        if !(c.is_ascii_alphanumeric() || c == '_') {
            end = i;
            break;
        }
    }
    let rest = t[end..].trim_start_matches([' ', '\t']);
    rest.starts_with('=') && !rest.starts_with("==")
}

/// Section 1.2 step 2: `//` and `#` start a comment outside strings.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                out.push(c);
            }
            '#' => skip_line(&mut chars),
            '/' if chars.peek() == Some(&'/') => skip_line(&mut chars),
            _ => out.push(c),
        }
    }
    out
}

fn skip_line(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(&n) = chars.peek() {
        if n == '\n' {
            break;
        }
        chars.next();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_with_late_fence() {
        let t = "Here you go:\n```openui\nroot = Stack([Text(\"a\")])\n```\nEnjoy.";
        assert_eq!(prepare(t), "root = Stack([Text(\"a\")])");
    }

    #[test]
    fn code_on_the_opening_line() {
        assert_eq!(prepare("```openui root = A()\n```"), "root = A()");
    }

    #[test]
    fn openui_js_block_is_skipped() {
        let t = "```openui\nroot = A()\n```\n```openui-js\nconst x = 1\n```";
        assert_eq!(prepare(t), "root = A()");
    }

    #[test]
    fn markers_take_the_last_content() {
        let t = "]]>openui:content\nroot = A()\n]]>openui:context\n{}\n]]>openui:end\n";
        assert_eq!(prepare(t), "root = A()");
    }

    #[test]
    fn comments_inside_strings_survive() {
        assert_eq!(
            prepare("a = \"x // y\" // z\n# n\nb = 'c # d'"),
            "a = \"x // y\" \n\nb = 'c # d'"
        );
    }
}
