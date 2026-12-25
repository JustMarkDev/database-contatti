use crate::document_layout::{
    Align, Block, Kind, Span, hex_color, light, render, spans_have_text, visible_background,
};
use crate::photo_text::{Float, Flow, Frame, Layer, Sheet};
use base64::Engine;
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::io::{Cursor, Read};

const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = crate::email_documents::MAX_PICTURE_BYTES;
const MAX_IMAGES: usize = 60;
const MAX_DEPTH: usize = 160;
const MAX_STYLE_DEPTH: usize = 20;
const MAX_COLUMNS: usize = 4;
const EMU_PER_PX: f64 = 9525.0;
const TWIPS_PER_PX: f64 = 15.0;

type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

#[derive(Debug, Default)]
struct Node {
    name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

impl Node {
    fn open(event: &BytesStart) -> Self {
        Self {
            name: local(event.name().as_ref()).to_owned(),
            attributes: event
                .attributes()
                .flatten()
                .map(|attribute| {
                    let value = quick_xml::escape::unescape(&attribute.value)
                        .map(|value| value.into_owned())
                        .unwrap_or_default();
                    (local(attribute.key.as_ref()).to_owned(), value)
                })
                .collect(),
            ..Self::default()
        }
    }

    fn parse(xml: &str) -> Result<Self, String> {
        let mut reader = quick_xml::Reader::from_str(xml);
        let mut stack = vec![Self::default()];
        loop {
            match reader.read_event() {
                Ok(Event::Start(event)) => {
                    if stack.len() >= MAX_DEPTH {
                        return Err("DOCX troppo annidato".to_owned());
                    }
                    stack.push(Self::open(&event));
                }
                Ok(Event::Empty(event)) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(Self::open(&event));
                    }
                }
                Ok(Event::End(_)) => {
                    if stack.len() > 1
                        && let Some(node) = stack.pop()
                        && let Some(parent) = stack.last_mut()
                    {
                        parent.children.push(node);
                    }
                }
                Ok(Event::Text(event)) => {
                    if let Some(node) = stack.last_mut() {
                        node.text.push_str(event.as_ref());
                    }
                }
                Ok(Event::CData(event)) => {
                    if let Some(node) = stack.last_mut() {
                        node.text.push_str(event.as_ref());
                    }
                }
                Ok(Event::GeneralRef(event)) => {
                    let entity = format!("&{};", event.as_ref() as &str);
                    if let Some(node) = stack.last_mut()
                        && let Ok(text) = quick_xml::escape::unescape(&entity)
                    {
                        node.text.push_str(&text);
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(error) => return Err(format!("DOCX non leggibile: {error}")),
            }
        }
        Ok(stack.swap_remove(0))
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    fn path(&self, names: &[&str]) -> Option<&Node> {
        names.iter().try_fold(self, |node, name| node.child(name))
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn value(&self) -> Option<&str> {
        self.attribute("val")
    }

    fn outside<'a>(&'a self, name: &str, barrier: &str, out: &mut Vec<&'a Node>) {
        for child in &self.children {
            if child.name == name {
                out.push(child);
            } else if child.name != barrier {
                child.outside(name, barrier, out);
            }
        }
    }

    fn find(&self, name: &str) -> Option<&Node> {
        self.children.iter().find_map(|child| {
            if child.name == name {
                Some(child)
            } else {
                child.find(name)
            }
        })
    }
}

#[derive(Debug, Clone, Default)]
struct Props {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    caps: Option<bool>,
    hidden: Option<bool>,
    color: Option<Option<String>>,
    size: Option<f64>,
    align: Option<Align>,
    background: Option<Option<String>>,
    level: Option<u8>,
    list: Option<String>,
    list_level: Option<String>,
}

fn toggle(node: Option<&Node>) -> Option<bool> {
    node.map(|node| !matches!(node.value(), Some("0" | "false" | "none" | "off")))
}

fn shading(node: Option<&Node>) -> Option<Option<String>> {
    node.map(|node| visible_background(node.attribute("fill").and_then(hex_color)))
}

impl Props {
    fn over(self, base: &Props) -> Props {
        Props {
            bold: self.bold.or(base.bold),
            italic: self.italic.or(base.italic),
            underline: self.underline.or(base.underline),
            strike: self.strike.or(base.strike),
            caps: self.caps.or(base.caps),
            hidden: self.hidden.or(base.hidden),
            color: self.color.or_else(|| base.color.clone()),
            size: self.size.or(base.size),
            align: self.align.or(base.align),
            background: self.background.or_else(|| base.background.clone()),
            level: self.level.or(base.level),
            list: self.list.or_else(|| base.list.clone()),
            list_level: self.list_level.or_else(|| base.list_level.clone()),
        }
    }

    fn run(node: Option<&Node>) -> Props {
        let Some(node) = node else {
            return Props::default();
        };
        Props {
            bold: toggle(node.child("b")),
            italic: toggle(node.child("i")),
            underline: toggle(node.child("u")),
            strike: toggle(node.child("strike")),
            caps: toggle(node.child("caps")),
            hidden: toggle(node.child("vanish")),
            background: node.child("shd").map(|node| shading(Some(node)).flatten()),
            color: node
                .child("color")
                .map(|color| color.value().and_then(hex_color)),
            size: node
                .child("sz")
                .and_then(Node::value)
                .and_then(|value| value.parse::<f64>().ok())
                .map(|half_points| half_points / 2.0 * 4.0 / 3.0),
            ..Props::default()
        }
    }

    fn paragraph(node: Option<&Node>) -> Props {
        let Some(node) = node else {
            return Props::default();
        };
        Props {
            align: node
                .child("jc")
                .and_then(Node::value)
                .map(|value| match value {
                    "center" => Align::Center,
                    "right" | "end" => Align::Right,
                    _ => Align::Left,
                }),
            background: shading(node.child("shd")),
            level: node
                .child("outlineLvl")
                .and_then(Node::value)
                .and_then(|value| value.parse::<u8>().ok())
                .map(|level| if level < 3 { level + 1 } else { 0 }),
            list: node
                .path(&["numPr", "numId"])
                .and_then(Node::value)
                .map(str::to_owned),
            list_level: node
                .path(&["numPr", "ilvl"])
                .and_then(Node::value)
                .map(str::to_owned),
            ..Props::default()
        }
    }
}

fn heading_from_name(name: &str) -> Option<u8> {
    match name.trim().to_lowercase().as_str() {
        "title" | "titolo" | "heading 1" => Some(1),
        "subtitle" | "sottotitolo" | "heading 2" => Some(2),
        "heading 3" | "heading 4" | "heading 5" | "heading 6" => Some(3),
        _ => None,
    }
}

struct Reader<'a> {
    archive: Archive<'a>,
    styles: HashMap<String, Node>,
    defaults: Props,
    default_paragraph: Option<String>,
    lists: HashMap<(String, String), bool>,
    theme: HashMap<String, String>,
    relations: HashMap<String, (String, String)>,
    images: usize,
    skipped: usize,
    sheet: Sheet,
    new_page: bool,
}

fn read_xml(archive: &mut Archive, name: &str) -> Result<Option<Node>, String> {
    let Ok(entry) = archive.by_name(name) else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    entry
        .take(MAX_XML_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("DOCX non leggibile: {error}"))?;
    if bytes.len() as u64 > MAX_XML_BYTES {
        return Err("DOCX troppo grande".to_owned());
    }
    Node::parse(&String::from_utf8_lossy(&bytes)).map(Some)
}

fn relations(
    archive: &mut Archive,
    name: &str,
) -> Result<HashMap<String, (String, String)>, String> {
    let Some(root) = read_xml(archive, name)? else {
        return Ok(HashMap::new());
    };
    Ok(root
        .child("Relationships")
        .into_iter()
        .flat_map(|node| &node.children)
        .filter_map(|relation| {
            Some((
                relation.attribute("Id")?.to_owned(),
                (
                    relation.attribute("Target")?.to_owned(),
                    relation.attribute("Type").unwrap_or_default().to_owned(),
                ),
            ))
        })
        .collect())
}

fn part_name(target: &str) -> String {
    match target.strip_prefix('/') {
        Some(absolute) => absolute.to_owned(),
        None => format!("word/{}", target.trim_start_matches("./")),
    }
}

fn list_kinds(numbering: Option<&Node>) -> HashMap<(String, String), bool> {
    let mut kinds = HashMap::new();
    let Some(root) = numbering.and_then(|node| node.child("numbering")) else {
        return kinds;
    };
    for number in root.children.iter().filter(|node| node.name == "num") {
        let Some(id) = number.attribute("numId") else {
            continue;
        };
        let target = number.child("abstractNumId").and_then(Node::value);
        let Some(definition) = root
            .children
            .iter()
            .find(|node| node.name == "abstractNum" && node.attribute("abstractNumId") == target)
        else {
            continue;
        };
        for level in definition.children.iter().filter(|node| node.name == "lvl") {
            let format = level.child("numFmt").and_then(Node::value);
            if let Some(index) = level.attribute("ilvl")
                && format != Some("none")
            {
                kinds.insert((id.to_owned(), index.to_owned()), format != Some("bullet"));
            }
        }
    }
    kinds
}

fn theme_colors(theme: Option<&Node>) -> HashMap<String, String> {
    let mut colors: HashMap<String, String> = theme
        .and_then(|node| node.find("clrScheme"))
        .into_iter()
        .flat_map(|scheme| &scheme.children)
        .filter_map(|entry| {
            let color = entry.children.first()?;
            let value = color.attribute("lastClr").or_else(|| color.value())?;
            Some((entry.name.clone(), hex_color(value)?))
        })
        .collect();
    for (alias, name) in [
        ("tx1", "dk1"),
        ("bg1", "lt1"),
        ("tx2", "dk2"),
        ("bg2", "lt2"),
    ] {
        if let Some(color) = colors.get(name).cloned() {
            colors.insert(alias.to_owned(), color);
        }
    }
    colors
}

#[derive(Default)]
struct Field {
    pending: Option<String>,
    active: Option<String>,
}

struct Paragraph {
    props: Props,
    spans: Vec<Span>,
    blocks: Vec<Block>,
    field: Field,
    shade: Option<Option<String>>,
}

impl Paragraph {
    fn flush(&mut self, ordered: Option<bool>) {
        let spans = std::mem::take(&mut self.spans);
        let shade = self.shade.take().flatten();
        if !spans_have_text(&spans) {
            return;
        }
        let background = shade.or_else(|| self.props.background.clone().flatten());
        let level = self.props.level.unwrap_or(0);
        let kind = match ordered {
            Some(ordered) if level == 0 => Kind::Item { ordered, spans },
            _ => Kind::Text {
                level,
                align: self.props.align.unwrap_or_default(),
                spans,
            },
        };
        self.blocks.push(Block::new(kind).on(background.as_ref()));
    }
}

fn hyperlink_target(instruction: &str) -> Option<String> {
    let rest = instruction.trim().strip_prefix("HYPERLINK")?;
    rest.split('"').nth(1).map(str::to_owned)
}

fn inside(group: &Node, shape: &Node, frame: Frame) -> Option<Frame> {
    let pair = |node: &Node, name: &str, keys: [&str; 2]| {
        let node = node.child(name)?;
        let value = |key: &str| node.attribute(key)?.parse::<f64>().ok();
        Some((value(keys[0])?, value(keys[1])?))
    };
    let whole = group.path(&["grpSpPr", "xfrm"])?;
    let own = shape.path(&["spPr", "xfrm"])?;
    let origin = pair(whole, "chOff", ["x", "y"])?;
    let space = pair(whole, "chExt", ["cx", "cy"])?;
    let offset = pair(own, "off", ["x", "y"])?;
    let size = pair(own, "ext", ["cx", "cy"])?;
    let (across, down) = (
        frame.width / space.0.max(1.0),
        frame.height / space.1.max(1.0),
    );
    Some(Frame {
        x: frame.x + (offset.0 - origin.0) * across,
        y: frame.y + (offset.1 - origin.1) * down,
        width: size.0 * across,
        height: size.1 * down,
    })
}

fn sheet(body: &Node) -> Sheet {
    let section = body.find("sectPr");
    let size = |part: &str, name: &str, usual: f64| {
        section
            .and_then(|section| section.child(part))
            .and_then(|node| node.attribute(name))
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(usual)
            / TWIPS_PER_PX
    };
    Sheet {
        width: size("pgSz", "w", 11906.0),
        height: size("pgSz", "h", 16838.0),
        left: size("pgMar", "left", 1134.0),
        top: size("pgMar", "top", 1134.0),
        right: size("pgMar", "right", 1134.0),
        bottom: size("pgMar", "bottom", 1134.0),
    }
}

impl Reader<'_> {
    fn style(&self, id: &str, depth: usize) -> Props {
        let Some(node) = self.styles.get(id).filter(|_| depth < MAX_STYLE_DEPTH) else {
            return Props::default();
        };
        let base = node
            .child("basedOn")
            .and_then(Node::value)
            .map(|parent| self.style(parent, depth + 1))
            .unwrap_or_default();
        let mut own = Props::run(node.child("rPr")).over(&Props::paragraph(node.child("pPr")));
        if let Some(level) = node
            .child("name")
            .and_then(Node::value)
            .and_then(heading_from_name)
        {
            own.level = Some(level);
        }
        own.over(&base)
    }

    fn list_kind(&self, props: &Props) -> Option<bool> {
        let list = props.list.clone()?;
        let level = props.list_level.clone().unwrap_or_else(|| "0".to_owned());
        self.lists.get(&(list, level)).copied()
    }

    fn solid_fill(&self, shape: &Node) -> Option<String> {
        let fill = shape.find("spPr")?.child("solidFill")?.children.first()?;
        if !fill.children.is_empty() {
            return None;
        }
        let value = fill.value()?;
        visible_background(match fill.name.as_str() {
            "srgbClr" => hex_color(value),
            "schemeClr" => self.theme.get(value).cloned(),
            _ => None,
        })
    }

    fn image(&mut self, relation: &str) -> Option<String> {
        if self.images >= MAX_IMAGES {
            return None;
        }
        let target = self.relations.get(relation)?.0.clone();
        let entry = self.archive.by_name(&part_name(&target)).ok()?;
        let mut bytes = Vec::new();
        entry
            .take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return None;
        }
        let content_type = crate::email_documents::picture_type(&bytes)?;
        self.images += 1;
        Some(format!(
            "data:{content_type};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ))
    }

    fn placement(&self, drawing: &Node) -> Option<(Frame, bool)> {
        let extent = drawing.find("extent")?;
        let size = |name: &str| {
            extent
                .attribute(name)
                .and_then(|value| value.parse::<f64>().ok())
                .map(|emu| emu / EMU_PER_PX)
        };
        let (width, height) = (size("cx")?, size("cy")?);
        let Some(anchor) = drawing.find("anchor") else {
            return Some((
                Frame {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height,
                },
                false,
            ));
        };
        let sheet = &self.sheet;
        let place = |name: &str, page: (f64, f64), text: f64, size: f64| {
            let node = anchor.child(name)?;
            let from = node.attribute("relativeFrom").unwrap_or_default();
            let (start, space) = if from == "page" {
                (-page.0, page.1)
            } else {
                (0.0, text)
            };
            let offset = node
                .child("posOffset")
                .and_then(|node| node.text.trim().parse::<f64>().ok())
                .map(|emu| emu / EMU_PER_PX);
            let aligned = match node.child("align").map(|node| node.text.trim()) {
                Some("center") => (space - size) / 2.0,
                Some("right" | "bottom" | "outside") => space - size,
                _ => 0.0,
            };
            Some((
                start + offset.unwrap_or(aligned),
                !matches!(from, "paragraph" | "line"),
            ))
        };
        let (x, _) = place(
            "positionH",
            (sheet.left, sheet.width),
            sheet.text_width(),
            width,
        )?;
        let (y, from_page) = place(
            "positionV",
            (sheet.top, sheet.height),
            sheet.text_height(),
            height,
        )?;
        Some((
            Frame {
                x,
                y,
                width,
                height,
            },
            from_page,
        ))
    }

    fn text_layer(&self, shape: &Node) -> Layer {
        let light = shape
            .path(&["style", "fontRef"])
            .and_then(|font| font.children.first())
            .and_then(Node::value)
            .is_some_and(|value| matches!(value, "lt1" | "bg1"));
        Layer::Text {
            panel: self.solid_fill(shape),
            ink: if light { "#ffffff" } else { "#000000" },
            middle: shape
                .child("bodyPr")
                .and_then(|body| body.attribute("anchor"))
                == Some("ctr"),
        }
    }

    fn drawing(&mut self, node: &Node, paragraph: &mut Paragraph, ordered: Option<bool>) {
        let behind = node
            .find("anchor")
            .and_then(|anchor| anchor.attribute("behindDoc"))
            == Some("1");
        let placement = self.placement(node);
        let group = node.find("wgp");
        let float = |shape: Option<&Node>, layer: Layer| {
            let (frame, from_page) = placement?;
            let frame = match group {
                Some(group) => inside(group, shape?, frame)?,
                None => frame,
            };
            Some(Float {
                frame,
                from_page,
                layer,
            })
        };
        let mut shapes = Vec::new();
        node.outside("pic", "txbxContent", &mut shapes);
        let mut pictures = Vec::new();
        node.outside("blip", "txbxContent", &mut pictures);
        if pictures.is_empty() {
            node.outside("imagedata", "txbxContent", &mut pictures);
        }
        if shapes.len() != pictures.len() {
            shapes.clear();
        }
        let extent = node
            .find("extent")
            .and_then(|extent| extent.attribute("cx"))
            .and_then(|value| value.parse::<f64>().ok())
            .map_or(600.0, |emu| emu / EMU_PER_PX);
        let width = extent / pictures.len().max(1) as f64;
        let alt = node
            .find("docPr")
            .and_then(|properties| properties.attribute("descr"))
            .unwrap_or_default();
        if width >= 12.0 {
            for (index, picture) in pictures.into_iter().enumerate() {
                let Some(src) = picture
                    .attribute("embed")
                    .or_else(|| picture.attribute("id"))
                    .and_then(|relation| self.image(relation))
                else {
                    self.skipped += 1;
                    continue;
                };
                paragraph.flush(ordered);
                let background = paragraph.props.background.clone().flatten();
                let place = float(shapes.get(index).copied(), Layer::Photo { behind });
                paragraph.blocks.push(
                    Block::new(Kind::Image {
                        src,
                        alt: alt.to_owned(),
                        width: place.as_ref().map_or(width, |place| place.frame.width),
                        align: paragraph.props.align.unwrap_or_default(),
                        href: None,
                    })
                    .on(background.as_ref())
                    .floating(place),
                );
            }
        }
        let mut boxes = Vec::new();
        node.outside("txbxContent", "txbxContent", &mut boxes);
        let mut shapes = Vec::new();
        node.outside("wsp", "txbxContent", &mut shapes);
        shapes.retain(|shape| shape.find("txbxContent").is_some());
        if shapes.len() != boxes.len() {
            shapes.clear();
        }
        let background = if boxes.len() == 1 {
            self.solid_fill(node)
        } else {
            None
        };
        for (index, content) in boxes.into_iter().enumerate() {
            paragraph.flush(ordered);
            let place = shapes
                .get(index)
                .and_then(|shape| float(Some(shape), self.text_layer(shape)));
            let inner = self.blocks(content);
            paragraph.blocks.extend(
                inner
                    .into_iter()
                    .map(|block| block.on(background.as_ref()).floating(place.clone())),
            );
        }
    }

    fn run(
        &mut self,
        node: &Node,
        href: Option<&String>,
        paragraph: &mut Paragraph,
        ordered: Option<bool>,
    ) {
        let properties = node.child("rPr");
        let style = properties
            .and_then(|node| node.child("rStyle"))
            .and_then(Node::value)
            .map(|id| self.style(id, 0))
            .unwrap_or_default();
        let own = Props::run(properties).over(&style);
        let shade = own.background.clone().flatten();
        let props = own.over(&paragraph.props);
        let hidden = props.hidden.unwrap_or(false);
        for child in &node.children {
            let text = match child.name.as_str() {
                "t" if !hidden => {
                    if props.caps.unwrap_or(false) {
                        child.text.to_uppercase()
                    } else {
                        child.text.clone()
                    }
                }
                "tab" => " ".to_owned(),
                "br" if child
                    .attribute("type")
                    .is_none_or(|kind| kind == "textWrapping") =>
                {
                    "\n".to_owned()
                }
                "br" | "lastRenderedPageBreak" => {
                    self.new_page = true;
                    continue;
                }
                "cr" => "\n".to_owned(),
                "noBreakHyphen" => "-".to_owned(),
                "instrText" => {
                    if let Some(target) = hyperlink_target(&child.text) {
                        paragraph.field.pending = Some(target);
                    }
                    continue;
                }
                "fldChar" => {
                    match child.attribute("fldCharType") {
                        Some("separate") => {
                            paragraph.field.active = paragraph.field.pending.take();
                        }
                        Some("end") => paragraph.field.active = None,
                        _ => {}
                    }
                    continue;
                }
                "drawing" | "pict" | "object" => {
                    self.drawing(child, paragraph, ordered);
                    continue;
                }
                "AlternateContent" => {
                    if let Some(choice) = child.child("Choice").or_else(|| child.child("Fallback"))
                    {
                        self.drawing(choice, paragraph, ordered);
                    }
                    continue;
                }
                _ => continue,
            };
            let href = href.cloned().or_else(|| paragraph.field.active.clone());
            if !text.trim().is_empty() {
                match &paragraph.shade {
                    Some(known) if *known != shade => paragraph.shade = Some(None),
                    Some(_) => {}
                    None => paragraph.shade = Some(shade.clone()),
                }
            }
            paragraph.spans.push(Span {
                text: text.replace(['\r', '\u{ad}'], ""),
                bold: props.bold.unwrap_or(false),
                italic: props.italic.unwrap_or(false),
                underline: props.underline.unwrap_or(false),
                strike: props.strike.unwrap_or(false),
                color: props.color.clone().flatten(),
                size: Some(props.size.unwrap_or(40.0 / 3.0)),
                href,
            });
        }
    }

    fn inline(
        &mut self,
        node: &Node,
        href: Option<&String>,
        paragraph: &mut Paragraph,
        ordered: Option<bool>,
    ) {
        for child in &node.children {
            match child.name.as_str() {
                "r" => self.run(child, href, paragraph, ordered),
                "hyperlink" => {
                    let target = child
                        .attribute("id")
                        .and_then(|id| self.relations.get(id))
                        .map(|(target, _)| target.clone());
                    self.inline(child, target.as_ref().or(href), paragraph, ordered);
                }
                "ins" | "smartTag" | "sdt" | "sdtContent" | "fldSimple" | "moveTo" => {
                    self.inline(child, href, paragraph, ordered);
                }
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, node: &Node) -> Vec<Block> {
        let properties = node.child("pPr");
        let style_id = properties
            .and_then(|node| node.child("pStyle"))
            .and_then(Node::value)
            .map(str::to_owned)
            .or_else(|| self.default_paragraph.clone());
        let style = style_id
            .map(|id| self.style(&id, 0))
            .unwrap_or_default()
            .over(&self.defaults);
        let props = Props::paragraph(properties).over(&style);
        let ordered = self.list_kind(&props);
        let mut paragraph = Paragraph {
            props,
            spans: Vec::new(),
            blocks: Vec::new(),
            field: Field::default(),
            shade: None,
        };
        self.inline(node, None, &mut paragraph, ordered);
        paragraph.flush(ordered);
        let mut blocks = paragraph.blocks;
        let border = |side: &str| {
            properties
                .and_then(|node| node.path(&["pBdr", side]))
                .and_then(Node::value)
                .is_some_and(|value| !matches!(value, "none" | "nil"))
        };
        if border("top") && !border("left") {
            blocks.insert(0, Block::new(Kind::Rule));
        }
        if border("bottom") && !border("left") {
            blocks.push(Block::new(Kind::Rule));
        }
        blocks
    }

    fn row(&mut self, row: &Node) -> Vec<Block> {
        let mut cells: Vec<(Vec<Block>, Option<String>)> = Vec::new();
        for cell in row.children.iter().filter(|node| node.name == "tc") {
            let background = shading(cell.path(&["tcPr", "shd"])).flatten();
            let blocks = self.blocks(cell);
            cells.push((blocks, background));
        }
        let filled = cells
            .iter()
            .filter(|(blocks, _)| !blocks.is_empty())
            .count();
        if filled <= 1 {
            return cells
                .into_iter()
                .flat_map(|(blocks, background)| {
                    blocks
                        .into_iter()
                        .map(move |block| block.on(background.as_ref()))
                })
                .collect();
        }
        if cells.len() > MAX_COLUMNS {
            let mut spans: Vec<Span> = Vec::new();
            for (blocks, _) in cells {
                for block in blocks {
                    if let Kind::Text { spans: text, .. } | Kind::Item { spans: text, .. } =
                        block.kind
                    {
                        if let Some(first) = text.first().filter(|_| !spans.is_empty()) {
                            spans.push(Span {
                                text: " · ".to_owned(),
                                size: first.size,
                                ..Span::default()
                            });
                        }
                        spans.extend(text);
                    }
                }
            }
            return vec![Block::paragraph(Align::Left, spans)];
        }
        let shared = cells
            .first()
            .and_then(|(_, background)| background.clone())
            .filter(|first| {
                cells
                    .iter()
                    .all(|(_, background)| background.as_ref() == Some(first))
            });
        let columns = cells
            .into_iter()
            .map(|(blocks, background)| {
                blocks
                    .into_iter()
                    .flat_map(|block| match block.kind {
                        Kind::Columns(inner) => inner.into_iter().flatten().collect(),
                        _ => vec![block],
                    })
                    .map(|block| block.on(background.as_ref()))
                    .collect()
            })
            .collect();
        vec![Block::new(Kind::Columns(columns)).on(shared.as_ref())]
    }

    fn blocks(&mut self, node: &Node) -> Vec<Block> {
        let mut flow = Flow::new(self.sheet);
        for child in &node.children {
            match child.name.as_str() {
                "p" => {
                    self.new_page = false;
                    let blocks = self.paragraph(child);
                    flow.add(blocks, self.new_page);
                }
                "tbl" => {
                    for row in child.children.iter().filter(|node| node.name == "tr") {
                        flow.add(self.row(row), false);
                    }
                }
                "sdt" | "sdtContent" | "ins" | "customXml" => {
                    flow.add(self.blocks(child), false);
                }
                _ => {}
            }
        }
        flow.finish()
    }

    fn header(&mut self, body: &Node) -> Result<Vec<Block>, String> {
        let Some(section) = body.find("sectPr") else {
            return Ok(Vec::new());
        };
        let wanted = if toggle(section.child("titlePg")).unwrap_or(false) {
            "first"
        } else {
            "default"
        };
        let Some(target) = section
            .children
            .iter()
            .find(|node| node.name == "headerReference" && node.attribute("type") == Some(wanted))
            .and_then(|node| node.attribute("id"))
            .and_then(|id| self.relations.get(id))
            .map(|(target, _)| part_name(target))
        else {
            return Ok(Vec::new());
        };
        let Some(root) = read_xml(&mut self.archive, &target)? else {
            return Ok(Vec::new());
        };
        let relation_file = match target.rsplit_once('/') {
            Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
            None => format!("_rels/{target}.rels"),
        };
        let own = relations(&mut self.archive, &relation_file)?;
        let previous = std::mem::replace(&mut self.relations, own);
        let blocks = root
            .child("hdr")
            .map(|header| self.blocks(header))
            .unwrap_or_default();
        self.relations = previous;
        Ok(blocks)
    }
}

pub(crate) fn docx_layout(bytes: &[u8]) -> Result<(String, usize), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("DOCX non leggibile: {error}"))?;
    let document = read_xml(&mut archive, "word/document.xml")?
        .ok_or("DOCX non valido: manca word/document.xml")?;
    let styles = read_xml(&mut archive, "word/styles.xml")?;
    let numbering = read_xml(&mut archive, "word/numbering.xml")?;
    let theme = read_xml(&mut archive, "word/theme/theme1.xml")?;
    let relations = relations(&mut archive, "word/_rels/document.xml.rels")?;
    let colored = read_xml(&mut archive, "word/settings.xml")?
        .as_ref()
        .and_then(|root| root.path(&["settings", "displayBackgroundShape"]))
        .is_some_and(|node| toggle(Some(node)).unwrap_or(false));
    let page = document
        .path(&["document", "background"])
        .filter(|_| colored)
        .and_then(|node| visible_background(node.attribute("color").and_then(hex_color)));
    let mut defaults = Props::default();
    let mut default_paragraph = None;
    let mut style_nodes = HashMap::new();
    if let Some(mut root) = styles
        && let Some(index) = root.children.iter().position(|node| node.name == "styles")
    {
        let root = root.children.swap_remove(index);
        defaults = Props::run(root.path(&["docDefaults", "rPrDefault", "rPr"]));
        for node in root.children {
            if node.name != "style" {
                continue;
            }
            let Some(id) = node.attribute("styleId").map(str::to_owned) else {
                continue;
            };
            if node.attribute("type") == Some("paragraph")
                && matches!(node.attribute("default"), Some("1" | "true"))
            {
                default_paragraph = Some(id.clone());
            }
            style_nodes.insert(id, node);
        }
    }
    let body = document
        .path(&["document", "body"])
        .ok_or("DOCX non valido: manca il testo")?;
    let mut reader = Reader {
        archive,
        styles: style_nodes,
        defaults,
        default_paragraph,
        lists: list_kinds(numbering.as_ref()),
        theme: theme_colors(theme.as_ref()),
        relations,
        images: 0,
        skipped: 0,
        sheet: sheet(body),
        new_page: false,
    };
    let mut blocks = reader.header(body)?;
    blocks.extend(reader.blocks(body));
    let html = render(light(blocks, page.as_ref())).ok_or("Il DOCX non contiene testo")?;
    Ok((html, reader.skipped))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    fn docx_html(bytes: &[u8]) -> Result<String, String> {
        docx_layout(bytes).map(|(html, _)| html)
    }

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    pub(crate) fn docx(body: &str) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
        let files = [
            (
                "word/document.xml",
                format!("<w:document><w:body>{body}</w:body></w:document>").into_bytes(),
            ),
            (
                "word/styles.xml",
                br#"<w:styles><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="24"/></w:rPr></w:rPrDefault></w:docDefaults>
                <w:style w:type="paragraph" w:default="1" w:styleId="Normale"><w:name w:val="Normal"/></w:style>
                <w:style w:type="paragraph" w:styleId="Titolo1"><w:name w:val="heading 1"/><w:basedOn w:val="Normale"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:b/><w:color w:val="C00000"/><w:sz w:val="48"/></w:rPr></w:style></w:styles>"#
                    .to_vec(),
            ),
            (
                "word/numbering.xml",
                br#"<w:numbering><w:abstractNum w:abstractNumId="4"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="4"/></w:num></w:numbering>"#
                    .to_vec(),
            ),
            (
                "word/_rels/document.xml.rels",
                br#"<Relationships><Relationship Id="rId1" Type="image" Target="media/a.png"/><Relationship Id="rId2" Type="hyperlink" Target="https://example.org/?a=1&amp;b=2"/></Relationships>"#
                    .to_vec(),
            ),
            (
                "word/media/a.png",
                base64::engine::general_purpose::STANDARD.decode(PNG).unwrap(),
            ),
        ];
        for (name, content) in files {
            writer.start_file(name, options).unwrap();
            writer.write_all(&content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn docx_keeps_titles_colors_lists_links_and_images() {
        let html = docx_html(&docx(
            r#"<w:p><w:pPr><w:pStyle w:val="Titolo1"/></w:pPr><w:r><w:t>Proposta &amp; programma</w:t></w:r></w:p>
            <w:p><w:r><w:t xml:space="preserve">Testo </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>forte</w:t></w:r><w:hyperlink r:id="rId2"><w:r><w:t xml:space="preserve"> sito</w:t></w:r></w:hyperlink></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Primo</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Secondo</w:t></w:r></w:p>
            <w:p><w:pPr><w:shd w:fill="1F3864"/></w:pPr><w:r><w:rPr><w:color w:val="FFFFFF"/></w:rPr><w:t>Riquadro</w:t></w:r></w:p>
            <w:p><w:r><w:drawing><wp:inline><wp:extent cx="1905000" cy="100"/><wp:docPr descr="Logo"/><a:blip r:embed="rId1"/></wp:inline></w:drawing></w:r></w:p>"#,
        ))
        .unwrap();
        assert!(
            html.starts_with(
                "<h1 align=\"center\" style=\"color:#c00000;font-size:32px\">Proposta &amp; programma</h1>"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "Testo <strong>forte</strong><a href=\"https://example.org/?a=1&amp;b=2\"> sito</a>"
            ),
            "{html}"
        );
        assert!(
            html.contains("<li>Primo</li><li>Secondo</li></ul>"),
            "{html}"
        );
        assert!(html.contains("<section style=\"background-color:#1f3864;padding:16px 24px\"><p style=\"color:#ffffff;font-size:16px\">Riquadro</p></section>"), "{html}");
        assert!(html.contains("alt=\"Logo\" width=\"200\">"), "{html}");
    }

    #[test]
    fn docx_tables_become_columns_and_text_boxes_are_read_once() {
        let html = docx_html(&docx(
            r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Sinistra</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Destra</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:r><mc:AlternateContent><mc:Choice><w:drawing><wps:spPr><a:solidFill><a:srgbClr val="FFF2CC"/></a:solidFill></wps:spPr><w:txbxContent><w:p><w:r><w:t>Casella</w:t></w:r></w:p></w:txbxContent></w:drawing></mc:Choice><mc:Fallback><w:pict><w:txbxContent><w:p><w:r><w:t>Casella</w:t></w:r></w:p></w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#,
        ))
        .unwrap();
        assert!(
            html.starts_with("<div data-columns=\"2\"><div data-column><p"),
            "{html}"
        );
        assert_eq!(html.matches("Casella").count(), 1, "{html}");
        assert!(html.contains("background-color:#fff2cc"), "{html}");
    }

    fn drawn(html: &str) -> String {
        let start = html.find("data:image/svg+xml;base64,").unwrap() + 26;
        let data = html[start..].split('"').next().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap();
        String::from_utf8(bytes).unwrap()
    }

    const PHOTO: &str = r#"<w:drawing><wp:anchor behindDoc="1"><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="5715000" cy="1905000"/><wp:docPr descr="Foto"/><pic:pic><a:blip r:embed="rId1"/></pic:pic></wp:anchor></w:drawing>"#;

    #[test]
    fn a_title_written_over_a_word_photo_is_drawn_on_it() {
        let empty = "<w:p/>".repeat(8);
        let html = docx_html(&docx(&format!(
            r#"<w:p><w:r>{PHOTO}</w:r><w:r><w:rPr><w:sz w:val="72"/><w:color w:val="FFFFFF"/></w:rPr><w:t>Festa</w:t></w:r></w:p>{empty}<w:p><w:r><w:t>Testo sotto la foto</w:t></w:r></w:p>"#
        )))
        .unwrap();
        assert!(html.starts_with("<img src=\"data:image/svg+xml"), "{html}");
        assert!(html.contains("alt=\"Festa\" width=\"100%\""), "{html}");
        assert!(!html.contains(">Festa<"), "{html}");
        assert!(html.contains("Testo sotto la foto</p>"), "{html}");
        assert!(drawn(&html).contains(">Festa</tspan>"), "{html}");
    }

    #[test]
    fn a_text_box_over_a_word_photo_is_drawn_on_it() {
        let label = r#"<w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="column"><wp:posOffset>952500</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>476250</wp:posOffset></wp:positionV><wp:extent cx="2857500" cy="952500"/><wps:wsp><wps:style><a:fontRef><a:schemeClr val="lt1"/></a:fontRef></wps:style><wps:txbx><w:txbxContent><w:p><w:r><w:t>Mostra</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr anchor="ctr"/></wps:wsp></wp:anchor></w:drawing>"#;
        let html = docx_html(&docx(&format!(
            "<w:p><w:r>{}</w:r><w:r>{label}</w:r></w:p><w:p><w:r><w:t>Corpo</w:t></w:r></w:p>",
            PHOTO.replace("behindDoc=\"1\"", "behindDoc=\"0\"")
        )))
        .unwrap();
        assert!(html.contains("alt=\"Mostra\""), "{html}");
        assert!(html.contains("Corpo</p>"), "{html}");
        let svg = drawn(&html);
        assert!(svg.contains("fill=\"#ffffff\">Mostra</tspan>"), "{svg}");
        assert!(svg.contains("x=\"109.60\""), "{svg}");
    }

    #[test]
    fn docx_without_text_is_an_error() {
        assert!(docx_html(&docx("<w:p/>")).is_err());
        assert!(docx_html(b"non uno zip").is_err());
    }
}
