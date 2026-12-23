use std::collections::BTreeMap;

const MAX_TEXT_CHARS: usize = 300_000;
const EMAIL_WIDTH_PX: f64 = 600.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Span {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strike: bool,
    pub(crate) color: Option<String>,
    pub(crate) size: Option<f64>,
    pub(crate) href: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Text {
        level: u8,
        align: Align,
        spans: Vec<Span>,
    },
    Item {
        ordered: bool,
        spans: Vec<Span>,
    },
    Image {
        src: String,
        alt: String,
        width: f64,
        align: Align,
    },
    Rule,
    Columns(Vec<Vec<Block>>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) kind: Kind,
    pub(crate) background: Option<String>,
}

impl Block {
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            background: None,
        }
    }

    pub(crate) fn paragraph(align: Align, spans: Vec<Span>) -> Self {
        Self::new(Kind::Text {
            level: 0,
            align,
            spans,
        })
    }

    pub(crate) fn on(mut self, background: Option<&String>) -> Self {
        if self.background.is_none() {
            self.background = background.cloned();
        }
        self
    }

    fn has_text(&self) -> bool {
        match &self.kind {
            Kind::Text { spans, .. } | Kind::Item { spans, .. } => spans_have_text(spans),
            Kind::Columns(columns) => columns.iter().flatten().any(Block::has_text),
            Kind::Image { .. } | Kind::Rule => false,
        }
    }
}

pub(crate) fn spans_have_text(spans: &[Span]) -> bool {
    spans.iter().any(|span| !span.text.trim().is_empty())
}

pub(crate) fn hex_color(value: &str) -> Option<String> {
    let value = value.trim().trim_start_matches('#');
    (value.len() == 6 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("#{}", value.to_ascii_lowercase()))
}

pub(crate) fn rgb_color(red: f64, green: f64, blue: f64) -> String {
    let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(red),
        channel(green),
        channel(blue)
    )
}

fn luminance(color: &str) -> f64 {
    let channel = |start: usize| {
        color
            .get(start..start + 2)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
            .map_or(0.0, |value| f64::from(value) / 255.0)
    };
    0.299 * channel(1) + 0.587 * channel(3) + 0.114 * channel(5)
}

pub(crate) fn visible_background(color: Option<String>) -> Option<String> {
    color.filter(|color| luminance(color) < 0.985)
}

fn readable(color: Option<&String>, background: Option<&String>) -> Option<String> {
    match background.map(|background| luminance(background)) {
        Some(behind) => match color {
            Some(color) if (luminance(color) - behind).abs() >= 0.2 => Some(color.clone()),
            _ if behind < 0.5 => Some("#ffffff".to_owned()),
            _ => None,
        },
        None => color
            .filter(|color| {
                let light = luminance(color);
                light > 0.12 && light < 0.8 || light <= 0.12 && saturated(color)
            })
            .cloned(),
    }
}

fn saturated(color: &str) -> bool {
    let channel = |start: usize| {
        color
            .get(start..start + 2)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
            .unwrap_or_default()
    };
    let channels = [channel(1), channel(3), channel(5)];
    let max = channels.iter().max().copied().unwrap_or_default();
    let min = channels.iter().min().copied().unwrap_or_default();
    max - min > 24
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn safe_href(href: &str) -> Option<String> {
    let href = href.trim();
    let lower = href.to_ascii_lowercase();
    ["https://", "http://", "mailto:", "tel:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
        .then(|| href.to_owned())
}

fn dominant<T: Ord + Clone>(values: impl Iterator<Item = (T, usize)>) -> Option<T> {
    let mut weights: BTreeMap<T, usize> = BTreeMap::new();
    for (value, weight) in values {
        *weights.entry(value).or_default() += weight;
    }
    weights
        .into_iter()
        .max_by_key(|(_, weight)| *weight)
        .map(|(value, _)| value)
}

fn weight(span: &Span) -> usize {
    span.text
        .chars()
        .filter(|char| !char.is_whitespace())
        .count()
}

fn main_color(spans: &[Span]) -> Option<String> {
    let plain: Vec<&Span> = spans.iter().filter(|span| span.href.is_none()).collect();
    dominant(
        plain
            .into_iter()
            .filter(|span| weight(span) > 0)
            .map(|span| (span.color.clone(), weight(span))),
    )
    .flatten()
}

fn main_size(spans: &[Span]) -> Option<u32> {
    dominant(
        spans
            .iter()
            .filter(|span| weight(span) > 0)
            .filter_map(|span| span.size.map(|size| (size.round() as u32, weight(span)))),
    )
}

fn split_lines(spans: &[Span]) -> Vec<Vec<Span>> {
    let mut lines = vec![Vec::new()];
    for span in spans {
        for (index, part) in span.text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            if !part.is_empty()
                && let Some(line) = lines.last_mut()
            {
                line.push(Span {
                    text: part.to_owned(),
                    ..span.clone()
                });
            }
        }
    }
    lines
}

fn trimmed(mut line: Vec<Span>) -> Vec<Span> {
    while let Some(first) = line.first_mut() {
        first.text = first.text.trim_start().to_owned();
        if !first.text.is_empty() {
            break;
        }
        line.remove(0);
    }
    while let Some(last) = line.last_mut() {
        last.text = last.text.trim_end().to_owned();
        if !last.text.is_empty() {
            break;
        }
        line.pop();
    }
    line
}

fn same_format(a: &Span, b: &Span) -> bool {
    a.bold == b.bold
        && a.italic == b.italic
        && a.underline == b.underline
        && a.strike == b.strike
        && a.href == b.href
}

fn inline_html(spans: &[Span], heading: bool) -> String {
    let mut merged: Vec<Span> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last)
                if same_format(last, span)
                    || span.text.trim().is_empty() && last.href == span.href =>
            {
                last.text.push_str(&span.text);
            }
            _ => merged.push(span.clone()),
        }
    }
    let heading_bold = heading && merged.iter().any(|span| span.bold);
    merged
        .iter()
        .map(|span| {
            let mut out = escape(&span.text);
            if span.text.trim().is_empty() {
                return out;
            }
            if span.strike {
                out = format!("<s>{out}</s>");
            }
            if span.underline && span.href.is_none() {
                out = format!("<u>{out}</u>");
            }
            if span.italic {
                out = format!("<em>{out}</em>");
            }
            if span.bold && !heading_bold {
                out = format!("<strong>{out}</strong>");
            }
            match span.href.as_deref().and_then(safe_href) {
                Some(href) => format!("<a href=\"{}\">{out}</a>", escape(&href)),
                None => out,
            }
        })
        .collect()
}

fn align_attr(align: Align) -> &'static str {
    match align {
        Align::Left => "",
        Align::Center => " align=\"center\"",
        Align::Right => " align=\"right\"",
    }
}

fn style_attr(declarations: &[String]) -> String {
    if declarations.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", declarations.join(";"))
    }
}

fn text_style(spans: &[Span], background: Option<&String>) -> Vec<String> {
    let mut style = Vec::new();
    if let Some(color) = readable(main_color(spans).as_ref(), background) {
        style.push(format!("color:{color}"));
    }
    if let Some(size) = main_size(spans) {
        style.push(format!("font-size:{}px", size.clamp(12, 48)));
    }
    style
}

fn heading_level(level: u8, spans: &[Span], body: u32) -> u8 {
    let chars: usize = spans.iter().map(|span| span.text.chars().count()).sum();
    if level > 0 || chars > 140 {
        return level.min(3);
    }
    match main_size(spans) {
        Some(size) if size >= 26 && size * 10 >= body * 14 => 1,
        Some(size) if size >= 19 && size * 10 >= body * 12 => 2,
        _ => 0,
    }
}

fn text_html(
    level: u8,
    align: Align,
    spans: &[Span],
    background: Option<&String>,
    body: u32,
) -> String {
    let mut groups: Vec<(Vec<String>, Vec<Vec<Span>>)> = Vec::new();
    for line in split_lines(spans).into_iter().map(trimmed) {
        if line.is_empty() {
            continue;
        }
        let style = text_style(&line, background);
        match groups.last_mut() {
            Some((current, lines)) if *current == style => lines.push(line),
            _ => groups.push((style, vec![line])),
        }
    }
    groups
        .into_iter()
        .map(|(mut style, lines)| {
            let all: Vec<Span> = lines.iter().flatten().cloned().collect();
            let level = heading_level(level, &all, body);
            let tag = match level {
                0 => "p".to_owned(),
                level => format!("h{level}"),
            };
            if level > 0 && !all.iter().any(|span| span.bold) {
                style.push("font-weight:400".to_owned());
            }
            let content = lines
                .iter()
                .map(|line| inline_html(line, level > 0))
                .collect::<Vec<_>>()
                .join("<br>");
            format!(
                "<{tag}{}{}>{content}</{tag}>",
                align_attr(align),
                style_attr(&style)
            )
        })
        .collect()
}

fn image_html(src: &str, alt: &str, width: f64, align: Align) -> String {
    let width = if width >= EMAIL_WIDTH_PX * 0.8 {
        "100%".to_owned()
    } else {
        format!("{}", width.max(16.0).round())
    };
    format!(
        "<img src=\"{}\" alt=\"{}\" width=\"{width}\"{}>",
        escape(src),
        escape(alt),
        align_attr(align)
    )
}

fn blocks_html(blocks: &[Block], background: Option<&String>, body: u32) -> String {
    let mut out = String::new();
    let mut index = 0;
    while index < blocks.len() {
        match &blocks[index].kind {
            Kind::Text {
                level,
                align,
                spans,
            } => out.push_str(&text_html(*level, *align, spans, background, body)),
            Kind::Image {
                src,
                alt,
                width,
                align,
            } => out.push_str(&image_html(src, alt, *width, *align)),
            Kind::Rule => out.push_str("<hr>"),
            Kind::Columns(columns) => {
                out.push_str(&format!("<div data-columns=\"{}\">", columns.len()));
                for column in columns {
                    out.push_str("<div data-column>");
                    out.push_str(&blocks_html(column, background, body));
                    out.push_str("</div>");
                }
                out.push_str("</div>");
            }
            Kind::Item { ordered, .. } => {
                let mut items: Vec<&[Span]> = Vec::new();
                while let Some(Block {
                    kind:
                        Kind::Item {
                            ordered: same,
                            spans,
                        },
                    ..
                }) = blocks.get(index)
                {
                    if same != ordered {
                        break;
                    }
                    if spans_have_text(spans) {
                        items.push(spans);
                    }
                    index += 1;
                }
                let all: Vec<Span> = items
                    .iter()
                    .flat_map(|spans| spans.iter().cloned())
                    .collect();
                let tag = if *ordered { "ol" } else { "ul" };
                out.push_str(&format!(
                    "<{tag}{}>",
                    style_attr(&text_style(&all, background))
                ));
                for spans in items {
                    let lines: Vec<String> = split_lines(spans)
                        .into_iter()
                        .map(trimmed)
                        .filter(|line| !line.is_empty())
                        .map(|line| inline_html(&line, false))
                        .collect();
                    out.push_str(&format!("<li>{}</li>", lines.join("<br>")));
                }
                out.push_str(&format!("</{tag}>"));
                continue;
            }
        }
        index += 1;
    }
    out
}

fn body_size(blocks: &[Block]) -> u32 {
    fn collect(blocks: &[Block], out: &mut Vec<(u32, usize)>) {
        for block in blocks {
            match &block.kind {
                Kind::Text { spans, .. } | Kind::Item { spans, .. } => out.extend(
                    spans
                        .iter()
                        .filter_map(|span| Some((span.size?.round() as u32, weight(span)))),
                ),
                Kind::Columns(columns) => {
                    for column in columns {
                        collect(column, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut sizes = Vec::new();
    collect(blocks, &mut sizes);
    dominant(sizes.into_iter()).unwrap_or(16)
}

fn limited(blocks: Vec<Block>) -> Vec<Block> {
    let mut chars = 0;
    blocks
        .into_iter()
        .take_while(|block| {
            if let Kind::Text { spans, .. } | Kind::Item { spans, .. } = &block.kind {
                chars += spans
                    .iter()
                    .map(|span| span.text.chars().count())
                    .sum::<usize>();
            }
            chars <= MAX_TEXT_CHARS
        })
        .collect()
}

pub(crate) fn render(blocks: Vec<Block>) -> Option<String> {
    let blocks: Vec<Block> = limited(blocks)
        .into_iter()
        .filter(|block| match &block.kind {
            Kind::Image { .. } | Kind::Rule => true,
            _ => block.has_text() || matches!(&block.kind, Kind::Columns(_)),
        })
        .collect();
    if !blocks.iter().any(Block::has_text) {
        return None;
    }
    let body = body_size(&blocks);
    let mut out = String::new();
    for group in blocks.chunk_by(|a, b| a.background == b.background) {
        let background = group[0].background.as_ref();
        let html = blocks_html(group, background, body);
        match background {
            Some(color) => out.push_str(&format!(
                "<section style=\"background-color:{color};padding:16px 24px\">{html}</section>"
            )),
            None => out.push_str(&html),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        Span {
            text: text.to_owned(),
            size: Some(16.0),
            ..Span::default()
        }
    }

    #[test]
    fn white_text_stays_readable_with_and_without_its_background() {
        let white = Span {
            color: Some("#ffffff".to_owned()),
            ..span("Invito")
        };
        let plain = render(vec![Block::paragraph(Align::Left, vec![white.clone()])]).unwrap();
        assert!(!plain.contains("color"), "{plain}");
        let dark = "#1f3864".to_owned();
        let boxed = render(vec![
            Block::paragraph(Align::Center, vec![white]).on(Some(&dark)),
        ])
        .unwrap();
        assert!(boxed.contains("<section style=\"background-color:#1f3864"));
        assert!(boxed.contains("color:#ffffff"));
    }

    #[test]
    fn lines_with_different_styles_become_separate_blocks() {
        let title = Span {
            text: "Titolo\n".to_owned(),
            size: Some(40.0),
            color: Some("#c00000".to_owned()),
            ..Span::default()
        };
        let html = render(vec![Block::paragraph(
            Align::Center,
            vec![title, span("testo del corpo molto più lungo del titolo")],
        )])
        .unwrap();
        assert_eq!(
            html,
            "<h1 align=\"center\" style=\"color:#c00000;font-size:40px;font-weight:400\">Titolo</h1>\
             <p align=\"center\" style=\"font-size:16px\">testo del corpo molto più lungo del titolo</p>"
        );
    }

    #[test]
    fn text_and_links_are_escaped() {
        let html = render(vec![Block::paragraph(
            Align::Left,
            vec![
                span("<b> & "),
                Span {
                    href: Some("javascript:alert(1)".to_owned()),
                    ..span("no")
                },
                Span {
                    href: Some("https://example.org/?a=1&b=\"2\"".to_owned()),
                    ..span("sì")
                },
            ],
        )])
        .unwrap();
        assert!(html.contains("&lt;b&gt; &amp; "));
        assert!(!html.contains("javascript"));
        assert!(html.contains("<a href=\"https://example.org/?a=1&amp;b=&quot;2&quot;\">sì</a>"));
    }
}
