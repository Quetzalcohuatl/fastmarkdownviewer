use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use eframe::egui;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use url::Url;

use crate::{
    appearance::ThemeChoice,
    document::Document,
    links::{self, LinkAction},
    math::MathRenderer,
    platform,
};

mod windows;
pub use windows::ViewerApp;

const LINE_SCROLL_POINTS: f32 = 48.0;
const PAGE_SCROLL_FRACTION: f32 = 0.9;
const MIN_ZOOM_FACTOR: f32 = 0.5;
const MAX_ZOOM_FACTOR: f32 = 3.0;

#[derive(Debug)]
pub enum InitialState {
    Empty,
    Path(PathBuf),
    Paths(Vec<PathBuf>),
    Error(String),
}

pub trait AppServices: Send + Sync {
    fn choose_markdown_file(&self) -> Option<PathBuf>;

    fn choose_markdown_files(&self) -> Vec<PathBuf> {
        self.choose_markdown_file().into_iter().collect()
    }

    /// Open a validated web URL.
    ///
    /// # Errors
    ///
    /// Returns an error when the platform cannot open the URL.
    fn open_browser(&self, url: &Url) -> io::Result<()>;

    /// Reveal a document in the system file manager.
    ///
    /// # Errors
    ///
    /// Returns an error when the platform cannot reveal the file.
    fn reveal_in_file_manager(&self, path: &Path) -> io::Result<()>;
}

#[derive(Debug, Default)]
pub struct PlatformServices;

impl AppServices for PlatformServices {
    fn choose_markdown_file(&self) -> Option<PathBuf> {
        platform::choose_markdown_file()
    }

    fn choose_markdown_files(&self) -> Vec<PathBuf> {
        platform::choose_markdown_files()
    }

    fn open_browser(&self, url: &Url) -> io::Result<()> {
        platform::open_browser(url)
    }

    fn reveal_in_file_manager(&self, path: &Path) -> io::Result<()> {
        platform::reveal_in_file_manager(path)
    }
}

/// Self-contained document state moved intact between native windows.
struct DocumentTab {
    pending_load: bool,
    load_error: Option<String>,
    restore_scroll: Option<f32>,
    restore_position: Option<crate::persistence::ReadingPosition>,
    id: u64,
    document: Document,
    markdown_cache: CommonMarkCache,
    document_layout: egui_commonmark::DocumentLayout,
    math: MathRenderer,
    mermaid: crate::mermaid::MermaidRenderer,
    scroll_offset: f32,
    max_scroll_offset: f32,
    search: crate::search::Search,
    heading_target: Option<usize>,
    fragment_target: Option<String>,
    navigation_error: Option<String>,
    fonts_checked: bool,
    title_fonts_checked: bool,
    image_uris: Arc<Mutex<HashSet<String>>>,
}

#[derive(Clone, Copy)]
struct TabDrag {
    tab_id: u64,
    origin: egui::Pos2,
    latest: egui::Pos2,
}

struct DetachRequest {
    tab_id: u64,
    pointer: Option<egui::Pos2>,
    position: Option<egui::Pos2>,
    size: egui::Vec2,
}

struct RenameDialog {
    tab_id: u64,
    name: String,
    focus: bool,
    error: Option<String>,
}

// Independent UI preferences and one-shot input/lifetime flags are not exclusive states.
#[allow(clippy::struct_excessive_bools)]
struct ViewerWindow {
    tabs: Vec<DocumentTab>,
    active: usize,
    tab_ids: Arc<AtomicU64>,
    error: Option<String>,
    services: Arc<dyn AppServices>,
    theme: Arc<Mutex<ThemeChoice>>,
    show_outline: bool,
    focus_search: bool,
    tab_drag: Option<TabDrag>,
    drag_cancelled: bool,
    detach_request: Option<DetachRequest>,
    picked_files: Vec<PathBuf>,
    close_requested: bool,
    rename_dialog: Option<RenameDialog>,
    // Viewport commands request repaint, so only send a changed native title.
    native_title: Option<String>,
}

impl ViewerWindow {
    #[must_use]
    pub fn with_services(initial: InitialState, services: Arc<dyn AppServices>) -> Self {
        let mut app = Self {
            tabs: Vec::new(),
            active: 0,
            tab_ids: Arc::new(AtomicU64::new(0)),
            error: None,
            services,
            theme: Arc::new(Mutex::new(ThemeChoice::default())),
            show_outline: true,
            focus_search: false,
            tab_drag: None,
            drag_cancelled: false,
            detach_request: None,
            picked_files: Vec::new(),
            close_requested: false,
            rename_dialog: None,
            native_title: None,
        };
        match initial {
            InitialState::Empty => {}
            InitialState::Path(path) => app.load(&path),
            InitialState::Paths(paths) => app.load_many(&paths),
            InitialState::Error(error) => app.error = Some(error),
        }
        app
    }

    #[must_use]
    pub fn document_path(&self) -> Option<&Path> {
        self.tabs
            .get(self.active)
            .map(|tab| tab.document.path.as_path())
    }

    #[must_use]
    pub fn error_message(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[must_use]
    pub fn document_scroll_offset(&self) -> f32 {
        self.tabs
            .get(self.active)
            .map_or(0.0, |tab| tab.scroll_offset)
    }

    #[must_use]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    #[must_use]
    pub const fn outline_visible(&self) -> bool {
        self.show_outline
    }

    #[must_use]
    pub fn search_status(&self) -> Option<(usize, usize)> {
        self.tabs
            .get(self.active)
            .filter(|tab| tab.search.open)
            .map(|tab| (tab.search.current(), tab.search.matches.len()))
    }

    fn activate_tab(&mut self, path: &Path) -> bool {
        if let Some(index) = self.tabs.iter().position(|tab| tab.document.path == path) {
            self.active = index;
            self.error = None;
            true
        } else {
            false
        }
    }

    fn load(&mut self, path: &Path) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        if self.activate_tab(&canonical) {
            return;
        }
        match Document::load(path) {
            Ok(document) => {
                self.tabs.push(DocumentTab {
                    pending_load: false,
                    load_error: None,
                    restore_scroll: None,
                    restore_position: None,
                    id: self.tab_ids.fetch_add(1, Ordering::Relaxed),
                    document,
                    markdown_cache: CommonMarkCache::default(),
                    document_layout: egui_commonmark::DocumentLayout::default(),
                    math: MathRenderer::default(),
                    mermaid: crate::mermaid::MermaidRenderer::default(),
                    scroll_offset: 0.0,
                    max_scroll_offset: 0.0,
                    search: crate::search::Search::default(),
                    heading_target: None,
                    fragment_target: None,
                    navigation_error: None,
                    fonts_checked: false,
                    title_fonts_checked: false,
                    image_uris: Arc::default(),
                });
                self.active = self.tabs.len() - 1;
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn close_tab(&mut self, index: usize, context: &egui::Context) {
        let tab = self.remove_tab(index);
        for uri in tab.image_uris.lock().expect("image references lock").iter() {
            context.forget_image(uri);
        }
    }

    fn reload(&mut self, context: &egui::Context) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        match Document::load(&tab.document.path) {
            Ok(document) => {
                for uri in tab
                    .image_uris
                    .lock()
                    .expect("image references lock")
                    .drain()
                {
                    context.forget_image(&uri);
                }
                tab.document = document;
                tab.pending_load = false;
                tab.load_error = None;
                tab.navigation_error = None;
                tab.markdown_cache = CommonMarkCache::default();
                tab.document_layout = egui_commonmark::DocumentLayout::default();
                tab.math = MathRenderer::default();
                tab.mermaid = crate::mermaid::MermaidRenderer::default();
                tab.heading_target = None;
                tab.fragment_target = None;
                tab.fonts_checked = false;
                tab.title_fonts_checked = false;
                tab.search.invalidate();
                self.error = None;
                context.request_repaint();
            }
            Err(error) => self.error = Some(format!("Could not reload: {error}")),
        }
    }

    fn remove_tab(&mut self, index: usize) -> DocumentTab {
        let tab = self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        tab
    }

    fn open_dialog(&mut self) {
        self.picked_files
            .extend(self.services.choose_markdown_files());
    }

    fn handle_drops(&mut self, context: &egui::Context) {
        let paths = context.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_owned())
                .collect::<Vec<_>>()
        });
        self.load_many(&paths);
    }

    fn load_many(&mut self, paths: &[PathBuf]) {
        let mut errors = Vec::new();
        for path in paths {
            self.load(path);
            if let Some(error) = self.error.take() {
                errors.push(error);
            }
        }
        if !errors.is_empty() {
            self.error = Some(errors.join("\n"));
        }
    }

    fn handle_link(&mut self, destination: &str) {
        let document_path = self.document_path();
        let result = match links::resolve(destination, document_path) {
            LinkAction::Browser(url) => self.services.open_browser(&url),
            LinkAction::Markdown { path, fragment } => {
                self.load(&path);
                if self.error.is_none() {
                    self.tabs[self.active].fragment_target = fragment;
                }
                return;
            }
            LinkAction::Anchor(fragment) => {
                self.error = None;
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.fragment_target = Some(fragment);
                }
                return;
            }
            LinkAction::Inert => return,
        };
        if let Err(error) = result {
            self.error = Some(format!("Could not open link: {error}"));
        }
    }

    fn intercept_links(&mut self, context: &egui::Context) {
        let destinations = context.output_mut(|output| {
            let mut retained = Vec::with_capacity(output.commands.len());
            let mut destinations = Vec::new();
            for command in std::mem::take(&mut output.commands) {
                if let egui::OutputCommand::OpenUrl(open) = command {
                    destinations.push(open.url);
                } else {
                    retained.push(command);
                }
            }
            output.commands = retained;
            destinations
        });
        for destination in destinations {
            self.handle_link(&destination);
            context.request_repaint();
        }
    }

    fn landing_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(((ui.available_height() - 360.0) * 0.35).max(16.0));
                ui.heading("FastMarkdownViewer");
                ui.label("Drop a Markdown file here, or open one.");
                ui.add_space(12.0);
                if ui.button("Open Markdown file…").clicked() {
                    self.open_dialog();
                }
                ui.add_space(8.0);
                ui.weak("Read-only · no history · no telemetry");
                ui.add_space(20.0);
                ui.strong("Keyboard shortcuts");
                for (shortcut, action) in [
                    ("Ctrl+O", "Open a Markdown file"),
                    ("Ctrl+F", "Show / hide Find"),
                    ("Ctrl+H", "Show / hide headings"),
                    ("Enter / Shift+Enter", "Next / previous match"),
                    ("Ctrl+Tab / Ctrl+Shift+Tab", "Next / previous tab"),
                    ("Ctrl+W", "Close tab"),
                    ("F5 / Ctrl+R", "Reload file"),
                    ("Ctrl+mouse wheel", "Zoom text"),
                ] {
                    ui.label(format!(
                        "{}   —   {action}",
                        crate::platform::shortcut_label(shortcut)
                    ));
                }
                ui.add_space(8.0);
                ui.weak("Drag a tab outside the window to open it in a new window.");
            });
        });
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let panel = ui.visuals().panel_fill;
        let text = ui.visuals().text_color();
        let mut bar = egui::Frame::new()
            .fill(panel.lerp_to_gamma(text, 0.16))
            .stroke(egui::Stroke::new(1.0, panel.lerp_to_gamma(text, 0.55)))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .corner_radius(6)
            .begin(ui);
        bar.content_ui.spacing_mut().interact_size.y = 24.0;
        egui::MenuBar::new().ui(&mut bar.content_ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Open…").clicked() {
                    self.open_dialog();
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.tabs.is_empty(),
                        egui::Button::new(crate::platform::shortcut_label("Close tab    Ctrl+W")),
                    )
                    .clicked()
                {
                    self.close_tab(self.active, ui.ctx());
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(
                        !self.tabs.is_empty(),
                        egui::Button::new(crate::platform::shortcut_label("Reload    F5 / Ctrl+R")),
                    )
                    .clicked()
                {
                    self.reload(ui.ctx());
                    ui.close();
                }
                if ui.button("Close window").clicked() {
                    self.close_requested = true;
                }
                if ui
                    .button("Quit application")
                    .on_hover_text("Save all open windows and tabs, then exit.")
                    .clicked()
                {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(egui::Id::unique("quit_application"), true)
                    });
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                }
            });
            if ui
                .add_enabled(!self.tabs.is_empty(), egui::Button::new("Find"))
                .on_hover_text(crate::platform::shortcut_label("Show / hide Find (Ctrl+F)"))
                .clicked()
            {
                self.open_find();
            }
            ui.menu_button("Settings", |ui| self.settings_menu(ui));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let handle = ui
                    .add(
                        egui::Button::new("")
                            .min_size(egui::vec2(44.0, ui.spacing().interact_size.y))
                            .fill(panel.lerp_to_gamma(text, 0.30))
                            .stroke(egui::Stroke::new(1.0, panel.lerp_to_gamma(text, 0.80)))
                            .sense(egui::Sense::drag()),
                    )
                    .on_hover_and_drag_cursor(egui::CursorIcon::Grab)
                    .on_hover_text("Move this window");
                handle.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        ui.is_enabled(),
                        "Move this window",
                    )
                });
                for x in [-5.0, 0.0, 5.0] {
                    for y in [-2.5, 2.5] {
                        ui.painter().circle_filled(
                            handle.rect.center() + egui::vec2(x, y),
                            1.4,
                            text,
                        );
                    }
                }
                if handle.drag_started_by(egui::PointerButton::Primary) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            });
        });
        bar.end(ui);
    }

    fn settings_menu(&mut self, ui: &mut egui::Ui) {
        let wrap_id = egui::Id::unique("word_wrap");
        let mut wrap = ui
            .ctx()
            .data(|data| data.get_temp::<bool>(wrap_id).unwrap_or(true));
        if ui
            .checkbox(&mut wrap, "Word wrap")
            .on_hover_text("Wrap prose, table cells, and code. Shared by this session's windows.")
            .changed()
        {
            ui.ctx().data_mut(|data| data.insert_temp(wrap_id, wrap));
            ui.ctx().request_repaint();
        }
        crate::appearance::DocumentWidth::menu(ui);
        ui.checkbox(
            &mut self.show_outline,
            crate::platform::shortcut_label("Outline sidebar    Ctrl+H"),
        );
        let mut automatic = crate::network::automatic_images(ui.ctx());
        if ui.checkbox(&mut automatic, "Automatically load remote images").on_hover_text("Shared by this session's windows. Turning off hides remote images and stops new automatic requests; requests already running may finish.").changed() {
            crate::network::set_automatic_images(ui.ctx(), automatic);
        }
        ui.separator();
        let mut theme = *self.theme.lock().expect("appearance lock");
        let previous = theme;
        ui.menu_button(format!("Color theme: {}", theme.label()), |ui| {
            for choice in ThemeChoice::ALL {
                if ui.radio_value(&mut theme, choice, choice.label()).clicked() {
                    ui.close();
                }
            }
        });
        if theme != previous {
            *self.theme.lock().expect("appearance lock") = theme;
            theme.apply(ui.ctx());
        }
        crate::fonts::menu(ui);

        ui.separator();
        crate::appearance::text_size_menu(ui);
        ui.label(format!(
            "Interface zoom: {:.0}%",
            ui.ctx().zoom_factor() * 100.0
        ));
        egui::gui_zoom::zoom_menu_buttons(ui);
        ui.weak("Appearance is shared by this session’s windows.");
    }

    fn open_find(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.search.open = true;
            self.focus_search = true;
        }
    }

    fn shortcuts(&mut self, context: &egui::Context) {
        if context.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            if let Some(tab) = self.tabs.get_mut(self.active)
                && tab.search.open
            {
                tab.search.open = false;
                context.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            } else {
                self.open_find();
            }
        }
        if context.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::W))
            && !self.tabs.is_empty()
        {
            self.close_tab(self.active, context);
        }
        if context.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, egui::Key::F5)
                || input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)
        }) {
            self.reload(context);
        }
        if context.input_mut(|input| {
            input.consume_key(egui::Modifiers::COMMAND, egui::Key::H)
                || input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::O,
                )
        }) {
            self.show_outline = !self.show_outline;
        }
        if !self.tabs.is_empty() {
            let backwards = context.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                    egui::Key::Tab,
                )
            });
            let forwards =
                context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Tab));
            if backwards || forwards {
                self.active = (self.active + if backwards { self.tabs.len() - 1 } else { 1 })
                    % self.tabs.len();
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let previous = context.input_mut(|input| {
                input.consume_key(egui::Modifiers::SHIFT, egui::Key::F3)
                    || (tab.search.open
                        && input.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter))
            });
            let next = context.input_mut(|input| {
                input.consume_key(egui::Modifiers::NONE, egui::Key::F3)
                    || (tab.search.open
                        && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            });
            if previous || next {
                tab.search.open = true;
                tab.search.advance(previous);
            }
        }
        if context.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.tab_drag.take().is_some() {
                self.drag_cancelled = true;
                return;
            }
            if let Some(tab) = self.tabs.get_mut(self.active)
                && tab.search.open
            {
                tab.search.open = false;
                context.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            } else {
                self.error = None;
            }
        }
    }

    fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        if self.tabs.is_empty() {
            return;
        }
        // Labels are visible even when their restored documents remain unloaded.
        for tab in &mut self.tabs {
            if !tab.title_fonts_checked {
                crate::fonts::ensure_for_text(ui.ctx(), &tab.document.title);
                tab.title_fonts_checked = true;
            }
        }
        let mut close = None;
        let mut detach = None;
        let mut rename = None;
        let mut reveal = None;
        let mut tab_rects = Vec::new();
        egui::ScrollArea::horizontal()
            .id_salt("tabs")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (index, tab) in self.tabs.iter().enumerate() {
                        ui.push_id(tab.id, |ui| {
                            let response = ui
                                .add(egui::Button::selectable(index == self.active, &tab.document.title)
                                    .sense(egui::Sense::click_and_drag()))
                                .on_hover_cursor(egui::CursorIcon::Grab)
                                .on_hover_text(format!("{}\nDrag to reorder, move to another viewer window, or create a new window.", tab.document.path.display()));
                            tab_rects.push((tab.id, response.rect));
                            if response.is_pointer_button_down_on()
                                && ui.input(|input| input.pointer.primary_down())
                                && self.tab_drag.is_none()
                                && !self.drag_cancelled
                                && let Some(origin) = ui.input(|input| input.pointer.press_origin())
                            {
                                self.tab_drag = Some(TabDrag { tab_id: tab.id, origin, latest: origin });
                            }
                            response.context_menu(|ui| {
                                if ui.button("Rename file…").clicked() {
                                    rename = Some((tab.id, tab.document.title.clone()));
                                    ui.close();
                                }
                                if ui.button(if cfg!(target_os = "windows") { "Show in Explorer" } else { "Show in file manager" }).clicked() {
                                    reveal = Some(tab.document.path.clone());
                                    ui.close();
                                }
                                if ui.button("Move to new window").clicked() {
                                    detach = Some(tab.id);
                                    ui.close();
                                }
                            });
                            if response.clicked() {
                                self.active = index;
                            }
                            if response.middle_clicked() {
                                close = Some(index);
                            }
                            if ui
                                .small_button("×")
                                .on_hover_text(crate::platform::shortcut_label("Close tab (Ctrl+W)"))
                                .clicked()
                            {
                                close = Some(index);
                            }
                            ui.separator();
                        });
                    }
                    if ui
                        .button("+")
                        .on_hover_text(crate::platform::shortcut_label("Open file in a tab (Ctrl+O)"))
                        .clicked()
                    {
                        self.open_dialog();
                    }
                });
            });
        if let Some(index) = close {
            self.close_tab(index, ui.ctx());
            self.tab_drag = None;
        }
        if let Some((tab_id, name)) = rename {
            self.rename_dialog = Some(RenameDialog {
                tab_id,
                name,
                focus: true,
                error: None,
            });
        }
        if let Some(path) = reveal
            && let Err(error) = self.services.reveal_in_file_manager(&path)
        {
            self.error = Some(format!("Could not show file: {error}"));
        }
        if let Some(tab_id) = detach {
            self.request_detach(ui.ctx(), tab_id, None);
        }
        self.finish_tab_drag(ui.ctx(), &tab_rects);
        ui.separator();
    }

    fn rename_tab(
        &mut self,
        context: &egui::Context,
        tab_id: u64,
        name: &str,
    ) -> Result<(), String> {
        let tab = self
            .tabs
            .iter_mut()
            .find(|tab| tab.id == tab_id)
            .ok_or("The tab is no longer open.")?;
        let document = crate::file_actions::rename_document(&tab.document.path, name)?;
        for uri in tab
            .image_uris
            .lock()
            .expect("image references lock")
            .drain()
        {
            context.forget_image(&uri);
        }
        tab.document = document;
        tab.markdown_cache = CommonMarkCache::default();
        tab.document_layout = egui_commonmark::DocumentLayout::default();
        tab.math = MathRenderer::default();
        tab.mermaid = crate::mermaid::MermaidRenderer::default();
        tab.heading_target = None;
        tab.fragment_target = None;
        tab.search.invalidate();
        tab.fonts_checked = false;
        tab.title_fonts_checked = false;
        context.request_repaint();
        Ok(())
    }

    fn rename_ui(&mut self, context: &egui::Context) {
        let Some(mut dialog) = self.rename_dialog.take() else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        crate::fonts::ensure_for_text(context, &dialog.name);
        egui::Modal::new(egui::Id::unique("rename file")).show(context, |ui| {
            ui.heading("Rename file");
            ui.label("Filename only. The file stays in its current folder.");
            let response = ui.text_edit_singleline(&mut dialog.name);
            if response.changed() {
                crate::fonts::ensure_for_text(context, &dialog.name);
            }
            if dialog.focus {
                response.request_focus();
                dialog.focus = false;
            }
            if let Some(error) = &dialog.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.horizontal(|ui| {
                submit = ui.button("Rename").clicked();
                cancel = ui.button("Cancel").clicked();
            });
            submit |=
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            cancel |=
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        });
        if cancel {
            return;
        }
        if submit {
            match self.rename_tab(context, dialog.tab_id, &dialog.name) {
                Ok(()) => {
                    self.error = None;
                    return;
                }
                Err(error) => dialog.error = Some(error),
            }
        }
        self.rename_dialog = Some(dialog);
    }

    fn finish_tab_drag(&mut self, context: &egui::Context, tab_rects: &[(u64, egui::Rect)]) {
        if self.drag_cancelled {
            if !context.input(|input| input.pointer.primary_down()) {
                self.drag_cancelled = false;
            }
            return;
        }
        let Some(mut drag) = self.tab_drag else {
            return;
        };
        let (released, down, focused, bounds) = context.input(|input| {
            let release = input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => Some(*pos),
                _ => None,
            });
            if let Some(position) = release.or_else(|| input.pointer.latest_pos()) {
                drag.latest = position;
            }
            let viewport = input.viewport();
            let bounds = viewport
                .outer_rect
                .zip(viewport.inner_rect)
                .map_or(input.viewport_rect(), |(outer, inner)| {
                    outer.translate(-inner.min.to_vec2())
                });
            (
                release.is_some(),
                input.pointer.primary_down(),
                input.focused,
                bounds,
            )
        });
        self.tab_drag = Some(drag);
        if !focused {
            self.tab_drag = None;
            self.drag_cancelled = down;
        } else if released {
            self.tab_drag = None;
            // A normal click or a release over the title bar/document must not tear out a tab.
            if drag.latest.distance(drag.origin) >= 12.0
                && !bounds.expand(8.0).contains(drag.latest)
            {
                self.request_detach(context, drag.tab_id, Some(drag.latest));
            } else if drag.latest.distance(drag.origin) >= 12.0
                && let Some((target, _)) = tab_rects
                    .iter()
                    .find(|(_, rect)| rect.contains(drag.latest))
                && let Some(from) = self.tabs.iter().position(|tab| tab.id == drag.tab_id)
                && let Some(to) = self.tabs.iter().position(|tab| tab.id == *target)
            {
                let active_id = self.tabs[self.active].id;
                let tab = self.tabs.remove(from);
                self.tabs.insert(to, tab);
                self.active = self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == active_id)
                    .unwrap();
                context.request_repaint();
            }
        } else if !down {
            self.tab_drag = None;
        } else if drag.latest.distance(drag.origin) >= 12.0 {
            context.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
    }

    fn request_detach(
        &mut self,
        context: &egui::Context,
        tab_id: u64,
        pointer: Option<egui::Pos2>,
    ) {
        let (position, size) = context.input(|input| {
            let viewport = input.viewport();
            let position = viewport.inner_rect.map(|inner| {
                pointer.map_or(inner.min + egui::vec2(40.0, 40.0), |pointer| {
                    inner.min + pointer.to_vec2() - egui::vec2(80.0, 20.0)
                })
            });
            // Keep a detached maximized window manageable, including on another monitor.
            let size = input
                .viewport_rect()
                .size()
                .clamp(egui::vec2(420.0, 280.0), egui::vec2(1000.0, 800.0));
            (position, size)
        });
        self.detach_request = Some(DetachRequest {
            tab_id,
            pointer,
            position,
            size,
        });
    }

    fn find_ui(&mut self, ui: &mut egui::Ui) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if !tab.search.open {
            return;
        }
        crate::fonts::ensure_for_text(ui.ctx(), &tab.search.query);
        ui.horizontal_wrapped(|ui| {
            ui.label("Find:");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut tab.search.query)
                        .id_salt(("find", tab.id))
                        .hint_text("Find (* wildcard)…")
                        .desired_width(180.0),
                )
                .on_hover_text(
                    r"* matches any text on the same line. Use \* for a literal asterisk.",
                );
            if response.changed() {
                crate::fonts::ensure_for_text(ui.ctx(), &tab.search.query);
            }
            if self.focus_search {
                response.request_focus();
                self.focus_search = false;
            }
            ui.label(format!(
                "{} / {}",
                tab.search.current(),
                tab.search.matches.len()
            ));
            if ui
                .add_enabled(
                    !tab.search.matches.is_empty(),
                    egui::Button::new("Previous"),
                )
                .clicked()
            {
                tab.search.advance(true);
            }
            if ui
                .add_enabled(!tab.search.matches.is_empty(), egui::Button::new("Next"))
                .clicked()
            {
                tab.search.advance(false);
            }
            ui.checkbox(&mut tab.search.case_sensitive, "Match case");
            if ui
                .small_button("Close find")
                .on_hover_text("Escape")
                .clicked()
            {
                tab.search.open = false;
                response.surrender_focus();
            }
        });
        ui.separator();
    }

    fn reading_ui(&mut self, ui: &mut egui::Ui) {
        self.load_active();
        if let Some(error) = &self.tabs[self.active].load_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Retry loading file").clicked() {
                self.reload(ui.ctx());
            }
            return;
        }
        let tab = &mut self.tabs[self.active];
        if !tab.fonts_checked {
            crate::fonts::ensure_for_text(ui.ctx(), &tab.document.source);
            tab.fonts_checked = true;
        }
        if self.show_outline {
            Self::document_outline(ui, tab, &mut self.show_outline);
        }
        tab.apply_keyboard_scroll(ui.ctx(), ui.available_height());
        // Offscreen document nodes remain available while a screen reader is active.
        let virtualized = tab.document.source.len() >= 128 * 1024
            && ui
                .ctx()
                .accesskit_node_builder(ui.unique_id(), |_| ())
                .is_none();
        let selection_id = ui.make_persistent_id(("selection-during-reflow", tab.id));
        let selection = virtualized.then(|| {
            ui.ctx()
                .plugin::<egui::text_selection::LabelSelectionState>()
        });
        let saved_selection = selection.as_ref().and_then(|selection| {
            let mut selection = selection.lock();
            if let Some(saved) = ui.ctx().data_mut(|data| {
                let saved =
                    data.get_temp::<egui::text_selection::LabelSelectionState>(selection_id);
                data.remove::<egui::text_selection::LabelSelectionState>(selection_id);
                saved
            }) {
                *selection = saved;
            }
            selection.has_selection().then(|| selection.clone())
        });
        let output = ui
            .scope(|ui| {
                // Reserve space for visible bars instead of fading overlays over text.
                // Nested table/code scroll areas inherit the same style.
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                ui.spacing_mut().scroll.content_margin = egui::Margin::same(4);
                // The solid bar animates its allocation during opening. Reserve its
                // final width so that a large document needs only one measurement.
                let reading_width = ui.available_width() - ui.spacing().scroll.allocated_width();
                egui::ScrollArea::both()
                    .id_salt(("document", tab.id))
                    .vertical_scroll_offset(tab.scroll_offset)
                    .auto_shrink([false, false])
                    .show_viewport(ui, |ui, viewport| {
                        // A horizontal scroll area otherwise offers unlimited width.
                        // Keep prose wrapping to the visible viewport, while allowing
                        // oversized objects to grow the scrollable content bounds.
                        let width = crate::appearance::DocumentWidth::current(ui.ctx());
                        let available = if virtualized {
                            reading_width
                        } else {
                            viewport.width()
                        };
                        ui.set_max_width(width.available(available - 8.0));
                        tab.document_ui(ui, virtualized)
                    })
            })
            .inner;
        let offset = output.state.clamped_offset().y;
        tab.max_scroll_offset = (output.content_size.y - output.inner_rect.height()).max(0.0);
        tab.scroll_offset = (offset + output.inner).clamp(0.0, tab.max_scroll_offset);
        if output.inner.abs() >= 1.0 && (tab.scroll_offset - offset).abs() >= 1.0 {
            // Draw again at the corrected offset before presenting this frame.
            // The discarded pass may have clipped the previous selection.
            if let Some(saved) = saved_selection {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(selection_id, saved));
            }
            ui.ctx()
                .request_discard("Keep the same text in view while reflowing");
            ui.ctx().request_repaint();
        }
        // Native startup can run a sizing pass before the viewport has its final
        // dimensions. Reapply the saved position once after that initial layout.
        if let Some(offset) = tab.restore_scroll.take() {
            tab.scroll_offset = tab
                .restore_position
                .take()
                .and_then(|position| tab.document_layout.scroll_to_position(position.into()))
                .map_or(offset, |offset| offset.clamp(0.0, tab.max_scroll_offset));
            ui.ctx().request_repaint();
        }
        if let Some(error) = tab.navigation_error.take() {
            self.error = Some(error);
        }
    }

    fn document_outline(ui: &mut egui::Ui, tab: &mut DocumentTab, open: &mut bool) {
        egui::Panel::left("outline")
            .resizable(true)
            .default_size(190.0)
            .size_range(100.0..=320.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Outline");
                    if ui.small_button("Hide").clicked() {
                        *open = false;
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("outline", tab.id))
                    .show(ui, |ui| {
                        if tab.markdown_cache.navigation.headings.is_empty() {
                            ui.weak("No headings");
                        }
                        for (index, heading) in
                            tab.markdown_cache.navigation.headings.iter().enumerate()
                        {
                            ui.horizontal(|ui| {
                                ui.add_space(f32::from(heading.level.saturating_sub(1)) * 10.0);
                                if ui
                                    .add(egui::Button::new(&heading.text).frame(false).wrap())
                                    .clicked()
                                {
                                    tab.heading_target = Some(index);
                                }
                            });
                        }
                    });
            });
    }

    fn apply_zoom_input(context: &egui::Context) {
        let wheel_points = context.input_mut(|input| {
            let mut wheel_points = 0.0;
            input.events.retain(|event| {
                let points = match event {
                    egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                        ..
                    } if modifiers.ctrl || modifiers.command => match unit {
                        egui::MouseWheelUnit::Point => delta.y,
                        egui::MouseWheelUnit::Line => delta.y * 24.0,
                        egui::MouseWheelUnit::Page => delta.y * 120.0,
                    },
                    _ => return true,
                };
                wheel_points += points;
                false
            });
            wheel_points
        });
        if wheel_points.abs() > f32::EPSILON {
            let zoom_delta = (wheel_points * 0.0015).exp();
            context.set_zoom_factor(
                (context.zoom_factor() * zoom_delta).clamp(MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR),
            );
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let context = ui.ctx().clone();
        if ui.input(|input| input.focused) {
            let id = context.viewport_id();
            context.data_mut(|data| data.insert_temp(egui::Id::unique("last_focused_window"), id));
        }
        self.load_active();
        Self::apply_zoom_input(&context);
        self.handle_drops(&context);
        if self.rename_dialog.is_none() {
            self.shortcuts(&context);
        }
        if self.rename_dialog.is_none()
            && context.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O))
        {
            self.open_dialog();
        }
        if let Some(tab) = self.tabs.get_mut(self.active)
            && !tab.fonts_checked
        {
            crate::fonts::ensure_for_text(&context, &tab.document.source);
            tab.fonts_checked = true;
        }

        ui.painter()
            .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
        egui::Frame::central_panel(ui.style())
            .inner_margin(egui::Margin::symmetric(18, 12))
            .show(ui, |ui| {
                self.menu_bar(ui);
                self.tabs_ui(ui);
                self.find_ui(ui);
                if let Some(error) = self.error.clone() {
                    let mut dismiss = false;
                    egui::Frame::new()
                        .fill(ui.visuals().error_fg_color.gamma_multiply(0.08))
                        .corner_radius(5)
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        dismiss = ui.small_button("Dismiss").clicked();
                                    },
                                );
                            });
                        });
                    if dismiss {
                        self.error = None;
                    }
                    ui.add_space(6.0);
                }
                if self.tabs.is_empty() {
                    self.landing_ui(ui);
                } else {
                    self.reading_ui(ui);
                }
            });

        self.intercept_links(&context);
        self.rename_ui(&context);
        let title = self.tabs.get(self.active).map_or_else(
            || "FastMarkdownViewer".to_owned(),
            |tab| format!("{} — FastMarkdownViewer", tab.document.title),
        );
        if self.native_title.as_ref() != Some(&title) {
            context.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.native_title = Some(title);
        }
    }
}

impl ViewerWindow {
    fn load_active(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if !tab.pending_load {
            return;
        }
        tab.pending_load = false;
        match Document::load(&tab.document.path) {
            Ok(document) => tab.document = document,
            Err(error) => tab.load_error = Some(error.to_string()),
        }
    }

    fn restore_session(&mut self, window: crate::persistence::Window) {
        self.show_outline = window.outline;
        self.tabs = window
            .tabs
            .into_iter()
            .map(|tab| DocumentTab {
                pending_load: true,
                load_error: None,
                restore_scroll: Some(tab.scroll),
                restore_position: tab.position,
                id: self.tab_ids.fetch_add(1, Ordering::Relaxed),
                document: Document {
                    title: tab
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    path: tab.path,
                    source: String::new(),
                    base_uri: String::new(),
                },
                markdown_cache: CommonMarkCache::default(),
                document_layout: egui_commonmark::DocumentLayout::default(),
                math: MathRenderer::default(),
                mermaid: crate::mermaid::MermaidRenderer::default(),
                scroll_offset: tab.scroll,
                max_scroll_offset: 0.0,
                search: crate::search::Search::default(),
                heading_target: None,
                fragment_target: None,
                navigation_error: None,
                fonts_checked: false,
                title_fonts_checked: false,
                image_uris: Arc::default(),
            })
            .collect();
        self.active = window.active.min(self.tabs.len().saturating_sub(1));
    }

    fn session(&self) -> crate::persistence::Window {
        crate::persistence::Window {
            tabs: self
                .tabs
                .iter()
                .map(|tab| crate::persistence::Tab {
                    path: tab.document.path.clone(),
                    scroll: tab.scroll_offset,
                    position: tab.restore_position.or_else(|| {
                        tab.document_layout
                            .reading_position(tab.scroll_offset)
                            .map(Into::into)
                    }),
                })
                .collect(),
            active: self.active,
            outline: self.show_outline,
        }
    }
}

impl DocumentTab {
    fn apply_keyboard_scroll(&mut self, context: &egui::Context, page_height: f32) {
        enum Command {
            Delta(f32),
            Start,
            End,
        }

        if context.egui_wants_keyboard_input() {
            return;
        }
        let command = context.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
                Some(Command::Start)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
                Some(Command::End)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)
                || input.consume_key(egui::Modifiers::NONE, egui::Key::Space)
            {
                Some(Command::Delta(page_height * PAGE_SCROLL_FRACTION))
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp) {
                Some(Command::Delta(-page_height * PAGE_SCROLL_FRACTION))
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                Some(Command::Delta(LINE_SCROLL_POINTS))
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                Some(Command::Delta(-LINE_SCROLL_POINTS))
            } else {
                None
            }
        });

        match command {
            Some(Command::Delta(delta)) => {
                self.scroll_offset = (self.scroll_offset + delta).max(0.0);
            }
            Some(Command::Start) => self.scroll_offset = 0.0,
            Some(Command::End) => {
                self.scroll_offset = self.max_scroll_offset;
            }
            None => {}
        }
    }

    fn document_ui(&mut self, ui: &mut egui::Ui, virtualized: bool) -> f32 {
        crate::appearance::scale_document_text(ui);
        let fragment = self.fragment_target.take();
        let fragment_pending = fragment.as_deref().filter(|fragment| {
            !fragment.is_empty()
                && (!virtualized || self.markdown_cache.navigation.headings.is_empty())
        });
        if let Some(fragment) = fragment.as_deref()
            && !fragment.is_empty()
            && fragment_pending.is_none()
        {
            self.resolve_heading(fragment);
        }
        self.markdown_cache.navigation.capture_text = self.search.open;
        self.markdown_cache.navigation.clear();
        if virtualized
            && self.search.open
            && let Some((text, _)) = self.document_layout.search_view()
        {
            self.search.update_matches(text, ui.ctx());
            if self.search.jump {
                self.markdown_cache.navigation.scroll_target =
                    self.search.matches.get(self.search.selected).cloned();
            }
        } else if !self.search.open {
            self.markdown_cache.navigation.scroll_target = None;
        }
        let scroll_correction = self.render_markdown(ui, virtualized);
        let pending_reflow = virtualized && self.document_layout.has_pending_reflow();
        let jump_animation = if pending_reflow {
            egui::style::ScrollAnimation::none()
        } else {
            ui.style().scroll_animation
        };
        let keep_position = !self.search.jump
            && self.heading_target.is_none()
            && fragment.is_none()
            && self.restore_scroll.is_none();
        if fragment.as_deref() == Some("") {
            self.scroll_offset = 0.0;
            ui.scroll_to_rect_animation(
                egui::Rect::from_min_size(ui.min_rect().min, egui::vec2(1.0, 1.0)),
                Some(egui::Align::TOP),
                jump_animation,
            );
        } else if let Some(fragment) = fragment_pending {
            self.resolve_heading(fragment);
        }
        let navigation = &mut self.markdown_cache.navigation;
        navigation.scroll_target = None;
        if let Some(index) = self.heading_target.take()
            && let Some(heading) = navigation.headings.get(index)
        {
            ui.scroll_to_rect_animation(
                egui::Rect::from_min_size(heading.position, egui::vec2(1.0, 24.0)),
                Some(egui::Align::TOP),
                jump_animation,
            );
        }
        let search_view = virtualized
            .then(|| self.document_layout.search_view())
            .flatten();
        self.search
            .paint(ui, navigation, search_view, jump_animation);
        if keep_position {
            scroll_correction
        } else {
            0.0
        }
    }

    fn resolve_heading(&mut self, fragment: &str) {
        let mut used = HashSet::new();
        self.heading_target = self
            .markdown_cache
            .navigation
            .headings
            .iter()
            .position(|heading| {
                let base = heading
                    .id
                    .clone()
                    .unwrap_or_else(|| links::heading_slug(&heading.text));
                let mut slug = base.clone();
                let mut suffix = 1;
                while !used.insert(slug.clone()) {
                    slug = format!("{base}-{suffix}");
                    suffix += 1;
                }
                slug == fragment
            });
        if self.heading_target.is_none() {
            self.navigation_error = Some(format!("Heading not found: #{fragment}"));
        }
    }

    fn render_markdown(&mut self, ui: &mut egui::Ui, virtualized: bool) -> f32 {
        let document = &self.document;
        let math = self.math.clone();
        let render_math = move |ui: &mut egui::Ui, formula: &str, inline: bool| {
            math.show(ui, formula, inline);
        };
        let mermaid = self.mermaid.clone();
        let render_diagram = move |ui: &mut egui::Ui, source: &str| mermaid.show(ui, source);
        let references = self.image_uris.clone();
        let image_gate = move |ui: &mut egui::Ui, uri: &str, alt: &str| {
            references
                .lock()
                .expect("image references lock")
                .insert(uri.to_owned());
            crate::network::image_placeholder(ui, uri, alt)
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let max_image_width = ui.available_width().max(1.0) as usize;
        let viewer = CommonMarkViewer::new()
            .wrap(ui.ctx().data(|data| {
                data.get_temp::<bool>(egui::Id::unique("word_wrap"))
                    .unwrap_or(true)
            }))
            .default_implicit_uri_scheme(document.base_uri.clone())
            .max_image_width(Some(max_image_width))
            .show_alt_text_on_hover(true)
            .enable_scroll_to_heading(true)
            .render_math_fn(Some(&render_math))
            .render_diagram_fn(Some(&render_diagram))
            .image_gate(Some(&image_gate));
        if virtualized {
            if let Some(index) = self.heading_target {
                self.document_layout.reveal_heading(index);
            }
            viewer.show_viewport(
                ui,
                &mut self.markdown_cache,
                &document.source,
                &mut self.document_layout,
            )
        } else {
            viewer.show(ui, &mut self.markdown_cache, &document.source);
            0.0
        }
    }
}
