//! Safe Markdown → HTML. Raw HTML is escaped and only http(s)/mailto/relative links survive.

use pulldown_cmark::{html, CowStr, Event, Options, LinkType, Parser, Tag};

fn safe_url(u: &str) -> bool {
    let l = u.trim().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("mailto:") || l.starts_with('/') || l.starts_with('#')
}

pub fn render(md: &str) -> String {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let parser = Parser::new_ext(md, opts).map(|ev| match ev {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        // <me@example.com> gets its mailto: when it is written out.
        Event::Start(Tag::Link { link_type, dest_url, title, id }) if link_type != LinkType::Email && !safe_url(&dest_url) => {
            Event::Start(Tag::Link { link_type, dest_url: CowStr::from("#"), title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) if !safe_url(&dest_url) => {
            Event::Start(Tag::Image { link_type, dest_url: CowStr::from("#"), title, id })
        }
        e => e,
    });
    let mut out = String::with_capacity(md.len() * 3 / 2);
    html::push_html(&mut out, parser);
    out
}

/// Only the words, on one line, for a summary.
pub fn plain(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    for ev in Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match ev {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak | Event::End(_) => out.push(' '),
            _ => {}
        }
    }
    // The end of bold text or a link adds a space that doesn't belong before a full stop.
    let text = out.split_whitespace().collect::<Vec<_>>().join(" ");
    [" .", " ,", " !", " ?", " :", " ;"].iter().fold(text, |t, p| t.replace(p, &p[1..]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_text_has_no_markup() {
        assert_eq!(super::plain("**Card payments** fail.\n\n- See [the docs](https://x.y), or `retry`.\n- Wait"), "Card payments fail. See the docs, or retry. Wait");
    }

    #[test]
    fn escapes_html_and_bad_links() {
        let out = super::render("<script>alert(1)</script>\n\nhi <img src=x onerror=alert(1)> [x](javascript:alert(1)) **ok**");
        assert!(!out.contains("<script>"));
        assert!(!out.contains("<img"));
        assert!(!out.contains("href=\"javascript"));
        assert!(out.contains("<strong>ok</strong>"));
        assert!(super::render("<me@example.com>").contains("mailto:me@example.com"));
    }
}
