# Third-party components

wellterm itself is MIT licensed (see `LICENSE`). The binary also contains:

| Component | Used for | License |
|---|---|---|
| [alacritty_terminal](https://github.com/alacritty/alacritty) | VT parser, terminal grid, scrollback, PTY | Apache-2.0 |
| [egui / eframe](https://github.com/emilk/egui) | GUI, rendering, clipboard | MIT OR Apache-2.0 |
| [Noto Color Emoji](https://github.com/googlefonts/noto-emoji) (COLRv1 build) | Embedded color emoji font (`assets/fonts/noto-emoji`, `bundled-emoji` feature) | SIL Open Font License 1.1 (`assets/fonts/noto-emoji/OFL.txt`) |
| [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) | Embedded terminal font (`assets/fonts`) | SIL Open Font License 1.1 (`assets/fonts/OFL.txt`) |

Plus their transitive Rust dependencies; run `cargo tree` for the full list.
The Apache-2.0 license text is available at <https://www.apache.org/licenses/LICENSE-2.0>.
