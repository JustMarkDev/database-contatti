use crate::document_layout::{Align, Block, Kind, Span, escape};
use base64::Engine;
use std::collections::BTreeSet;

pub(crate) const MAX_PHOTO_CHARS: usize = 300;
const LINE_HEIGHT: f64 = 1.25;
const PARAGRAPH_GAP: f64 = 10.0;
const EMPTY_LINE: f64 = 26.0;
const PICTURE_SHAPE: f64 = 0.66;
const INSET: (f64, f64) = (9.6, 4.8);
const MIN_PHOTO: (f64, f64) = (200.0, 80.0);
const INK: &str = "#000000";
const ON_PHOTO: &str = "#ffffff";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Frame {
    fn common(&self, other: &Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let width = (self.x + self.width).min(other.x + other.width) - x;
        let height = (self.y + self.height).min(other.y + other.height) - y;
        (width > 0.0 && height > 0.0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
    }
}

pub(crate) struct Panel {
    pub(crate) frame: Frame,
    pub(crate) color: String,
    pub(crate) alpha: f64,
}

pub(crate) struct Lettering {
    pub(crate) x: f64,
    pub(crate) baseline: f64,
    pub(crate) width: Option<f64>,
    pub(crate) align: Align,
    pub(crate) spans: Vec<Span>,
}

pub(crate) fn compose(
    src: &str,
    size: (f64, f64),
    photo: Frame,
    panels: &[Panel],
    letterings: &[Lettering],
) -> String {
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{0:.2}\" height=\"{1:.2}\" viewBox=\"0 0 {0:.2} {1:.2}\"><image x=\"{2:.2}\" y=\"{3:.2}\" width=\"{4:.2}\" height=\"{5:.2}\" preserveAspectRatio=\"none\" href=\"{6}\"/>",
        size.0,
        size.1,
        photo.x,
        photo.y,
        photo.width,
        photo.height,
        escape(src)
    );
    for Panel {
        frame,
        color,
        alpha,
    } in panels
    {
        svg.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{color}\" fill-opacity=\"{alpha:.2}\"/>",
            frame.x, frame.y, frame.width, frame.height
        ));
    }
    for lettering in letterings {
        let anchor = match lettering.align {
            Align::Left => "start",
            Align::Center => "middle",
            Align::Right => "end",
        };
        let fitted = lettering
            .width
            .map(|width| format!(" textLength=\"{width:.2}\" lengthAdjust=\"spacingAndGlyphs\""))
            .unwrap_or_default();
        svg.push_str(&format!(
            "<text xml:space=\"preserve\" x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"{anchor}\" font-family=\"Calibri, Arial, Helvetica, sans-serif\"{fitted}>",
            lettering.x, lettering.baseline
        ));
        for span in &lettering.spans {
            let text: String = span
                .text
                .chars()
                .map(|char| if char.is_control() { ' ' } else { char })
                .collect();
            svg.push_str(&format!(
                "<tspan font-size=\"{:.2}\" fill=\"{}\"{}{}>{}</tspan>",
                span.size.unwrap_or(16.0),
                span.color.as_deref().unwrap_or(ON_PHOTO),
                if span.bold {
                    " font-weight=\"700\""
                } else {
                    ""
                },
                if span.italic {
                    " font-style=\"italic\""
                } else {
                    ""
                },
                escape(&text)
            ));
        }
        svg.push_str("</text>");
    }
    svg.push_str("</svg>");
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    )
}

fn text_width(span: &Span) -> f64 {
    let size = span.size.unwrap_or(16.0);
    let share = if span.bold { 0.55 } else { 0.5 };
    span.text
        .chars()
        .map(|char| match char {
            ' ' | 'i' | 'l' | 'j' | '.' | ',' | '\'' | '’' | '!' | ':' | ';' => size * 0.27,
            'm' | 'w' | 'M' | 'W' => size * 0.85,
            _ if char.is_uppercase() => size * (share + 0.12),
            _ => size * share,
        })
        .sum()
}

fn wrapped(spans: &[Span], width: f64) -> Vec<Vec<Span>> {
    let mut lines: Vec<Vec<Span>> = vec![Vec::new()];
    let mut used = 0.0;
    for span in spans {
        for (index, part) in span.text.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
                used = 0.0;
            }
            for word in part.split_inclusive(' ') {
                let word = Span {
                    text: word.to_owned(),
                    ..span.clone()
                };
                let advance = text_width(&word);
                if used > 0.0 && used + advance > width * 1.05 {
                    lines.push(Vec::new());
                    used = 0.0;
                }
                used += advance;
                if let Some(line) = lines.last_mut() {
                    line.push(word);
                }
            }
        }
    }
    for line in &mut lines {
        if let Some(last) = line.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
    }
    lines
}

pub(crate) fn lay(block: &Block, x: f64, top: f64, width: f64) -> Option<(Vec<Lettering>, f64)> {
    let (align, spans) = match &block.kind {
        Kind::Text { align, spans, .. } => (*align, spans.clone()),
        Kind::Item { spans, .. } => {
            let mut spans = spans.clone();
            if let Some(first) = spans.first_mut() {
                first.text.insert_str(0, "• ");
            }
            (Align::Left, spans)
        }
        _ => return None,
    };
    let anchor = match align {
        Align::Left => x,
        Align::Center => x + width / 2.0,
        Align::Right => x + width,
    };
    let mut bottom = top;
    let letterings = wrapped(&spans, width)
        .into_iter()
        .map(|spans| {
            let size = spans
                .iter()
                .filter_map(|span| span.size)
                .fold(0.0, f64::max)
                .max(8.0);
            let baseline = bottom + size;
            bottom += size * LINE_HEIGHT;
            Lettering {
                x: anchor,
                baseline,
                width: None,
                align,
                spans,
            }
        })
        .collect();
    Some((letterings, bottom + PARAGRAPH_GAP))
}

pub(crate) fn description<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    lines
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" – ")
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Layer {
    Photo {
        behind: bool,
    },
    Text {
        panel: Option<String>,
        ink: &'static str,
        middle: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Float {
    pub(crate) frame: Frame,
    pub(crate) from_page: bool,
    pub(crate) layer: Layer,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheet {
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
}

impl Sheet {
    pub(crate) fn text_width(&self) -> f64 {
        (self.width - self.left - self.right).max(100.0)
    }

    pub(crate) fn text_height(&self) -> f64 {
        (self.height - self.top - self.bottom).max(100.0)
    }
}

pub(crate) struct Flow {
    sheet: Sheet,
    page: f64,
    y: f64,
    items: Vec<(Block, Frame)>,
}

impl Flow {
    pub(crate) fn new(sheet: Sheet) -> Self {
        Self {
            sheet,
            page: 0.0,
            y: 0.0,
            items: Vec::new(),
        }
    }

    pub(crate) fn add(&mut self, blocks: Vec<Block>, new_page: bool) {
        if new_page && self.y > self.page {
            self.page += self.sheet.height;
            self.y = self.page;
        }
        let top = self.y;
        let width = self.sheet.text_width();
        for block in blocks {
            let frame = match &block.float {
                Some(float) => Frame {
                    y: float.frame.y + if float.from_page { self.page } else { top },
                    ..float.frame
                },
                None => {
                    let start = self.y;
                    self.y = match (&block.kind, lay(&block, 0.0, start, width)) {
                        (_, Some((_, bottom))) => bottom,
                        (Kind::Image { width, .. }, None) => start + width * PICTURE_SHAPE,
                        _ => start + EMPTY_LINE,
                    };
                    Frame {
                        x: 0.0,
                        y: start,
                        width,
                        height: self.y - start,
                    }
                }
            };
            self.items.push((block, frame));
        }
        if self.y == top {
            self.y += EMPTY_LINE;
        }
        while self.y >= self.page + self.sheet.text_height() {
            self.page += self.sheet.height;
            self.y = self.y.max(self.page);
        }
    }

    pub(crate) fn finish(mut self) -> Vec<Block> {
        let mut index = 0;
        while index < self.items.len() {
            index = self.letter(index).unwrap_or(index) + 1;
        }
        let sheet = self.sheet;
        self.items
            .into_iter()
            .filter(|(block, frame)| {
                let backdrop = matches!(
                    block.float,
                    Some(Float {
                        layer: Layer::Photo { behind: true },
                        ..
                    })
                );
                !backdrop || frame.width < sheet.width * 0.8 || frame.height < sheet.height * 0.6
            })
            .map(|(block, _)| block)
            .collect()
    }

    fn letter(&mut self, index: usize) -> Option<usize> {
        let (block, photo) = &self.items[index];
        let photo = *photo;
        let Some(Float {
            layer: Layer::Photo { behind },
            ..
        }) = block.float
        else {
            return None;
        };
        let Kind::Image { src, .. } = &block.kind else {
            return None;
        };
        let src = src.clone();
        let page = (photo.y / self.sheet.height).floor().max(0.0) * self.sheet.height;
        let shown = photo.common(&Frame {
            x: -self.sheet.left,
            y: page - self.sheet.top,
            width: self.sheet.width,
            height: self.sheet.height,
        })?;
        if shown.width < MIN_PHOTO.0 || shown.height < MIN_PHOTO.1 {
            return None;
        }
        let mut chosen: BTreeSet<usize> = (0..self.items.len())
            .filter(|other| self.is_over(*other, &shown, behind))
            .collect();
        let links: BTreeSet<String> = chosen
            .iter()
            .flat_map(|item| spans_of(&self.items[*item].0))
            .filter_map(|span| span.href.clone())
            .collect();
        let single = links.len() == 1;
        if links.len() > 1 {
            chosen.retain(|item| {
                spans_of(&self.items[*item].0)
                    .iter()
                    .all(|span| span.href.is_none())
            });
        }
        let texts: Vec<String> = chosen
            .iter()
            .map(|item| {
                spans_of(&self.items[*item].0)
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect()
            })
            .collect();
        let chars: usize = texts.iter().map(|text| text.trim().chars().count()).sum();
        if chars == 0 || chars > MAX_PHOTO_CHARS {
            return None;
        }
        let (panels, letterings) = self.drawn(&chosen, &shown);
        let picture = compose(
            &src,
            (shown.width, shown.height),
            moved(photo, &shown),
            &panels,
            &letterings,
        );
        let block = &mut self.items[index].0;
        block.float = None;
        if let Kind::Image {
            src,
            alt,
            href,
            width,
            ..
        } = &mut block.kind
        {
            *src = picture;
            *alt = description(texts.iter().map(String::as_str));
            *href = links.into_iter().next().filter(|_| single);
            *width = shown.width;
        }
        let before = chosen.iter().filter(|item| **item < index).count();
        let mut position = 0;
        self.items.retain(|_| {
            position += 1;
            !chosen.contains(&(position - 1))
        });
        Some(index - before)
    }

    fn is_over(&self, index: usize, photo: &Frame, behind: bool) -> bool {
        let (block, frame) = &self.items[index];
        let spans = spans_of(block);
        if spans.is_empty() {
            return false;
        }
        let middle = frame.y + frame.height / 2.0;
        match &block.float {
            Some(Float {
                layer: Layer::Text { .. },
                ..
            }) => photo.contains(frame.x + frame.width / 2.0, middle),
            Some(_) => false,
            None => {
                let used = spans.iter().map(text_width).sum::<f64>().min(frame.width);
                let align = match &block.kind {
                    Kind::Text { align, .. } => *align,
                    _ => Align::Left,
                };
                let center = match align {
                    Align::Left => used / 2.0,
                    Align::Center => frame.width / 2.0,
                    Align::Right => frame.width - used / 2.0,
                };
                behind && photo.contains(center, middle)
            }
        }
    }

    fn drawn(&self, chosen: &BTreeSet<usize>, photo: &Frame) -> (Vec<Panel>, Vec<Lettering>) {
        let mut panels = Vec::new();
        let mut letterings = Vec::new();
        let items: Vec<&(Block, Frame)> = chosen.iter().map(|index| &self.items[*index]).collect();
        for group in items.chunk_by(|a, b| a.0.float.is_some() && a.0.float == b.0.float) {
            let frame = moved(group[0].1, photo);
            let (ink, middle, inset) = match group[0].0.float.as_ref().map(|float| &float.layer) {
                Some(Layer::Text { panel, ink, middle }) => {
                    if let Some(color) = panel {
                        panels.push(Panel {
                            frame,
                            color: color.clone(),
                            alpha: 1.0,
                        });
                    }
                    (*ink, *middle, INSET)
                }
                _ => (INK, false, (0.0, 0.0)),
            };
            let mut bottom = frame.y + inset.1;
            let mut lines = Vec::new();
            for (block, _) in group {
                if let Some((laid, next)) = lay(
                    block,
                    frame.x + inset.0,
                    bottom,
                    frame.width - inset.0 * 2.0,
                ) {
                    lines.extend(laid);
                    bottom = next;
                }
            }
            let used = bottom - PARAGRAPH_GAP - frame.y + inset.1;
            let shift = if middle {
                ((frame.height - used) / 2.0).max(0.0)
            } else {
                0.0
            };
            letterings.extend(lines.into_iter().map(|mut line| {
                line.baseline += shift;
                for span in &mut line.spans {
                    span.color.get_or_insert_with(|| ink.to_owned());
                }
                line
            }));
        }
        (panels, letterings)
    }
}

fn spans_of(block: &Block) -> &[Span] {
    match &block.kind {
        Kind::Text { spans, .. } | Kind::Item { spans, .. } => spans,
        _ => &[],
    }
}

fn moved(frame: Frame, origin: &Frame) -> Frame {
    Frame {
        x: frame.x - origin.x,
        y: frame.y - origin.y,
        ..frame
    }
}
