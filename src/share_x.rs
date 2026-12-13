//! X (Twitter) weighted character length (`twitter-text` v3) and thread splitting.

/// Standard X (Twitter) single-post weighted character limit (`twitter-text` v3).
pub const X_POST_LIMIT: usize = 280;
/// Weight X assigns to any `http://` or `https://` URL regardless of actual length.
pub const X_URL_WEIGHT: usize = 23;

fn is_variation_or_skin_tone(c: char) -> bool {
    matches!(c, '\u{FE0E}' | '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}')
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

fn x_char_weight(c: char) -> usize {
    let cp = c as u32;
    if cp <= 0x10FF
        || (0x2000..=0x200D).contains(&cp)
        || (0x2010..=0x201F).contains(&cp)
        || (0x2032..=0x2037).contains(&cp)
    {
        1
    } else {
        2
    }
}

fn x_plain_token_weight(token: &str) -> usize {
    let mut total = 0;
    let mut after_zwj = false;
    let mut pending_flag = false;
    for c in token.chars() {
        if c == '\u{200D}' {
            after_zwj = true;
            pending_flag = false;
            continue;
        }
        if is_variation_or_skin_tone(c) {
            continue;
        }
        if after_zwj {
            after_zwj = false;
            continue;
        }
        if is_regional_indicator(c) {
            if pending_flag {
                pending_flag = false;
                continue;
            }
            pending_flag = true;
            total += 2;
            continue;
        }
        pending_flag = false;
        total += x_char_weight(c);
    }
    total
}

fn split_url_token(token: &str) -> Option<(&str, &str, &str)> {
    let lead_len = token
        .char_indices()
        .find(|&(_, c)| !matches!(c, '(' | '[' | '{' | '"' | '\'' | '\u{201C}' | '\u{2018}'))
        .map_or(token.len(), |(i, _)| i);
    let (lead, rest) = token.split_at(lead_len);
    let scheme_len = if rest
        .as_bytes()
        .get(..8)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"https://"))
    {
        8
    } else if rest
        .as_bytes()
        .get(..7)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"http://"))
    {
        7
    } else {
        return None;
    };
    let mut end = rest.len();
    while end > scheme_len {
        let Some(last) = rest[..end].chars().next_back() else {
            break;
        };
        let strip = matches!(
            last,
            '.' | ','
                | '!'
                | '?'
                | ';'
                | ':'
                | '\''
                | '"'
                | '\u{201D}'
                | '\u{2019}'
                | ']'
                | '}'
                | '>'
        ) || (last == ')' && !rest[..end - 1].contains('('));
        if strip {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    let url = &rest[..end];
    let host = &url[scheme_len..];
    if host.is_empty() || !host.contains('.') {
        return None;
    }
    Some((lead, url, &rest[end..]))
}

/// Weighted length of `text` under X's `twitter-text` v3 rules:
/// - `http://` / `https://` URLs count as [`X_URL_WEIGHT`] (23)
/// - Latin / standard punctuation ranges count as 1
/// - CJK and emoji sequences count as 2
pub fn x_weighted_len(text: &str) -> usize {
    let mut total = 0;
    let mut start = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                total += x_token_weight(&text[s..i]);
            }
            total += x_char_weight(c);
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        total += x_token_weight(&text[s..]);
    }
    total
}

fn x_token_weight(token: &str) -> usize {
    if let Some((lead, _url, trail)) = split_url_token(token) {
        x_plain_token_weight(lead) + X_URL_WEIGHT + x_plain_token_weight(trail)
    } else {
        x_plain_token_weight(token)
    }
}

/// Splits `text` into X posts of at most [`X_POST_LIMIT`] weighted characters, with clean
/// `1/N` numbering when more than one post is needed. Breaks at paragraphs, lines,
/// sentences, words, and only inside a word as a last resort.
pub fn split_x_thread(text: &str) -> Vec<String> {
    split_thread_with(text, X_POST_LIMIT, true, x_weighted_len)
}

/// Joins split X thread posts with a clear divider ready to paste into X or a thread tool.
pub fn format_x_thread(posts: &[String]) -> String {
    posts.join("\n\n---\n\n")
}

pub(super) fn split_thread_with(
    text: &str,
    limit: usize,
    numbered: bool,
    measure: fn(&str) -> usize,
) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() || limit == 0 {
        return Vec::new();
    }
    if measure(text) <= limit {
        return vec![text.to_string()];
    }
    if !numbered {
        return pack_with(text, limit, measure);
    }
    let mut digits = 1;
    loop {
        let room = limit.saturating_sub(2 * digits + 2).max(1);
        let posts = pack_with(text, room, measure);
        let width = posts.len().to_string().len();
        if width <= digits {
            let n = posts.len();
            return posts
                .into_iter()
                .enumerate()
                .map(|(i, post)| format!("{post} {}/{n}", i + 1))
                .collect();
        }
        digits = width;
    }
}

/// Separators between the pieces of each level: paragraphs, lines, sentences, words,
/// characters.
const LEVELS: [&str; 5] = ["\n\n", "\n", " ", " ", ""];

fn pack_with(text: &str, max: usize, measure: fn(&str) -> usize) -> Vec<String> {
    let mut posts = Vec::new();
    let mut current = String::new();
    add_with(text, 0, "", max, measure, &mut posts, &mut current);
    if !current.is_empty() {
        posts.push(current);
    }
    posts
}

fn add_with(
    piece: &str,
    level: usize,
    lead: &str,
    max: usize,
    measure: fn(&str) -> usize,
    posts: &mut Vec<String>,
    current: &mut String,
) {
    for (i, part) in pieces(piece, level, max, measure).into_iter().enumerate() {
        let sep = if i == 0 { lead } else { LEVELS[level] };
        let joined = if current.is_empty() {
            measure(&part)
        } else {
            measure(current) + measure(sep) + measure(&part)
        };
        if joined <= max {
            if !current.is_empty() {
                current.push_str(sep);
            }
            current.push_str(&part);
        } else if measure(&part) <= max {
            posts.push(std::mem::take(current));
            *current = part;
        } else if level < 4 {
            add_with(&part, level + 1, sep, max, measure, posts, current);
        } else {
            if !current.is_empty() {
                posts.push(std::mem::take(current));
            }
            posts.push(part);
        }
    }
}

fn pieces(text: &str, level: usize, max: usize, measure: fn(&str) -> usize) -> Vec<String> {
    match level {
        0 => paragraphs(text),
        1 => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        2 => sentences(text),
        3 => text.split_whitespace().map(str::to_string).collect(),
        _ => chunk_by_measure(text, max.max(1), measure),
    }
}

/// Last-resort chunker for a single unbroken token that exceeds `max`, keeping emoji ZWJ
/// sequences, variation selectors, skin-tone modifiers, and flag pairs together.
fn chunk_by_measure(text: &str, max: usize, measure: fn(&str) -> usize) -> Vec<String> {
    let mut clusters: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if i == start {
            if is_regional_indicator(c)
                && let Some(&(_, next)) = iter.peek()
                && is_regional_indicator(next)
            {
                iter.next();
            }
            loop {
                match iter.peek() {
                    Some(&(_, next)) if is_variation_or_skin_tone(next) => {
                        iter.next();
                    }
                    Some(&(_, '\u{200D}')) => {
                        iter.next();
                        if iter.peek().is_some() {
                            iter.next();
                        }
                    }
                    _ => break,
                }
            }
            let end = iter.peek().map_or(text.len(), |&(j, _)| j);
            clusters.push(&text[start..end]);
            start = end;
        }
    }
    let mut out = Vec::new();
    let mut buf = String::new();
    for cluster in clusters {
        let candidate = if buf.is_empty() {
            cluster.to_string()
        } else {
            format!("{buf}{cluster}")
        };
        if !buf.is_empty() && measure(&candidate) > max {
            out.push(std::mem::take(&mut buf));
            buf.push_str(cluster);
        } else {
            buf = candidate;
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

pub(super) fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                out.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line.trim_end());
        }
    }
    if !current.is_empty() {
        out.push(current.join("\n"));
    }
    out
}

/// Sentences end at `.`, `!`, `?` or `…` (and any closing quotes or brackets) before a
/// space.
pub(super) fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if !matches!(c, '.' | '!' | '?' | '\u{2026}') {
            continue;
        }
        let mut end = i + c.len_utf8();
        while let Some(&(j, close)) = iter.peek() {
            if matches!(
                close,
                '"' | '\'' | ')' | ']' | '\u{201D}' | '\u{2019}' | '.' | '!' | '?'
            ) {
                end = j + close.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        if iter.peek().is_some_and(|(_, next)| next.is_whitespace()) {
            let sentence = text[start..end].trim();
            if !sentence.is_empty() {
                out.push(sentence.to_string());
            }
            start = end;
        }
    }
    let rest = text[start..].trim();
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}
