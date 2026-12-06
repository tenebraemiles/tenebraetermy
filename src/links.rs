//! Links in the terminal: hyperlinks set by programs (OSC 8, e.g. `ls --hyperlink`, gcc, systemd)
//! and URLs found in the text.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Boundary, Direction, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::{RegexIter, RegexSearch};

/// URLs in the text: a known scheme, then anything up to whitespace, quotes, brackets used as
/// delimiters or control characters (the same rule as Alacritty's URL hints).
pub(crate) const URL_PATTERN: &str = "(ipfs:|ipns:|magnet:|mailto:|gemini://|gopher://|https://|http://|news:|file:|git://|ssh:|ftp://)\
                               [^\u{0000}-\u{001F}\u{007F}-\u{009F}<>\"\\s{-}\\^⟨⟩`\\\\]+";

/// Schemes that may be opened (with Ctrl+click or "Open Link"). Others, which programs could put
/// in an OSC 8 hyperlink, can only be copied.
const OPENABLE_SCHEMES: &[&str] = &[
    "http:", "https:", "ftp:", "file:", "mailto:", "ssh:", "git:", "gemini:", "gopher:", "news:", "magnet:",
    "ipfs:", "ipns:",
];

/// A link and the cells it covers (inclusive, grid coordinates).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub uri: String,
    pub start: Point,
    pub end: Point,
}

impl Link {
    pub(crate) fn openable(&self) -> bool {
        let uri = self.uri.to_ascii_lowercase();
        OPENABLE_SCHEMES.iter().any(|scheme| uri.starts_with(scheme))
    }
}

pub(crate) fn url_regex() -> RegexSearch {
    RegexSearch::new(URL_PATTERN).expect("valid URL pattern")
}

/// The link at a cell: an OSC 8 hyperlink if the program set one there, otherwise a URL in the text.
pub(crate) fn link_at<T>(term: &Term<T>, regex: &mut RegexSearch, point: Point) -> Option<Link> {
    // The point may be from before a resize (the pointer resting on a terminal that got smaller).
    if point.line < term.topmost_line() || point.line > term.bottommost_line() || point.column >= term.columns() {
        return None;
    }
    hyperlink_at(term, point).or_else(|| url_at(term, regex, point))
}

/// An OSC 8 hyperlink: the run of cells (also across wrapped lines) with the same link.
fn hyperlink_at<T>(term: &Term<T>, point: Point) -> Option<Link> {
    // Prompt marks from shell integration aren't links.
    let link = term
        .grid()[point]
        .hyperlink()
        .filter(|l| !crate::shell_integration::is_prompt_mark(l.uri()) && !crate::images::is_image_mark(l.uri()))?;
    let same = |p: Point| term.grid()[p].hyperlink().as_ref() == Some(&link);
    let mut start = point;
    loop {
        let previous = start.sub(term, Boundary::Grid, 1);
        if previous == start || !same(previous) {
            break;
        }
        start = previous;
    }
    let mut end = point;
    loop {
        let next = end.add(term, Boundary::Grid, 1);
        if next == end || !same(next) {
            break;
        }
        end = next;
    }
    Some(Link { uri: link.uri().to_owned(), start, end })
}

/// A URL in the text around the point (the whole line, including wrapped parts).
fn url_at<T>(term: &Term<T>, regex: &mut RegexSearch, point: Point) -> Option<Link> {
    let line_start = term.line_search_left(point);
    let line_end = term.line_search_right(point);
    let found = RegexIter::new(line_start, line_end, Direction::Right, term, regex)
        .find(|m| m.contains(&point))?;
    let (start, mut end) = (*found.start(), *found.end());

    // Punctuation after a URL usually ends the sentence, and a closing bracket without an opening
    // one in the URL belongs to the text around it: "(see https://example.com)."
    let mut uri = term.bounds_to_string(start, end);
    loop {
        let last = uri.chars().last()?;
        let unbalanced = |open: char, close: char| {
            last == close && uri.matches(close).count() > uri.matches(open).count()
        };
        let trailing = matches!(last, '.' | ',' | ':' | ';' | '!' | '?' | '\'')
            || unbalanced('(', ')')
            || unbalanced('[', ']');
        if !trailing {
            break;
        }
        uri.pop();
        end = end.sub(term, Boundary::Grid, 1);
    }
    (start <= point && point <= end && uri.contains(':')).then_some(Link { uri, start, end })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    use crate::terminal::TermSize;

    fn term(text: &str, columns: usize) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize { columns, lines: 5 }, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, text.replace('\n', "\r\n").as_bytes());
        term
    }

    fn at(line: i32, column: usize) -> Point {
        Point::new(Line(line), Column(column))
    }

    #[test]
    fn urls_in_text() {
        let mut regex = url_regex();
        let term = term("see https://example.com/a_(b) now\n(at http://x.org/p).", 60);
        let link = link_at(&term, &mut regex, at(0, 10)).unwrap();
        assert_eq!(link.uri, "https://example.com/a_(b)");
        assert_eq!((link.start, link.end), (at(0, 4), at(0, 28)));
        assert!(link.openable());
        assert!(link_at(&term, &mut regex, at(0, 1)).is_none());
        // Brackets and the period around the URL are not part of it.
        assert_eq!(link_at(&term, &mut regex, at(1, 8)).unwrap().uri, "http://x.org/p");
    }

    #[test]
    fn urls_across_wrapped_lines() {
        let mut regex = url_regex();
        let term = term("https://example.com/a/very/long/path", 20);
        let link = link_at(&term, &mut regex, at(1, 3)).unwrap();
        assert_eq!(link.uri, "https://example.com/a/very/long/path");
        assert_eq!((link.start, link.end), (at(0, 0), at(1, 15)));
    }

    #[test]
    fn points_outside_the_grid_have_no_link() {
        let mut regex = url_regex();
        let term = term("https://example.com", 20);
        assert!(link_at(&term, &mut regex, at(0, 20)).is_none());
        assert!(link_at(&term, &mut regex, at(9, 0)).is_none());
    }

    #[test]
    fn osc8_hyperlinks() {
        let mut regex = url_regex();
        let term = term("ls: \x1b]8;;file:///etc/hosts\x1b\\hosts\x1b]8;;\x1b\\ done", 40);
        let link = link_at(&term, &mut regex, at(0, 6)).unwrap();
        assert_eq!(link.uri, "file:///etc/hosts");
        assert_eq!((link.start, link.end), (at(0, 4), at(0, 8)));
        assert!(link_at(&term, &mut regex, at(0, 10)).is_none());

        let odd = Link { uri: "javascript:alert(1)".into(), start: at(0, 0), end: at(0, 0) };
        assert!(!odd.openable());
    }
}
