//! Web addresses in plain text, found by the same rule as the browser version's links.

use std::ops::Range;

/// Only these ever open.
pub fn is_web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Where the http and https addresses are, as ranges of characters.
pub fn find(text: &[char]) -> Vec<Range<usize>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < text.len() {
        let Some(scheme) = ["https://", "http://"].iter().find(|s| s.chars().eq(text[at..].iter().take(s.len()).copied())) else {
            at += 1;
            continue;
        };
        let start = at + scheme.len();
        let mut end = start + text[start..].iter().take_while(|c| belongs(**c)).count();
        // a full stop or a bracket after an address is the sentence's, not the address's
        while end > start && ":,.?~[]".contains(text[end - 1]) {
            end -= 1;
        }
        if end > start {
            out.push(at..end);
        }
        at = end;
    }
    out
}

/// Can this be part of an address? Not a space, a quote, a bracket, or the line of a box round it.
fn belongs(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !"\"'!*(){}|\\^<>`".contains(c) && !('\u{2500}'..='\u{259f}').contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_end_where_the_sentence_goes_on() {
        let urls = |s: &str| {
            let text: Vec<char> = s.chars().collect();
            find(&text).into_iter().map(|r| text[r].iter().collect::<String>()).collect::<Vec<_>>()
        };
        assert_eq!(urls("see https://a.dev/x?y=1#z, or (http://b.dev)."), ["https://a.dev/x?y=1#z", "http://b.dev"]);
        assert_eq!(urls("│https://a.dev/é│ 漢 https://b.dev/~me/"), ["https://a.dev/é", "https://b.dev/~me/"]);
        assert_eq!(urls("https:// ftp://a.dev file:///etc http"), [""; 0]);
    }
}
