//! Readable text of a fetched page, for the model.

use std::fmt::Write;

use dom_query::Document;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    /// driver.top: the post and every comment, without who wrote them.
    DriverTop,
    Generic,
}

const NOISE: &str =
    "script, style, noscript, template, svg, iframe, form, nav, header, footer, aside, button";

pub fn readable(html: &str, site: Site) -> String {
    let doc = Document::from(html);
    doc.select(NOISE).remove();
    let text = match site {
        Site::DriverTop if doc.select("#exp-title").exists() => driver_top(&doc),
        _ => generic(&doc),
    };
    tidy(&text)
}

fn generic(doc: &Document) -> String {
    format!(
        "{}\n\n{}",
        doc.select("title").text().trim(),
        doc.select("body").formatted_text()
    )
}

// SOURCES.md: driver.top allows summaries with links but not storing commenter
// names. Comment text sits in span#cmt-<id> inside #comment-<id>; names, avatars,
// cars and quoted replies (which repeat the quoted author's name) are dropped.
// Replies open with the addressee's name as plain text, so every name seen on
// the page is also replaced inside the text.
fn driver_top(doc: &Document) -> String {
    let mut names: Vec<String> = doc
        .select(".comment-login, .user-login, .quoteBlock b")
        .iter()
        .map(|n| n.text().trim().to_owned())
        .filter(|n| n.chars().count() >= 2)
        .collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    names.dedup();

    doc.select(
        "a[href^='/user/'], .comment-login, .comment-car, .user-info-block, .quoteBlock, \
         .commentpic, .userpic",
    )
    .remove();

    let mut out = String::new();
    let _ = writeln!(out, "{}\n", doc.select("#exp-title").text().trim());
    let _ = writeln!(out, "{}", doc.select(".exp-content-block").formatted_text());

    let mut wrote_heading = false;
    for span in doc.select("span[id^='cmt-']").iter() {
        let Some(id) = span.attr("id") else { continue };
        let Some(id) = id
            .strip_prefix("cmt-")
            .filter(|i| i.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let anchor = doc.select(&format!("#comment-{id}"));
        let text = span.formatted_text();
        if !anchor.exists() || text.trim().is_empty() {
            continue;
        }
        if !wrote_heading {
            out.push_str("\nComments (author names removed):\n");
            wrote_heading = true;
        }
        let mut label = format!("#comment-{id}");
        let date = anchor.select(".comment-date").first().text();
        if !date.trim().is_empty() {
            let _ = write!(label, ", {}", date.trim());
        }
        let head = anchor.select(".comment-head").first();
        if head.select(".comment-author-tag").exists() {
            label.push_str(", by the post author");
        }
        let _ = writeln!(out, "\n[{label}] {}", text.trim());
    }
    for name in &names {
        out = out.replace(name.as_str(), "[user]");
    }
    out
}

fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if blank {
            out.push('\n');
            blank = false;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVER_TOP: &str = include_str!("../../tests/fixtures/notes/driver_top.html");

    #[test]
    fn driver_top_keeps_the_post_and_comments_without_names() {
        let text = readable(DRIVER_TOP, Site::DriverTop);
        assert!(text.starts_with("Synthetic post about a firmware update\n"));
        assert!(text.contains("The update from 0438 to 0479 took about forty minutes."));
        assert!(
            text.contains(
                "[#comment-101, 12 May 2024] After the update the Bluetooth list was empty"
            )
        );
        assert!(text.contains(
            "[#comment-102, 13 May 2024, by the post author] [user], pairing again fixed it"
        ));
        assert!(text.contains("[#comment-103, 14 May 2024] Same here, see the thread"));
        for private in [
            "AuthorName",
            "CommenterOne",
            "CommenterTwo",
            "Example Car",
            "Kyiv",
            "/user/",
        ] {
            assert!(!text.contains(private), "{private} leaked:\n{text}");
        }
        assert!(!text.contains("tracking()"));
        assert!(!text.contains("Sort by"));
    }

    #[test]
    fn generic_pages_lose_scripts_and_navigation() {
        let html = "<html><head><title>T</title><script>x()</script></head><body>\
            <nav>Menu</nav><h1>Head</h1><p>One <b>two</b></p><p>Three</p><footer>F</footer></body></html>";
        assert_eq!(
            readable(html, Site::Generic),
            "T\n\nHead\n\nOne two\n\nThree\n"
        );
    }

    #[test]
    fn driver_top_markup_missing_falls_back_to_generic() {
        let html = "<html><head><title>T</title></head><body><p>Text</p></body></html>";
        assert_eq!(readable(html, Site::DriverTop), "T\n\nText\n");
    }
}
