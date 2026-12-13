//! View source's layout of an app's code: its HTML one element per line and indented, its CSS
//! one declaration per line, its scripts one statement per line. The viewer shows this text and
//! Explain numbers this same text for the model, so the explanation's "Lines 12–40" match.
//!
//! Only the layout changes. Scripts get line breaks and indentation and nothing else, so they
//! run as before; HTML text has its runs of spaces collapsed, as a browser shows them; CSS gets
//! `prop: value;`. `pre`, `textarea` and scripts of a kind not known are kept as written.

/// One level of indentation.
const INDENT: &str = "  ";
/// An element whose tags and text fit in this many bytes stays on one line.
const WIDTH: usize = 120;
/// Nesting deeper than this is laid out flat, so a malformed page cannot exhaust the stack.
const MAX_DEPTH: usize = 200;

/// An app's HTML, laid out (see the module's notes). Ends with a newline.
pub fn html(src: &str) -> String {
    if src.trim().is_empty() {
        return src.to_string();
    }
    let nodes = parse_html(src);
    let mut out = Vec::new();
    render_children(&nodes, 0, &mut out);
    let mut text = out.join("\n");
    text.push('\n');
    text
}

// ---------------------------------------------------------------------------------------------
// HTML

enum Node<'a> {
    Text(&'a str),
    /// A comment, a doctype or a closing tag with nothing open to close: a line of its own.
    Other(&'a str),
    Elem(Elem<'a>),
}

struct Elem<'a> {
    name: String,
    open: &'a str,
    children: Vec<Node<'a>>,
    /// What a script, style, `pre` or `textarea` holds, as written.
    raw: Option<&'a str>,
    close: Option<&'a str>,
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "param" | "source"
            | "track" | "wbr"
    )
}

fn is_raw(name: &str) -> bool {
    matches!(name, "script" | "style" | "pre" | "textarea")
}

/// Elements that sit in a line of text.
fn is_inline(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr" | "b" | "bdi" | "bdo" | "br" | "button" | "cite" | "code" | "data" | "dfn" | "em" | "font"
            | "i" | "img" | "input" | "kbd" | "label" | "mark" | "q" | "s" | "samp" | "small" | "span" | "strike"
            | "strong" | "sub" | "sup" | "time" | "tt" | "u" | "var" | "wbr"
    )
}

/// Opening one of these closes one of its kind left open just before it (`<li>a<li>b`).
fn closes_its_kind(name: &str, open: &str) -> bool {
    match name {
        "li" | "option" | "tr" | "dt" | "dd" | "p" => open == name,
        "td" | "th" => matches!(open, "td" | "th"),
        _ => false,
    }
}

fn tag_name(s: &str) -> String {
    s.bytes()
        .take_while(|c| !c.is_ascii_whitespace() && *c != b'/' && *c != b'>')
        .map(|c| c.to_ascii_lowercase() as char)
        .collect()
}

fn find(src: &str, needle: &str, from: usize) -> Option<usize> {
    src.get(from..)?.find(needle).map(|p| p + from)
}

fn find_byte(b: &[u8], c: u8, from: usize) -> Option<usize> {
    b.get(from..)?.iter().position(|&x| x == c).map(|p| p + from)
}

/// Where an opening tag that starts at `i` ends (just past its `>`). Quotes count only where
/// an attribute's value starts.
fn tag_end(b: &[u8], i: usize) -> usize {
    let n = b.len();
    let mut j = i + 1;
    let mut after_eq = false;
    while j < n {
        match b[j] {
            b'>' => return j + 1,
            q @ (b'"' | b'\'') if after_eq => {
                j = find_byte(b, q, j + 1).map_or(n, |p| p + 1);
                after_eq = false;
                continue;
            }
            b'=' => after_eq = true,
            c if c.is_ascii_whitespace() => {}
            _ => after_eq = false,
        }
        j += 1;
    }
    n
}

/// Where `</name` starts, from `from` on, in any case.
fn find_close(b: &[u8], name: &str, from: usize) -> Option<usize> {
    let name = name.as_bytes();
    let mut j = from;
    while let Some(p) = find_byte(b, b'<', j) {
        let after = p + 2 + name.len();
        if b.get(p + 1) == Some(&b'/')
            && b.get(p + 2..after).is_some_and(|s| s.eq_ignore_ascii_case(name))
            && !b.get(after).is_some_and(|c| c.is_ascii_alphanumeric())
        {
            return Some(p);
        }
        j = p + 1;
    }
    None
}

fn add<'a>(stack: &mut [Elem<'a>], root: &mut Vec<Node<'a>>, node: Node<'a>) {
    match stack.last_mut() {
        Some(e) => e.children.push(node),
        None => root.push(node),
    }
}

fn pop<'a>(stack: &mut Vec<Elem<'a>>, root: &mut Vec<Node<'a>>) {
    if let Some(e) = stack.pop() {
        add(stack, root, Node::Elem(e));
    }
}

fn parse_html(src: &str) -> Vec<Node<'_>> {
    let b = src.as_bytes();
    let n = b.len();
    let mut root = Vec::new();
    let mut stack: Vec<Elem> = Vec::new();
    let (mut i, mut text) = (0, 0);
    while i < n {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(0);
        let end = if src[i..].starts_with("<!--") {
            find(src, "-->", i + 4).map_or(n, |p| p + 3)
        } else if next == b'!' || next == b'?' {
            find_byte(b, b'>', i).map_or(n, |p| p + 1)
        } else if next.is_ascii_alphabetic() || (next == b'/' && b.get(i + 2).is_some_and(|c| c.is_ascii_alphabetic())) {
            tag_end(b, i)
        } else {
            i += 1;
            continue;
        };
        if text < i {
            add(&mut stack, &mut root, Node::Text(&src[text..i]));
        }
        let tag = &src[i..end];
        let (mut i_next, mut text_next) = (end, end);
        if next == b'!' || next == b'?' {
            add(&mut stack, &mut root, Node::Other(tag));
        } else if next == b'/' {
            let name = tag_name(&tag[2..]);
            match stack.iter().rposition(|e| e.name == name) {
                Some(at) => {
                    while stack.len() > at + 1 {
                        pop(&mut stack, &mut root);
                    }
                    if let Some(e) = stack.last_mut() {
                        e.close = Some(tag);
                    }
                    pop(&mut stack, &mut root);
                }
                None => add(&mut stack, &mut root, Node::Other(tag)),
            }
        } else {
            let name = tag_name(&tag[1..]);
            if stack.last().is_some_and(|e| e.close.is_none() && closes_its_kind(&name, &e.name)) {
                pop(&mut stack, &mut root);
            }
            let mut elem = Elem { name, open: tag, children: Vec::new(), raw: None, close: None };
            if is_raw(&elem.name) && !tag.ends_with("/>") {
                let (content_end, close_end) = match find_close(b, &elem.name, end) {
                    Some(p) => (p, find_byte(b, b'>', p).map_or(n, |q| q + 1)),
                    None => (n, n),
                };
                elem.raw = Some(&src[end..content_end]);
                if content_end < n {
                    elem.close = Some(&src[content_end..close_end]);
                }
                (i_next, text_next) = (close_end, close_end);
                add(&mut stack, &mut root, Node::Elem(elem));
            } else if is_void(&elem.name) || tag.ends_with("/>") || stack.len() >= MAX_DEPTH {
                add(&mut stack, &mut root, Node::Elem(elem));
            } else {
                stack.push(elem);
            }
        }
        i = i_next;
        text = text_next;
    }
    if text < n {
        add(&mut stack, &mut root, Node::Text(&src[text..]));
    }
    while !stack.is_empty() {
        pop(&mut stack, &mut root);
    }
    root
}

fn inline(node: &Node) -> bool {
    match node {
        Node::Text(_) => true,
        Node::Other(_) => false,
        Node::Elem(e) => is_inline(&e.name) && e.raw.is_none() && e.children.iter().all(inline),
    }
}

/// Text with each run of spaces as one space, as a browser shows it.
fn collapse_into(t: &str, s: &mut String) {
    let mut space = false;
    for ch in t.chars() {
        if ch.is_ascii_whitespace() {
            space = true;
            continue;
        }
        if space && !s.is_empty() && !s.ends_with(' ') {
            s.push(' ');
        }
        space = false;
        s.push(ch);
    }
    if space && !s.ends_with(' ') {
        s.push(' ');
    }
}

/// A node written on one line.
fn flat(node: &Node, s: &mut String) {
    match node {
        Node::Text(t) => collapse_into(t, s),
        Node::Other(o) => s.push_str(o),
        Node::Elem(e) => {
            s.push_str(e.open);
            for c in &e.children {
                flat(c, s);
            }
            if let Some(c) = e.close {
                s.push_str(c);
            }
        }
    }
}

fn render_children(nodes: &[Node], depth: usize, out: &mut Vec<String>) {
    let pad = INDENT.repeat(depth);
    let mut line = String::new();
    let flush = |line: &mut String, out: &mut Vec<String>| {
        let t = line.trim();
        if !t.is_empty() {
            out.push(format!("{pad}{t}"));
        }
        line.clear();
    };
    for node in nodes {
        if inline(node) {
            flat(node, &mut line);
        } else {
            flush(&mut line, out);
            render(node, depth, out);
        }
    }
    flush(&mut line, out);
}

fn render(node: &Node, depth: usize, out: &mut Vec<String>) {
    let pad = INDENT.repeat(depth);
    let e = match node {
        Node::Elem(e) => e,
        Node::Other(o) => return out.push(format!("{pad}{}", o.trim())),
        Node::Text(t) => {
            let mut s = String::new();
            collapse_into(t, &mut s);
            if !s.trim().is_empty() {
                out.push(format!("{pad}{}", s.trim()));
            }
            return;
        }
    };
    let close = e.close.unwrap_or("");
    if let Some(raw) = e.raw {
        return render_raw(e, raw, &pad, out);
    }
    if e.children.iter().all(inline) {
        let mut inner = String::new();
        for c in &e.children {
            flat(c, &mut inner);
        }
        let inner = inner.trim();
        if inner.is_empty() || e.open.len() + inner.len() + close.len() <= WIDTH {
            out.push(format!("{pad}{}{inner}{close}", e.open));
        } else {
            out.push(format!("{pad}{}", e.open));
            out.push(format!("{pad}{INDENT}{inner}"));
            if !close.is_empty() {
                out.push(format!("{pad}{close}"));
            }
        }
        return;
    }
    out.push(format!("{pad}{}", e.open));
    render_children(&e.children, depth + 1, out);
    if !close.is_empty() {
        out.push(format!("{pad}{close}"));
    }
}

fn render_raw(e: &Elem, raw: &str, pad: &str, out: &mut Vec<String>) {
    let close = e.close.unwrap_or("");
    if !matches!(e.name.as_str(), "script" | "style") {
        // pre and textarea: what they hold shows as written.
        return out.push(format!("{pad}{}{raw}{close}", e.open));
    }
    if raw.trim().is_empty() {
        return out.push(format!("{pad}{}{close}", e.open));
    }
    out.push(format!("{pad}{}", e.open));
    let base = format!("{pad}{INDENT}");
    out.extend(if e.name == "style" {
        css(raw, &base)
    } else if script_is_code(e.open) {
        js(raw, &base)
    } else {
        as_written(raw, &base)
    });
    if !close.is_empty() {
        out.push(format!("{pad}{close}"));
    }
}

/// Whether a script's `type` is one laid out as code (JavaScript, JSON, shaders); one with no
/// type is JavaScript.
fn script_is_code(open: &str) -> bool {
    let lower = open.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = find(&lower, "type", from) {
        from = p + 4;
        let before = lower[..p].bytes().last();
        let rest = lower[p + 4..].trim_start();
        if !before.is_some_and(|c| c.is_ascii_whitespace()) || !rest.starts_with('=') {
            continue;
        }
        let value = rest[1..].trim_start().trim_start_matches(['"', '\'']);
        let value: String = value.chars().take_while(|c| !matches!(c, '"' | '\'' | ' ' | '>')).collect();
        return value.is_empty()
            || ["javascript", "module", "ecmascript", "json", "importmap", "babel", "jsx", "shader", "glsl"]
                .iter()
                .any(|k| value.contains(k));
    }
    true
}

/// Text kept as written, its common indentation replaced by `base`.
fn as_written(raw: &str, base: &str) -> Vec<String> {
    let lines: Vec<&str> = raw.lines().collect();
    let first = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let last = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(first, |p| p + 1);
    let lines = &lines[first..last];
    let lead = |l: &str| l.len() - l.trim_start().len();
    let cut = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| lead(l)).min().unwrap_or(0);
    lines
        .iter()
        .map(|l| if l.trim().is_empty() { String::new() } else { format!("{base}{}", l[cut..].trim_end()) })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// CSS

enum Css {
    Rule(String, Vec<Css>),
    Decl(String),
    Comment(String),
}

/// Runs of spaces outside quotes as one space, trimmed.
fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut quote = None;
    let mut space = false;
    for ch in s.trim().chars() {
        match quote {
            Some(q) => {
                out.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None if ch.is_whitespace() => space = true,
            None => {
                if space {
                    out.push(' ');
                    space = false;
                }
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                }
                out.push(ch);
            }
        }
    }
    out
}

/// A quoted string starting at `i`: where it ends (past its closing quote, or at the line's end).
fn skip_quoted(b: &[u8], i: usize) -> usize {
    let (q, n) = (b[i], b.len());
    let mut j = i + 1;
    while j < n {
        match b[j] {
            b'\\' => j += 2,
            b'\n' => return j,
            c if c == q => return j + 1,
            _ => j += 1,
        }
    }
    n
}

/// The bytes of the character starting with `c`.
fn char_len(c: u8) -> usize {
    match c {
        0..=0x7f => 1,
        0xf0.. => 4,
        0xe0.. => 3,
        _ => 2,
    }
}

/// A style sheet laid out, each line starting with `base`.
pub fn css(src: &str, base: &str) -> Vec<String> {
    let b = src.as_bytes();
    let n = b.len();
    let mut stack: Vec<(String, Vec<Css>)> = vec![(String::new(), Vec::new())];
    let mut buf = String::new();
    let mut paren = 0usize;
    let end_decl = |buf: &mut String, stack: &mut Vec<(String, Vec<Css>)>| {
        let d = collapse(buf);
        if !d.is_empty() {
            if let Some(top) = stack.last_mut() {
                top.1.push(Css::Decl(d));
            }
        }
        buf.clear();
    };
    let mut i = 0;
    while i < n {
        match b[i] {
            b'"' | b'\'' => {
                let end = skip_quoted(b, i).min(n);
                buf.push_str(&src[i..end]);
                i = end;
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = find(src, "*/", i + 2).map_or(n, |p| p + 2);
                if buf.trim().is_empty() {
                    buf.clear();
                    if let Some(top) = stack.last_mut() {
                        top.1.push(Css::Comment(src[i..end].to_string()));
                    }
                } else {
                    buf.push_str(&src[i..end]);
                }
                i = end;
                continue;
            }
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'{' if paren == 0 && stack.len() < MAX_DEPTH => {
                stack.push((collapse(&buf), Vec::new()));
                buf.clear();
                i += 1;
                continue;
            }
            b';' if paren == 0 => {
                end_decl(&mut buf, &mut stack);
                i += 1;
                continue;
            }
            b'}' => {
                paren = 0;
                end_decl(&mut buf, &mut stack);
                if stack.len() > 1 {
                    close_rule(&mut stack);
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        let end = (i + char_len(b[i])).min(n);
        buf.push_str(&src[i..end]);
        i = end;
    }
    end_decl(&mut buf, &mut stack);
    while stack.len() > 1 {
        close_rule(&mut stack);
    }
    let mut out = Vec::new();
    render_css(&stack.pop().unwrap_or_default().1, base, 0, &mut out);
    out
}

fn close_rule(stack: &mut Vec<(String, Vec<Css>)>) {
    if let Some((prelude, items)) = stack.pop() {
        if let Some(top) = stack.last_mut() {
            top.1.push(Css::Rule(prelude, items));
        }
    }
}

/// `prop:value` as `prop: value`.
fn tidy_decl(d: &str) -> String {
    if let Some(p) = d.find(':') {
        let key = d[..p].trim();
        if !key.is_empty() && key.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'*')) {
            return format!("{key}: {}", d[p + 1..].trim());
        }
    }
    d.to_string()
}

fn render_css(items: &[Css], base: &str, depth: usize, out: &mut Vec<String>) {
    let pad = format!("{base}{}", INDENT.repeat(depth));
    for item in items {
        match item {
            Css::Comment(c) => out.push(format!("{pad}{}", c.trim())),
            Css::Decl(d) => out.push(format!("{pad}{};", tidy_decl(d))),
            Css::Rule(p, kids) if kids.is_empty() => out.push(format!("{pad}{p} {{}}")),
            Css::Rule(p, kids) => {
                out.push(format!("{pad}{p} {{"));
                render_css(kids, base, depth + 1, out);
                out.push(format!("{pad}}}"));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// JavaScript

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum K {
    Space,
    Newline,
    Word,
    /// A string or a template literal, whole.
    Str,
    Comment,
    LineComment,
    Regex,
    Punct,
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'\\' | b'#') || c >= 0x80
}

/// A template literal starting at `i`: where it ends.
fn skip_template(b: &[u8], i: usize, depth: usize) -> usize {
    let n = b.len();
    if depth > MAX_DEPTH {
        return n;
    }
    let mut j = i + 1;
    while j < n {
        match b[j] {
            b'\\' => j += 2,
            b'`' => return j + 1,
            b'$' if b.get(j + 1) == Some(&b'{') => j = skip_braced(b, j + 2, depth + 1),
            _ => j += 1,
        }
    }
    n
}

/// The code of a template's `${…}` from `j`: where it ends, past its `}`.
fn skip_braced(b: &[u8], mut j: usize, depth: usize) -> usize {
    let n = b.len();
    let mut level = 1;
    while j < n {
        match b[j] {
            b'\'' | b'"' => j = skip_quoted(b, j),
            b'`' => j = skip_template(b, j, depth),
            b'/' if b.get(j + 1) == Some(&b'*') => {
                j = b[j + 2..].windows(2).position(|w| w == b"*/").map_or(n, |p| j + 2 + p + 2)
            }
            b'/' if b.get(j + 1) == Some(&b'/') => j = find_byte(b, b'\n', j).unwrap_or(n),
            b'{' => {
                level += 1;
                j += 1;
            }
            b'}' => {
                level -= 1;
                j += 1;
                if level == 0 {
                    return j;
                }
            }
            _ => j += 1,
        }
    }
    n
}

/// A regular expression starting at `i`: where it ends, past its flags; none when the line ends
/// first (it was a division).
fn scan_regex(b: &[u8], i: usize) -> Option<usize> {
    let n = b.len();
    let (mut j, mut class) = (i + 1, false);
    while j < n {
        match b[j] {
            b'\\' => j += 2,
            b'\n' | b'\r' => return None,
            b'[' => {
                class = true;
                j += 1;
            }
            b']' => {
                class = false;
                j += 1;
            }
            b'/' if !class => {
                j += 1;
                while j < n && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                return Some(j);
            }
            _ => j += 1,
        }
    }
    None
}

/// Whether a `/` after `prev` starts a regular expression rather than a division.
fn regex_allowed(src: &str, prev: Option<(K, usize, usize)>) -> bool {
    match prev {
        None => true,
        Some((K::Punct, s, _)) => !matches!(src.as_bytes()[s], b')' | b']'),
        Some((K::Word, s, e)) => matches!(
            &src[s..e],
            "return" | "typeof" | "instanceof" | "in" | "of" | "new" | "delete" | "void" | "throw" | "case" | "do"
                | "else" | "yield" | "await"
        ),
        _ => false,
    }
}

/// The last of the top few that `f` picks: a closing bracket is matched among the brackets opened
/// last, so one that closes nothing costs little.
fn last_within<T>(stack: &[T], f: impl Fn(&T) -> bool) -> Option<usize> {
    let from = stack.len().saturating_sub(64);
    stack[from..].iter().rposition(f).map(|p| p + from)
}

fn js_tokens(src: &str) -> Vec<(K, usize, usize)> {
    let b = src.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut prev = None;
    let mut i = 0;
    while i < n {
        let start = i;
        let c = b[i];
        let next = b.get(i + 1).copied();
        let k = match c {
            b'\n' => {
                i += 1;
                K::Newline
            }
            b'\r' if next == Some(b'\n') => {
                i += 2;
                K::Newline
            }
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => {
                i += 1;
                while i < n && (matches!(b[i], b' ' | b'\t' | 0x0b | 0x0c) || (b[i] == b'\r' && b.get(i + 1) != Some(&b'\n'))) {
                    i += 1;
                }
                K::Space
            }
            b'/' if next == Some(b'/') => {
                i = find_byte(b, b'\n', i).unwrap_or(n);
                if i > start && b[i - 1] == b'\r' {
                    i -= 1;
                }
                K::LineComment
            }
            b'/' if next == Some(b'*') => {
                i = find(src, "*/", i + 2).map_or(n, |p| p + 2);
                K::Comment
            }
            b'/' if regex_allowed(src, prev) => match scan_regex(b, i) {
                Some(end) => {
                    i = end;
                    K::Regex
                }
                None => {
                    i += 1;
                    K::Punct
                }
            },
            b'\'' | b'"' => {
                i = skip_quoted(b, i);
                K::Str
            }
            b'`' => {
                i = skip_template(b, i, 0);
                K::Str
            }
            // A number, whole: `1.5`, `.4`, `1e-5` (spacing its `-` would break it).
            c if c.is_ascii_digit() || (c == b'.' && next.is_some_and(|d| d.is_ascii_digit())) => {
                i += 1;
                while i < n {
                    let exponent = matches!(b[i - 1], b'e' | b'E') && matches!(b[i], b'+' | b'-') && !src[start..i].starts_with("0x");
                    if is_word(b[i]) || b[i] == b'.' || exponent {
                        i += 1;
                    } else {
                        break;
                    }
                }
                K::Word
            }
            c if is_word(c) => {
                while i < n && is_word(b[i]) {
                    i += 1;
                }
                K::Word
            }
            _ => {
                i += operator_len(&b[i..]);
                K::Punct
            }
        };
        // Escapes near the end can step past it.
        i = i.min(n);
        while !src.is_char_boundary(i) {
            i += 1;
        }
        out.push((k, start, i));
        if !matches!(k, K::Space | K::Newline | K::Comment | K::LineComment) {
            prev = Some((k, start, i));
        }
    }
    out
}

/// Operators of more than one character, longest first, read as one token.
const OPERATORS: [&str; 33] = [
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=",
    "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "**", "<<", ">>",
];

/// How long the punctuation at the start of `b` is.
fn operator_len(b: &[u8]) -> usize {
    OPERATORS
        .iter()
        // `a?.5:1` is a condition, not `?.`.
        .find(|op| b.starts_with(op.as_bytes()) && !(**op == "?." && b.get(2).is_some_and(u8::is_ascii_digit)))
        .map_or(1, |op| op.len())
}

/// Binary operators, spaced on both sides.
const BINARY: [&str; 40] = [
    "=", "==", "===", "!=", "!==", "<", "<=", ">", ">=", "+", "-", "*", "/", "%", "**", "&&", "||", "??", "&",
    "|", "^", "<<", ">>", ">>>", "+=", "-=", "*=", "/=", "%=", "**=", "&&=", "||=", "??=", "&=", "|=", "^=",
    "<<=", ">>=", ">>>=", "=>",
];

/// Words after which a value comes, not an operator.
fn expects_value(word: &str) -> bool {
    matches!(
        word,
        "return" | "typeof" | "instanceof" | "in" | "of" | "new" | "delete" | "void" | "throw" | "case" | "do"
            | "else" | "yield" | "await"
    )
}

/// A script laid out, each line starting with `base`: a statement per line, blocks indented and
/// spaces around operators, after commas and before blocks. Only whitespace is added, so the
/// script runs as before; breaks and spaces it already has are kept.
pub fn js(src: &str, base: &str) -> Vec<String> {
    let b = src.as_bytes();
    let toks = js_tokens(src);
    let text = |t: usize| &src[toks[t].1..toks[t].2];
    let punct = |t: usize| -> &str { if toks[t].0 == K::Punct { text(t) } else { "" } };
    let significant = |k: K| !matches!(k, K::Space | K::Newline | K::Comment | K::LineComment);
    let significant_before = |t: usize| (0..t).rev().find(|&u| significant(toks[u].0));
    let significant_after = |t: usize| (t + 1..toks.len()).find(|&u| significant(toks[u].0));

    // Which brackets close which, which braces are broken over lines, and which are objects.
    let mut opener = vec![None; toks.len()];
    let mut broken = vec![false; toks.len()];
    let mut object = vec![false; toks.len()];
    let mut open = Vec::new();
    for t in 0..toks.len() {
        let want = match punct(t) {
            "{" | "(" | "[" => {
                open.push(t);
                continue;
            }
            "}" => "{",
            ")" => "(",
            "]" => "[",
            _ => continue,
        };
        let Some(at) = last_within(&open, |&o| punct(o) == want) else { continue };
        let o = open[at];
        open.truncate(at);
        opener[t] = Some(o);
        if want != "{" {
            continue;
        }
        // Broken when it holds statements, line breaks, or more than fits. Spaces do not count, so a
        // second pass, with the spaces this one adds, lays it out the same.
        let mut len = 0;
        for &(k, s, e) in &toks[o + 1..t] {
            if matches!(k, K::Newline | K::LineComment) || (k == K::Punct && b[s] == b';') || len > 64 {
                broken[o] = true;
                break;
            }
            if k != K::Space {
                len += e - s;
            }
        }
        broken[o] |= len > 64;
        // An object where an expression goes: after `=`, `(`, `,`, `:`, `[`, `?`, `||` or `return`.
        object[o] = significant_before(o).is_some_and(|p| {
            matches!(punct(p), "=" | "(" | "," | ":" | "[" | "?" | "||" | "&&" | "??") || text(p) == "return"
        });
    }
    // After a block closes, the next statement starts a line (but not `} else`).
    let break_after_close = |t: usize| {
        let Some(u) = (t + 1..toks.len()).find(|&u| toks[u].0 != K::Space) else { return false };
        match toks[u].0 {
            K::Comment => true,
            K::Word => !matches!(text(u), "else" | "catch" | "finally" | "while" | "instanceof" | "in" | "of"),
            _ => false,
        }
    };
    // Whether a value ends with token `t`, so an operator after it is binary (`a - b`, not `-b`).
    let value_ends = |t: Option<usize>, sign: bool| match t {
        None => false,
        Some(t) => match toks[t].0 {
            K::Word => !expects_value(text(t)),
            K::Str | K::Regex => true,
            K::Punct => matches!(punct(t), ")" | "]" | "++" | "--") || (!sign && punct(t) == "}"),
            _ => false,
        },
    };

    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut started = false;
    let mut level = 0;
    let mut stack: Vec<(usize, usize)> = Vec::new(); // (opening token, its line's level)
    // Conditions (`a ? b : c`) waiting for their `:`, at each depth of brackets.
    let mut conditions: Vec<u32> = vec![0];
    let mut pending = false;
    // The last token on the line, and whether a space goes after it.
    let mut last: Option<usize> = None;
    let mut space_after = false;
    let mut prev: Option<usize> = None;
    let end_line = |out: &mut Vec<String>, line: &mut String, started: &mut bool, blank: bool| {
        if *started {
            out.push(line.trim_end().to_string());
        } else if blank && out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        line.clear();
        *started = false;
    };
    let start_line = |line: &mut String, started: &mut bool, level: usize| {
        line.push_str(base);
        line.push_str(&INDENT.repeat(level));
        *started = true;
    };
    for t in 0..toks.len() {
        let k = toks[t].0;
        let here = text(t);
        match k {
            K::Newline => {
                pending = false;
                end_line(&mut out, &mut line, &mut started, true);
                continue;
            }
            K::Space => {
                if started && !pending {
                    line.push_str(here);
                }
                continue;
            }
            K::LineComment if pending => {
                line.push(' ');
                line.push_str(here);
                continue;
            }
            _ => {}
        }
        if pending {
            end_line(&mut out, &mut line, &mut started, false);
            pending = false;
        }
        if !started {
            last = None;
        }

        // The spaces Prettier would put around this token.
        let mut before = false;
        let mut after = false;
        let op = punct(t);
        if k == K::Punct {
            let binary = BINARY.contains(&op) && value_ends(prev, matches!(op, "+" | "-"));
            let depth = conditions.len() - 1;
            if binary || op == "," || op == ";" {
                (before, after) = (binary, true);
            } else if op == "?" && value_ends(prev, false) {
                conditions[depth] += 1;
                (before, after) = (true, true);
            } else if op == ":" && conditions[depth] > 0 {
                conditions[depth] -= 1;
                (before, after) = (true, true);
            } else if op == ":" {
                after = stack.last().is_some_and(|x| object[x.0]);
            } else if op == "{" {
                before = last.is_some_and(|l| matches!(toks[l].0, K::Word | K::Str) || punct(l) == ")");
                // A brace kept on one line is padded inside: `{ a: 1 }`.
                after = !broken[t];
            } else if op == "}" {
                before = opener[t].is_some_and(|o| !broken[o] && last != Some(o));
            }
            if op == ";" {
                conditions[depth] = 0;
            }
        } else if k != K::Comment {
            before = last.is_some_and(|l| {
                punct(l) == ")" || (punct(l) == "}" && matches!(here, "else" | "catch" | "finally" | "while"))
            });
            after = k == K::Word
                && matches!(here, "if" | "for" | "while" | "switch" | "catch" | "with" | "else" | "try" | "finally" | "do");
        }
        let tight_before = matches!(op, ")" | "]" | "," | ";" | "." | "?.") || (op == "}" && !before);
        let tight_after = |l: usize| matches!(punct(l), "(" | "[" | "." | "?." | "..." | "!" | "~");
        if started
            && !line.ends_with(char::is_whitespace)
            && !tight_before
            && last.is_some_and(|l| !tight_after(l) && (space_after || before))
        {
            line.push(' ');
        }

        if let Some(o) = opener[t] {
            let at = last_within(&stack, |x| x.0 == o);
            if broken[o] && started {
                end_line(&mut out, &mut line, &mut started, false);
            }
            if !started {
                level = at.map_or_else(|| stack.last().map_or(0, |x| x.1 + 1), |p| stack[p].1);
                start_line(&mut line, &mut started, level);
            }
            line.push_str(here);
            if let Some(p) = at {
                stack.truncate(p);
                conditions.truncate(p + 1);
            }
            pending = punct(o) == "{" && !object[o] && break_after_close(t);
        } else {
            if !started {
                level = stack.last().map_or(0, |x| x.1 + 1);
                start_line(&mut line, &mut started, level);
            }
            line.push_str(here);
            let top = stack.last().map(|x| x.0);
            match op {
                "{" | "(" | "[" => {
                    stack.push((t, level));
                    conditions.push(0);
                    pending = op == "{" && broken[t];
                }
                // Not before `else` (`if (a) b(); else c();`).
                ";" => {
                    pending = top.map_or(true, |o| punct(o) == "{")
                        && !significant_after(t).is_some_and(|u| text(u) == "else")
                }
                "," => pending = top.is_some_and(|o| punct(o) == "{" && broken[o] && object[o]),
                _ => {}
            }
        }
        last = Some(t);
        space_after = after;
        if significant(k) {
            prev = Some(t);
        }
    }
    end_line(&mut out, &mut line, &mut started, false);
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    while out.first().is_some_and(|l| l.trim().is_empty()) {
        out.remove(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn squeeze(s: &str) -> String {
        s.chars().filter(|c| !c.is_whitespace()).collect()
    }

    #[test]
    fn scripts_get_a_statement_per_line() {
        let src = "function s1(c,lt){bg(c,'summer');const cx=185;for(let i=0;i<5;i++){note(c,i)}if(a){b()}else{c()}}s1();";
        assert_eq!(
            js(src, ""),
            [
                "function s1(c, lt) {",
                "  bg(c, 'summer');",
                "  const cx = 185;",
                "  for (let i = 0; i < 5; i++) { note(c, i) }",
                "  if (a) { b() } else { c() }",
                "}",
                "s1();",
            ]
        );
    }

    #[test]
    fn scripts_keep_strings_templates_and_regexes() {
        let src = "const a='x;{y}';const t=`a;${b?{c:1}:2};\n  z`;const r=/[;}]+/g;x=a/2;y=3;";
        let lines = js(src, "  ");
        assert_eq!(lines[0], "  const a = 'x;{y}';");
        assert_eq!(lines[1], "  const t = `a;${b?{c:1}:2};\n  z`;");
        assert_eq!(lines[2], "  const r = /[;}]+/g;");
        assert_eq!(lines[3], "  x = a / 2;");
        assert_eq!(squeeze(&lines.join("\n")), squeeze(src));
    }

    #[test]
    fn scripts_keep_their_own_line_breaks_and_comments() {
        let src = "if (a) {\n        b(); // why\n\n\n        c();\n}\n";
        assert_eq!(js(src, ""), ["if (a) {", "  b(); // why", "", "  c();", "}"]);
    }

    #[test]
    fn scripts_get_spaces_where_prettier_puts_them() {
        assert_eq!(js("a=lt*.4+1e-5-2.5e+3*0xE-1;", ""), ["a = lt * .4 + 1e-5 - 2.5e+3 * 0xE - 1;"]);
        let src = "if(dir)cat.vx=dir*7;else cat.vx*=0.8;x=-1;y=a?-b:{t:lt,s:[1,-2]};z=o?.p??q;i++;f(...args,!ok);w=a=>a<0;";
        assert_eq!(
            js(src, ""),
            [
                "if (dir) cat.vx = dir * 7; else cat.vx *= 0.8;",
                "x = -1;",
                "y = a ? -b : { t: lt, s: [1, -2] };",
                "z = o?.p ?? q;",
                "i++;",
                "f(...args, !ok);",
                "w = a => a < 0;",
            ]
        );
    }

    #[test]
    fn long_objects_get_a_property_per_line() {
        let src = "const P={navy:'#17304f',amber:'#f5a623',brown:'#6b4226',cream:'#fff8e7',ink:'#111111',sky:'#a0c8f0'};go();";
        assert_eq!(
            js(src, ""),
            [
                "const P = {",
                "  navy: '#17304f',",
                "  amber: '#f5a623',",
                "  brown: '#6b4226',",
                "  cream: '#fff8e7',",
                "  ink: '#111111',",
                "  sky: '#a0c8f0'",
                "};",
                "go();",
            ]
        );
    }

    #[test]
    fn style_sheets_get_a_declaration_per_line() {
        let src = ".a{color:red;margin:0 auto}@media(max-width:640px){.b{padding:8px}}/* note */.c{}";
        assert_eq!(
            css(src, ""),
            [
                ".a {",
                "  color: red;",
                "  margin: 0 auto;",
                "}",
                "@media(max-width:640px) {",
                "  .b {",
                "    padding: 8px;",
                "  }",
                "}",
                "/* note */",
                ".c {}",
            ]
        );
    }

    #[test]
    fn pages_get_an_element_per_line() {
        let src = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>T</title><style>a{b:c}</style></head>\
<body><div class=\"x\"><p>Hello <b>you</b> there</p><ul><li>a<li>b</ul><pre>  kept\n as is</pre></div>\
<script>go();stop();</script></body></html>";
        assert_eq!(
            html(src),
            "<!DOCTYPE html>
<html>
  <head>
    <meta charset=\"utf-8\">
    <title>T</title>
    <style>
      a {
        b: c;
      }
    </style>
  </head>
  <body>
    <div class=\"x\">
      <p>Hello <b>you</b> there</p>
      <ul>
        <li>a
        <li>b
      </ul>
      <pre>  kept
 as is</pre>
    </div>
    <script>
      go();
      stop();
    </script>
  </body>
</html>
"
        );
    }

    #[test]
    fn data_scripts_and_odd_input_do_not_break_it() {
        let page = html("<script type=\"text/x-template\">\n    <b>hi</b>\n      there\n</script>");
        assert_eq!(page, "<script type=\"text/x-template\">\n  <b>hi</b>\n    there\n</script>\n");
        for odd in ["<", "<div", "</p>", "<a href='x>", "<script>", "`${", "{{{{", "<style>a{", "/*", "<p>á</p>ção"] {
            let _ = html(odd);
            let _ = js(odd, "");
            let _ = css(odd, "");
        }
        assert_eq!(html("   "), "   ");
    }

    #[test]
    fn deep_nesting_stays_within_bounds() {
        let deep = "<div>".repeat(5000) + "x";
        assert!(html(&deep).contains('x'));
        let braces = "{".repeat(100_000);
        let _ = css(&braces, "");
        let _ = js(&braces, "");
        let templates = "`${".repeat(10_000);
        let _ = js(&templates, "");
    }
}
