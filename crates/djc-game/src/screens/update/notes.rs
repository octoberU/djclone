//! The text of a release, as it was written on GitHub, in lines that fit on a board. Knows the Markdown that release
//! notes use. Anything else stays as it was typed.

use crate::look;
use crate::theme;
use djc_ui::{Align, Canvas, Face, Fonts, Rect, vec2};

/// Letters of the text, and the distance of its lines.
const SIZE: f32 = 28.0;
const PITCH: f32 = 38.0;
const HEADING: f32 = 40.0;
/// How far points are moved in, for every level.
const INDENT: f32 = 34.0;

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Heading,
    Text,
    /// With its level, from 0, and its number if it has one.
    Point(usize, Option<String>),
}

/// The lines of the text that say something, and whether there is a gap above them.
fn read(text: &str) -> Vec<(Kind, String, bool)> {
    let mut lines = vec![];
    let mut gap = false;
    for line in without_tags(text).lines() {
        let deep = line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
        let line = line.trim();
        let rule = line.len() > 2 && ['-', '*', '_', '='].iter().any(|r| line.chars().all(|c| c == *r));
        if line.is_empty() || rule || line.starts_with("```") {
            gap = true;
            continue;
        }
        let (kind, rest) = kind(line, deep);
        let words = plain(rest);
        if !words.is_empty() {
            lines.push((kind, words, std::mem::take(&mut gap)));
        }
    }
    lines
}

fn kind(line: &str, deep: usize) -> (Kind, &str) {
    let level = (deep / 2).min(3);
    if let Some(rest) = line.trim_start_matches('#').strip_prefix(' ')
        && line.starts_with('#')
    {
        return (Kind::Heading, rest.trim_end_matches('#'));
    }
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|p| line.strip_prefix(p)) {
        return (Kind::Point(level, None), rest);
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..4).contains(&digits)
        && let Some(rest) = line[digits..].strip_prefix(". ")
    {
        return (Kind::Point(level, Some(line[..=digits].into())), rest);
    }
    (Kind::Text, line.strip_prefix("> ").unwrap_or(line))
}

/// Leaves out HTML: comments, which GitHub puts into the notes it writes, and tags such as pictures.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out += &rest[..at];
        rest = &rest[at..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|e| e + 3)
        } else {
            let name = rest[1..].trim_start_matches('/');
            let after = name.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
            let tag = name.starts_with(|c: char| c.is_ascii_alphabetic()) && after.starts_with([' ', '>', '/']);
            rest.find('>').filter(|_| tag).map(|e| e + 1)
        };
        let end = end.unwrap_or_else(|| {
            out.push('<');
            1
        });
        rest = &rest[end..];
    }
    out + rest
}

/// A line without the marks for bold text, code and links.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let whole = line.matches('`').count().is_multiple_of(2);
    for (i, part) in line.split('`').enumerate() {
        match (whole, i % 2) {
            (true, 1) => out += part,
            (false, 1..) => out = out + "`" + &unmarked(part),
            _ => out += &unmarked(part),
        }
    }
    // The fonts have no colored pictures.
    out.retain(|c| !matches!(c, '\u{200d}' | '\u{2600}'..='\u{27bf}' | '\u{fe0f}' | '\u{1f000}'..='\u{1faff}'));
    out.split_whitespace().map(short).collect::<Vec<_>>().join(" ")
}

fn unmarked(text: &str) -> String {
    let text = without_links(text);
    let letters: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < letters.len() {
        let c = letters[i];
        if c == '\\' && letters.get(i + 1).is_some_and(char::is_ascii_punctuation) {
            out.push(letters[i + 1]);
            i += 2;
            continue;
        }
        let run = letters[i..].iter().take_while(|l| **l == c).count();
        let (before, after) = (i.checked_sub(1).map(|b| letters[b]), letters.get(i + run).copied());
        let is = |side: Option<char>, what: fn(char) -> bool, edge| side.map_or(edge, what);
        // Not the ones in `2 * 3` and `snake_case`.
        let alone = is(before, char::is_whitespace, true) && is(after, char::is_whitespace, true);
        let within = is(before, char::is_alphanumeric, false) && is(after, char::is_alphanumeric, false);
        let mark = match c {
            '*' => !alone && (run > 1 || !within),
            '_' => !alone && !within,
            '~' => !alone && run == 2,
            _ => false,
        };
        if !mark {
            out.extend(&letters[i..i + run]);
        }
        i += run;
    }
    out
}

/// `[words](address)` to its words. Pictures disappear.
fn without_links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let link = rest[at..].split_once("](").and_then(|(words, more)| Some((&words[1..], more.split_once(')')?.1)));
        match link {
            Some((words, more)) if !words.contains('[') => {
                match rest[..at].strip_suffix('!') {
                    Some(before) => out += before,
                    None => out = out + &rest[..at] + words,
                }
                rest = more;
            }
            _ => {
                out += &rest[..=at];
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}

/// Addresses on GitHub the way it shows them itself: `#3` and `v0.1.0...v0.2.0`.
fn short(word: &str) -> String {
    let path = word.strip_prefix("https://github.com/").map(|p| p.split('/').collect::<Vec<_>>());
    match path.as_deref() {
        Some([_, _, "pull" | "issues", number]) => format!("#{number}"),
        Some([_, _, "compare", versions]) => versions.to_string(),
        _ => word.into(),
    }
}

/// A line on the board.
#[derive(Debug)]
struct Line {
    kind: Kind,
    text: String,
    /// The first of its point, which gets the mark.
    first: bool,
    /// Its baseline, from the top of the text.
    y: f32,
}

/// Release notes that are split into lines once, as measuring them takes a while.
#[derive(Debug)]
pub struct Notes {
    lines: Vec<Line>,
    pub height: f32,
}

impl Notes {
    pub fn new(fonts: &mut Fonts, text: &str, w: f32) -> Self {
        let mut notes = Self { lines: vec![], height: 0.0 };
        for (kind, words, gap) in read(text) {
            let heading = kind == Kind::Heading;
            if !notes.lines.is_empty() {
                notes.height += if heading {
                    26.0
                } else if gap {
                    14.0
                } else {
                    0.0
                };
            }
            let (face, size, words) =
                if heading { (Face::Poster, HEADING, words.to_uppercase()) } else { (Face::Regular, SIZE, words) };
            for (i, text) in fonts.wrap(face, &words, size, w - inset(&kind)).into_iter().enumerate() {
                let y = notes.height + size;
                notes.height += if heading { 54.0 } else { PITCH };
                notes.lines.push(Line { kind: kind.clone(), text, first: i == 0, y });
            }
        }
        notes
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Draws what is in view.
    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, view: Rect, scroll: f32) {
        c.scope(|c| {
            c.clip(view);
            c.translate(view.x, view.y - scroll);
            for l in self.lines.iter().filter(|l| (scroll - PITCH..scroll + view.h + PITCH).contains(&l.y)) {
                let at = vec2(inset(&l.kind), l.y);
                match &l.kind {
                    Kind::Heading => {
                        look::letters(c, fonts, &l.text, at, HEADING, Align::Left, look::ACID);
                        continue;
                    }
                    Kind::Point(_, None) if l.first => {
                        c.rect(Rect::centered(vec2(at.x - 21.0, at.y - 9.0), 9.0, 9.0), 1.0, look::ACID);
                    }
                    Kind::Point(_, Some(number)) if l.first => {
                        c.text(fonts, Face::Bold, number, at - vec2(9.0, 0.0), SIZE, Align::Right, look::ACID);
                    }
                    _ => {}
                }
                c.text(fonts, Face::Regular, &l.text, at, SIZE, Align::Left, theme::TEXT);
            }
        });
    }
}

fn inset(kind: &Kind) -> f32 {
    match kind {
        Kind::Point(level, _) => INDENT * (level + 1) as f32,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(text: &str) -> (Kind, String, bool) {
        (Kind::Point(0, None), text.into(), false)
    }

    #[test]
    fn notes_written_by_hand_are_read() {
        let text =
            "First beta release, includes\r\n- Loading charts from existing iso's\r\n\r\n- A custom chart editor";
        let gap = (Kind::Point(0, None), "A custom chart editor".into(), true);
        let first = (Kind::Text, "First beta release, includes".into(), false);
        assert_eq!(read(text), [first, point("Loading charts from existing iso's"), gap]);
        assert_eq!(read("\r\n \n---\n"), []);
    }

    #[test]
    fn notes_written_by_github_are_read() {
        let text = "<!-- Release notes generated using\nconfiguration in .github/release.yml -->\n\n## What's Changed\n\
                    * Faster scratches by @someone in https://github.com/octoberU/djclone/pull/3\n\n\
                    **Full Changelog**: https://github.com/octoberU/djclone/compare/v0.1.0...v0.2.0";
        assert_eq!(
            read(text),
            [
                (Kind::Heading, "What's Changed".into(), true),
                point("Faster scratches by @someone in #3"),
                (Kind::Text, "Full Changelog: v0.1.0...v0.2.0".into(), true),
            ]
        );
    }

    #[test]
    fn lists_have_levels_and_numbers() {
        let kinds: Vec<_> = read("- a\n  - b\n\t* c\n12. d\n2027. e\n-f\n#g").into_iter().map(|l| (l.0, l.1)).collect();
        let point = |level, number: Option<&str>, text: &str| (Kind::Point(level, number.map(Into::into)), text.into());
        let text = |text: &str| (Kind::Text, text.into());
        assert_eq!(
            kinds,
            [
                point(0, None, "a"),
                point(1, None, "b"),
                point(2, None, "c"),
                point(0, Some("12."), "d"),
                text("2027. e"),
                text("-f"),
                text("#g"),
            ]
        );
    }

    #[test]
    fn marks_disappear_but_nothing_else() {
        for (text, want) in [
            ("**Bold**, *slanted*, _too_ and ~~gone~~!", "Bold, slanted, too and gone!"),
            ("2 * 3, 2*3 and snake_case_name", "2 * 3, 2*3 and snake_case_name"),
            ("`**kept**` in `--root DIR`", "**kept** in --root DIR"),
            ("one ` alone", "one ` alone"),
            (r"\*not slanted\*", "*not slanted*"),
            ("[Words](https://example.com/a_b) and [x]", "Words and [x]"),
            ("before ![a picture](https://example.com/a.png) after", "before after"),
            ("a < b > c, <kbd>Esc</kbd><br/> <img src=\"a\">", "a < b > c, Esc"),
            ("Party \u{1f389} time \u{2728}", "Party time"),
            ("https://example.com/a", "https://example.com/a"),
            ("[ ]( [", "[ ]( ["),
        ] {
            assert_eq!(plain(&without_tags(text)), want);
        }
    }

    #[test]
    fn long_lines_go_on_below() {
        let Ok(font) = std::fs::read("C:/Windows/Fonts/trebuc.ttf") else { return };
        let mut fonts = Fonts::new(&font, &font, &font, None).unwrap();
        let notes = Notes::new(&mut fonts, &format!("# Title\n- {}\n- b", "word ".repeat(40)), 600.0);
        let marks: Vec<_> = notes.lines.iter().filter(|l| l.first).map(|l| l.text.as_str()).collect();
        assert!(notes.lines.len() > 4);
        assert_eq!((marks[0], marks.len(), marks[2]), ("TITLE", 3, "b"));
        for l in &notes.lines[1..] {
            assert!(fonts.width(Face::Regular, &l.text, SIZE) <= 600.0 - INDENT);
        }
        assert!(notes.lines.is_sorted_by(|a, b| a.y < b.y) && notes.lines.last().unwrap().y < notes.height);
        assert!(Notes::new(&mut fonts, "", 600.0).is_empty());
    }
}
