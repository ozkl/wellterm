//! The application: a tab bar (drawn in egui) and the active terminal.

use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::TermMode;
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Event, EventFilter, Id, Key, Layout, Modifiers,
    MouseWheelUnit, PointerButton, Pos2, Rect, Sense, Stroke, Vec2,
};

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::colors::{Palette, to_color32};
use crate::config::{self, Config};
use crate::input;
use crate::render::{CellMetrics, Frame};
use crate::settings::Settings;
use crate::terminal::{GridSize, Session};

const MIN_FONT_SIZE: f32 = 4.0;
const MAX_FONT_SIZE: f32 = 96.0;
const TAB_BAR_HEIGHT: f32 = 30.0;

struct Tab {
    id: u64,
    session: Session,
    /// The bell rang while this tab was in the background.
    bell: bool,
}

/// Mouse state for the terminal area.
#[derive(Default)]
struct MouseState {
    /// Button currently held down and being reported to the application.
    reported_button: Option<u8>,
    /// Last cell reported for motion events.
    last_cell: Option<(usize, usize)>,
    /// Fractional wheel lines carried over between events.
    wheel_accum: f32,
    /// Selection drag in progress.
    selecting: bool,
}

pub struct WellTerm {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    palette: Palette,
    font_size: f32,
    metrics: Option<CellMetrics>,
    last_grid: GridSize,
    mouse: MouseState,
    /// Modifiers at the time of the most recent key event (for Alt+text).
    mods: Modifiers,
    error: Option<String>,
    window_title: String,
    /// The first tab is opened on the first frame, once fonts are available.
    started: bool,
    config: Config,
    config_path: Option<PathBuf>,
    config_error: Option<String>,
    watcher: Option<config::Watcher>,
    /// When the visual bell started flashing.
    bell_flash: Option<Instant>,
    settings: Settings,
}

impl WellTerm {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: Config,
        config_path: Option<PathBuf>,
        config_error: Option<String>,
    ) -> Self {
        crate::fonts::install(&cc.egui_ctx);
        let palette = Palette::from_config(&config.colors);
        style_ui(&cc.egui_ctx, &palette);
        let watcher = config_path
            .clone()
            .map(|path| config::Watcher::spawn(path, cc.egui_ctx.clone()));

        Self {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            palette,
            font_size: config.font_size,
            metrics: None,
            last_grid: GridSize { cols: 80, rows: 24 },
            mouse: MouseState::default(),
            mods: Modifiers::NONE,
            error: None,
            window_title: String::new(),
            started: false,
            settings: Settings::new(config_path.clone()),
            config,
            config_path,
            config_error,
            watcher,
            bell_flash: None,
        }
    }

    /// Re-read the config file and apply it. On error, keep the current config.
    fn reload_config(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.config_path else {
            return;
        };
        match Config::load(path) {
            Ok(new) => {
                self.config_error = None;
                self.settings.on_external_change(&new);
                self.apply_config(ctx, new);
            }
            Err(err) => self.config_error = Some(err),
        }
    }

    /// Make `new` the active config (from the file or the Settings window).
    fn apply_config(&mut self, ctx: &egui::Context, new: Config) {
        if new == self.config {
            return;
        }
        if new.font_size != self.config.font_size {
            self.font_size = new.font_size;
        }
        self.palette = Palette::from_config(&new.colors);
        style_ui(ctx, &self.palette);
        for tab in &mut self.tabs {
            tab.session.apply_config(&new);
        }
        self.config = new;
    }

    fn padding(&self) -> Vec2 {
        Vec2::new(self.config.window_padding.x, self.config.window_padding.y)
    }

    fn metrics(&mut self, ctx: &egui::Context) -> CellMetrics {
        match self.metrics {
            Some(m) if m.font_size == self.font_size => m,
            _ => {
                let m = CellMetrics::measure(ctx, self.font_size);
                self.metrics = Some(m);
                m
            }
        }
    }

    fn new_tab(&mut self, ctx: &egui::Context) {
        let metrics = self.metrics(ctx);
        let cell_px = metrics.pixels(ctx.pixels_per_point());
        match Session::spawn(ctx, self.last_grid, cell_px, None, &self.config) {
            Ok(session) => {
                self.tabs.push(Tab {
                    id: self.next_id,
                    session,
                    bell: false,
                });
                self.next_id += 1;
                self.active = self.tabs.len() - 1;
                self.error = None;
            }
            Err(err) => self.error = Some(format!("Failed to start shell: {err}")),
        }
    }

    fn close_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.tabs.remove(index);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            } else if index < self.active {
                self.active -= 1;
            }
        }
    }

    fn select_tab(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n > 0 {
            self.active = ((self.active as isize + delta).rem_euclid(n)) as usize;
        }
    }

    fn active_session(&self) -> Option<&Session> {
        self.tabs.get(self.active).map(|t| &t.session)
    }

    fn copy_selection(&self, ctx: &egui::Context) {
        if let Some(text) = self.active_session().and_then(|s| s.selection_text()) {
            ctx.copy_text(text);
        }
    }

    fn zoom(&mut self, delta: f32) {
        self.font_size = if delta == 0.0 {
            self.config.font_size
        } else {
            (self.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        };
    }

    /// Application shortcuts. Returns true when the key was consumed.
    fn handle_shortcut(&mut self, ctx: &egui::Context, key: Key, m: Modifiers) -> bool {
        // On macOS the Command key is free for the app; elsewhere use Ctrl+Shift so
        // that plain Ctrl+<key> keeps reaching the shell.
        let app_mod = if cfg!(target_os = "macos") {
            m.mac_cmd
        } else {
            m.ctrl && m.shift
        };

        if app_mod {
            match key {
                Key::C => self.copy_selection(ctx),
                Key::Comma => self.settings.open(&self.config),
                Key::V => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
                Key::T => self.new_tab(ctx),
                Key::W => self.close_tab(self.active),
                Key::A => {
                    if let Some(s) = self.active_session() {
                        s.select_all();
                    }
                }
                Key::OpenBracket => self.select_tab(-1),
                Key::CloseBracket => self.select_tab(1),
                Key::Plus | Key::Equals => self.zoom(1.0),
                Key::Minus => self.zoom(-1.0),
                Key::Num0 => self.zoom(0.0),
                _ => return false,
            }
            return true;
        }

        if m.ctrl && !m.alt {
            match key {
                Key::Tab => self.select_tab(if m.shift { -1 } else { 1 }),
                Key::PageUp if !m.shift => self.select_tab(-1),
                Key::PageDown if !m.shift => self.select_tab(1),
                Key::Plus | Key::Equals => self.zoom(1.0),
                Key::Num0 if !m.shift => self.zoom(0.0),
                _ => return false,
            }
            return true;
        }

        if m.shift && !m.ctrl && !m.alt {
            let Some(session) = self.active_session() else {
                return false;
            };
            let alt_screen = session.mode().contains(TermMode::ALT_SCREEN);
            match key {
                Key::PageUp if !alt_screen => session.scroll_page(true),
                Key::PageDown if !alt_screen => session.scroll_page(false),
                Key::Insert => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
                _ => return false,
            }
            return true;
        }
        false
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut close = None;
        let mut activate = None;
        let mut add = false;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            let available = ui.available_width() - 40.0;
            let count = self.tabs.len().max(1) as f32;
            let tab_width = (available / count - 4.0).clamp(60.0, 220.0);

            for (i, tab) in self.tabs.iter().enumerate() {
                let active = i == self.active;
                let title = tab
                    .session
                    .title
                    .clone()
                    .unwrap_or_else(|| "shell".to_owned());
                let title = if tab.bell {
                    format!("🔔 {title}")
                } else {
                    title
                };
                let (rect, response) = ui.allocate_exact_size(
                    Vec2::new(tab_width, TAB_BAR_HEIGHT - 6.0),
                    Sense::click(),
                );
                let painter = ui.painter_at(rect);

                // Tab colors come from the terminal palette so they suit any theme.
                let bg = to_color32(self.palette.background);
                let fg = to_color32(self.palette.foreground);
                let fill = if active {
                    bg
                } else if response.hovered() {
                    blend(tab_bar_color(bg), fg, 0.16)
                } else {
                    blend(tab_bar_color(bg), fg, 0.07)
                };
                painter.rect_filled(rect, CornerRadius::same(5), fill);
                if active {
                    let accent = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0));
                    painter.rect_filled(
                        accent,
                        CornerRadius::same(1),
                        to_color32(self.palette.cursor),
                    );
                }

                // Close button.
                let close_rect = Rect::from_center_size(
                    Pos2::new(rect.right() - 12.0, rect.center().y),
                    Vec2::splat(16.0),
                );
                let close_resp = ui.interact(
                    close_rect,
                    Id::unique(("tab-close", tab.id)),
                    Sense::click(),
                );
                if close_resp.hovered() {
                    painter.rect_filled(close_rect, CornerRadius::same(3), blend(fill, fg, 0.2));
                }
                let text_color = if active { fg } else { blend(fg, bg, 0.35) };
                let c = close_rect.center();
                let d = 3.5;
                let stroke = Stroke::new(1.3, text_color);
                painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], stroke);
                painter.line_segment([c + Vec2::new(-d, d), c + Vec2::new(d, -d)], stroke);

                // Title, elided to fit.
                let font = egui::FontId::proportional(12.5);
                let max_text = (rect.width() - 34.0).max(10.0);
                let label = elide(&ctx, &title, &font, max_text);
                painter.text(
                    Pos2::new(rect.left() + 10.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    font,
                    text_color,
                );

                if close_resp.clicked() || response.middle_clicked() {
                    close = Some(i);
                } else if response.clicked() {
                    activate = Some(i);
                }
                response.on_hover_text(&title);
            }

            let plus = ui.add_sized(
                Vec2::new(28.0, TAB_BAR_HEIGHT - 6.0),
                egui::Button::new("+").frame(false),
            );
            if plus.on_hover_text(new_tab_hint()).clicked() {
                add = true;
            }
        });

        if let Some(i) = activate {
            self.active = i;
        }
        if let Some(i) = close {
            self.close_tab(i);
        }
        if add {
            self.new_tab(&ctx);
        }
    }

    fn terminal_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let metrics = self.metrics(&ctx);
        let full = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(full, Sense::click_and_drag());
        let padding = self.padding();
        let inner = full.shrink2(padding);

        let cols = ((inner.width() / metrics.width).floor() as usize).max(2);
        let rows = ((inner.height() / metrics.height).floor() as usize).max(1);
        let grid = GridSize { cols, rows };
        self.last_grid = grid;
        let cell_px = metrics.pixels(ctx.pixels_per_point());

        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        tab.session.resize(grid, cell_px);

        // Keep keyboard focus on the terminal and receive Tab/arrows/Escape ourselves.
        // While a menu or the Settings window is open, the terminal leaves input to them.
        let menu_open = response.context_menu_opened() || self.settings.is_open();
        if !menu_open {
            response.request_focus();
        }
        ctx.memory_mut(|mem| {
            mem.set_focus_lock_filter(
                response.id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));

        if !menu_open {
            self.handle_keyboard(&ctx);
            self.handle_mouse(&ctx, &response, inner, metrics);
        }

        if response.hovered() {
            ctx.set_cursor_icon(CursorIcon::Text);
        }

        // Paint.
        let painter = ui.painter_at(full);
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        {
            let term = tab.session.term.lock();
            Frame {
                painter: &painter,
                origin: inner.min,
                metrics,
                palette: &self.palette,
                focused,
                bold_is_bright: self.config.bold_is_bright,
            }
            .paint(&term);
        }

        // Visual bell: a quick flash that fades out.
        if let Some(start) = self.bell_flash {
            let duration = Duration::from_millis(self.config.bell.duration_ms.max(1));
            let elapsed = start.elapsed();
            if elapsed < duration {
                let fade = 1.0 - elapsed.as_secs_f32() / duration.as_secs_f32();
                let color = to_color32(
                    self.config
                        .bell
                        .color
                        .map(|c| c.0)
                        .unwrap_or(self.palette.foreground),
                );
                painter.rect_filled(full, 0.0, color.gamma_multiply(0.3 * fade));
                ctx.request_repaint();
            } else {
                self.bell_flash = None;
            }
        }

        self.context_menu(&response);
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    self.mods = modifiers;
                    if self.handle_shortcut(ctx, key, modifiers) {
                        continue;
                    }
                    let Some(session) = self.active_session() else {
                        continue;
                    };
                    if let Some(bytes) = input::key_to_bytes(key, modifiers, session.mode()) {
                        session.write_user_input(bytes);
                    }
                }
                Event::Key { modifiers, .. } | Event::ModifiersChanged(modifiers) => {
                    self.mods = modifiers
                }
                Event::Text(text) => {
                    let Some(session) = self.active_session() else {
                        continue;
                    };
                    // Alt+key sends ESC-prefixed text (except on macOS, where Option composes characters).
                    let alt_prefix = self.mods.alt && !self.mods.ctrl && !cfg!(target_os = "macos");
                    let mut bytes = Vec::with_capacity(text.len() + 1);
                    if alt_prefix {
                        bytes.push(0x1b);
                    }
                    bytes.extend_from_slice(text.as_bytes());
                    session.write_user_input(bytes);
                }
                Event::Ime(egui::ImeEvent::Commit(text)) => {
                    if let Some(session) = self.active_session() {
                        session.write_user_input(text.into_bytes());
                    }
                }
                Event::Paste(text) => {
                    if let Some(session) = self.active_session() {
                        session.paste(&text);
                    }
                }
                Event::Copy => self.copy_selection(ctx),
                _ => {}
            }
        }
    }

    fn handle_mouse(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        inner: Rect,
        metrics: CellMetrics,
    ) {
        let Some(session) = self.tabs.get(self.active).map(|t| &t.session) else {
            return;
        };
        let grid = session.size();
        let mode = session.mode();

        let to_cell = |pos: Pos2| -> (usize, usize, Side) {
            let x = ((pos.x - inner.min.x) / metrics.width).max(0.0);
            let y = ((pos.y - inner.min.y) / metrics.height).max(0.0);
            let col = (x as usize).min(grid.cols - 1);
            let row = (y as usize).min(grid.rows - 1);
            let side = if x.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            };
            (row, col, side)
        };

        let (events, shift) = ctx.input(|i| (i.events.clone(), i.modifiers.shift));
        // Shift bypasses mouse reporting so you can still select text in apps like vim/htop.
        let reporting = mode.intersects(TermMode::MOUSE_MODE) && !shift;
        let hovered = response.hovered() || response.dragged();

        for event in &events {
            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } if reporting => {
                    let Some(code) = input::mouse_button_code(*button) else {
                        continue;
                    };
                    if *button == PointerButton::Secondary {
                        continue; // right click opens our context menu
                    }
                    if *pressed && !inner.expand2(self.padding()).contains(*pos) {
                        continue;
                    }
                    let (row, col, _) = to_cell(*pos);
                    if *pressed {
                        self.mouse.reported_button = Some(code);
                    } else if self.mouse.reported_button.take().is_none() {
                        continue;
                    }
                    if let Some(bytes) =
                        input::mouse_report(mode, code, *pressed, false, col, row, *modifiers)
                    {
                        session.write(bytes);
                    }
                    self.mouse.last_cell = Some((row, col));
                }
                Event::PointerMoved(pos) if reporting && hovered => {
                    let (row, col, _) = to_cell(*pos);
                    if self.mouse.last_cell == Some((row, col)) {
                        continue;
                    }
                    let held = self.mouse.reported_button;
                    let report = mode.contains(TermMode::MOUSE_MOTION)
                        || (mode.contains(TermMode::MOUSE_DRAG) && held.is_some());
                    if report {
                        let code = held.unwrap_or(3);
                        if let Some(bytes) =
                            input::mouse_report(mode, code, true, true, col, row, self.mods)
                        {
                            session.write(bytes);
                        }
                    }
                    self.mouse.last_cell = Some((row, col));
                }
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if hovered => {
                    let lines = match unit {
                        MouseWheelUnit::Line => delta.y,
                        MouseWheelUnit::Point => delta.y / metrics.height,
                        MouseWheelUnit::Page => delta.y * grid.rows as f32,
                    };
                    self.mouse.wheel_accum += lines;
                    let steps = self.mouse.wheel_accum.trunc() as i32;
                    if steps == 0 {
                        continue;
                    }
                    self.mouse.wheel_accum -= steps as f32;

                    if reporting {
                        let pos = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(inner.min);
                        let (row, col, _) = to_cell(pos);
                        let code = if steps > 0 { 64 } else { 65 };
                        for _ in 0..steps.unsigned_abs() {
                            if let Some(bytes) =
                                input::mouse_report(mode, code, true, false, col, row, *modifiers)
                            {
                                session.write(bytes);
                            }
                        }
                    } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
                        // Full-screen apps without mouse support (less, man…) get arrow keys.
                        let app = mode.contains(TermMode::APP_CURSOR);
                        let seq: &[u8] = match (steps > 0, app) {
                            (true, true) => b"\x1bOA",
                            (true, false) => b"\x1b[A",
                            (false, true) => b"\x1bOB",
                            (false, false) => b"\x1b[B",
                        };
                        session.write(seq.repeat(steps.unsigned_abs() as usize));
                    } else {
                        session.scroll(steps * 3);
                    }
                }
                Event::MiddleClickPaste { text, .. } if hovered && !reporting => {
                    session.paste(text)
                }
                _ => {}
            }
        }

        if reporting {
            return;
        }

        // Text selection with the left button.
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        if response.triple_clicked_by(PointerButton::Primary) {
            if let Some(pos) = pointer {
                let (row, col, side) = to_cell(pos);
                session.start_selection(SelectionType::Lines, row, col, side);
            }
        } else if response.double_clicked_by(PointerButton::Primary) {
            if let Some(pos) = pointer {
                let (row, col, side) = to_cell(pos);
                session.start_selection(SelectionType::Semantic, row, col, side);
            }
        } else if response.clicked_by(PointerButton::Primary) {
            session.clear_selection();
        }

        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ctx.input(|i| i.pointer.press_origin())
        {
            let (row, col, side) = to_cell(origin);
            session.start_selection(SelectionType::Simple, row, col, side);
            self.mouse.selecting = true;
        }
        if self.mouse.selecting
            && response.dragged_by(PointerButton::Primary)
            && let Some(pos) = pointer
        {
            // Auto-scroll when dragging above or below the grid.
            if pos.y < inner.min.y {
                session.scroll(1);
            } else if pos.y > inner.max.y {
                session.scroll(-1);
            }
            let (row, col, side) = to_cell(pos);
            session.update_selection(row, col, side);
            if pos.y < inner.min.y || pos.y > inner.max.y {
                ctx.request_repaint();
            }
        }
        if response.drag_stopped() {
            self.mouse.selecting = false;
        }
    }

    fn context_menu(&mut self, response: &egui::Response) {
        let has_selection = self.active_session().is_some_and(|s| s.has_selection());
        let ctx = response.ctx.clone();
        let mut action = None;
        response.context_menu(|ui| {
            ui.set_min_width(200.0);
            let shortcut = |s: &str| {
                if cfg!(target_os = "macos") {
                    format!("⌘{s}")
                } else {
                    format!("Ctrl+Shift+{s}")
                }
            };
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new("Copy").shortcut_text(shortcut("C")),
                )
                .clicked()
            {
                action = Some(MenuAction::Copy);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Paste").shortcut_text(shortcut("V")))
                .clicked()
            {
                action = Some(MenuAction::Paste);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Select All").shortcut_text(shortcut("A")))
                .clicked()
            {
                action = Some(MenuAction::SelectAll);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("New Tab").shortcut_text(shortcut("T")))
                .clicked()
            {
                action = Some(MenuAction::NewTab);
                ui.close();
            }
            if ui
                .add(egui::Button::new("Close Tab").shortcut_text(shortcut("W")))
                .clicked()
            {
                action = Some(MenuAction::CloseTab);
                ui.close();
            }
            ui.separator();
            if ui
                .add(egui::Button::new("Settings…").shortcut_text(shortcut(",")))
                .clicked()
            {
                action = Some(MenuAction::Settings);
                ui.close();
            }
        });

        match action {
            Some(MenuAction::Copy) => self.copy_selection(&ctx),
            Some(MenuAction::Paste) => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Some(MenuAction::SelectAll) => {
                if let Some(s) = self.active_session() {
                    s.select_all();
                }
            }
            Some(MenuAction::NewTab) => self.new_tab(&ctx),
            Some(MenuAction::CloseTab) => self.close_tab(self.active),
            Some(MenuAction::Settings) => self.settings.open(&self.config),
            None => {}
        }
    }
}

enum MenuAction {
    Copy,
    Paste,
    SelectAll,
    NewTab,
    CloseTab,
    Settings,
}

impl eframe::App for WellTerm {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.started {
            self.started = true;
            self.new_tab(&ctx);
        }

        if self.watcher.as_ref().is_some_and(|w| w.take_changed()) {
            self.reload_config(&ctx);
        }

        // Drain terminal events; drop tabs whose shell has exited.
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let events = tab.session.process_events(&self.palette, &self.config);
            if let Some(text) = events.clipboard {
                ctx.copy_text(text);
            }
            if events.bell && self.config.bell.flash {
                if i == self.active {
                    self.bell_flash = Some(Instant::now());
                    ctx.request_repaint();
                } else {
                    tab.bell = true;
                }
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.bell = false;
        }
        let before = self.tabs.len();
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        self.tabs.retain(|t| !t.session.exited);
        if self.tabs.len() != before {
            self.active = active_id
                .and_then(|id| self.tabs.iter().position(|t| t.id == id))
                .unwrap_or_else(|| self.active.min(self.tabs.len().saturating_sub(1)));
        }
        if self.tabs.is_empty() && self.error.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let bg = to_color32(self.palette.background);
        let bar_bg = tab_bar_color(bg);

        egui::Panel::top("tabs")
            .exact_size(TAB_BAR_HEIGHT)
            .frame(
                egui::Frame::new()
                    .fill(bar_bg)
                    .inner_margin(egui::Margin::symmetric(6, 0)),
            )
            .show(ui, |ui| self.tab_bar(ui));

        if let Some(err) = self.config_error.clone() {
            egui::Panel::bottom("config-error")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(0x5a, 0x1e, 0x24))
                        .inner_margin(egui::Margin::symmetric(10, 6)),
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.small_button("✕").on_hover_text("Dismiss").clicked() {
                            self.config_error = None;
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("Config error: {err}"))
                                    .color(Color32::WHITE),
                            )
                            .wrap(),
                        );
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg))
            .show(ui, |ui| {
                if let Some(err) = &self.error {
                    ui.with_layout(Layout::top_down(Align::Center), |ui| {
                        ui.add_space(40.0);
                        ui.colored_label(Color32::from_rgb(0xe0, 0x6c, 0x75), err);
                    });
                    if self.tabs.is_empty() {
                        return;
                    }
                }
                self.terminal_view(ui);
            });

        if let Some(new) = self.settings.show(&ctx) {
            self.apply_config(&ctx, new);
        }

        let title = self
            .active_session()
            .and_then(|s| s.title.clone())
            .map(|t| format!("{t} — wellterm"))
            .unwrap_or_else(|| "wellterm".to_owned());
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        to_color32(self.palette.background).to_normalized_gamma_f32()
    }
}

fn new_tab_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "New tab (⌘T)"
    } else {
        "New tab (Ctrl+Shift+T)"
    }
}

fn darken(c: Color32, f: f32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 * f) as u8,
        (c.g() as f32 * f) as u8,
        (c.b() as f32 * f) as u8,
    )
}

fn elide(ctx: &egui::Context, text: &str, font: &egui::FontId, max_width: f32) -> String {
    let width = |s: &str| {
        ctx.fonts_mut(|f| {
            f.layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    };
    if width(text) <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        n -= 1;
        let candidate: String = chars[..n].iter().collect::<String>() + "…";
        if width(&candidate) <= max_width {
            return candidate;
        }
    }
    "…".to_owned()
}

fn is_light(c: Color32) -> bool {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 > 140.0
}

/// The tab bar is a slightly darker shade of the terminal background.
fn tab_bar_color(bg: Color32) -> Color32 {
    if is_light(bg) {
        darken(bg, 0.9)
    } else {
        darken(bg, 0.75)
    }
}

/// Linear mix of two colors: `t = 0` is `a`, `t = 1` is `b`.
fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn style_ui(ctx: &egui::Context, palette: &Palette) {
    let bg = to_color32(palette.background);
    let light = is_light(bg);
    ctx.set_visuals(if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    });
    ctx.global_style_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = bg;
        v.window_fill = if light {
            darken(bg, 0.96)
        } else {
            darken(bg, 0.85)
        };
        v.extreme_bg_color = to_color32(palette.background);
        v.selection.bg_fill = to_color32(palette.selection_bg);
        v.window_corner_radius = CornerRadius::same(6);
        v.menu_corner_radius = CornerRadius::same(6);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
    });
}
