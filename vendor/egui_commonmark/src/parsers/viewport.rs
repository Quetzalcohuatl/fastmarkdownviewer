use egui::{FontId, Pos2, Rect, TextStyle, Ui, Vec2};
use egui_commonmark_backend::{navigation::Heading, pulldown::EventIteratorItem};
use std::{collections::BTreeMap, ops::Range};

use pulldown_cmark::{Event, Options, Parser, TagEnd};

use super::pulldown::CommonMarkViewerInternal;
use crate::{CommonMarkCache, CommonMarkOptions};

/// Layout measurements for one immutable Markdown document. Replace on reload.
#[derive(Default)]
pub struct DocumentLayout {
    chunks: Vec<Chunk>,
    parser_options: Option<Options>,
    source_len: usize,
    key: Option<LayoutKey>,
    width: f32,
    heading_target: Option<usize>,
    search_text: Option<String>,
    visible_text: Range<usize>,
}

#[derive(Default)]
struct Chunk {
    end_event: usize,
    source_bytes: usize,
    events: Option<Vec<EventIteratorItem<'static>>>,
    size: Vec2,
    measured_width: f32,
    block_offsets: Vec<BlockOffset>,
    next_row_height: f32,
    headings: Vec<Heading>,
    bytes: Range<usize>,
}

/// A position in the source that can be resolved after wrapping changes.
#[derive(Clone, Copy)]
pub struct ReadingPosition {
    pub source_len: usize,
    pub block_byte: usize,
    pub offset: f32,
}

pub(super) struct BlockOffset {
    pub byte: usize,
    pub y: f32,
}

#[derive(PartialEq)]
struct LayoutKey {
    pixels_per_point: f32,
    fonts: [FontId; 4],
    font_families: BTreeMap<egui::FontFamily, Vec<String>>,
    wrap: bool,
}

impl DocumentLayout {
    /// Search text for the complete document and the ranges to highlight this frame.
    pub fn search_view(&self) -> Option<(&str, &Range<usize>)> {
        Some((self.search_text.as_deref()?, &self.visible_text))
    }

    /// Include the given outline entry when laying out the next frame.
    pub fn reveal_heading(&mut self, index: usize) {
        self.heading_target = Some(index);
    }

    /// Whether some offscreen chunks still have measurements from an earlier width.
    pub fn has_pending_reflow(&self) -> bool {
        self.chunks
            .iter()
            .any(|chunk| chunk.measured_width != self.width)
    }

    /// Locate the current reading position using the measured chunk geometry.
    pub fn reading_position(&self, scroll_offset: f32) -> Option<ReadingPosition> {
        if scroll_offset <= 0.0 {
            return None;
        }
        let mut top = 0.0;
        for chunk in &self.chunks {
            if top + chunk.size.y > scroll_offset {
                let block = chunk
                    .block_offsets
                    .iter()
                    .rfind(|block| top + block.y <= scroll_offset)
                    .or_else(|| chunk.block_offsets.first())?;
                return Some(ReadingPosition {
                    source_len: self.source_len,
                    block_byte: block.byte,
                    offset: scroll_offset - top - block.y,
                });
            }
            top += chunk.size.y;
        }
        None
    }

    /// Recover a saved position after measuring at the current width.
    pub fn scroll_to_position(&self, position: ReadingPosition) -> Option<f32> {
        if position.source_len != self.source_len || !position.offset.is_finite() {
            return None;
        }
        let mut top = 0.0;
        for chunk in &self.chunks {
            if let Some(block) = chunk
                .block_offsets
                .iter()
                .find(|block| block.byte == position.block_byte)
            {
                return Some(top + block.y + position.offset);
            }
            top += chunk.size.y;
        }
        None
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        cache: &mut CommonMarkCache,
        options: &CommonMarkOptions,
        parser_options: Options,
        text: &str,
    ) -> f32 {
        if self.parser_options != Some(parser_options) {
            *self = Self {
                chunks: chunks(text, parser_options),
                parser_options: Some(parser_options),
                source_len: text.len(),
                ..Self::default()
            };
        }
        cache.navigation.clear();
        let width = options.max_width(ui);
        self.width = width;
        let heading_target = self.heading_target.take();
        let key = LayoutKey {
            pixels_per_point: ui.pixels_per_point(),
            fonts: [
                TextStyle::Body,
                TextStyle::Heading,
                TextStyle::Monospace,
                TextStyle::Small,
            ]
            .map(|style| style.resolve(ui.style())),
            font_families: ui.ctx().fonts(|fonts| fonts.definitions().families.clone()),
            wrap: options.wrap,
        };
        let already_measured = self.key.is_some();
        let measure_all = self.key.as_ref() != Some(&key);
        self.key = Some(key);
        let capture_text = cache.navigation.capture_text;
        self.visible_text = 0..0;
        if !capture_text {
            self.search_text = None;
        }
        let index_text = capture_text && self.search_text.is_none();
        let target = cache.navigation.scroll_target.clone();
        let mut measuring_text = index_text.then(String::new);

        let mut parser = None;
        let mut next_event = 0;
        let mut start_event = 0;
        let origin = ui.next_widget_position();
        let visible = ui.clip_rect().expand(160.0);
        let mut position = origin;
        let mut previous_row_height = None;
        let viewport_top = ui.clip_rect().top();
        let anchor_tolerance = ui.text_style_height(&TextStyle::Body);
        let mut old_y = origin.y;
        let mut scroll_correction = 0.0;
        let mut heading_start = 0;
        let mut widest = 0.0_f32;
        let last_chunk = self.chunks.len().saturating_sub(1);
        for (index, chunk) in self.chunks.iter_mut().enumerate() {
            let old_height = chunk.size.y;
            let old_top = old_y;
            old_y += old_height;
            let top_in_chunk = viewport_top - old_top;
            let heading_end = heading_start + chunk.headings.len();
            let contains_heading =
                heading_target.is_some_and(|target| (heading_start..heading_end).contains(&target));
            heading_start = heading_end;
            let anchor = (already_measured
                && chunk.measured_width != width
                && origin.y + 1.0 < viewport_top
                && (0.0..old_height).contains(&top_in_chunk))
            .then(|| {
                chunk
                    .block_offsets
                    .iter()
                    .rposition(|block| block.y <= top_in_chunk + anchor_tolerance)
                    .map(|index| (index, chunk.block_offsets[index].y))
            })
            .flatten();
            let on_screen =
                position.y <= visible.bottom() && position.y + old_height >= visible.top();
            let contains_target = target.as_ref().is_some_and(|target| {
                chunk.bytes.start < target.end && target.start < chunk.bytes.end
            });
            // Earlier widths remain useful estimates for offscreen chunks. Update
            // them on demand as they enter the viewport or a jump targets them.
            if !on_screen {
                chunk.events = None;
            }
            if measure_all
                || index_text
                || contains_target
                || contains_heading
                || on_screen
                || anchor.is_some()
            {
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .scope_id(ui.scope_id().with(("markdown-chunk", index)))
                        .max_rect(Rect::from_min_size(
                            position,
                            egui::vec2(width, previous_row_height.unwrap_or_default()),
                        ))
                        .layout(
                            egui::Layout::left_to_right(egui::Align::BOTTOM).with_main_wrap(true),
                        ),
                );
                let text_start = measuring_text
                    .as_ref()
                    .map_or(chunk.bytes.start, String::len);
                cache.navigation.begin_text_chunk(text_start);
                let heading_start = cache.navigation.headings.len();
                let mut render = |events: &mut dyn Iterator<Item = EventIteratorItem<'_>>| {
                    CommonMarkViewerInternal::new().show_chunk(
                        &mut child,
                        cache,
                        options,
                        events,
                        previous_row_height,
                        index == last_chunk,
                    )
                };
                chunk.block_offsets = if let Some(events) = &chunk.events {
                    render(&mut events.iter().cloned())
                } else {
                    let parser = parser.get_or_insert_with(|| {
                        Parser::new_ext(text, parser_options)
                            .into_offset_iter()
                            .enumerate()
                    });
                    if start_event > next_event {
                        let _ = parser.nth(start_event - next_event - 1);
                    }
                    let mut events = parser.by_ref().take(chunk.end_event - start_event);
                    next_event = chunk.end_event;
                    // Keep just the nearby chunks. The source limit keeps a large
                    // single block from being copied and retained in the cache.
                    if on_screen && chunk.source_bytes <= 64 * 1024 {
                        let prepared = events
                            .map(|(index, (event, span))| (index, (event.into_static(), span)))
                            .collect::<Vec<_>>();
                        let positions = render(&mut prepared.iter().cloned());
                        chunk.events = Some(prepared);
                        positions
                    } else {
                        render(&mut events)
                    }
                };
                if let Some(text) = &mut measuring_text {
                    text.push_str(&cache.navigation.text);
                    chunk.bytes = text_start..text.len();
                }
                if capture_text && on_screen && !chunk.bytes.is_empty() {
                    if self.visible_text.is_empty() {
                        self.visible_text.start = chunk.bytes.start;
                    }
                    self.visible_text.end = chunk.bytes.end;
                }
                chunk.size = child.min_size();
                chunk.measured_width = width;
                chunk.next_row_height = child.cursor().height();
                if index != last_chunk {
                    // The continuation starts at the top of the empty row
                    // already opened by the previous block's trailing newline.
                    chunk.size.y = child.cursor().top() - position.y;
                }
                chunk.headings.clear();
                chunk.headings.extend(
                    cache.navigation.headings[heading_start..]
                        .iter()
                        .cloned()
                        .map(|mut heading| {
                            heading.position -= position.to_vec2();
                            heading
                        }),
                );
            } else {
                cache
                    .navigation
                    .headings
                    .extend(chunk.headings.iter().cloned().map(|mut heading| {
                        heading.position += position.to_vec2();
                        heading
                    }));
            }
            if already_measured && old_y <= viewport_top {
                scroll_correction += chunk.size.y - old_height;
            } else if let Some((index, old_offset)) = anchor
                && let Some(new_offset) = chunk.block_offsets.get(index)
            {
                scroll_correction += new_offset.y - old_offset;
            }
            previous_row_height = Some(chunk.next_row_height);
            start_event = chunk.end_event;
            position.y += chunk.size.y;
            let estimated_width = if options.wrap
                && chunk.measured_width != width
                && chunk.size.x <= chunk.measured_width + 1.0
            {
                chunk.size.x.min(width)
            } else {
                chunk.size.x
            };
            widest = widest.max(estimated_width);
        }
        if let Some(text) = measuring_text {
            self.search_text = Some(text);
        }
        ui.expand_to_include_rect(Rect::from_min_max(
            origin,
            Pos2::new(origin.x + widest, position.y),
        ));
        scroll_correction
    }
}

/// Split only after complete top-level blocks that end their row.
/// Parse the whole document so reference links and nested blocks retain their context.
fn chunks(text: &str, options: Options) -> Vec<Chunk> {
    const TARGET_BYTES: usize = 8 * 1024;
    let mut chunks = Vec::new();
    let mut depth = 0;
    let mut source_start = 0;
    let mut end_event = 0;
    for (index, (event, span)) in Parser::new_ext(text, options)
        .into_offset_iter()
        .enumerate()
    {
        end_event = index + 1;
        let row_ended = match event {
            Event::Start(_) => {
                depth += 1;
                false
            }
            Event::End(tag) => {
                depth -= 1;
                matches!(
                    tag,
                    TagEnd::Paragraph
                        | TagEnd::Heading(_)
                        | TagEnd::CodeBlock
                        | TagEnd::List(_)
                        | TagEnd::BlockQuote(_)
                        | TagEnd::Table
                        | TagEnd::DefinitionList
                        | TagEnd::FootnoteDefinition
                )
            }
            Event::Rule => true,
            _ => false,
        };
        if depth == 0 && row_ended && span.end >= source_start + TARGET_BYTES {
            chunks.push(Chunk {
                end_event,
                source_bytes: span.end - source_start,
                ..Default::default()
            });
            source_start = span.end;
        }
    }
    if chunks
        .last()
        .is_none_or(|chunk| chunk.end_event < end_event)
    {
        chunks.push(Chunk {
            end_event,
            source_bytes: text.len() - source_start,
            ..Default::default()
        });
    }
    chunks
}
