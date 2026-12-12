//! Safe link targets (the original's `doc/links.ts`). Only `http:`, `https:`, `mailto:` and
//! `www.` links are kept; everything else reads as plain text.

fn has_space(s: &str) -> bool {
    s.chars().any(crate::chars::is_space)
}

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// What `new URL(candidate)` would accept, narrowed to the checks the original makes.
fn validated(candidate: &str) -> Option<String> {
    if starts_with_ci(candidate, "mailto:") {
        let rest = &candidate[7..];
        let path = rest.split(['?', '#']).next().unwrap_or("");
        return crate::chars::has_non_space(path).then(|| candidate.to_string());
    }
    let scheme_end = candidate.find("://")?;
    let scheme = &candidate[..scheme_end];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let after = &candidate[scheme_end + 3..];
    let authority = after.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = match host_port.rfind(':') {
        Some(i) if !host_port.starts_with('[') || host_port[..i].ends_with(']') => {
            let port = &host_port[i + 1..];
            if !port.bytes().all(|b| b.is_ascii_digit())
                || port.parse::<u32>().is_ok_and(|p| p > 65535)
            {
                return None;
            }
            &host_port[..i]
        }
        _ => host_port,
    };
    if host.is_empty()
        || host.chars().any(|c| {
            matches!(c, '<' | '>' | '^' | '|' | '%' | '"' | '`' | '{' | '}') || c.is_control()
        })
    {
        return None;
    }
    let host = host.to_lowercase();
    (host.contains('.') || host == "localhost").then(|| candidate.to_string())
}

pub fn normalize_link_href(raw: &str, allow_bare_domain: bool) -> Option<String> {
    let trimmed = crate::chars::trim(raw);
    if trimmed.is_empty() || has_space(trimmed) {
        return None;
    }
    if starts_with_ci(trimmed, "http://")
        || starts_with_ci(trimmed, "https://")
        || starts_with_ci(trimmed, "mailto:")
    {
        return validated(trimmed);
    }
    if starts_with_ci(trimmed, "www.") {
        return validated(&format!("https://{trimmed}"));
    }
    if allow_bare_domain {
        let has_scheme = trimmed.find(':').is_some_and(|i| {
            let s = &trimmed[..i];
            s.starts_with(|c: char| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
        });
        let host = trimmed.split(['/', '?', '#']).next().unwrap_or("");
        let bare = host.contains('.')
            && host
                .split('.')
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        if !has_scheme && bare {
            return validated(&format!("https://{trimmed}"));
        }
    }
    None
}

/// The link target to keep for `raw`, or None.
pub fn safe_href(raw: &str) -> Option<String> {
    normalize_link_href(raw, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_links() {
        assert_eq!(
            safe_href("https://example.com/x").as_deref(),
            Some("https://example.com/x")
        );
        assert_eq!(
            safe_href("www.example.com").as_deref(),
            Some("https://www.example.com")
        );
        assert_eq!(safe_href("mailto:a@b.c").as_deref(), Some("mailto:a@b.c"));
        assert_eq!(safe_href("javascript:alert(1)"), None);
        assert_eq!(safe_href("https://intranet"), None);
        assert_eq!(
            safe_href("http://localhost:8080/").as_deref(),
            Some("http://localhost:8080/")
        );
        assert_eq!(safe_href("example.com"), None);
        assert_eq!(
            normalize_link_href("example.com/a", true).as_deref(),
            Some("https://example.com/a")
        );
    }
}
