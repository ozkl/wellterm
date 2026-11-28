//! The Settings window: edits the config with a live preview and writes config.json.

use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, DragValue, RichText, Slider, Vec2};

use crate::config::{ColorsConfig, Config, CursorStyle, HexColor, ShellConfig};

const ANSI_NAMES: [&str; 8] = [
    "Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White",
];

pub struct Settings {
    open: bool,
    /// What is being edited; applied live while the window is open.
    draft: Config,
    /// The config as it is on disk (what Cancel goes back to).
    saved: Config,
    path: Option<PathBuf>,
    /// Shell arguments as typed (split on whitespace when applied).
    shell_args: String,
    status: Option<(String, bool)>, // (message, is_error)
}

impl Settings {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            open: false,
            draft: Config::default(),
            saved: Config::default(),
            path,
            shell_args: String::new(),
            status: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, current: &Config) {
        if !self.open {
            self.open = true;
            self.saved = current.clone();
            self.set_draft(current.clone());
            self.status = None;
        }
    }

    /// The config file changed on disk while the window is open.
    pub fn on_external_change(&mut self, new: &Config) {
        if self.open && new != &self.saved {
            self.saved = new.clone();
            self.set_draft(new.clone());
            self.status = Some(("Reloaded: config.json changed on disk".into(), false));
        }
    }

    fn set_draft(&mut self, config: Config) {
        self.shell_args = config
            .shell
            .as_ref()
            .map(|s| s.args.join(" "))
            .unwrap_or_default();
        self.draft = config;
    }

    fn save(&mut self) {
        let Some(path) = &self.path else {
            self.status = Some(("No config location (HOME/APPDATA not set)".into(), true));
            return;
        };
        let result = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, self.draft.to_pretty_json() + "\n"));
        match result {
            Ok(()) => {
                self.saved = self.draft.clone();
                self.status = Some((format!("Saved to {}", path.display()), false));
            }
            Err(e) => self.status = Some((format!("Could not save: {e}"), true)),
        }
    }

    /// Draw the window. Returns a config to apply to the terminal when the
    /// draft changed (live preview) or edits were cancelled.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Config> {
        if !self.open {
            return None;
        }
        let before = self.draft.clone();
        let mut open = true;
        let mut close = false;
        let screen = ctx.content_rect();
        let height = (screen.height() - 140.0).clamp(240.0, 720.0);

        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([460.0, height])
            .max_height(screen.height() - 60.0)
            .pivot(Align2::CENTER_TOP)
            .default_pos(screen.center_top() + Vec2::new(0.0, 50.0))
            .show(ctx, |ui| {
                // Footer first, so the buttons stay visible however small the window is.
                egui::Panel::bottom("settings-footer")
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
                    .show(ui, |ui| close = self.footer(ui));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.contents(ui));
            });

        let unsaved_rollback = (!open || close) && self.draft != self.saved;
        if !open || close {
            self.open = false;
        }
        if unsaved_rollback {
            // Closed without saving: go back to what's on disk.
            self.set_draft(self.saved.clone());
            return Some(self.saved.clone());
        }
        (self.draft != before).then(|| self.draft.clone())
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        let d = &mut self.draft;

        section(ui, "Text", |ui| {
            grid(ui, "text", |ui| {
                ui.label("Font size");
                ui.add(
                    Slider::new(&mut d.font_size, 6.0..=40.0)
                        .step_by(0.5)
                        .suffix(" pt"),
                );
                ui.end_row();

                ui.label("Cursor");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut d.cursor_style, CursorStyle::Block, "Block");
                    ui.selectable_value(&mut d.cursor_style, CursorStyle::Beam, "Beam");
                    ui.selectable_value(&mut d.cursor_style, CursorStyle::Underline, "Underline");
                });
                ui.end_row();

                ui.label("Bold text");
                ui.checkbox(&mut d.bold_is_bright, "Use bright colors");
                ui.end_row();
            });
        });

        section(ui, "Window padding", |ui| {
            grid(ui, "padding", |ui| {
                ui.label("Horizontal");
                ui.add(Slider::new(&mut d.window_padding.x, 0.0..=100.0).suffix(" pt"));
                ui.end_row();
                ui.label("Vertical");
                ui.add(Slider::new(&mut d.window_padding.y, 0.0..=100.0).suffix(" pt"));
                ui.end_row();
            });
        });

        section(ui, "Colors", |ui| {
            grid(ui, "colors", |ui| {
                color_row(ui, "Foreground", &mut d.colors.foreground);
                color_row(ui, "Background", &mut d.colors.background);
                color_row(ui, "Cursor", &mut d.colors.cursor);
                color_row(ui, "Selection text", &mut d.colors.selection_foreground);
                color_row(
                    ui,
                    "Selection background",
                    &mut d.colors.selection_background,
                );
            });

            ui.add_space(6.0);
            ui.label("ANSI palette (normal / bright)");
            // A config may list fewer than 16 colors; fill the rest with defaults.
            let defaults = ColorsConfig::default();
            let have = d.colors.palette.len().min(16);
            d.colors.palette.truncate(16);
            d.colors
                .palette
                .extend_from_slice(&defaults.palette[have..16]);
            egui::Grid::new("palette")
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for row in 0..2 {
                        for (col, base) in ANSI_NAMES.iter().enumerate() {
                            let i = row * 8 + col;
                            let name = if row == 0 {
                                (*base).to_owned()
                            } else {
                                format!("Bright {}", base.to_lowercase())
                            };
                            color_button(ui, &mut d.colors.palette[i]).on_hover_text(name);
                        }
                        ui.end_row();
                    }
                });

            ui.add_space(4.0);
            if ui.button("Reset colors").clicked() {
                d.colors = ColorsConfig::default();
            }
        });

        section(ui, "Bell", |ui| {
            grid(ui, "bell", |ui| {
                ui.label("Visual bell");
                ui.checkbox(&mut d.bell.flash, "Flash when a program rings the bell");
                ui.end_row();

                ui.label("Duration");
                ui.add_enabled(
                    d.bell.flash,
                    Slider::new(&mut d.bell.duration_ms, 50..=2000).suffix(" ms"),
                );
                ui.end_row();

                ui.label("Color");
                ui.horizontal(|ui| {
                    let mut custom = d.bell.color.is_some();
                    if ui
                        .add_enabled(d.bell.flash, egui::Checkbox::new(&mut custom, "Custom"))
                        .changed()
                    {
                        d.bell.color = custom.then_some(d.colors.foreground);
                    }
                    if let Some(color) = d.bell.color.as_mut() {
                        color_button(ui, color);
                    } else {
                        ui.weak("(foreground)");
                    }
                });
                ui.end_row();
            });
        });

        section(ui, "Programs", |ui| {
            ui.checkbox(
                &mut d.allow_title_change,
                "Allow programs to change the tab and window title",
            );
            ui.checkbox(
                &mut d.allow_clipboard_write,
                "Allow programs to copy to the clipboard (OSC 52)",
            );
            ui.add_space(4.0);
            grid(ui, "programs", |ui| {
                ui.label("Scrollback");
                ui.add(
                    DragValue::new(&mut d.scrollback_lines)
                        .range(0..=1_000_000)
                        .speed(100)
                        .suffix(" lines"),
                );
                ui.end_row();

                ui.label("Shell");
                let mut custom = d.shell.is_some();
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut custom, "Custom").changed() {
                        d.shell = custom.then(|| ShellConfig {
                            program: default_shell(),
                            args: Vec::new(),
                        });
                        self.shell_args.clear();
                    }
                    if d.shell.is_none() {
                        ui.weak("(login shell)");
                    }
                });
                ui.end_row();

                if let Some(shell) = d.shell.as_mut() {
                    ui.label("Program");
                    ui.add(egui::TextEdit::singleline(&mut shell.program).desired_width(260.0));
                    ui.end_row();
                    ui.label("Arguments");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.shell_args)
                                .hint_text("e.g. -l")
                                .desired_width(260.0),
                        )
                        .changed()
                    {
                        shell.args = self
                            .shell_args
                            .split_whitespace()
                            .map(String::from)
                            .collect();
                    }
                    ui.end_row();
                }
            });
            if d.shell.is_some() {
                ui.weak("Applies to new tabs.");
            }
        });
    }

    /// Bottom bar. Returns true when the window should close.
    fn footer(&mut self, ui: &mut egui::Ui) -> bool {
        let mut close = false;
        let dirty = self.draft != self.saved;

        if let Some((msg, is_error)) = &self.status {
            let color = if *is_error {
                Color32::from_rgb(0xe0, 0x6c, 0x75)
            } else {
                ui.visuals().weak_text_color()
            };
            ui.label(RichText::new(msg).color(color).small());
        } else if let Some(path) = &self.path {
            ui.label(RichText::new(path.display().to_string()).weak().small());
        }

        ui.horizontal(|ui| {
            if ui
                .button("Defaults")
                .on_hover_text("Reset every setting to its default (not saved yet)")
                .clicked()
            {
                self.set_draft(Config::default());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save = ui.add_enabled(dirty, egui::Button::new(RichText::new("Save").strong()));
                if save.clicked() {
                    self.save();
                }
                if ui
                    .button(if dirty { "Cancel" } else { "Close" })
                    .on_hover_text(if dirty { "Discard unsaved changes" } else { "" })
                    .clicked()
                {
                    close = true;
                }
                if dirty {
                    ui.weak("Unsaved changes");
                }
            });
        });
        close
    }
}

fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).strong());
    ui.add_space(2.0);
    ui.indent(title, add);
    ui.add_space(6.0);
}

fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([16.0, 8.0])
        .min_col_width(110.0)
        .show(ui, add);
}

fn color_row(ui: &mut egui::Ui, label: &str, color: &mut HexColor) {
    ui.label(label);
    ui.horizontal(|ui| {
        color_button(ui, color);
        let rgb = color.0;
        ui.monospace(format!("#{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b));
    });
    ui.end_row();
}

fn color_button(ui: &mut egui::Ui, color: &mut HexColor) -> egui::Response {
    let mut srgb = [color.0.r, color.0.g, color.0.b];
    let response = egui::color_picker::color_edit_button_srgb(ui, &mut srgb);
    color.0.r = srgb[0];
    color.0.g = srgb[1];
    color.0.b = srgb[2];
    response
}

fn default_shell() -> String {
    if cfg!(windows) {
        "powershell.exe".to_owned()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned())
    }
}
