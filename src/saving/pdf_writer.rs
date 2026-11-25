//! A small, dependency-free PDF writer for [`Document`] export. Mirrors the
//! role of the Python `saving/pdf_writer.py`, but is an independent
//! implementation: it lays out the document (title/date/time, outline runs with
//! list markers, tables, images, attachments, hyperlinks) and emits a valid PDF
//! on `std` only (standard Helvetica fonts, JPEG `DCTDecode` and RGB-PNG
//! `FlateDecode`-with-predictor image XObjects, and `/URI` link annotations).
//!
//! The semantic [`PdfManifest`] (page count plus per-page text, links, and image
//! count) is produced from the same layout pass and backs the golden tests.

use std::collections::HashMap;

use crate::model::{
    AttachedFile, Document, Image, Node, NumberList, Outline, OutlineElement, Page, RichText,
    Table, TableCell, TableRow, TextRun, TypedNode,
};
use crate::saving::PdfSaveOptions;

const POINTS_WIDTH: f64 = 595.0;
const POINTS_HEIGHT: f64 = 842.0;
const LEFT_MARGIN: f64 = 50.0;
const TOP_MARGIN: f64 = 50.0;
const BOTTOM_MARGIN: f64 = 50.0;
const HYPERLINK_COLOR: (f64, f64, f64) = (0.0, 0.2, 0.65);

/// The semantic description of a rendered PDF: one entry per page with the
/// normalized text, the sorted unique hyperlink targets, and the number of
/// distinct embedded images.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfManifest {
    pub page_count: usize,
    pub pages: Vec<PdfPageManifest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfPageManifest {
    pub index: usize,
    pub text: String,
    pub links: Vec<String>,
    pub image_count: usize,
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Render `document` to PDF bytes using `options`.
pub fn write_pdf(document: &Document, options: &PdfSaveOptions) -> Vec<u8> {
    let pages = layout_document(document, options);
    serialize_pdf(&pages, document, options)
}

/// Build the semantic manifest for `document` without serializing a PDF.
pub fn build_pdf_manifest(document: &Document, options: &PdfSaveOptions) -> PdfManifest {
    let pages = layout_document(document, options);
    let manifest_pages = pages
        .iter()
        .enumerate()
        .map(|(index, page)| PdfPageManifest {
            index,
            text: page.manifest_text(),
            links: page.manifest_links(),
            image_count: page.images.len(),
        })
        .collect::<Vec<_>>();
    PdfManifest {
        page_count: manifest_pages.len(),
        pages: manifest_pages,
    }
}

// ---------------------------------------------------------------------------
// Layout model
// ---------------------------------------------------------------------------

struct TextLine {
    text: String,
    size: f64,
    bold: bool,
    italic: bool,
    color: (f64, f64, f64),
    link: Option<String>,
}

enum Item {
    Text(TextLine),
    Image(usize),
}

struct EncodedImage {
    width: u32,
    height: u32,
    color_space: &'static str,
    colors: u32,
    filter: ImageFilter,
    data: Vec<u8>,
}

#[derive(Clone, Copy)]
enum ImageFilter {
    Dct,
    FlatePredictor,
}

struct PageLayout {
    items: Vec<Item>,
    images: Vec<EncodedImage>,
    image_keys: Vec<Vec<u8>>,
}

impl PageLayout {
    fn new() -> PageLayout {
        PageLayout {
            items: Vec::new(),
            images: Vec::new(),
            image_keys: Vec::new(),
        }
    }

    fn push_text(&mut self, line: TextLine) {
        self.items.push(Item::Text(line));
    }

    /// Register a distinct image (deduped by bytes) and record a draw item.
    fn push_image(&mut self, bytes: &[u8]) {
        if let Some(index) = self.image_keys.iter().position(|key| key == bytes) {
            self.items.push(Item::Image(index));
            return;
        }
        if let Some(encoded) = encode_image(bytes) {
            let index = self.images.len();
            self.images.push(encoded);
            self.image_keys.push(bytes.to_vec());
            self.items.push(Item::Image(index));
        }
    }

    fn manifest_text(&self) -> String {
        let joined = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text(line) => Some(line.text.clone()),
                Item::Image(_) => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        normalize_text_block(&joined)
    }

    fn manifest_links(&self) -> Vec<String> {
        let mut links: Vec<String> = Vec::new();
        for item in &self.items {
            if let Item::Text(line) = item {
                if let Some(link) = &line.link {
                    if !line.text.trim().is_empty() && !links.contains(link) {
                        links.push(link.clone());
                    }
                }
            }
        }
        links.sort();
        links
    }
}

fn layout_document(document: &Document, options: &PdfSaveOptions) -> Vec<PageLayout> {
    let all_pages = document.child_pages();
    let start = options.page_index().max(0) as usize;
    let selected: Vec<Page> = match options.page_count() {
        Some(count) if count >= 0 => all_pages
            .into_iter()
            .skip(start)
            .take(count as usize)
            .collect(),
        _ => all_pages.into_iter().skip(start).collect(),
    };

    if selected.is_empty() {
        let mut page = PageLayout::new();
        let name = document.display_name().unwrap_or_else(|| "Empty document".to_string());
        page.push_text(plain_line(name, 12.0));
        return vec![page];
    }

    selected.iter().map(layout_page).collect()
}

fn layout_page(page: &Page) -> PageLayout {
    let mut layout = PageLayout::new();
    let mut title_nodes: Vec<Node> = Vec::new();

    if let Some(title) = page.title() {
        if let Some(title_text) = title.title_text() {
            title_nodes.push(title_text.as_node());
            push_rich_text(&mut layout, &title_text, 14.0);
        }
        if let Some(title_date) = title.title_date() {
            title_nodes.push(title_date.as_node());
            push_rich_text(&mut layout, &title_date, 9.0);
        }
        if let Some(title_time) = title.title_time() {
            title_nodes.push(title_time.as_node());
            push_rich_text(&mut layout, &title_time, 9.0);
        }
    }

    for outline in page.get_child_nodes::<Outline>() {
        let mut state = HashMap::new();
        render_container(&mut layout, &outline.as_node(), 0, &mut state);
    }

    for rich_text in page.get_child_nodes::<RichText>() {
        let node = rich_text.as_node();
        if title_nodes.iter().any(|title| Node::ptr_eq(title, &node)) {
            continue;
        }
        if has_ancestor::<Outline>(&node)
            || has_ancestor::<Table>(&node)
            || has_ancestor::<TableCell>(&node)
        {
            continue;
        }
        if rich_text.text().trim().is_empty() {
            continue;
        }
        push_rich_text(&mut layout, &rich_text, 11.0);
    }

    for table in page.get_child_nodes::<Table>() {
        if has_ancestor::<Outline>(&table.as_node()) {
            continue;
        }
        render_table(&mut layout, &table);
    }

    for image in page.get_child_nodes::<Image>() {
        if has_ancestor::<Outline>(&image.as_node()) {
            continue;
        }
        let bytes = image.bytes();
        if bytes.is_empty() {
            continue;
        }
        layout.push_image(&bytes);
    }

    for attached in page.get_child_nodes::<AttachedFile>() {
        let node = attached.as_node();
        if has_ancestor::<Outline>(&node) || has_ancestor::<TableCell>(&node) {
            continue;
        }
        layout.push_text(plain_line(attachment_display_name(&attached), 11.0));
    }

    layout
}

/// Render a generic container node (outline, table cell, or nested group),
/// dispatching on the concrete node type. `depth` is the current list nesting.
fn render_container(
    layout: &mut PageLayout,
    node: &Node,
    depth: usize,
    state: &mut HashMap<(usize, String), i64>,
) {
    if let Some(outline_element) = OutlineElement::from_node(node) {
        render_outline_element(layout, &outline_element, depth, state);
        return;
    }
    if let Some(rich_text) = RichText::from_node(node) {
        if !rich_text.text().trim().is_empty() {
            push_rich_text(layout, &rich_text, 11.0);
        }
        return;
    }
    if let Some(table) = Table::from_node(node) {
        render_table(layout, &table);
        return;
    }
    if let Some(image) = Image::from_node(node) {
        let bytes = image.bytes();
        if !bytes.is_empty() {
            layout.push_image(&bytes);
        }
        return;
    }
    if let Some(attached) = AttachedFile::from_node(node) {
        layout.push_text(plain_line(attachment_display_name(&attached), 11.0));
        return;
    }
    for child in node.child_nodes() {
        render_container(layout, &child, depth, state);
    }
}

fn render_outline_element(
    layout: &mut PageLayout,
    outline_element: &OutlineElement,
    depth: usize,
    state: &mut HashMap<(usize, String), i64>,
) {
    let number_list = outline_element.number_list();
    for child in outline_element.child_nodes() {
        if let Some(rich_text) = RichText::from_node(&child) {
            if rich_text.text().trim().is_empty() {
                continue;
            }
            if let Some(number_list) = &number_list {
                let marker = resolve_list_marker(number_list, depth, state);
                if !marker.is_empty() {
                    layout.push_text(plain_line(marker, 11.0));
                }
            }
            push_rich_text(layout, &rich_text, 11.0);
            continue;
        }
        if OutlineElement::from_node(&child).is_some() {
            render_container(layout, &child, depth + 1, state);
        } else {
            render_container(layout, &child, depth, state);
        }
    }
}

fn render_table(layout: &mut PageLayout, table: &Table) {
    for row in direct_children::<TableRow>(&table.as_node()) {
        for cell in direct_children::<TableCell>(&row.as_node()) {
            let mut state = HashMap::new();
            for child in cell.child_nodes() {
                render_container(layout, &child, 0, &mut state);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Rich-text runs & hyperlinks
// ---------------------------------------------------------------------------

fn push_rich_text(layout: &mut PageLayout, rich_text: &RichText, default_size: f64) {
    let mut pending_target: Option<String> = None;
    for run in iter_runs(rich_text) {
        let raw = &run.text;
        if let Some(target) = extract_hyperlink_target(raw) {
            pending_target = normalize_hyperlink_target(Some(&target));
        }
        let text = sanitize_text(raw);
        let mut run_target = normalize_hyperlink_target(run.style.hyperlink_address.as_deref());
        if run_target.is_none() && run.style.is_hyperlink {
            run_target = pending_target.clone();
        }
        let size = run.style.font_size.unwrap_or(default_size).max(1.0);
        let color = if run_target.is_some() {
            HYPERLINK_COLOR
        } else {
            rgb_components(run.style.font_color)
        };
        let sanitized_non_empty = !text.trim().is_empty();
        layout.push_text(TextLine {
            text,
            size,
            bold: run.style.is_bold,
            italic: run.style.is_italic,
            color,
            link: run_target.clone(),
        });
        if sanitized_non_empty && run_target.is_some() {
            pending_target = None;
        }
    }
}

fn iter_runs(rich_text: &RichText) -> Vec<TextRun> {
    let runs = rich_text.text_runs();
    if !runs.is_empty() {
        return runs;
    }
    let text = rich_text.text();
    if text.is_empty() {
        return Vec::new();
    }
    vec![TextRun::new(text)]
}

fn extract_hyperlink_target(text: &str) -> Option<String> {
    let marker = text.find("\u{fddf}HYPERLINK")?;
    let rest = &text[marker..];
    let first_quote = rest.find('"')?;
    let after = &rest[first_quote + 1..];
    let second_quote = after.find('"')?;
    let target = after[..second_quote].trim();
    if target.is_empty() {
        None
    } else {
        Some(target.to_string())
    }
}

fn sanitize_text(text: &str) -> String {
    let mut result = text.to_string();
    while let Some(marker) = result.find("\u{fddf}HYPERLINK") {
        let rest = &result[marker..];
        if let Some(first_quote) = rest.find('"') {
            let after_first = first_quote + 1;
            if let Some(second_rel) = rest[after_first..].find('"') {
                let end = marker + after_first + second_rel + 1;
                result.replace_range(marker..end, "");
                continue;
            }
        }
        let token_end = marker + "\u{fddf}HYPERLINK".len();
        result.replace_range(marker..token_end, "");
    }
    result.replace('\u{fddf}', "")
}

fn normalize_hyperlink_target(target: Option<&str>) -> Option<String> {
    let target = target?.trim();
    if target.is_empty() {
        return None;
    }
    if has_uri_scheme(target) {
        return Some(target.to_string());
    }
    if target.contains('@') && !target.contains(' ') {
        return Some(format!("mailto:{target}"));
    }
    Some(format!("https://{target}"))
}

fn has_uri_scheme(target: &str) -> bool {
    let mut chars = target.char_indices();
    match chars.next() {
        Some((_, first)) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for (index, ch) in chars {
        if ch == ':' {
            return index > 0;
        }
        if !(ch.is_ascii_alphanumeric() || ch == '+' || ch == '.' || ch == '-') {
            return false;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// List markers
// ---------------------------------------------------------------------------

fn number_list_payload(format: &str) -> String {
    let chars: Vec<char> = format.chars().collect();
    if chars.len() > 1 && chars[0] as usize == chars.len() - 1 {
        chars[1..].iter().collect()
    } else {
        format.to_string()
    }
}

fn resolve_list_marker(
    number_list: &NumberList,
    depth: usize,
    state: &mut HashMap<(usize, String), i64>,
) -> String {
    let format = match &number_list.format {
        Some(format) => format,
        None => return String::new(),
    };
    let payload = number_list_payload(format);
    if payload.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = payload.chars().collect();
    let marker_index = match chars.iter().position(|&ch| ch == '\u{fffd}') {
        Some(index) => index,
        None => return payload,
    };
    let format_char = chars.get(marker_index + 1).copied().unwrap_or('\u{0}');
    let key = (depth, payload.clone());
    let value = match number_list.restart {
        Some(restart) if restart > 0 => restart,
        _ => state.get(&key).copied().unwrap_or(0) + 1,
    };
    state.insert(key, value);
    let prefix: String = chars[..marker_index].iter().collect();
    let suffix: String = chars[marker_index + 2..].iter().collect();
    format!(
        "{prefix}{}{suffix}",
        format_list_number(value, format_char as u32)
    )
}

fn format_list_number(value: i64, number_format: u32) -> String {
    match number_format {
        4 => to_alpha(value),
        3 => to_alpha(value).to_uppercase(),
        2 => to_roman(value).to_lowercase(),
        1 => to_roman(value),
        _ => value.to_string(),
    }
}

fn to_roman(value: i64) -> String {
    if value <= 0 {
        return value.to_string();
    }
    const NUMERALS: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut remaining = value;
    let mut result = String::new();
    for (amount, numeral) in NUMERALS {
        while remaining >= amount {
            result.push_str(numeral);
            remaining -= amount;
        }
    }
    result
}

fn to_alpha(value: i64) -> String {
    if value <= 0 {
        return value.to_string();
    }
    let mut current = value;
    let mut chars: Vec<char> = Vec::new();
    while current > 0 {
        current -= 1;
        chars.push((b'a' + (current % 26) as u8) as char);
        current /= 26;
    }
    chars.iter().rev().collect()
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn plain_line(text: String, size: f64) -> TextLine {
    TextLine {
        text,
        size,
        bold: false,
        italic: false,
        color: (0.0, 0.0, 0.0),
        link: None,
    }
}

fn attachment_display_name(attached: &AttachedFile) -> String {
    let name = attached.file_name().unwrap_or_default();
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "attachment.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

fn rgb_components(color: Option<i64>) -> (f64, f64, f64) {
    match color {
        None => (0.0, 0.0, 0.0),
        Some(color) => {
            let value = color as u64;
            (
                (value & 0xFF) as f64 / 255.0,
                ((value >> 8) & 0xFF) as f64 / 255.0,
                ((value >> 16) & 0xFF) as f64 / 255.0,
            )
        }
    }
}

fn normalize_text_block(text: &str) -> String {
    text.replace('\u{a0}', " ")
        .lines()
        .filter_map(|line| {
            let compact = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if compact.is_empty() {
                None
            } else {
                Some(compact)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn has_ancestor<T: TypedNode>(node: &Node) -> bool {
    let mut current = node.parent_node();
    while let Some(parent) = current {
        if T::from_node(&parent).is_some() {
            return true;
        }
        current = parent.parent_node();
    }
    false
}

fn direct_children<T: TypedNode>(node: &Node) -> Vec<T> {
    node.child_nodes()
        .iter()
        .filter_map(T::from_node)
        .collect()
}

// ---------------------------------------------------------------------------
// Image decoding (JPEG / PNG)
// ---------------------------------------------------------------------------

fn encode_image(bytes: &[u8]) -> Option<EncodedImage> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return encode_jpeg(bytes);
    }
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return encode_png(bytes);
    }
    None
}

fn encode_jpeg(bytes: &[u8]) -> Option<EncodedImage> {
    let mut index = 2;
    while index + 4 <= bytes.len() {
        if bytes[index] != 0xFF {
            index += 1;
            continue;
        }
        let marker = bytes[index + 1];
        if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) {
            index += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize;
        let is_sof = matches!(marker, 0xC0..=0xCF)
            && marker != 0xC4
            && marker != 0xC8
            && marker != 0xCC;
        if is_sof && index + 9 < bytes.len() {
            let height = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]) as u32;
            let width = u16::from_be_bytes([bytes[index + 7], bytes[index + 8]]) as u32;
            let components = bytes[index + 9];
            let (color_space, colors) = match components {
                1 => ("DeviceGray", 1),
                4 => ("DeviceCMYK", 4),
                _ => ("DeviceRGB", 3),
            };
            return Some(EncodedImage {
                width,
                height,
                color_space,
                colors,
                filter: ImageFilter::Dct,
                data: bytes.to_vec(),
            });
        }
        index += 2 + length;
    }
    None
}

fn encode_png(bytes: &[u8]) -> Option<EncodedImage> {
    let mut index = 8;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut idat: Vec<u8> = Vec::new();
    while index + 8 <= bytes.len() {
        let length = u32::from_be_bytes([
            bytes[index],
            bytes[index + 1],
            bytes[index + 2],
            bytes[index + 3],
        ]) as usize;
        let chunk_type = &bytes[index + 4..index + 8];
        let data_start = index + 8;
        let data_end = data_start + length;
        if data_end + 4 > bytes.len() {
            break;
        }
        match chunk_type {
            b"IHDR" => {
                width = u32::from_be_bytes([
                    bytes[data_start],
                    bytes[data_start + 1],
                    bytes[data_start + 2],
                    bytes[data_start + 3],
                ]);
                height = u32::from_be_bytes([
                    bytes[data_start + 4],
                    bytes[data_start + 5],
                    bytes[data_start + 6],
                    bytes[data_start + 7],
                ]);
                bit_depth = bytes[data_start + 8];
                color_type = bytes[data_start + 9];
                interlace = bytes[data_start + 12];
            }
            b"IDAT" => idat.extend_from_slice(&bytes[data_start..data_end]),
            b"IEND" => break,
            _ => {}
        }
        index = data_end + 4;
    }

    if interlace != 0 || bit_depth != 8 || idat.is_empty() {
        return None;
    }
    let (color_space, colors) = match color_type {
        0 => ("DeviceGray", 1),
        2 => ("DeviceRGB", 3),
        _ => return None,
    };
    Some(EncodedImage {
        width,
        height,
        color_space,
        colors,
        filter: ImageFilter::FlatePredictor,
        data: idat,
    })
}

// ---------------------------------------------------------------------------
// PDF serialization
// ---------------------------------------------------------------------------

struct PdfBuilder {
    objects: Vec<Vec<u8>>,
}

impl PdfBuilder {
    fn new() -> PdfBuilder {
        PdfBuilder {
            objects: vec![Vec::new()],
        }
    }

    fn alloc(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len() - 1
    }

    fn set(&mut self, id: usize, body: Vec<u8>) {
        self.objects[id] = body;
    }

    fn finish(self, root: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = vec![0usize; self.objects.len()];
        for (id, object) in self.objects.iter().enumerate().skip(1) {
            offsets[id] = out.len();
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(object);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = out.len();
        let count = self.objects.len();
        out.extend_from_slice(format!("xref\n0 {count}\n").as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in offsets.iter().skip(1) {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size {count} /Root {root} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }
}

fn serialize_pdf(pages: &[PageLayout], _document: &Document, options: &PdfSaveOptions) -> Vec<u8> {
    let (page_width, page_height) = page_size(options);
    let mut builder = PdfBuilder::new();
    let catalog_id = builder.alloc();
    let pages_id = builder.alloc();

    let font_ids: [usize; 4] = [
        builder.alloc(),
        builder.alloc(),
        builder.alloc(),
        builder.alloc(),
    ];
    let font_names = [
        "Helvetica",
        "Helvetica-Bold",
        "Helvetica-Oblique",
        "Helvetica-BoldOblique",
    ];
    for (id, name) in font_ids.iter().zip(font_names) {
        builder.set(
            *id,
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>")
                .into_bytes(),
        );
    }

    let mut page_ids: Vec<usize> = Vec::new();
    for page in pages {
        let image_ids: Vec<usize> = page.images.iter().map(|_| builder.alloc()).collect();
        for (image, id) in page.images.iter().zip(&image_ids) {
            builder.set(*id, image_object(image));
        }

        let (content, annotations) =
            render_content(page, page_width, page_height, &image_ids);
        let content_id = builder.alloc();
        builder.set(content_id, stream_object(&content));

        let mut annotation_ids: Vec<usize> = Vec::new();
        for annotation in annotations {
            let id = builder.alloc();
            builder.set(id, annotation);
            annotation_ids.push(id);
        }

        let page_id = builder.alloc();
        let mut resources = String::from("<< /Font << ");
        for (slot, id) in font_ids.iter().enumerate() {
            resources.push_str(&format!("/F{slot} {id} 0 R "));
        }
        resources.push_str(">>");
        if !image_ids.is_empty() {
            resources.push_str(" /XObject << ");
            for (slot, id) in image_ids.iter().enumerate() {
                resources.push_str(&format!("/Im{slot} {id} 0 R "));
            }
            resources.push_str(">>");
        }
        resources.push_str(" >>");

        let mut body = format!(
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {page_width} {page_height}] /Resources {resources} /Contents {content_id} 0 R"
        );
        if !annotation_ids.is_empty() {
            body.push_str(" /Annots [");
            for id in &annotation_ids {
                body.push_str(&format!("{id} 0 R "));
            }
            body.push(']');
        }
        body.push_str(" >>");
        builder.set(page_id, body.into_bytes());
        page_ids.push(page_id);
    }

    let kids = page_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    builder.set(
        pages_id,
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            page_ids.len()
        )
        .into_bytes(),
    );
    builder.set(
        catalog_id,
        format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes(),
    );

    builder.finish(catalog_id)
}

fn page_size(options: &PdfSaveOptions) -> (f64, f64) {
    match options.page_settings.as_deref() {
        Some(value) if value.eq_ignore_ascii_case("letter") => (612.0, 792.0),
        _ => (POINTS_WIDTH, POINTS_HEIGHT),
    }
}

fn render_content(
    page: &PageLayout,
    page_width: f64,
    page_height: f64,
    image_ids: &[usize],
) -> (Vec<u8>, Vec<Vec<u8>>) {
    let mut content = String::new();
    let mut annotations: Vec<Vec<u8>> = Vec::new();
    let mut cursor_y = page_height - TOP_MARGIN;
    let max_width = page_width - 2.0 * LEFT_MARGIN;

    for item in &page.items {
        match item {
            Item::Text(line) => {
                let line_height = (line.size * 1.4).max(12.0);
                if cursor_y < BOTTOM_MARGIN {
                    cursor_y = page_height - TOP_MARGIN;
                }
                if !line.text.trim().is_empty() {
                    let slot = font_slot(line.bold, line.italic);
                    let (r, g, b) = line.color;
                    content.push_str(&format!(
                        "BT /F{slot} {size} Tf {r:.3} {g:.3} {b:.3} rg {x:.2} {y:.2} Td ({text}) Tj ET\n",
                        size = trim_number(line.size),
                        x = LEFT_MARGIN,
                        y = cursor_y,
                        text = escape_pdf_text(&line.text),
                    ));
                    if let Some(link) = &line.link {
                        let width = estimate_width(&line.text, line.size);
                        annotations.push(link_annotation(
                            link,
                            LEFT_MARGIN,
                            cursor_y - line.size * 0.25,
                            LEFT_MARGIN + width,
                            cursor_y + line.size,
                        ));
                    }
                }
                cursor_y -= line_height;
            }
            Item::Image(index) => {
                let image = &page.images[*index];
                if *index >= image_ids.len() {
                    continue;
                }
                let (draw_width, draw_height) =
                    scaled_image_size(image.width as f64, image.height as f64, max_width, 300.0);
                if cursor_y - draw_height < BOTTOM_MARGIN {
                    cursor_y = page_height - TOP_MARGIN;
                }
                let draw_y = cursor_y - draw_height;
                content.push_str(&format!(
                    "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im{index} Do Q\n",
                    w = draw_width,
                    h = draw_height,
                    x = LEFT_MARGIN,
                    y = draw_y,
                ));
                cursor_y -= draw_height + 12.0;
            }
        }
    }

    (content.into_bytes(), annotations)
}

fn scaled_image_size(width: f64, height: f64, max_width: f64, max_height: f64) -> (f64, f64) {
    if width <= 0.0 || height <= 0.0 {
        return (max_width.min(200.0), 150.0);
    }
    let mut scale = 1.0;
    if width > max_width {
        scale = max_width / width;
    }
    if height * scale > max_height {
        scale = max_height / height;
    }
    (width * scale, height * scale)
}

fn font_slot(bold: bool, italic: bool) -> usize {
    match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

fn trim_number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn estimate_width(text: &str, size: f64) -> f64 {
    text.chars().count() as f64 * size * 0.5
}

fn image_object(image: &EncodedImage) -> Vec<u8> {
    let mut header = format!(
        "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /{cs} /BitsPerComponent 8",
        w = image.width,
        h = image.height,
        cs = image.color_space,
    );
    match image.filter {
        ImageFilter::Dct => header.push_str(" /Filter /DCTDecode"),
        ImageFilter::FlatePredictor => header.push_str(&format!(
            " /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors {colors} /BitsPerComponent 8 /Columns {w} >>",
            colors = image.colors,
            w = image.width,
        )),
    }
    header.push_str(&format!(" /Length {} >>\nstream\n", image.data.len()));
    let mut body = header.into_bytes();
    body.extend_from_slice(&image.data);
    body.extend_from_slice(b"\nendstream");
    body
}

fn stream_object(content: &[u8]) -> Vec<u8> {
    let mut body = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    body.extend_from_slice(content);
    body.extend_from_slice(b"\nendstream");
    body
}

fn link_annotation(uri: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<u8> {
    format!(
        "<< /Type /Annot /Subtype /Link /Rect [{x0:.2} {y0:.2} {x1:.2} {y1:.2}] /Border [0 0 0] /A << /S /URI /URI ({uri}) >> >>",
        uri = escape_pdf_text(uri),
    )
    .into_bytes()
}

fn escape_pdf_text(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(win_ansi_char(ch)),
        }
    }
    out
}

/// Map a character to a WinAnsi-representable char; characters outside the
/// encoding (e.g. Cyrillic) are drawn as `?` while the manifest keeps the true
/// text.
fn win_ansi_char(ch: char) -> char {
    let code = ch as u32;
    if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
        ch
    } else {
        '?'
    }
}
