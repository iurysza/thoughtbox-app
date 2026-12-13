//! HTML run serialization supporting both single-level and nested Sentence/Word spans.

use super::{escape_attribute, escape_text};
use crate::model::Run;

fn styled_text(run: &Run, include_link: bool) -> String {
    let mut html = escape_text(&run.text);
    if run.code {
        html = format!("<code>{html}</code>");
    }
    if run.underline {
        html = format!("<u>{html}</u>");
    }
    if run.italic {
        html = format!("<em>{html}</em>");
    }
    if run.bold {
        html = format!("<strong>{html}</strong>");
    }
    if include_link && let Some(href) = &run.href {
        html = format!("<a href=\"{}\">{html}</a>", escape_attribute(href));
    }
    html
}

fn runs_to_html_level(runs: &[&Run], vid_of: impl Fn(&Run) -> Option<&String>) -> String {
    let mut units: Vec<(Option<&String>, Vec<&Run>)> = Vec::new();
    for &run in runs {
        let rv = vid_of(run);
        match units.last_mut() {
            Some((vid, list)) if rv.is_some() && *vid == rv => list.push(run),
            _ => units.push((rv, vec![run])),
        }
    }
    let mut html = String::new();
    let mut in_ghost = false;
    for (vid, list) in &units {
        let ghost = list.iter().all(|r| r.ghost);
        if ghost != in_ghost {
            html.push_str(if ghost {
                "<span data-ghost>"
            } else {
                "</span>"
            });
            in_ghost = ghost;
        }
        match vid {
            None => html.push_str(&styled_text(list[0], true)),
            Some(vid) => {
                html.push_str(&format!("<span data-vid=\"{}\">", escape_attribute(vid)));
                for run in list {
                    if run.ghost && !ghost {
                        html.push_str(&format!(
                            "<span data-ghost>{}</span>",
                            styled_text(run, true)
                        ));
                    } else {
                        html.push_str(&styled_text(run, true));
                    }
                }
                html.push_str("</span>");
            }
        }
    }
    if in_ghost {
        html.push_str("</span>");
    }
    html
}

pub fn runs_to_html(runs: &[Run]) -> String {
    let has_nested = runs
        .iter()
        .any(|r| r.sentence_vid.is_some() && r.vid.is_some());
    if !has_nested {
        let refs: Vec<&Run> = runs.iter().collect();
        return runs_to_html_level(&refs, |r| r.vid.as_ref().or(r.sentence_vid.as_ref()));
    }
    let mut outer: Vec<(Option<&String>, Vec<&Run>)> = Vec::new();
    for run in runs {
        let sv = run.sentence_vid.as_ref();
        match outer.last_mut() {
            Some((vid, list)) if sv.is_some() && *vid == sv => list.push(run),
            _ => outer.push((sv, vec![run])),
        }
    }
    let mut html = String::new();
    for (sv, list) in &outer {
        let inner = runs_to_html_level(list, |r| r.vid.as_ref());
        match sv {
            Some(vid) => html.push_str(&format!(
                "<span data-vid=\"{}\">{inner}</span>",
                escape_attribute(vid)
            )),
            None => html.push_str(&inner),
        }
    }
    html
}
