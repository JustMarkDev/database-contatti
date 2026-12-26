use crate::photo_text::Float;
use std::collections::BTreeMap;

const MAX_TEXT_CHARS: usize = 300_000;
const EMAIL_WIDTH_PX: f64 = 600.0;
const LINK_ON_DARK: &str = "#8ab4f8";
const INK: &str = "#181818";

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
        href: Option<String>,
    },
    Rule,
    Columns(Vec<Vec<Block>>),
    Button {
        href: String,
        label: String,
        color: String,
        fill: String,
        align: Align,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) kind: Kind,
    pub(crate) background: Option<String>,
    pub(crate) float: Option<Float>,
}

impl Block {
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            background: None,
            float: None,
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

    pub(crate) fn floating(mut self, float: Option<Float>) -> Self {
        self.float = float;
        self
    }

    fn has_text(&self) -> bool {
        match &self.kind {
            Kind::Text { spans, .. } | Kind::Item { spans, .. } => spans_have_text(spans),
            Kind::Columns(columns) => columns.iter().flatten().any(Block::has_text),
            Kind::Button { .. } => true,
            Kind::Image { src, .. } => src.starts_with("data:image/svg"),
            Kind::Rule => false,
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

fn channel(color: &str, start: usize) -> Option<u8> {
    color
        .get(start..start + 2)
        .and_then(|part| u8::from_str_radix(part, 16).ok())
}

fn luminance(color: &str) -> f64 {
    let channel =
        |start: usize| channel(color, start).map_or(0.0, |value| f64::from(value) / 255.0);
    0.299 * channel(1) + 0.587 * channel(3) + 0.114 * channel(5)
}

pub(crate) fn visible_background(color: Option<String>) -> Option<String> {
    color.filter(|color| luminance(color) < 0.985)
}

fn is_dark(color: &str) -> bool {
    luminance(color) < 0.5
}

fn link_color(color: Option<&String>, background: Option<&String>) -> Option<String> {
    let behind = background?;
    match color {
        Some(color) if (luminance(color) - luminance(behind)).abs() >= 0.2 => Some(color.clone()),
        _ => is_dark(behind).then(|| LINK_ON_DARK.to_owned()),
    }
}

pub(crate) fn button_text(color: Option<&String>, fill: &str) -> String {
    readable(color, Some(&fill.to_owned())).unwrap_or_else(|| INK.to_owned())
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

fn channels(color: &str) -> [f64; 3] {
    [1, 3, 5].map(|start| channel(color, start).map_or(0.0, |value| f64::from(value) / 255.0))
}

fn strength(color: &str) -> f64 {
    let channels = channels(color);
    channels.iter().copied().fold(0.0, f64::max) - channels.iter().copied().fold(1.0, f64::min)
}

fn saturated(color: &str) -> bool {
    strength(color) > 24.0 / 255.0
}

fn contrast_on_white(color: &str) -> f64 {
    let [red, green, blue] = channels(color).map(|value| {
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    1.05 / (0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05)
}

fn text_on_light(color: &str, size: f64) -> String {
    let wanted = if size >= 24.0 { 3.0 } else { 4.5 };
    let mut out = if saturated(color) {
        channels(color)
    } else {
        [(1.0 - luminance(color)) * 0.9; 3]
    };
    loop {
        let shade = rgb_color(out[0], out[1], out[2]);
        if contrast_on_white(&shade) >= wanted {
            return shade;
        }
        out = out.map(|channel| channel * 0.94);
    }
}

fn surface_on_light(color: &str) -> String {
    let [red, green, blue] = channels(color).map(|channel| 1.0 - (1.0 - channel) * 0.07);
    rgb_color(red, green, blue)
}

pub(crate) fn light(blocks: Vec<Block>, page: Option<&String>) -> Vec<Block> {
    match page {
        Some(page) => blocks
            .into_iter()
            .map(|block| light_block(block, page))
            .collect(),
        None => blocks,
    }
}

fn light_block(mut block: Block, page: &String) -> Block {
    let own = block.background.take().filter(|color| color != page);
    let muted = own
        .as_ref()
        .is_none_or(|color| is_dark(color) && strength(color) <= 80.0 / 255.0);
    let turned = is_dark(page) && muted;
    block.background = match own {
        Some(color) if turned => Some(surface_on_light(&color)),
        own => own,
    };
    match &mut block.kind {
        Kind::Text { spans, .. } | Kind::Item { spans, .. } if turned => {
            for span in spans {
                let size = span.size.unwrap_or(16.0);
                span.color = span.color.take().map(|color| text_on_light(&color, size));
            }
        }
        Kind::Columns(columns) => {
            let shared = block.background.clone();
            for column in columns {
                *column = std::mem::take(column)
                    .into_iter()
                    .map(|cell| {
                        let plain = cell.background.is_none();
                        let cell = light_block(cell, page);
                        if plain {
                            cell.on(shared.as_ref())
                        } else {
                            cell
                        }
                    })
                    .collect();
            }
        }
        Kind::Button { color, fill, .. }
            if block.background.is_none() && luminance(fill) > 0.88 =>
        {
            *fill = INK.to_owned();
            *color = "#ffffff".to_owned();
        }
        _ => {}
    }
    block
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

fn inline_html(spans: &[Span], heading: bool, background: Option<&String>) -> String {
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
                Some(href) => {
                    let color = link_color(span.color.as_ref(), background)
                        .map(|color| format!(" style=\"color:{color}\""))
                        .unwrap_or_default();
                    format!("<a href=\"{}\"{color}>{out}</a>", escape(&href))
                }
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
                .map(|line| inline_html(line, level > 0, background))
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

fn image_html(src: &str, alt: &str, width: f64, align: Align, href: Option<&String>) -> String {
    let width = if width >= EMAIL_WIDTH_PX * 0.8 {
        "100%".to_owned()
    } else {
        format!("{}", width.max(16.0).round())
    };
    let image = format!(
        "<img src=\"{}\" alt=\"{}\" width=\"{width}\"{}>",
        escape(src),
        escape(alt),
        align_attr(align)
    );
    match href.and_then(|href| safe_href(href)) {
        Some(href) => format!("<a href=\"{}\">{image}</a>", escape(&href)),
        None => image,
    }
}

fn button_html(href: &str, label: &str, color: &str, fill: &str, align: Align) -> String {
    let (href, label, align) = (escape(href), escape(label), align_attr(align));
    let style = format!(
        "background-color:{fill};color:{color};border-radius:8px;padding:12px 24px;font-weight:700"
    );
    format!("<a data-button href=\"{href}\"{align} style=\"{style}\">{label}</a>")
}

fn shared_background(blocks: &[Block]) -> Option<&String> {
    let mut colored = blocks
        .iter()
        .filter(|block| !matches!(block.kind, Kind::Image { .. } | Kind::Rule));
    let first = colored.next()?.background.as_ref()?;
    colored
        .all(|block| block.background.as_ref() == Some(first))
        .then_some(first)
}

fn columns_html(
    columns: &[Vec<Block>],
    own: Option<&String>,
    background: Option<&String>,
    body: u32,
) -> String {
    let mut out = format!("<div data-columns=\"{}\">", columns.len());
    for column in columns {
        let cell = shared_background(column).or(own);
        match cell.filter(|cell| Some(*cell) != background) {
            Some(cell) => out.push_str(&format!(
                "<div data-column style=\"background-color:{cell};padding:12px 12px 4px 12px\">{}</div>",
                blocks_html(column, Some(cell), body)
            )),
            None => out.push_str(&format!(
                "<div data-column>{}</div>",
                blocks_html(column, background, body)
            )),
        }
    }
    out.push_str("</div>");
    out
}

fn list_html(ordered: bool, items: &[&[Span]], background: Option<&String>) -> String {
    let all: Vec<Span> = items
        .iter()
        .flat_map(|spans| spans.iter().cloned())
        .collect();
    let style = style_attr(&text_style(&all, background));
    let texts = items.iter().map(|spans| {
        split_lines(spans)
            .into_iter()
            .map(trimmed)
            .filter(|line| !line.is_empty())
            .map(|line| inline_html(&line, false, background))
            .collect::<Vec<_>>()
            .join("<br>")
    });
    let tag = if ordered { "ol" } else { "ul" };
    let texts: String = texts.map(|text| format!("<li>{text}</li>")).collect();
    format!("<{tag}{style}>{texts}</{tag}>")
}

fn blocks_html(blocks: &[Block], background: Option<&String>, body: u32) -> String {
    let mut out = String::new();
    let mut index = 0;
    while index < blocks.len() {
        let block = &blocks[index];
        match &block.kind {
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
                href,
            } => out.push_str(&image_html(src, alt, *width, *align, href.as_ref())),
            Kind::Rule if background.is_some_and(|color| is_dark(color)) => {
                out.push_str("<hr style=\"border-top-color:#4a4a4a\">");
            }
            Kind::Rule => out.push_str("<hr>"),
            Kind::Columns(columns) => out.push_str(&columns_html(
                columns,
                block.background.as_ref(),
                background,
                body,
            )),
            Kind::Button {
                href,
                label,
                color,
                fill,
                align,
            } => out.push_str(&button_html(href, label, color, fill, *align)),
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
                out.push_str(&list_html(*ordered, &items, background));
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

fn block_text_chars(block: &Block) -> usize {
    match &block.kind {
        Kind::Text { spans, .. } | Kind::Item { spans, .. } => spans
            .iter()
            .map(|span| span.text.chars().count())
            .sum::<usize>(),
        Kind::Columns(columns) => columns.iter().flatten().map(block_text_chars).sum(),
        _ => 0,
    }
}

fn limited(blocks: Vec<Block>) -> Vec<Block> {
    let mut chars = 0;
    blocks
        .into_iter()
        .take_while(|block| {
            chars += block_text_chars(block);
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

    #[test]
    fn a_dark_page_becomes_a_light_email() {
        let page = "#0b0b0d".to_owned();
        let gold = "#d9a441".to_owned();
        let tile = "#1a1a20".to_owned();
        let colored = |text: &str, color: &str| Span {
            color: Some(color.to_owned()),
            ..span(text)
        };
        let html = render(light(
            vec![
                Block::paragraph(Align::Left, vec![colored("Programma", "#f2efe6")])
                    .on(Some(&page)),
                Block::paragraph(Align::Left, vec![colored("Oro", &gold)]).on(Some(&page)),
                Block::new(Kind::Columns(vec![
                    vec![
                        Block::paragraph(Align::Left, vec![colored("Uno", "#ffffff")])
                            .on(Some(&tile)),
                    ],
                    vec![
                        Block::paragraph(Align::Left, vec![colored("Due", "#ffffff")])
                            .on(Some(&tile)),
                    ],
                ]))
                .on(Some(&page)),
                Block::paragraph(Align::Center, vec![colored("Prenotate", "#1a1204")])
                    .on(Some(&gold)),
                Block::new(Kind::Button {
                    href: "https://example.org/prenota".to_owned(),
                    label: "Prenota".to_owned(),
                    color: "#111111".to_owned(),
                    fill: "#ffffff".to_owned(),
                    align: Align::Center,
                })
                .on(Some(&page)),
            ],
            Some(&page),
        ))
        .unwrap();
        assert!(
            !html.contains("#0b0b0d") && !html.contains("#1a1a20"),
            "{html}"
        );
        assert!(!html.contains("#f2efe6"), "{html}");
        assert!(
            html.contains(">Oro</p>") && !html.contains("color:#d9a441;font"),
            "{html}"
        );
        assert_eq!(
            html.matches("<div data-column style=\"background-color:#efefef")
                .count(),
            2,
            "{html}"
        );
        assert!(
            html.contains("<section style=\"background-color:#d9a441"),
            "{html}"
        );
        assert!(
            html.contains("background-color:#181818;color:#ffffff"),
            "{html}"
        );
    }
}
