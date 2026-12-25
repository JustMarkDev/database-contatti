use crate::document_layout::{
    Align, Block, Kind, Span, button_text, light, render, rgb_color, safe_href, spans_have_text,
    visible_background,
};
use crate::photo_text::{Frame, Lettering, MAX_PHOTO_CHARS, Panel, compose, description};
use base64::Engine;
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap, HashSet};

const LETTER_GAP: char = '\u{2009}';
const MAX_PAGES: usize = 40;
const MAX_FORM_DEPTH: usize = 6;
const MAX_CONTENT_BYTES: usize = 64 * 1024 * 1024;
const MAX_FONT_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = crate::email_documents::MAX_PICTURE_BYTES as usize;
const MAX_IMAGES: usize = 60;
const MAX_PIECES: usize = 200_000;
const MAX_COLUMNS: usize = 4;
const GUTTER: f64 = 14.0;
const OPAQUE: f64 = 0.9;
const VEIL: f64 = 0.3;
const MIN_PHOTO: (f64, f64) = (150.0, 60.0);
const PX_PER_PT: f64 = 4.0 / 3.0;
const BULLETS: [char; 14] = [
    '•', '●', '▪', '■', '◦', '○', '‣', '·', '➢', '✓', '✔', '\u{f0b7}', '\u{f0a7}', '\u{f0d8}',
];

type Matrix = [f64; 6];

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(matrix: &Matrix, x: f64, y: f64) -> (f64, f64) {
    (
        x * matrix[0] + y * matrix[2] + matrix[4],
        x * matrix[1] + y * matrix[3] + matrix[5],
    )
}

fn number(object: &Object) -> Option<f64> {
    match object {
        Object::Integer(value) => Some(*value as f64),
        Object::Real(value) => Some(*value),
        _ => None,
    }
}

fn numbers(objects: &[Object]) -> Vec<f64> {
    objects.iter().filter_map(number).collect()
}

fn matrix(values: &[f64]) -> Option<Matrix> {
    <[f64; 6]>::try_from(values).ok()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    left: f64,
    bottom: f64,
    right: f64,
    top: f64,
}

impl Area {
    fn of(points: &[(f64, f64)]) -> Option<Self> {
        let (x, y) = *points.first()?;
        Some(points.iter().fold(
            Self {
                left: x,
                bottom: y,
                right: x,
                top: y,
            },
            |area, (x, y)| Self {
                left: area.left.min(*x),
                bottom: area.bottom.min(*y),
                right: area.right.max(*x),
                top: area.top.max(*y),
            },
        ))
    }

    fn transformed(matrix: &Matrix, x: f64, y: f64, width: f64, height: f64) -> Self {
        let points = [
            apply(matrix, x, y),
            apply(matrix, x + width, y),
            apply(matrix, x, y + height),
            apply(matrix, x + width, y + height),
        ];
        Self::of(&points).unwrap_or(Self {
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
            top: 0.0,
        })
    }

    fn width(&self) -> f64 {
        self.right - self.left
    }

    fn height(&self) -> f64 {
        self.top - self.bottom
    }

    fn joined(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            bottom: self.bottom.min(other.bottom),
            right: self.right.max(other.right),
            top: self.top.max(other.top),
        }
    }

    fn common(&self, other: &Self) -> Option<Self> {
        let area = Self {
            left: self.left.max(other.left),
            bottom: self.bottom.max(other.bottom),
            right: self.right.min(other.right),
            top: self.top.min(other.top),
        };
        (area.right > area.left && area.top > area.bottom).then_some(area)
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.left && x <= self.right && y >= self.bottom && y <= self.top
    }
}

struct Font<'a> {
    encoding: Option<Encoding<'a>>,
    composite: bool,
    widths: HashMap<u32, f64>,
    missing: f64,
    bold: bool,
    italic: bool,
}

fn resolve<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Object> {
    document.dereference(object).ok().map(|(_, object)| object)
}

fn entry<'a>(document: &'a Document, dictionary: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    resolve(document, dictionary.get(key).ok()?)
}

fn dictionary(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

fn composite_widths(document: &Document, font: &Dictionary) -> HashMap<u32, f64> {
    let mut widths = HashMap::new();
    let Some(Object::Array(entries)) = entry(document, font, b"W") else {
        return widths;
    };
    let mut index = 0;
    while let Some(first) = entries.get(index).and_then(number) {
        match entries
            .get(index + 1)
            .and_then(|next| resolve(document, next))
        {
            Some(Object::Array(list)) => {
                for (offset, width) in numbers(list).into_iter().enumerate() {
                    widths.insert(first as u32 + offset as u32, width);
                }
                index += 2;
            }
            Some(last) => {
                let (Some(last), Some(width)) =
                    (number(last), entries.get(index + 2).and_then(number))
                else {
                    break;
                };
                for code in (first as u32)..=(last as u32).min(0xffff) {
                    widths.insert(code, width);
                }
                index += 3;
            }
            None => break,
        }
    }
    widths
}

impl<'a> Font<'a> {
    fn load(document: &'a Document, font: &'a Dictionary) -> Self {
        let composite = matches!(entry(document, font, b"Subtype"), Some(Object::Name(name)) if name == b"Type0");
        let descendant = match entry(document, font, b"DescendantFonts") {
            Some(Object::Array(fonts)) => fonts
                .first()
                .and_then(|font| resolve(document, font))
                .and_then(dictionary),
            _ => None,
        };
        let main = descendant.unwrap_or(font);
        let descriptor = entry(document, main, b"FontDescriptor").and_then(dictionary);
        let (widths, missing) = if composite {
            (
                composite_widths(document, main),
                entry(document, main, b"DW")
                    .and_then(number)
                    .unwrap_or(1000.0),
            )
        } else {
            let first = entry(document, font, b"FirstChar")
                .and_then(number)
                .unwrap_or(0.0) as u32;
            let widths = match entry(document, font, b"Widths") {
                Some(Object::Array(list)) => list
                    .iter()
                    .enumerate()
                    .filter_map(|(offset, width)| {
                        Some((first + offset as u32, number(resolve(document, width)?)?))
                    })
                    .collect(),
                _ => HashMap::new(),
            };
            let missing = descriptor
                .and_then(|descriptor| entry(document, descriptor, b"MissingWidth"))
                .and_then(number)
                .filter(|width| *width > 0.0)
                .unwrap_or(500.0);
            (widths, missing)
        };
        let name = match entry(document, font, b"BaseFont") {
            Some(Object::Name(name)) => String::from_utf8_lossy(name).to_lowercase(),
            _ => String::new(),
        };
        let weight = descriptor
            .and_then(|descriptor| entry(document, descriptor, b"FontWeight"))
            .and_then(number)
            .unwrap_or(400.0);
        let name = name.split_once('+').map_or(name.as_str(), |(_, name)| name);
        Self {
            encoding: font
                .get_font_encoding_with_limit(document, MAX_FONT_BYTES)
                .ok(),
            composite,
            widths,
            missing,
            bold: weight >= 600.0
                || ["bold", "black", "heavy"]
                    .iter()
                    .any(|part| name.contains(part)),
            italic: name.contains("italic") || name.contains("oblique"),
        }
    }

    fn text(&self, bytes: &[u8]) -> String {
        self.encoding
            .as_ref()
            .and_then(|encoding| Document::decode_text(encoding, bytes).ok())
            .unwrap_or_else(|| {
                if self.composite {
                    String::new()
                } else {
                    bytes.iter().map(|byte| char::from(*byte)).collect()
                }
            })
            .chars()
            .filter(|char| !char.is_control() || *char == '\t')
            .collect()
    }

    fn codes(&self, bytes: &[u8]) -> Vec<u32> {
        if self.composite {
            bytes
                .chunks(2)
                .map(|pair| {
                    pair.iter()
                        .fold(0, |code, byte| code << 8 | u32::from(*byte))
                })
                .collect()
        } else {
            bytes.iter().map(|byte| u32::from(*byte)).collect()
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Space {
    Device,
    Other,
}

#[derive(Clone)]
struct State {
    matrix: Matrix,
    color: Option<String>,
    space: Space,
    font: Option<Vec<u8>>,
    size: f64,
    char_space: f64,
    word_space: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    alpha: f64,
    clip: Option<Area>,
}

#[derive(Debug, Clone)]
struct Piece {
    area: Area,
    baseline: f64,
    span: Span,
    background: Option<String>,
    fills: usize,
}

struct Fill {
    area: Area,
    color: Option<String>,
    alpha: f64,
}

impl Fill {
    fn is_solid(&self) -> bool {
        self.color.is_some() && self.alpha >= OPAQUE
    }
}

#[derive(Debug, Clone)]
struct Picture {
    area: Area,
    src: String,
    id: Option<ObjectId>,
    pieces: usize,
    fills: usize,
    clip: Option<Area>,
}

impl Picture {
    fn shown(&self, page: &Area) -> Option<Area> {
        let area = self.area.common(page)?;
        match &self.clip {
            Some(clip) => area.common(clip),
            None => Some(area),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Photo {
    src: String,
    alt: String,
    href: Option<String>,
}

struct Page<'a> {
    document: &'a Document,
    pieces: Vec<Piece>,
    fills: Vec<Fill>,
    rules: Vec<Area>,
    dots: Vec<Area>,
    pictures: Vec<Picture>,
    skipped: usize,
}

fn device_color(values: &[f64]) -> Option<String> {
    match values {
        [gray] => Some(rgb_color(*gray, *gray, *gray)),
        [red, green, blue] => Some(rgb_color(*red, *green, *blue)),
        [cyan, magenta, yellow, black] => Some(rgb_color(
            (1.0 - cyan) * (1.0 - black),
            (1.0 - magenta) * (1.0 - black),
            (1.0 - yellow) * (1.0 - black),
        )),
        _ => None,
    }
}

fn components(document: &Document, space: &Object) -> Option<usize> {
    match resolve(document, space)? {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" | b"G" | b"CalGray" => Some(1),
            b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(3),
            _ => None,
        },
        Object::Array(parts) => match resolve(document, parts.first()?)? {
            Object::Name(name) if name == b"ICCBased" => {
                let profile = dictionary(resolve(document, parts.get(1)?)?)?;
                let count = number(entry(document, profile, b"N")?)? as usize;
                (count == 1 || count == 3).then_some(count)
            }
            Object::Name(name) if name == b"CalRGB" => Some(3),
            Object::Name(name) if name == b"CalGray" => Some(1),
            _ => None,
        },
        _ => None,
    }
}

fn plain(stream: &Stream) -> Option<Vec<u8>> {
    stream.get_plain_content_with_limit(MAX_CONTENT_BYTES).ok()
}

fn dimension(document: &Document, image: &Dictionary, key: &[u8]) -> Option<usize> {
    entry(document, image, key)
        .and_then(number)
        .filter(|value| (1.0..=20_000.0).contains(value))
        .map(|value| value as usize)
}

fn alpha_channel(
    document: &Document,
    image: &Dictionary,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    let Object::Stream(mask) = entry(document, image, b"SMask")? else {
        return None;
    };
    let same = dimension(document, &mask.dict, b"Width") == Some(width)
        && dimension(document, &mask.dict, b"Height") == Some(height)
        && entry(document, &mask.dict, b"BitsPerComponent").and_then(number) == Some(8.0);
    if !same
        || mask
            .filters()
            .is_ok_and(|filters| filters.contains(&b"DCTDecode".as_slice()))
    {
        return None;
    }
    plain(mask).filter(|alpha| alpha.len() >= width * height)
}

fn raster(document: &Document, stream: &Stream) -> Option<Vec<u8>> {
    let image = &stream.dict;
    let width = dimension(document, image, b"Width")?;
    let height = dimension(document, image, b"Height")?;
    if width * height > MAX_CONTENT_BYTES / 4
        || entry(document, image, b"BitsPerComponent").and_then(number) != Some(8.0)
    {
        return None;
    }
    let space = entry(document, image, b"ColorSpace")?;
    let palette = match space {
        Object::Array(parts) if matches!(parts.first(), Some(Object::Name(name)) if name == b"Indexed" || name == b"I") =>
        {
            let count = components(document, parts.get(1)?)?;
            let table = match resolve(document, parts.get(3)?)? {
                Object::String(bytes, _) => bytes.clone(),
                Object::Stream(stream) => plain(stream)?,
                _ => return None,
            };
            Some((count, table))
        }
        _ => None,
    };
    let count = match &palette {
        Some(_) => 1,
        None => components(document, space)?,
    };
    let data = plain(stream)?;
    if data.len() < width * height * count {
        return None;
    }
    let alpha = alpha_channel(document, image, width, height);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for (index, sample) in data.chunks_exact(count).take(width * height).enumerate() {
        let source = match &palette {
            Some((count, table)) => {
                let start = usize::from(sample[0]) * count;
                table.get(start..start + count)?
            }
            None => sample,
        };
        match source {
            [gray] => pixels.extend([*gray; 3]),
            [red, green, blue] => pixels.extend([*red, *green, *blue]),
            _ => return None,
        }
        pixels.push(
            alpha
                .as_ref()
                .and_then(|alpha| alpha.get(index).copied())
                .unwrap_or(255),
        );
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(out)
}

fn picture_source(document: &Document, stream: &Stream) -> Option<String> {
    let filters = stream.filters().unwrap_or_default();
    let bytes = if filters == [b"DCTDecode".as_slice()] {
        stream.content.clone()
    } else {
        raster(document, stream)?
    };
    if bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let content_type = crate::email_campaigns::sniff_image(&bytes)?;
    Some(format!(
        "data:{content_type};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

fn clipped(current: Option<Area>, paths: &[Area]) -> Option<Area> {
    let Some(path) = paths.iter().copied().reduce(|a, b| a.joined(&b)) else {
        return current;
    };
    match current {
        Some(clip) => Some(clip.common(&path).unwrap_or(clip)),
        None => Some(path),
    }
}

impl<'a> Page<'a> {
    fn resource(
        &self,
        resources: &[&'a Dictionary],
        kind: &[u8],
        name: &[u8],
    ) -> Option<&'a Object> {
        resources.iter().find_map(|resources| {
            let group = dictionary(entry(self.document, resources, kind)?)?;
            group.get(name).ok()
        })
    }

    fn space(&self, resources: &[&'a Dictionary], operands: &[Object]) -> Space {
        let Some(Object::Name(name)) = operands.first() else {
            return Space::Other;
        };
        if matches!(
            name.as_slice(),
            b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK"
        ) {
            return Space::Device;
        }
        let known = self
            .resource(resources, b"ColorSpace", name)
            .and_then(|space| components(self.document, space));
        if known.is_some() {
            Space::Device
        } else {
            Space::Other
        }
    }

    fn show(&mut self, state: &State, font: &Font, text_matrix: &mut Matrix, bytes: &[u8]) {
        let codes = font.codes(bytes);
        let advance: f64 = codes
            .iter()
            .map(|code| {
                let width = font.widths.get(code).copied().unwrap_or(font.missing);
                let word = if !font.composite && *code == 32 {
                    state.word_space
                } else {
                    0.0
                };
                (width / 1000.0 * state.size + state.char_space + word) * state.scale
            })
            .sum();
        let full = multiply(text_matrix, &state.matrix);
        *text_matrix = multiply(&[1.0, 0.0, 0.0, 1.0, advance, 0.0], text_matrix);
        let size = state.size.abs() * full[2].hypot(full[3]);
        let upright = full[1].abs() <= full[0].abs() * 0.2 && full[0] > 0.0;
        let text = font.text(bytes);
        if text.is_empty() || !upright || size < 1.0 || self.pieces.len() >= MAX_PIECES {
            return;
        }
        let (left, baseline) = apply(&full, 0.0, state.rise);
        let (right, _) = apply(&full, advance, state.rise);
        let area = Area {
            left: left.min(right),
            right: left.max(right),
            bottom: baseline - size * 0.2,
            top: baseline + size * 0.8,
        };
        let center = ((area.left + area.right) / 2.0, baseline + size * 0.3);
        let background = self
            .fills
            .iter()
            .rev()
            .find(|fill| fill.area.height() >= size * 0.9 && fill.area.contains(center.0, center.1))
            .and_then(|fill| visible_background(fill.color.clone()));
        self.pieces.push(Piece {
            area,
            baseline,
            span: Span {
                text,
                bold: font.bold,
                italic: font.italic,
                color: state.color.clone(),
                size: Some(size * PX_PER_PT),
                ..Span::default()
            },
            background,
            fills: self.fills.len(),
        });
    }

    fn picture(&mut self, state: &State, stream: &Stream, id: Option<ObjectId>) {
        let area = Area::transformed(&state.matrix, 0.0, 0.0, 1.0, 1.0);
        let mask = matches!(
            entry(self.document, &stream.dict, b"ImageMask"),
            Some(Object::Boolean(true))
        );
        if mask || area.width() < 12.0 || area.height() < 12.0 || self.pictures.len() >= MAX_IMAGES
        {
            return;
        }
        if let Some(src) = picture_source(self.document, stream) {
            self.pictures.push(Picture {
                area,
                src,
                id,
                pieces: self.pieces.len(),
                fills: self.fills.len(),
                clip: state.clip,
            });
        } else {
            self.skipped += 1;
        }
    }

    fn paint(&mut self, paths: &[Area], state: &State, stroke: bool) {
        for area in paths {
            let (width, height) = (area.width(), area.height());
            if (1.5..=8.0).contains(&width) && (width - height).abs() <= width * 0.3 {
                self.dots.push(*area);
            } else if height <= 3.0 {
                if area.width() >= 40.0 {
                    self.rules.push(*area);
                }
            } else if !stroke && area.width() > 3.0 {
                self.fills.push(Fill {
                    area: *area,
                    color: state.color.clone(),
                    alpha: state.alpha,
                });
            }
        }
    }

    fn interpret(
        &mut self,
        bytes: &[u8],
        resources: &[&'a Dictionary],
        initial: State,
        depth: usize,
    ) {
        let Ok(content) = Content::decode(bytes) else {
            return;
        };
        let document = self.document;
        let mut fonts: HashMap<Vec<u8>, Option<Font<'a>>> = HashMap::new();
        let mut state = initial;
        let mut stack: Vec<State> = Vec::new();
        let mut text_matrix = IDENTITY;
        let mut line_matrix = IDENTITY;
        let mut paths: Vec<Area> = Vec::new();
        let mut points: Vec<(f64, f64)> = Vec::new();
        let mut clipping = false;
        for operation in &content.operations {
            let operands = &operation.operands;
            let values = numbers(operands);
            let value = |index: usize| values.get(index).copied().unwrap_or(0.0);
            let next_line =
                |line: &Matrix, x: f64, y: f64| multiply(&[1.0, 0.0, 0.0, 1.0, x, y], line);
            match operation.operator.as_str() {
                "q" if stack.len() < 512 => stack.push(state.clone()),
                "Q" => {
                    if let Some(previous) = stack.pop() {
                        state = previous;
                    }
                }
                "cm" => {
                    if let Some(change) = matrix(&values) {
                        state.matrix = multiply(&change, &state.matrix);
                    }
                }
                "BT" => {
                    text_matrix = IDENTITY;
                    line_matrix = IDENTITY;
                }
                "Tf" => {
                    if let Some(Object::Name(name)) = operands.first() {
                        state.font = Some(name.clone());
                    }
                    state.size = value(0);
                }
                "gs" => {
                    if let Some(Object::Name(name)) = operands.first()
                        && let Some(alpha) = self
                            .resource(resources, b"ExtGState", name)
                            .and_then(|graphics| resolve(document, graphics))
                            .and_then(dictionary)
                            .and_then(|graphics| entry(document, graphics, b"ca"))
                            .and_then(number)
                    {
                        state.alpha = alpha;
                    }
                }
                "Tc" => state.char_space = value(0),
                "Tw" => state.word_space = value(0),
                "Tz" => state.scale = value(0) / 100.0,
                "TL" => state.leading = value(0),
                "Ts" => state.rise = value(0),
                "Td" | "TD" => {
                    if operation.operator == "TD" {
                        state.leading = -value(1);
                    }
                    line_matrix = next_line(&line_matrix, value(0), value(1));
                    text_matrix = line_matrix;
                }
                "Tm" => {
                    if let Some(next) = matrix(&values) {
                        line_matrix = next;
                        text_matrix = next;
                    }
                }
                "T*" => {
                    line_matrix = next_line(&line_matrix, 0.0, -state.leading);
                    text_matrix = line_matrix;
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if matches!(operation.operator.as_str(), "'" | "\"") {
                        if operation.operator == "\"" {
                            state.word_space = value(0);
                            state.char_space = value(1);
                        }
                        line_matrix = next_line(&line_matrix, 0.0, -state.leading);
                        text_matrix = line_matrix;
                    }
                    let Some(name) = state.font.clone() else {
                        continue;
                    };
                    if !fonts.contains_key(&name) {
                        let font = self
                            .resource(resources, b"Font", &name)
                            .and_then(|font| resolve(document, font))
                            .and_then(dictionary)
                            .map(|font| Font::load(document, font));
                        fonts.insert(name.clone(), font);
                    }
                    let Some(Some(font)) = fonts.get(&name) else {
                        continue;
                    };
                    let parts = match operands.last() {
                        Some(Object::Array(parts)) => parts.as_slice(),
                        Some(text @ Object::String(..)) => std::slice::from_ref(text),
                        _ => continue,
                    };
                    for part in parts {
                        match part {
                            Object::String(bytes, _) => {
                                self.show(&state, font, &mut text_matrix, bytes);
                            }
                            other => {
                                if let Some(shift) = number(other) {
                                    let x = -shift / 1000.0 * state.size * state.scale;
                                    text_matrix = next_line(&text_matrix, x, 0.0);
                                }
                            }
                        }
                    }
                }
                "g" | "rg" | "k" => {
                    state.space = Space::Device;
                    state.color = device_color(&values);
                }
                "cs" => {
                    state.space = self.space(resources, operands);
                    state.color = None;
                }
                "sc" | "scn" => {
                    state.color = match state.space {
                        Space::Device => device_color(&values),
                        Space::Other => None,
                    };
                }
                "re" => paths.push(Area::transformed(
                    &state.matrix,
                    value(0),
                    value(1),
                    value(2),
                    value(3),
                )),
                "m" => {
                    paths.extend(Area::of(&points));
                    points = vec![apply(&state.matrix, value(0), value(1))];
                }
                "l" | "c" | "v" | "y" => {
                    points.extend(
                        values
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pair| apply(&state.matrix, pair[0], pair[1])),
                    );
                }
                "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "S" | "s" => {
                    paths.extend(Area::of(&points));
                    points.clear();
                    let stroke = matches!(operation.operator.as_str(), "S" | "s");
                    self.paint(&paths, &state, stroke);
                    if std::mem::take(&mut clipping) {
                        state.clip = clipped(state.clip, &paths);
                    }
                    paths.clear();
                }
                "W" | "W*" => clipping = true,
                "n" => {
                    paths.extend(Area::of(&points));
                    if std::mem::take(&mut clipping) {
                        state.clip = clipped(state.clip, &paths);
                    }
                    paths.clear();
                    points.clear();
                }
                "Do" => {
                    let Some(Object::Name(name)) = operands.first() else {
                        continue;
                    };
                    let Some(object) = self.resource(resources, b"XObject", name) else {
                        continue;
                    };
                    let id = object.as_reference().ok();
                    let Some(Object::Stream(stream)) = resolve(document, object) else {
                        continue;
                    };
                    match entry(document, &stream.dict, b"Subtype") {
                        Some(Object::Name(kind)) if kind == b"Image" => {
                            self.picture(&state, stream, id);
                        }
                        Some(Object::Name(kind)) if kind == b"Form" && depth < MAX_FORM_DEPTH => {
                            let Some(bytes) = plain(stream) else {
                                continue;
                            };
                            let mut inner = state.clone();
                            if let Some(Object::Array(values)) =
                                entry(document, &stream.dict, b"Matrix")
                                && let Some(change) = matrix(&numbers(values))
                            {
                                inner.matrix = multiply(&change, &inner.matrix);
                            }
                            let own =
                                entry(document, &stream.dict, b"Resources").and_then(dictionary);
                            let nested: Vec<&Dictionary> =
                                own.into_iter().chain(resources.iter().copied()).collect();
                            self.interpret(&bytes, &nested, inner, depth + 1);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Debug, Clone)]
enum Shape {
    Line {
        spans: Vec<Span>,
        baseline: f64,
        size: f64,
        background: Option<String>,
    },
    Picture(Photo),
    Rule,
    Button {
        href: String,
        label: String,
        color: String,
        fill: String,
        behind: Option<String>,
    },
}

#[derive(Debug, Clone)]
struct Element {
    area: Area,
    content: Shape,
}

impl Element {
    fn text(&self) -> String {
        match &self.content {
            Shape::Line { spans, .. } => spans.iter().map(|span| span.text.as_str()).collect(),
            _ => String::new(),
        }
    }
}

fn line_elements(mut pieces: Vec<Piece>) -> Vec<Element> {
    pieces.sort_by(|a, b| {
        b.baseline
            .total_cmp(&a.baseline)
            .then(a.area.left.total_cmp(&b.area.left))
    });
    let mut rows: Vec<Vec<Piece>> = Vec::new();
    for piece in pieces {
        match rows.last_mut() {
            Some(row)
                if row.first().is_some_and(|first| {
                    let size = first.area.height().max(piece.area.height());
                    (first.baseline - piece.baseline).abs() <= size * 0.35
                }) =>
            {
                row.push(piece);
            }
            _ => rows.push(vec![piece]),
        }
    }
    let mut lines = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.area.left.total_cmp(&b.area.left));
        let mut current: Option<Element> = None;
        for piece in row {
            let size = piece.area.height();
            if let Some(Element {
                area,
                content:
                    Shape::Line {
                        spans,
                        size: largest,
                        background,
                        ..
                    },
            }) = current.as_mut()
            {
                let gap = piece.area.left - area.right;
                if gap <= (size.max(*largest) * 2.5).max(20.0) && *background == piece.background {
                    let spaced = spans.last().is_some_and(|last| last.text.ends_with(' '))
                        || piece.span.text.starts_with(' ');
                    if gap > size * 0.18
                        && !spaced
                        && let Some(last) = spans.last_mut()
                    {
                        let single = piece.span.text.chars().count() == 1
                            && gap <= size * 0.45
                            && last.text.chars().last().is_some_and(char::is_alphanumeric);
                        last.text.push(if single { LETTER_GAP } else { ' ' });
                    }
                    *area = area.joined(&piece.area);
                    *largest = largest.max(size);
                    match spans.last_mut() {
                        Some(last)
                            if Span {
                                text: String::new(),
                                ..last.clone()
                            } == (Span {
                                text: String::new(),
                                ..piece.span.clone()
                            }) =>
                        {
                            last.text.push_str(&piece.span.text);
                        }
                        _ => spans.push(piece.span),
                    }
                    continue;
                }
            }
            lines.extend(current.take());
            current = Some(Element {
                area: piece.area,
                content: Shape::Line {
                    baseline: piece.baseline,
                    size,
                    background: piece.background,
                    spans: vec![piece.span],
                },
            });
        }
        lines.extend(current);
    }
    lines.retain(|line| !line.text().trim().is_empty());
    for line in &mut lines {
        settle_letter_gaps(line);
    }
    lines
}

fn settle_letter_gaps(line: &mut Element) {
    let text = line.text();
    let gaps = text.matches(LETTER_GAP).count();
    if gaps == 0 {
        return;
    }
    let letters = text.chars().filter(|char| char.is_alphanumeric()).count();
    let spread = gaps >= 3 && gaps * 10 >= letters * 6;
    if let Shape::Line { spans, .. } = &mut line.content {
        for span in spans {
            span.text = span.text.replace(LETTER_GAP, if spread { "" } else { " " });
        }
    }
}

fn mark_bullets(elements: &mut [Element], dots: &[Area]) {
    for element in elements {
        let Shape::Line { spans, .. } = &mut element.content else {
            continue;
        };
        let area = element.area;
        let marked = dots.iter().any(|dot| {
            let gap = area.left - dot.right;
            let middle = (dot.top + dot.bottom) / 2.0;
            (2.0..=24.0).contains(&gap) && middle > area.bottom && middle < area.top
        });
        if marked && let Some(first) = spans.first_mut() {
            first.text.insert_str(0, "• ");
        }
    }
}

fn columns_of(band: &[Element]) -> Vec<(f64, f64)> {
    let mut intervals: Vec<(f64, f64)> = band
        .iter()
        .map(|element| (element.area.left, element.area.right))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut columns: Vec<(f64, f64)> = Vec::new();
    for (left, right) in intervals {
        match columns.last_mut() {
            Some(last) if left - last.1 < GUTTER => last.1 = last.1.max(right),
            _ => columns.push((left, right)),
        }
    }
    columns
}

fn bands(mut elements: Vec<Element>) -> Vec<Vec<Element>> {
    elements.sort_by(|a, b| {
        b.area
            .top
            .total_cmp(&a.area.top)
            .then(a.area.left.total_cmp(&b.area.left))
    });
    let mut bands: Vec<(f64, Vec<Element>)> = Vec::new();
    for element in elements {
        let middle = (element.area.top + element.area.bottom) / 2.0;
        match bands.last_mut() {
            Some((bottom, band)) if middle > *bottom => {
                *bottom = bottom.min(element.area.bottom);
                band.push(element);
            }
            _ => bands.push((element.area.bottom, vec![element])),
        }
    }
    bands.into_iter().map(|(_, band)| band).collect()
}

fn compatible(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
    a.len() == b.len()
        && a.windows(2).zip(b.windows(2)).all(|(first, second)| {
            let left = first[0].1.max(second[0].1);
            let right = first[1].0.min(second[1].0);
            right - left >= GUTTER
        })
}

fn starts_with_number(text: &str) -> bool {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    (1..=3).contains(&digits)
        && text[digits..]
            .strip_prefix(['.', ')'])
            .is_some_and(|rest| rest.starts_with(' '))
}

fn without_bullet(spans: &[Span]) -> Option<Vec<Span>> {
    let mut spans = spans.to_vec();
    let first = spans.first_mut()?;
    let text = first.text.trim_start();
    let marker = text.chars().next()?;
    let rest = &text[marker.len_utf8()..];
    let dash = matches!(marker, '-' | '–' | '—') && rest.starts_with(' ');
    if !dash && !BULLETS.contains(&marker) {
        return None;
    }
    first.text = rest.trim_start().to_owned();
    if first.text.is_empty() {
        spans.remove(0);
        if let Some(next) = spans.first_mut() {
            next.text = next.text.trim_start().to_owned();
        }
    }
    spans_have_text(&spans).then_some(spans)
}

fn line_align(area: &Area, bounds: (f64, f64)) -> Align {
    let width = bounds.1 - bounds.0;
    let before = area.left - bounds.0;
    let after = bounds.1 - area.right;
    if before > width * 0.04 && (before - after).abs() <= width * 0.04 {
        Align::Center
    } else if before > width * 0.2 && after <= width * 0.03 {
        Align::Right
    } else {
        Align::Left
    }
}

struct Open {
    block: Block,
    area: Area,
    baseline: f64,
    size: f64,
    left: f64,
}

fn block_spans(block: &mut Block) -> Option<&mut Vec<Span>> {
    match &mut block.kind {
        Kind::Text { spans, .. } | Kind::Item { spans, .. } => Some(spans),
        _ => None,
    }
}

fn join_line(spans: &mut Vec<Span>, next: Vec<Span>, full: bool) {
    if !full {
        spans.push(Span {
            text: "\n".to_owned(),
            ..spans.last().cloned().unwrap_or_default()
        });
        spans.extend(next);
        return;
    }
    let lowercase = next
        .first()
        .and_then(|span| span.text.chars().next())
        .is_some_and(char::is_lowercase);
    if let Some(last) = spans.last_mut() {
        let text = last.text.trim_end().to_owned();
        let hyphenated = text
            .strip_suffix(['-', '\u{ad}'])
            .filter(|rest| lowercase && rest.ends_with(char::is_alphabetic));
        last.text = match hyphenated {
            Some(rest) => rest.to_owned(),
            None => format!("{text} "),
        };
    }
    spans.extend(next);
}

fn flow(elements: Vec<Element>, bounds: (f64, f64), limit: f64) -> Vec<Block> {
    let width = bounds.1 - bounds.0;
    let mut blocks: Vec<Block> = Vec::new();
    let mut open: Option<Open> = None;
    for element in elements {
        let align = line_align(&element.area, bounds);
        let (spans, baseline, size, background) = match element.content {
            Shape::Line {
                spans,
                baseline,
                size,
                background,
            } => (spans, baseline, size, background),
            Shape::Picture(Photo { src, alt, href }) => {
                blocks.extend(open.take().map(|open| open.block));
                blocks.push(Block::new(Kind::Image {
                    src,
                    alt,
                    href,
                    width: if element.area.width() >= width * 0.85 && width > 200.0 {
                        600.0
                    } else {
                        element.area.width() * PX_PER_PT
                    },
                    align,
                }));
                continue;
            }
            Shape::Rule => {
                blocks.extend(open.take().map(|open| open.block));
                blocks.push(Block::new(Kind::Rule));
                continue;
            }
            Shape::Button {
                href,
                label,
                color,
                fill,
                behind,
            } => {
                blocks.extend(open.take().map(|open| open.block));
                blocks.push(
                    Block::new(Kind::Button {
                        href,
                        label,
                        color,
                        fill,
                        align,
                    })
                    .on(behind.as_ref()),
                );
                continue;
            }
        };
        let text: String = spans.iter().map(|span| span.text.as_str()).collect();
        let bullet = without_bullet(&spans);
        if bullet.is_none()
            && !starts_with_number(text.trim_start())
            && let Some(current) = open.as_mut()
        {
            let distance = current.baseline - baseline;
            let same = (current.size - size).abs() <= size * 0.08
                && current.block.background == background
                && distance <= size * 1.75;
            let item = matches!(current.block.kind, Kind::Item { .. });
            let block_align = match &current.block.kind {
                Kind::Text { align, .. } => *align,
                _ => Align::Left,
            };
            let first_word = text
                .split_whitespace()
                .next()
                .map_or(0, |word| word.chars().count());
            let room = limit - current.area.right;
            let full = room <= first_word as f64 * size * 0.6 + size;
            let fits = if item {
                element.area.left > current.left + size * 0.3
            } else {
                block_align == align || full && block_align == Align::Left
            };
            if same && fits {
                if let Some(target) = block_spans(&mut current.block) {
                    join_line(target, spans, full);
                }
                current.baseline = baseline;
                current.area = element.area;
                continue;
            }
        }
        blocks.extend(open.take().map(|open| open.block));
        let kind = match bullet {
            Some(spans) => Kind::Item {
                ordered: false,
                spans,
            },
            None => Kind::Text {
                level: 0,
                align,
                spans,
            },
        };
        open = Some(Open {
            block: Block::new(kind).on(background.as_ref()),
            left: element.area.left,
            area: element.area,
            baseline,
            size,
        });
    }
    blocks.extend(open.map(|open| open.block));
    blocks
}

fn column_blocks(group: Vec<Vec<Element>>, bounds: (f64, f64)) -> Vec<Block> {
    let mut intervals = columns_of(group.first().map(Vec::as_slice).unwrap_or_default());
    for band in &group {
        if columns_of(band).len() != intervals.len() {
            continue;
        }
        for (own, other) in intervals.iter_mut().zip(columns_of(band)) {
            *own = (own.0.min(other.0), own.1.max(other.1));
        }
    }
    let rows = group.len();
    let picture = group
        .iter()
        .flatten()
        .any(|element| matches!(element.content, Shape::Picture(_)));
    if rows == 1 && !picture || intervals.len() > MAX_COLUMNS {
        return group
            .into_iter()
            .flat_map(|mut band| {
                band.sort_by(|a, b| a.area.left.total_cmp(&b.area.left));
                let mut joined: Vec<Element> = Vec::new();
                for element in band {
                    if let Some(Element {
                        area,
                        content:
                            Shape::Line {
                                spans, background, ..
                            },
                    }) = joined.last_mut()
                        && let Shape::Line {
                            spans: next,
                            background: other,
                            ..
                        } = &element.content
                        && background == other
                    {
                        if let Some(last) = spans.last_mut() {
                            last.text.push_str("  ");
                        }
                        spans.extend(next.iter().cloned());
                        *area = area.joined(&element.area);
                    } else {
                        joined.push(element);
                    }
                }
                flow(joined, bounds, bounds.1)
            })
            .collect();
    }
    let mut columns: Vec<Vec<Element>> = vec![Vec::new(); intervals.len()];
    for element in group.into_iter().flatten() {
        let index = intervals
            .iter()
            .rposition(|(left, _)| element.area.left >= *left - 1.0)
            .unwrap_or(0);
        columns[index].push(element);
    }
    let columns: Vec<Vec<Block>> = columns
        .into_iter()
        .enumerate()
        .map(|(index, elements)| {
            let limit = intervals
                .get(index + 1)
                .map_or(bounds.1, |next| next.0 - GUTTER);
            flow(elements, intervals[index], limit.max(intervals[index].1))
        })
        .collect();
    let first = columns
        .iter()
        .flatten()
        .find(|block| !matches!(block.kind, Kind::Image { .. } | Kind::Rule))
        .and_then(|block| block.background.clone());
    let shared = first.filter(|first| {
        columns
            .iter()
            .flatten()
            .filter(|block| !matches!(block.kind, Kind::Image { .. } | Kind::Rule))
            .all(|block| block.background.as_ref() == Some(first))
    });
    vec![Block::new(Kind::Columns(columns)).on(shared.as_ref())]
}

fn continues_column(group: &[Vec<Element>], band: &[Element]) -> bool {
    let ([element], Some(first), Some(last)) = (band, group.first(), group.last()) else {
        return false;
    };
    let Shape::Line { size, .. } = &element.content else {
        return false;
    };
    let columns = columns_of(first);
    last.iter().any(|above| {
        let Shape::Line { size: other, .. } = &above.content else {
            return false;
        };
        let gap = above.area.bottom - element.area.top;
        let next = columns
            .iter()
            .map(|column| column.0)
            .find(|left| *left > above.area.left + GUTTER)
            .unwrap_or(f64::MAX);
        (above.area.left - element.area.left).abs() <= 2.0
            && (size - other).abs() <= size * 0.08
            && gap <= size * 0.9
            && element.area.right < next
    })
}

fn page_color(fills: &[Fill], page: &Area) -> Option<String> {
    fills
        .iter()
        .rev()
        .find(|fill| {
            let width = fill.area.right.min(page.right) - fill.area.left.max(page.left);
            let height = fill.area.top.min(page.top) - fill.area.bottom.max(page.bottom);
            width >= page.width() * 0.95 && height >= page.height() * 0.9
        })
        .and_then(|fill| visible_background(fill.color.clone()))
}

fn mark_buttons(elements: &mut [Element], fills: &[Fill], page: &Area) {
    for element in elements {
        let Shape::Line {
            spans,
            baseline,
            size,
            background: Some(fill),
        } = &element.content
        else {
            continue;
        };
        let Some(href) = spans
            .iter()
            .find_map(|span| span.href.as_deref())
            .and_then(safe_href)
        else {
            continue;
        };
        if spans
            .iter()
            .any(|span| span.href.as_ref() != Some(&href) && !span.text.trim().is_empty())
        {
            continue;
        }
        let center = (
            (element.area.left + element.area.right) / 2.0,
            baseline + size * 0.3,
        );
        let mut under = fills.iter().rev().filter(|fill| {
            fill.area.height() >= size * 0.9 && fill.area.contains(center.0, center.1)
        });
        let framed = under.next().is_some_and(|fill| {
            fill.area.height() <= size * 5.0 && fill.area.width() <= page.width() * 0.6
        });
        let behind = under
            .map(|below| visible_background(below.color.clone()))
            .find(|below| below.as_ref() != Some(fill))
            .flatten();
        if !framed {
            continue;
        }
        element.content = Shape::Button {
            href,
            label: element.text().trim().to_owned(),
            color: button_text(spans.first().and_then(|span| span.color.as_ref()), fill),
            fill: fill.clone(),
            behind,
        };
    }
}

fn page_blocks(elements: Vec<Element>, page: Area) -> Vec<Block> {
    let Some(area) = elements
        .iter()
        .map(|element| element.area)
        .reduce(|a, b| a.joined(&b))
    else {
        return Vec::new();
    };
    let margin = (area.left - page.left).max(0.0);
    let wrapped = elements
        .iter()
        .filter(|element| {
            matches!(element.content, Shape::Line { .. })
                && element.area.right >= area.right - area.width() * 0.06
        })
        .count();
    let right = if wrapped >= 3 {
        area.right
    } else {
        area.right.max(page.right - margin)
    };
    let bounds = (area.left, right);
    let mut blocks = Vec::new();
    let mut single: Vec<Element> = Vec::new();
    let mut group: Vec<Vec<Element>> = Vec::new();
    for band in bands(elements) {
        let columns = columns_of(&band);
        if columns.len() < 2 {
            if continues_column(&group, &band) {
                group.push(band);
                continue;
            }
            if !group.is_empty() {
                blocks.extend(column_blocks(std::mem::take(&mut group), bounds));
            }
            single.extend(band);
            continue;
        }
        if !single.is_empty() {
            blocks.extend(flow(std::mem::take(&mut single), bounds, bounds.1));
        }
        if group
            .first()
            .is_some_and(|first| !compatible(&columns_of(first), &columns))
        {
            blocks.extend(column_blocks(std::mem::take(&mut group), bounds));
        }
        group.push(band);
    }
    if !group.is_empty() {
        blocks.extend(column_blocks(group, bounds));
    }
    blocks.extend(flow(single, bounds, bounds.1));
    blocks
}

fn page_links(document: &Document, page: ObjectId) -> Vec<(Area, String)> {
    document
        .get_page_annotations(page)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|annotation| {
            let action = dictionary(entry(document, annotation, b"A")?)?;
            let Object::String(target, _) = entry(document, action, b"URI")? else {
                return None;
            };
            let href = safe_href(&String::from_utf8_lossy(target))?;
            let Object::Array(rect) = entry(document, annotation, b"Rect")? else {
                return None;
            };
            let [x0, y0, x1, y1] = numbers(rect)[..] else {
                return None;
            };
            Some((Area::of(&[(x0, y0), (x1, y1)])?, href))
        })
        .collect()
}

fn page_area(document: &Document, page: ObjectId) -> Area {
    let mut node = document.get_dictionary(page).ok();
    for _ in 0..16 {
        let Some(current) = node else {
            break;
        };
        if let Some(Object::Array(values)) = entry(document, current, b"MediaBox") {
            let values: Vec<f64> = values
                .iter()
                .filter_map(|value| number(resolve(document, value)?))
                .collect();
            if let [x0, y0, x1, y1] = values[..]
                && let Some(area) = Area::of(&[(x0, y0), (x1, y1)])
            {
                return area;
            }
        }
        node = entry(document, current, b"Parent").and_then(dictionary);
    }
    Area {
        left: 0.0,
        bottom: 0.0,
        right: 595.0,
        top: 842.0,
    }
}

fn is_page_number(text: &str) -> bool {
    let rest: String = text
        .to_lowercase()
        .replace("pagina", "")
        .replace("pag.", "")
        .replace("page", "")
        .split_whitespace()
        .filter(|word| !matches!(*word, "di" | "of" | "/" | "-" | "–" | "|"))
        .collect();
    text.chars().any(|char| char.is_ascii_digit())
        && rest.len() <= 7
        && rest
            .chars()
            .all(|char| char.is_ascii_digit() || matches!(char, '/' | '-'))
}

fn covers(picture: &Picture, page: &Area) -> bool {
    picture
        .shown(page)
        .is_some_and(|shown| shown.width() * shown.height() >= page.width() * page.height() * 0.8)
}

fn letter_photos(page: &mut Page, area: &Area, repeated: &HashSet<ObjectId>) -> Vec<Element> {
    let mut lettered = Vec::new();
    let mut pictures = Vec::new();
    for picture in std::mem::take(&mut page.pictures) {
        let template =
            covers(&picture, area) && picture.id.is_some_and(|id| repeated.contains(&id));
        let photo = if template {
            None
        } else {
            letter_photo(&mut page.pieces, &page.fills, &picture, area)
        };
        match photo {
            Some(element) => lettered.push(element),
            None => pictures.push(picture),
        }
    }
    page.pictures = pictures;
    lettered
}

fn letter_photo(
    pieces: &mut Vec<Piece>,
    fills: &[Fill],
    picture: &Picture,
    page: &Area,
) -> Option<Element> {
    let shown = picture.shown(page)?;
    if shown.width() < MIN_PHOTO.0 || shown.height() < MIN_PHOTO.1 {
        return None;
    }
    let center = |piece: &Piece| {
        (
            (piece.area.left + piece.area.right) / 2.0,
            piece.baseline + piece.area.height() * 0.3,
        )
    };
    let above = |index: usize, piece: &Piece| {
        let (x, y) = center(piece);
        index >= picture.pieces && shown.contains(x, y)
    };
    let hrefs: HashSet<String> = pieces
        .iter()
        .enumerate()
        .filter(|(index, piece)| above(*index, piece))
        .filter_map(|(_, piece)| piece.span.href.clone())
        .collect();
    let single = hrefs.len() == 1;
    let covered = |piece: &Piece| {
        let (x, y) = center(piece);
        fills
            .iter()
            .take(piece.fills)
            .skip(picture.fills)
            .any(|fill| fill.is_solid() && fill.area.contains(x, y))
    };
    let chosen: Vec<bool> = pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| {
            above(index, piece)
                && match piece.span.href {
                    Some(_) => single,
                    None => !covered(piece),
                }
        })
        .collect();
    let chars: usize = pieces
        .iter()
        .zip(&chosen)
        .filter(|(_, chosen)| **chosen)
        .map(|(piece, _)| piece.span.text.trim().chars().count())
        .sum();
    if chars == 0 || chars > MAX_PHOTO_CHARS {
        return None;
    }
    let mut picked = Vec::new();
    let mut left = Vec::new();
    for (index, piece) in std::mem::take(pieces).into_iter().enumerate() {
        if chosen[index] {
            picked.push(piece);
        } else {
            left.push(piece);
        }
    }
    let frame = |area: &Area| Frame {
        x: (area.left - shown.left) * PX_PER_PT,
        y: (shown.top - area.top) * PX_PER_PT,
        width: area.width() * PX_PER_PT,
        height: area.height() * PX_PER_PT,
    };
    let light_text = picked.iter().any(|piece| {
        visible_background(piece.span.color.clone()).is_none() && piece.span.color.is_some()
    });
    let panels: Vec<Panel> = fills
        .iter()
        .skip(picture.fills)
        .filter(|fill| fill.area.common(&shown).is_some())
        .filter(|fill| {
            !fill.is_solid()
                || !left.iter().any(|piece| {
                    let (x, y) = center(piece);
                    fill.area.contains(x, y)
                })
        })
        .filter_map(|fill| {
            let (color, alpha) = match &fill.color {
                Some(color) => (color.clone(), fill.alpha),
                None if light_text => ("#000000".to_owned(), VEIL),
                None => return None,
            };
            Some(Panel {
                frame: frame(&fill.area),
                color,
                alpha,
            })
        })
        .collect();
    let letterings: Vec<Lettering> = picked
        .iter()
        .map(|piece| Lettering {
            x: (piece.area.left - shown.left) * PX_PER_PT,
            baseline: (shown.top - piece.baseline) * PX_PER_PT,
            width: Some(piece.area.width() * PX_PER_PT),
            align: Align::Left,
            spans: vec![piece.span.clone()],
        })
        .collect();
    let src = compose(
        &picture.src,
        (shown.width() * PX_PER_PT, shown.height() * PX_PER_PT),
        frame(&picture.area),
        &panels,
        &letterings,
    );
    *pieces = left;
    let lines: Vec<String> = line_elements(picked).iter().map(Element::text).collect();
    Some(Element {
        area: shown,
        content: Shape::Picture(Photo {
            src,
            alt: description(lines.iter().map(String::as_str)),
            href: hrefs.into_iter().next().filter(|_| single),
        }),
    })
}

fn read_page(document: &Document, id: ObjectId) -> Option<Page<'_>> {
    let bytes = document
        .get_page_content_with_limit(id, MAX_CONTENT_BYTES)
        .ok()?;
    let (own, inherited) = document.get_page_resources(id).ok()?;
    let resources: Vec<&Dictionary> = own
        .into_iter()
        .chain(
            inherited
                .iter()
                .filter_map(|id| document.get_dictionary(*id).ok()),
        )
        .collect();
    let mut page = Page {
        document,
        pieces: Vec::new(),
        fills: Vec::new(),
        rules: Vec::new(),
        dots: Vec::new(),
        pictures: Vec::new(),
        skipped: 0,
    };
    page.interpret(
        &bytes,
        &resources,
        State {
            matrix: IDENTITY,
            color: Some("#000000".to_owned()),
            space: Space::Device,
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            alpha: 1.0,
            clip: None,
        },
        0,
    );
    for (link, href) in page_links(document, id) {
        for piece in &mut page.pieces {
            let center = (piece.area.left + piece.area.right) / 2.0;
            if link.contains(center, piece.baseline + piece.area.height() * 0.3) {
                piece.span.href = Some(href.clone());
            }
        }
    }
    Some(page)
}

fn page_elements(
    mut page: Page,
    area: Area,
    repeated: &HashSet<ObjectId>,
    seen_text: &mut HashSet<String>,
    seen_pictures: &mut BTreeMap<ObjectId, usize>,
) -> (Vec<Element>, Option<String>) {
    let lettered = letter_photos(&mut page, &area, repeated);
    let margin = area.height() * 0.1;
    let edge = |own: &Area| own.bottom >= area.top - margin || own.top <= area.bottom + margin;
    let has_text = !page.pieces.is_empty() || !lettered.is_empty();
    let mut elements = line_elements(page.pieces);
    mark_bullets(&mut elements, &page.dots);
    elements.retain(|element| {
        if !edge(&element.area) {
            return true;
        }
        let text = element.text();
        !is_page_number(text.trim()) && seen_text.insert(text.trim().to_owned())
    });
    mark_buttons(&mut elements, &page.fills, &area);
    let color = page_color(&page.fills, &area);
    for picture in page.pictures {
        if covers(&picture, &area) && has_text {
            continue;
        }
        if let Some(id) = picture.id {
            let count = seen_pictures.entry(id).or_default();
            *count += 1;
            if *count > 1 && edge(&picture.area) {
                continue;
            }
        }
        elements.push(Element {
            area: picture.area,
            content: Shape::Picture(Photo {
                src: picture.src,
                alt: String::new(),
                href: None,
            }),
        });
    }
    elements.extend(lettered);
    let rules: Vec<Area> = page
        .rules
        .into_iter()
        .filter(|rule| rule.width() >= area.width() * 0.5)
        .collect();
    if rules.len() <= 3 {
        elements.extend(rules.into_iter().map(|area| Element {
            area,
            content: Shape::Rule,
        }));
    }
    (elements, color)
}

fn continue_paragraph(blocks: &mut [Block], next: &mut Vec<Block>) {
    let Some(last) = blocks.last_mut() else {
        return;
    };
    let Some(first) = next.first() else {
        return;
    };
    let (Kind::Text { spans, .. } | Kind::Item { spans, .. }, Kind::Text { spans: added, .. }) =
        (&mut last.kind, &first.kind)
    else {
        return;
    };
    let ended = spans
        .last()
        .and_then(|span| span.text.trim_end().chars().last())
        .is_none_or(|char| !char.is_alphanumeric() && char != ',' && char != '-');
    let continues = added
        .first()
        .and_then(|span| span.text.trim_start().chars().next())
        .is_some_and(char::is_lowercase);
    let same_size = spans.last().and_then(|span| span.size).map(f64::round)
        == added.first().and_then(|span| span.size).map(f64::round);
    if ended || !continues || !same_size || last.background != first.background {
        return;
    }
    join_line(spans, added.clone(), true);
    next.remove(0);
}

pub(crate) fn pdf_layout(bytes: &[u8]) -> Result<(String, usize), String> {
    let document = Document::load_mem(bytes).map_err(|error| error.to_string())?;
    if document.is_encrypted() {
        return Err("PDF protetto da password".to_owned());
    }
    let mut seen_text = HashSet::new();
    let mut seen_pictures = BTreeMap::new();
    let mut blocks: Vec<Block> = Vec::new();
    let pages: Vec<(Page, Area)> = document
        .get_pages()
        .into_values()
        .take(MAX_PAGES)
        .filter_map(|id| Some((read_page(&document, id)?, page_area(&document, id))))
        .collect();
    let mut backdrops = HashSet::new();
    let mut repeated = HashSet::new();
    for (page, area) in &pages {
        let ids: HashSet<ObjectId> = page
            .pictures
            .iter()
            .filter(|picture| covers(picture, area))
            .filter_map(|picture| picture.id)
            .collect();
        for id in ids {
            if !backdrops.insert(id) {
                repeated.insert(id);
            }
        }
    }
    let mut skipped = 0;
    for (page, area) in pages {
        skipped += page.skipped;
        let (elements, color) =
            page_elements(page, area, &repeated, &mut seen_text, &mut seen_pictures);
        let mut next = light(page_blocks(elements, area), color.as_ref());
        continue_paragraph(&mut blocks, &mut next);
        blocks.extend(next);
    }
    let html = render(blocks).ok_or("PDF senza testo (immagini)")?;
    Ok((html, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    fn pdf_html(bytes: &[u8]) -> Result<String, String> {
        pdf_layout(bytes).map(|(html, _)| html)
    }

    fn pdf(contents: &[&str]) -> Vec<u8> {
        let mut document = Document::with_version("1.5");
        let pages = document.new_object_id();
        let font = |name: &str| {
            dictionary! {
                "Type" => "Font",
                "Subtype" => "Type1",
                "BaseFont" => name,
                "Encoding" => "WinAnsiEncoding",
            }
        };
        let regular = document.add_object(font("Helvetica"));
        let bold = document.add_object(font("Helvetica-Bold"));
        let image = document.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => 2,
                "Height" => 1,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
            },
            vec![255, 0, 0, 0, 0, 255],
        ));
        let kids: Vec<Object> = contents
            .iter()
            .map(|content| {
                let content =
                    document.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
                document
                    .add_object(dictionary! {
                        "Type" => "Page",
                        "Parent" => pages,
                        "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()],
                        "Contents" => content,
                        "Resources" => dictionary! {
                            "Font" => dictionary! { "F1" => regular, "F2" => bold },
                            "XObject" => dictionary! { "Im" => image },
                        },
                    })
                    .into()
            })
            .collect();
        let count = kids.len() as i64;
        document.objects.insert(
            pages,
            dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
        );
        let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        document.trailer.set("Root", catalog);
        let mut out = Vec::new();
        document.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn pdf_keeps_colored_titles_boxes_lists_and_images() {
        let html = pdf_html(&pdf(&["\
            0.75 0 0 rg BT /F2 28 Tf 60 720 Td (Proposta) Tj ET \
            0 g BT /F1 12 Tf 60 680 Td (Una riga di testo abbastanza lunga da arrivare davvero fino al margine destro,) Tj 0 -15 Td (che continua qui sotto.) Tj ET \
            BT /F1 12 Tf 60 630 Td (\\225 Primo punto) Tj 0 -16 Td (\\225 Secondo punto) Tj ET \
            0.12 0.22 0.39 rg 60 540 400 40 re f 1 g BT /F1 12 Tf 80 555 Td (Riquadro) Tj ET \
            q 100 0 0 50 60 450 cm /Im Do Q"]))
        .unwrap();
        assert!(
            html.starts_with("<h1 style=\"color:#bf0000;font-size:37px\">Proposta</h1>"),
            "{html}"
        );
        assert!(
            html.contains("margine destro, che continua qui sotto.</p>"),
            "{html}"
        );
        assert!(
            html.contains("<li>Primo punto</li><li>Secondo punto</li></ul>"),
            "{html}"
        );
        assert!(html.contains("<section style=\"background-color:#1f3863;padding:16px 24px\"><p style=\"color:#ffffff;"), "{html}");
        assert!(html.contains("<img src=\"data:image/png;base64,"), "{html}");
    }

    #[test]
    fn pdf_reads_side_by_side_text_as_columns() {
        let html = pdf_html(&pdf(&["\
            BT /F1 12 Tf 60 700 Td (Sinistra uno) Tj 0 -15 Td (sinistra due) Tj ET \
            BT /F1 12 Tf 330 700 Td (Destra uno) Tj 0 -15 Td (destra due) Tj ET"]))
        .unwrap();
        assert!(
            html.starts_with("<div data-columns=\"2\"><div data-column>"),
            "{html}"
        );
        assert!(
            html.find("sinistra due") < html.find("Destra uno"),
            "{html}"
        );
    }

    #[test]
    fn pdf_bullets_drawn_as_shapes_become_a_list() {
        let html = pdf_html(&pdf(&["\
            50 703 m 52 706 l 54 703 l 52 702 l f 50 687 4 4 re f \
            BT /F1 12 Tf 62 700 Td (Primo) Tj 0 -16 Td (Secondo) Tj ET"]))
        .unwrap();
        assert!(html.contains("<li>Primo</li><li>Secondo</li>"), "{html}");
        let html = pdf_html(&pdf(&["\
            BT /F1 12 Tf 60 700 Td (Mattina) Tj 0 -15 Td (ore 9) Tj ET \
            BT /F1 12 Tf 330 700 Td (Sera) Tj 0 -15 Td (ore 21) Tj ET"]))
        .unwrap();
        assert!(html.contains("Mattina<br>ore 9"), "{html}");
        assert!(html.contains("Sera<br>ore 21"), "{html}");
    }

    #[test]
    fn pdf_drops_page_numbers_and_repeated_headers() {
        let page = |number: usize| {
            format!(
                "BT /F1 9 Tf 60 780 Td (Teatro Esempio) Tj ET BT /F1 12 Tf 60 500 Td (Corpo {number}) Tj ET BT /F1 9 Tf 280 20 Td (Pagina {number} di 2) Tj ET"
            )
        };
        let html = pdf_html(&pdf(&[&page(1), &page(2)])).unwrap();
        assert_eq!(html.matches("Teatro Esempio").count(), 1, "{html}");
        assert!(
            html.contains("Corpo 1") && html.contains("Corpo 2"),
            "{html}"
        );
        assert!(!html.contains("Pagina"), "{html}");
    }

    #[test]
    fn letters_drawn_one_by_one_stay_words() {
        let piece = |text: &str, left: f64, width: f64| Piece {
            area: Area {
                left,
                right: left + width,
                bottom: 0.0,
                top: 10.0,
            },
            baseline: 2.0,
            span: Span {
                text: text.to_owned(),
                ..Span::default()
            },
            background: None,
            fills: 0,
        };
        let spread = "ARTE 27"
            .chars()
            .enumerate()
            .map(|(index, char)| piece(&char.to_string(), index as f64 * 9.0, 6.5))
            .collect();
        assert_eq!(line_elements(spread)[0].text(), "ARTE 27");
        let words = vec![
            piece("Vieni", 0.0, 25.0),
            piece("a", 28.0, 5.0),
            piece("scuola", 36.0, 30.0),
        ];
        assert_eq!(line_elements(words)[0].text(), "Vieni a scuola");
    }

    #[test]
    fn a_dark_pdf_page_becomes_a_light_email() {
        let html = pdf_html(&pdf(&[
            "0.05 0.05 0.05 rg 0 0 600 800 re f 1 1 1 rg BT /F1 14 Tf 72 700 Td (Testo chiaro su fondo scuro) Tj ET",
        ]))
        .unwrap();
        assert!(!html.contains("<section"), "{html}");
        assert!(!html.contains("#ffffff"), "{html}");
        assert!(html.contains("Testo chiaro su fondo scuro"), "{html}");
    }

    fn drawn(html: &str) -> String {
        let start = html.find("base64,").unwrap() + 7;
        let data = html[start..].split('"').next().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn a_title_over_a_pdf_photo_is_drawn_on_it() {
        let html = pdf_html(&pdf(&["\
            q 500 0 0 300 50 450 cm /Im Do Q 1 g BT /F2 40 Tf 80 600 Td (Festa) Tj ET \
            0 g BT /F1 12 Tf 60 400 Td (Testo sotto la foto) Tj ET"]))
        .unwrap();
        assert!(
            html.starts_with("<img src=\"data:image/svg+xml;base64,"),
            "{html}"
        );
        assert!(html.contains("alt=\"Festa\" width=\"100%\""), "{html}");
        assert!(!html.contains(">Festa<"), "{html}");
        assert!(html.contains("Testo sotto la foto</p>"), "{html}");
        let svg = drawn(&html);
        assert!(
            svg.contains(">Festa</tspan>") && svg.contains("<image "),
            "{svg}"
        );
        assert!(
            svg.contains("fill=\"#ffffff\" font-weight=\"700\""),
            "{svg}"
        );
    }

    #[test]
    fn a_cropped_photo_under_a_gradient_keeps_its_title() {
        let html = pdf_html(&pdf(&["\
            q 50 500 400 200 re W n q 400 0 0 600 50 300 cm /Im Do Q \
            /Pattern cs /P1 scn 50 500 400 200 re f Q 1 g BT /F2 40 Tf 80 600 Td (Festa) Tj ET \
            0 g BT /F1 12 Tf 60 400 Td (Testo sotto la foto) Tj ET"]))
        .unwrap();
        assert!(html.contains("alt=\"Festa\""), "{html}");
        let svg = drawn(&html);
        assert!(svg.contains("viewBox=\"0 0 533.33 266.67\""), "{svg}");
        assert!(svg.contains("fill-opacity=\"0.30\""), "{svg}");
    }

    #[test]
    fn a_full_page_photo_with_a_title_is_kept_but_a_template_is_not() {
        let page = |title: &str| {
            format!("q 600 0 0 800 0 0 cm /Im Do Q 1 g BT /F2 40 Tf 80 600 Td ({title}) Tj ET")
        };
        let one = pdf_html(&pdf(&[&page("Copertina")])).unwrap();
        assert!(one.contains("alt=\"Copertina\""), "{one}");
        let many = pdf_html(&pdf(&[&page("Uno"), &page("Due")])).unwrap();
        assert!(!many.contains("<img"), "{many}");
        assert!(many.contains("Uno") && many.contains("Due"), "{many}");
    }

    #[test]
    fn pdf_without_text_is_an_error() {
        assert!(pdf_html(&pdf(&[""])).is_err());
        assert!(pdf_html(b"non un pdf").is_err());
    }
}
