use egui::{FontId, Pos2, Rect, TextStyle, Ui, Vec2};
use egui_commonmark_backend::navigation::Heading;
use std::{collections::BTreeMap, ops::Range};

use pulldown_cmark::{Event, Options, Parser, TagEnd};

use super::pulldown::CommonMarkViewerInternal;
use crate::{CommonMarkCache, CommonMarkOptions};

/// Layout measurements for one immutable Markdown document. Replace on reload.
#[derive(Default)]
pub struct DocumentLayout {
    chunks: Vec<Chunk>,
    parser_options: Option<Options>,
    key: Option<LayoutKey>,
    search_text: Option<String>,
    visible_text: Range<usize>,
}

#[derive(Default)]
struct Chunk {
    end_event: usize,
    size: Vec2,
    next_row_height: f32,
    headings: Vec<Heading>,
    bytes: Range<usize>,
}

#[derive(PartialEq)]
struct LayoutKey {
    width: f32,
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
                ..Self::default()
            };
        }
        cache.navigation.clear();
        let width = options.max_width(ui);
        let key = LayoutKey {
            width,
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

        let mut events = Parser::new_ext(text, parser_options)
            .into_offset_iter()
            .enumerate();
        let mut next_event = 0;
        let mut start_event = 0;
        let origin = ui.next_widget_position();
        let visible = ui.clip_rect().expand(160.0);
        let mut position = origin;
        let mut previous_row_height = None;
        let mut old_y = origin.y;
        let mut changed_above_viewport = 0.0;
        let mut widest = 0.0_f32;
        let last_chunk = self.chunks.len().saturating_sub(1);
        for (index, chunk) in self.chunks.iter_mut().enumerate() {
            let old_height = chunk.size.y;
            old_y += old_height;
            let on_screen =
                position.y <= visible.bottom() && position.y + chunk.size.y >= visible.top();
            let contains_target = target.as_ref().is_some_and(|target| {
                chunk.bytes.start < target.end && target.start < chunk.bytes.end
            });
            if measure_all || index_text || contains_target || on_screen {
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
                if start_event > next_event {
                    let _ = events.nth(start_event - next_event - 1);
                }
                let text_start = measuring_text
                    .as_ref()
                    .map_or(chunk.bytes.start, String::len);
                cache.navigation.begin_text_chunk(text_start);
                let heading_start = cache.navigation.headings.len();
                CommonMarkViewerInternal::new().show_chunk(
                    &mut child,
                    cache,
                    options,
                    events.by_ref().take(chunk.end_event - start_event),
                    previous_row_height,
                    index == last_chunk,
                );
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
                next_event = chunk.end_event;
                chunk.size = child.min_size();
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
            if already_measured && old_y <= ui.clip_rect().top() {
                changed_above_viewport += chunk.size.y - old_height;
            }
            previous_row_height = Some(chunk.next_row_height);
            start_event = chunk.end_event;
            position.y += chunk.size.y;
            widest = widest.max(chunk.size.x);
        }
        if let Some(text) = measuring_text {
            self.search_text = Some(text);
        }
        ui.expand_to_include_rect(Rect::from_min_max(
            origin,
            Pos2::new(origin.x + widest, position.y),
        ));
        changed_above_viewport
    }
}

/// Split only after complete top-level blocks that end their row.
/// Parse the whole document so reference links and nested blocks retain their context.
fn chunks(text: &str, options: Options) -> Vec<Chunk> {
    const TARGET_BYTES: usize = 8 * 1024;
    let mut chunks = Vec::new();
    let mut depth = 0;
    let mut boundary = TARGET_BYTES;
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
        if depth == 0 && row_ended && span.end >= boundary {
            chunks.push(Chunk {
                end_event,
                ..Default::default()
            });
            boundary = span.end + TARGET_BYTES;
        }
    }
    if chunks
        .last()
        .is_none_or(|chunk| chunk.end_event < end_event)
    {
        chunks.push(Chunk {
            end_event,
            ..Default::default()
        });
    }
    chunks
}
