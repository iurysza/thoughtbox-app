//! X (Twitter) weighted character length (`twitter-text` v3).

/// Maximum weighted character limit accepted when sharing a post to X (Twitter).
pub const X_POST_LIMIT: usize = 25_000;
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
