use egui::{Galley, Pos2, Rect, Ui};
use std::{ops::Range, sync::Arc};

#[derive(Debug, Clone)]
pub struct Heading {
    pub id: Option<String>,
    pub level: u8,
    pub text: String,
    pub position: Pos2,
}

#[derive(Debug)]
pub struct TextRegion {
    pub bytes: Range<usize>,
    pub position: Pos2,
    pub galley: Arc<Galley>,
    pub clip: Rect,
    char_offsets: Option<Vec<usize>>,
}

/// Geometry is rebuilt with layout, so navigation survives wrapping, zoom and images loading.
#[derive(Debug)]
pub struct Navigation {
    pub text: String,
    pub regions: Vec<TextRegion>,
    pub headings: Vec<Heading>,
    pub capture_text: bool,
    pub scroll_target: Option<Range<usize>>,
    text_offset: usize,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            text: String::new(),
            regions: Vec::new(),
            headings: Vec::new(),
            capture_text: true,
            scroll_target: None,
            text_offset: 0,
        }
    }
}

impl Navigation {
    pub fn clear(&mut self) {
        self.begin_text_chunk(0);
        self.regions.clear();
        self.headings.clear();
    }

    /// Start collecting a chunk while keeping earlier screen regions in document byte order.
    pub fn begin_text_chunk(&mut self, document_offset: usize) {
        self.text.clear();
        self.text_offset = document_offset;
    }

    pub fn separator(&mut self, separator: &str) {
        if self.capture_text {
            self.text.push_str(separator);
        }
    }

    pub fn record(&mut self, position: Pos2, galley: Arc<Galley>, clip: Rect) {
        if !self.capture_text {
            return;
        }
        let start = self.text_offset + self.text.len();
        self.text.push_str(galley.text());
        let char_offsets = if galley.text().is_ascii() {
            None
        } else {
            Some(
                galley
                    .text()
                    .char_indices()
                    .map(|(index, _)| index)
                    .chain(std::iter::once(galley.text().len()))
                    .collect(),
            )
        };
        self.regions.push(TextRegion {
            bytes: start..self.text_offset + self.text.len(),
            position,
            galley,
            clip,
            char_offsets,
        });
    }

    pub fn scroll_recorded(&self, ui: &mut Ui) {
        if let (Some(target), Some(region)) = (&self.scroll_target, self.regions.last()) {
            if target.start >= region.bytes.start && target.start < region.bytes.end {
                if let Some((rect, _)) = self.match_rects(target.clone()).first() {
                    ui.scroll_to_rect(*rect, Some(egui::Align::Center));
                }
            }
        }
    }

    /// Exact per-row rectangles, including matches spanning styled inline widgets.
    pub fn match_rects(&self, bytes: Range<usize>) -> Vec<(Rect, Rect)> {
        self.match_rects_impl(bytes, false)
    }

    pub fn visible_match_rects(&self, bytes: Range<usize>) -> Vec<(Rect, Rect)> {
        self.match_rects_impl(bytes, true)
    }

    fn match_rects_impl(&self, bytes: Range<usize>, visible_only: bool) -> Vec<(Rect, Rect)> {
        let mut rects = Vec::new();
        let first = self
            .regions
            .partition_point(|region| region.bytes.end <= bytes.start);
        for region in &self.regions[first..] {
            if region.bytes.start >= bytes.end {
                break;
            }
            if visible_only
                && !region
                    .galley
                    .rect
                    .translate(region.position.to_vec2())
                    .intersects(region.clip)
            {
                continue;
            }
            let start = bytes.start.max(region.bytes.start);
            let end = bytes.end.min(region.bytes.end);
            if start >= end {
                continue;
            }
            let char_index = |byte: usize| {
                region.char_offsets.as_ref().map_or(byte, |offsets| {
                    offsets.partition_point(|index| *index < byte)
                })
            };
            let start = char_index(start - region.bytes.start);
            let end = char_index(end - region.bytes.start);
            let min = region
                .galley
                .layout_from_cursor(egui::text::CCursor::new(start));
            let max = region
                .galley
                .layout_from_cursor(egui::text::CCursor::new(end));
            for index in min.row..=max.row {
                let row = &region.galley.rows[index];
                let left = if index == min.row {
                    row.x_offset(min.column)
                } else {
                    0.0
                };
                let right = if index == max.row {
                    row.x_offset(max.column)
                } else {
                    row.size.x
                };
                let rect = Rect::from_min_max(egui::pos2(left, 0.0), egui::pos2(right, row.size.y))
                    .translate(region.position.to_vec2() + row.pos.to_vec2());
                rects.push((rect, region.clip));
            }
        }
        rects
    }
}

/// Same layout, selection and accessibility path as egui's Label, with geometry capture.
pub fn label(
    ui: &mut Ui,
    text: egui::WidgetText,
    navigation: &mut Navigation,
    link: bool,
) -> egui::Response {
    // Inline spans are separate widgets: reserve trailing spaces for the next span.
    let mut job = Arc::unwrap_or_clone(text.into_layout_job(
        ui.style(),
        egui::FontSelection::Default,
        ui.text_valign(),
    ));
    job.keep_trailing_whitespace = true;
    // Epaint removes leading whitespace when aligning a row. Between inline
    // widgets it is a word separator, so reserve it before laying out the span.
    if ui.layout().is_horizontal()
        && ui.cursor().left() > ui.max_rect().left()
        && !job.text.trim().is_empty()
        && let Some(section) = job.sections.first()
    {
        let leading_width: f32 = ui.fonts_mut(|fonts| {
            job.text
                .chars()
                .take_while(|c| c.is_whitespace())
                .map(|c| fonts.glyph_width(&section.format.font_id, c))
                .sum()
        });
        if leading_width > 0.0 {
            ui.add_space(leading_width);
        }
    }
    let mut label = egui::Label::new(job).wrap_mode(ui.wrap_mode());
    if link {
        label = label.sense(egui::Sense::click());
    }
    let (position, galley, response) = label.layout_in_ui(ui);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text())
    });
    navigation.record(position, galley.clone(), ui.clip_rect());
    if ui.is_rect_visible(response.rect) {
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &response,
            position,
            galley,
            ui.visuals().text_color(),
            egui::Stroke::NONE,
        );
    }
    response
}
