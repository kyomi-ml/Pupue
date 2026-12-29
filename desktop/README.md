# Silune desktop

The application is a native Rust desktop with one top-level HWND. It needs Windows x64, the stable MSVC Rust toolchain, Visual Studio C++ Build Tools, Windows SDK and Windows Media Foundation. The app does not load a web document or install a browser runtime. Website packages belong to [site](../site/README.md).

## Build and test

Run in PowerShell 7 from the repository root. Tests use synthetic inputs. Close any running session before tests that acquire the machine-wide Silune mutex.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -p silune-desktop --all-targets
cargo test --locked -p silune-studio --lib library::
cargo test --locked -p pupue --lib silune::
.\scripts\test_native_desktop.ps1 -Preview
cargo build --locked --release --bin pupue
```

The offline preview exports frames into a new temporary directory. They use the actual layout, font rendering, window buttons, glass and clip tiles. Fixture posters and mixer signals are synthetic. The commands do not connect to a controller, capture the display, play a sound or register a hotkey.

```powershell
cargo run --locked -p silune-desktop --example preview -- "$env:TEMP\silune-preview" ru 888 motion
cargo run --locked -p silune-desktop --example preview -- "$env:TEMP\silune-preview" en 1332 all
.\scripts\render_silune.ps1
```

The last command needs FFmpeg on PATH or the FFMPEG environment variable. Review the pictures in the reported temporary folder first. To update the project media, run the script with -PublishMedia, then follow the [website media instructions](../site/README.md). Local screenshots never require access to a user's library.

For the motion fixture, compare runs with the same build profile, display scale and pixel dimensions. It measures the CPU time to handle input, advance the spring, lay out the view and render through Direct2D into a DIB. It exercises interrupted transitions, dragging and the final idle second. System composition, monitor scanout, display latency and live capture are outside that measurement.

## Boundaries

| Owner | Responsibility |
| --- | --- |
| [Window host](../src/silune/native.rs) | STA, Win32 messages, placement, clipboard, UI Automation and rendering lifecycle |
| [State](src/app.rs) | Commands, section and sheet stacks, focus, edit state, gestures and replies by sequence number |
| [Views](src/view.rs) | One scene and control tree at the current DPI. Sheets temporarily take over keyboard and screen-reader access |
| [Renderer](src/render.rs) | Reusable Direct2D target, DirectWrite, WIC, bounded photos and vector icons |
| [Backdrop](src/glass.rs) | One procedural surface per current size, with refraction at rounded edges |
| [Media](../studio/src/ui/mod.rs) | Capture settings, sound routing, encoder, hotkeys and headless workers |
| [Library](../studio/src/library/mod.rs) | SQLite catalog, authorization, thumbnails, file leases and local retention |
| [Host playback](../src/silune/native/playback.rs) | Child video surface, revocation on close and event-driven playback state |
| [Profile](../src/silune.rs) | Optional controller state and settings. Opening developer settings does not start a controller session |

The renderer accepts only local JPEG or PNG frames. Playback resolves a short-lived library grant into a revocable stream. The player starts muted. Action tables keep asynchronous work off the UI thread. The window schedules a timer while animation or background status requires one. Reduced motion, reduced transparency and high contrast take precedence over the normal material.

## Resources

The ten locale catalogs under locales/ are the source of UI text. The 24-unit Lucide paths in [lucide.json](assets/lucide.json) are normalized to 1/64 coordinates and covered by the [icon license](assets/LICENSE-lucide.txt). Preserve the required notices when changing icons. The app uses Rust bindings to Windows APIs and third-party native libraries, including SQLite. Build tools for packaging, preview media and the public site are independent of the installed desktop.
