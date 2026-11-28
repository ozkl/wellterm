//! A single terminal session: a PTY running the user's shell, plus the
//! `alacritty_terminal` state machine that the PTY output is fed into.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, Osc52, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle};

use crate::colors::Palette;
use crate::config::{self, Config};

/// What happened in a session since the last frame, for the UI to act on.
#[derive(Default)]
pub struct SessionEvents {
    /// Text a program asked to put on the clipboard (OSC 52).
    pub clipboard: Option<String>,
    /// A program rang the bell.
    pub bell: bool,
}

/// Terminal-core options derived from the user config.
fn term_config(config: &Config) -> term::Config {
    let shape = match config.cursor_style {
        config::CursorStyle::Block => CursorShape::Block,
        config::CursorStyle::Beam => CursorShape::Beam,
        config::CursorStyle::Underline => CursorShape::Underline,
    };
    term::Config {
        scrolling_history: config.scrollback_lines,
        default_cursor_style: CursorStyle {
            shape,
            blinking: false,
        },
        osc52: if config.allow_clipboard_write {
            Osc52::OnlyCopy
        } else {
            Osc52::Disabled
        },
        ..term::Config::default()
    }
}

/// Grid dimensions, as `alacritty_terminal` wants them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Forwards terminal events to the UI thread and wakes it up.
#[derive(Clone)]
pub struct EventProxy {
    tx: Sender<Event>,
    ctx: eframe::egui::Context,
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<EventProxy>>>,
    sender: EventLoopSender,
    events: Receiver<Event>,
    pub title: Option<String>,
    pub exited: bool,
    size: GridSize,
    cell_px: (u16, u16),
}

impl Session {
    pub fn spawn(
        ctx: &eframe::egui::Context,
        size: GridSize,
        cell_px: (u16, u16),
        working_directory: Option<std::path::PathBuf>,
        config: &Config,
    ) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let proxy = EventProxy {
            tx,
            ctx: ctx.clone(),
        };

        let term = Arc::new(FairMutex::new(Term::new(
            term_config(config),
            &size,
            proxy.clone(),
        )));

        let mut env = std::collections::HashMap::new();
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        env.insert("COLORTERM".to_owned(), "truecolor".to_owned());
        env.insert("TERM_PROGRAM".to_owned(), "wellterm".to_owned());
        env.insert(
            "TERM_PROGRAM_VERSION".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned(),
        );

        // Apps started from Finder/the Dock get no locale; without one, shells mangle UTF-8.
        if std::env::var_os("LANG").is_none() && std::env::var_os("LC_ALL").is_none() {
            env.insert("LANG".to_owned(), "en_US.UTF-8".to_owned());
        }

        // Apps started from a file manager or the Dock run in "/"; start shells at home instead.
        let working_directory = working_directory.or_else(|| {
            let cwd = std::env::current_dir().ok()?;
            (cwd.parent().is_none()).then(home_dir).flatten()
        });

        let options = tty::Options {
            // Default: the user's login shell ($SHELL / passwd entry / cmd on Windows).
            shell: config
                .shell
                .as_ref()
                .map(|s| tty::Shell::new(s.program.clone(), s.args.clone())),
            working_directory,
            drain_on_exit: false,
            env,
            #[cfg(target_os = "windows")]
            escape_args: false,
        };

        let window_size = window_size(size, cell_px);
        let pty = tty::new(&options, window_size, 0)?;
        let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();

        Ok(Self {
            term,
            sender,
            events: rx,
            title: None,
            exited: false,
            size,
            cell_px,
        })
    }

    /// Send raw bytes to the shell.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return;
        }
        let _ = self.sender.send(Msg::Input(bytes));
    }

    /// Typing into the terminal: jump back to the live screen and drop the selection.
    pub fn write_user_input(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write(bytes);
    }

    pub fn paste(&self, text: &str) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let bytes = if bracketed {
            // Strip any embedded end-of-paste marker so pasted text can't escape the bracket.
            let clean = text.replace("\x1b[201~", "");
            format!("\x1b[200~{clean}\x1b[201~")
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r")
        };
        self.write_user_input(bytes.into_bytes());
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    pub fn resize(&mut self, size: GridSize, cell_px: (u16, u16)) {
        if size == self.size && cell_px == self.cell_px {
            return;
        }
        self.size = size;
        self.cell_px = cell_px;
        self.term.lock().resize(size);
        let _ = self.sender.send(Msg::Resize(window_size(size, cell_px)));
    }

    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
    }

    pub fn scroll_page(&self, up: bool) {
        self.term
            .lock()
            .scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term
            .lock()
            .selection_to_string()
            .filter(|s| !s.is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.term
            .lock()
            .selection
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let top = term.grid().topmost_line();
        let bottom = term.grid().bottommost_line();
        let last_col = term.grid().last_column();
        let mut sel = Selection::new(
            SelectionType::Simple,
            Point::new(top, Column(0)),
            Side::Left,
        );
        sel.update(Point::new(bottom, last_col), Side::Right);
        term.selection = Some(sel);
    }

    /// Start a mouse selection at a viewport-relative cell.
    pub fn start_selection(&self, ty: SelectionType, row: usize, col: usize, side: Side) {
        let mut term = self.term.lock();
        let point = viewport_point(&term, row, col);
        term.selection = Some(Selection::new(ty, point, side));
    }

    pub fn update_selection(&self, row: usize, col: usize, side: Side) {
        let mut term = self.term.lock();
        let point = viewport_point(&term, row, col);
        if let Some(sel) = term.selection.as_mut() {
            sel.update(point, side);
        }
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    /// Apply a changed config to a running session.
    pub fn apply_config(&mut self, config: &Config) {
        if !config.allow_title_change {
            self.title = None;
        }
        // Also re-sends the current title, so re-enabling titles restores it.
        self.term.lock().set_options(term_config(config));
    }

    /// Handle events coming from the terminal (title changes, OSC 52, bell, queries…).
    pub fn process_events(&mut self, palette: &Palette, config: &Config) -> SessionEvents {
        let mut out = SessionEvents::default();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Title(t) if config.allow_title_change => self.title = Some(t),
                Event::Title(_) => {}
                Event::ResetTitle => self.title = None,
                Event::ClipboardStore(_, text) => out.clipboard = Some(text),
                Event::Bell => out.bell = true,
                Event::ClipboardLoad(..) => {} // never let programs read the clipboard
                Event::ColorRequest(index, format) => {
                    let rgb = {
                        let term = self.term.lock();
                        term.colors()[index].unwrap_or_else(|| palette.rgb_for_index(index))
                    };
                    self.write(format(rgb).into_bytes());
                }
                Event::TextAreaSizeRequest(format) => {
                    self.write(format(window_size(self.size, self.cell_px)).into_bytes());
                }
                Event::PtyWrite(text) => self.write(text.into_bytes()),
                Event::Exit | Event::ChildExit(_) => self.exited = true,
                Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => {}
            }
        }
        out
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn home_dir() -> Option<std::path::PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(std::path::PathBuf::from)
}

fn viewport_point<T>(term: &Term<T>, row: usize, col: usize) -> Point {
    let offset = term.grid().display_offset() as i32;
    let row = row.min(term.screen_lines().saturating_sub(1));
    let col = col.min(term.columns().saturating_sub(1));
    Point::new(Line(row as i32 - offset), Column(col))
}

fn window_size(size: GridSize, (cell_w, cell_h): (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: size.rows as u16,
        num_cols: size.cols as u16,
        cell_width: cell_w,
        cell_height: cell_h,
    }
}
