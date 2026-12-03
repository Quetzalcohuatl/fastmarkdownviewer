# Changelog

All notable changes are documented here. This project follows Semantic Versioning.

## [Unreleased]

## [0.2.9] - 2026-11-04

- Open multiple files as tabs in the running viewer from the desktop, command line, or file picker.
- Reopen an existing file by selecting its tab and bringing its window forward, including detached windows.
- Drag tabs between windows in the same session, keeping their reading position and Find state.
- Make the menu bar easier to distinguish in light and dark themes, with a grip icon for moving the window.
- Keep ISO dates consistently colored in Python console output, including zero-padded months and days.
- `fmv-macos-events`: open-documents (`odoc`) items are decoded from their raw
  descriptor bytes before `fileURLValue()` is tried. On macOS 13 a bookmark whose path
  holds an NFC-precomposed name does not resolve there, and the item was dropped without
  an error: the app opened nothing. An item that nothing verifies is now delivered as an
  unverified path, so the viewer's own load error reports it, and a direct object that
  is not a list is decoded as the one item.
- Update the Markdown parser, TLS libraries, and certificate roots to address
  seven RustSec advisories, and replace the yanked Windows clipboard dependency.
- Update the Markdown parser to 0.13.6 for [RUSTSEC-2026-0433](https://rustsec.org/advisories/RUSTSEC-2026-0433.html).
- Replace the yanked Linux `async-executor` dependency with 1.14.1.
- Track the upstream Linux D-Bus crate migration with review dates for exceptions to
  three unmaintained-only advisories; vulnerability and yanked-crate checks remain enabled.
- `fmv-macos-events`: deliver GetURL Apple events (`GURL`/`GURL`) as
  `Event::Url(String)`, for apps that declare `CFBundleURLTypes` (for example
  `mailto:`). URLs over `MAX_URL_BYTES` (8192) are dropped. `Event` is now
  `#[non_exhaustive]`, which is a breaking change (needs a 0.2.0 release).

## [0.2.8] - 2026-10-01

- Replace the stretched 32-pixel app icon with platform artwork: a rounded,
  Retina macOS bundle icon, multiple Windows EXE/installer resolutions, and
  installed Linux launcher icons including a scalable SVG. Cache runtime icon
  decoding and retain pixel-aligned artwork at small sizes.
- Show large code blocks immediately as plain text, then add syntax colors in
  the background without byte, token-count, or formatted-output cutoffs. Cancel
  stale work on appearance changes and document close/reload, with bounded queues
  and repaint notifications for the originating window.
- Add large-code and tiled-Mermaid regressions to native desktop validation on
  Windows, Linux, and both Mac architectures, including Linux graphics captures
  on X11 and Wayland.
- Remove application size cutoffs for Markdown, Mermaid source/output, and local
  or downloaded images. Keep image cache budgets as soft eviction targets that
  can accommodate an individual larger resource.
- Render Mermaid progressively in background tiles when visible, with a Cancel
  control in place of the ten-second timeout. Remove the four-megapixel and
  32-diagram cache cutoffs; retain and document the flowchart crash guards.
- Size image uploads for their display and graphics hardware after background
  decoding, and document the remaining renderer and compatibility limits.
- Default new settings to Monokai while preserving saved theme choices.
- Add a saved Document text size slider (75–200%) with numeric entry. Prose,
  headings, tables, code, and math resize independently of the interface; retain
  the existing zoom controls under the clearer Interface zoom label.
- Add a saved Document width setting: Comfortable (960) remains the default;
  Fit window uses all available width, including ultrawide displays. Word wrap
  stays enabled by default and can be changed independently.
- Match Mermaid backgrounds, labels, and diagram colors to the active reader
  palette and text font. Refresh diagrams in the background when appearance
  changes while retaining bounded caching and reusing images during resize.

## [0.2.4] - 2026-09-15 (Cargo distribution)

- Publish Cargo distribution for 0.2.4 with versioned, attributed rendering forks
  and the macOS event adapter; registry builds retain the viewer's local fixes.
- Add native Cargo package and registry-install checks plus enterprise registry
  and binary-mirroring instructions.
- Submit the existing Windows 0.2.3 installer to WinGet and preserve its manifest.
- Packaged desktop downloads remain at 0.2.3; the WinGet submission awaits review.

## [0.2.3] - 2026-09-15

- Use full link-time optimization while retaining speed-focused optimization.
  The Windows executable saves a further 931,328 bytes (5.1%) after the image-loader
  cleanup, with similar CPU reading medians in the recorded comparison.
- Reduce executable size by removing redundant framework image loaders and their
  older SVG rendering dependencies. Local/remote images, generated math SVGs,
  Mermaid diagrams, and font coverage retain the existing FMV rendering path.
  The Windows comparison saves 1,104,896 bytes (5.7%) with unchanged compiler settings.

## [0.2.2] - 2026-09-14

- Update rustls to 0.23.45 to address RUSTSEC-2026-0285 in the HTTPS image
  transport dependency. Published 0.2.1 benchmark measurements remain unchanged.
- Expand the README's competitor comparison with Google discovery, current
  feature coverage and gaps, and 120 Windows resource samples including Markpad,
  Moji, and MarkLite; preserve raw data, acquisition limits, and reproducible methods.
- Load script fallback fonts for Find and rename text, even when the open
  document and existing filenames contain only English.
- Expand multilingual regression coverage across Windows, macOS, and Ubuntu,
  including separate script contexts, restored/renamed/detached tabs, text/code
  font changes, headings, search, native clipboard input, and visual captures.
- Update the egui stack, file-opening helper, SVG renderer, and pinned GitHub
  Actions; remove the obsolete rustybuzz advisory exception after its removal.

## [0.2.1] - 2026-09-13

- Load script fallback fonts for every tab title, including inactive restored
  tabs and renamed files whose document text is English.
- Find macOS fonts stored in system asset folders, including PingFang on macOS 15,
  and use built-in Heiti when optional PingFang is absent.

## [0.2.0] - 2026-09-13

- Add official macOS 15+ app bundles for Apple Silicon and Intel, and Ubuntu 24.04 x64 Debian and tar packages, with platform checks gating publication alongside Windows.
- Register Markdown documents with Finder and handle opening files into the running Mac app, including Unicode paths and duplicate-tab activation.
- Save themes, fonts, zoom, wrapping, remote-image preferences, open tabs/windows, and reading positions on normal exit. Bare launches restore the session; inactive tabs load lazily.
- Stop continuously repainting unchanged native window titles, fixing sustained idle CPU usage.
- Add native packaged-app acceptance for Finder opening, Linux portals, clipboard, saved sessions, and X11/Wayland rendering. Set the Mac minimum to the tested macOS 15 baseline.
- Retain unsigned Windows and ad-hoc-signed, unnotarized Mac distribution; no automatic updater is added.

## [0.1.5] - 2026-09-10

- Render Mermaid fences offline using patched Rusty, retaining searchable and copyable source below each diagram.
- Isolate rendering in a hidden child process with a timeout and resource limits; retain readable errors and source for unsupported or oversized diagrams.
- Fix malformed flowchart label handling, nested-subgraph membership, and shaped mindmap root labels; reject oversized flowcharts before recursive layout.
- Add renderer comparison corpora and executable integration regressions. Other exploratory features in torturetest3.md remain unclaimed.

## [0.1.4] - 2026-09-09

- Add Solarized Light/Dark, Quiet Light, Monokai, and Tomorrow Night Blue palettes with matching lazy code highlighting.
- Add separate session-wide text/code font menus using installed Windows fonts while retaining emoji and multilingual fallbacks.
- Add two research-backed manual torture-test suites with companion assets, covering supported behavior and unclaimed features.

## [0.1.3] - 2026-09-09

- Fix multiline code backgrounds and table row/column alignment; remove stray cell delimiters and empty trailing rows.
- Add Settings → Word wrap, enabled by default for prose, table cells, and code. Disabling it preserves long lines with horizontal scrolling.

- Add document-level horizontal overflow scrolling and visible, space-reserving scrollbars for the document, tables, and code blocks; keep long words wrapping and code frames inside their own container.

- Fixed nested blockquote boundaries, definition-list indentation, and nested inline style restoration.
- Preserve spaces between formatted text spans.
- Wrap prose in a bounded reading column and size table columns by content, with cell wrapping and independent horizontal overflow.
- Replace failed-image dots with readable alt-text placeholders, error details, and Retry.
- Load Windows Indic and Thai/Lao font fallbacks on demand; verify Hindi/Devanagari and Thai sample glyphs.

## [0.1.2] - 2026-09-09

- Local Markdown links open or activate tabs in the current window, including relative paths and heading fragments.
- Heading anchors use outline geometry, practical lowercase slugs, explicit IDs, and consistent duplicate suffixes.
- Added tab context-menu Rename file and Show in Explorer actions. Rename changes the filename on disk, rejects collisions/non-Markdown extensions, and preserves tab state.
- Evaluated two native Mermaid renderers in an isolated corpus harness; deferred app integration because of SVG text compatibility and size costs. See `docs/MERMAID_EVALUATION.md`.

## [0.1.1] - 2026-09-08

- Added a session-wide automatic remote-image setting, enabled by default, with individual Load image buttons when disabled.
- Bounded image caches and concurrent loading/decoding; release redundant image copies after texture upload and invalidate images when tabs close or reload.
- Added F5 / Ctrl+R reload, preserving tab identity and reading position; failed reloads preserve the open document.
- Added tab reordering by dragging onto another tab, retaining native window tear-out.
- Limit local image inputs to 10 MiB and validate SVG raster dimensions before allocation.
- Added reproducible exploratory comparisons against v0.1.0, including native process memory and CPU layout measurements.

## [0.1.0] - 2026-09-08

First stable Windows x64 release, including the beta.3 reading tools and documented limitations.

- Find supports `*` for zero or more characters on the same line, with `\*` for a literal asterisk.
- Updated the website, download links, and release documentation for stable v0.1.0.

## [0.1.0-beta.3] - 2026-09-08

### Added

- Ctrl+F find with Unicode-aware case matching, highlighted results, and wrapping next/previous navigation, including horizontal code scrolling.
- Lazy background syntect code highlighting with bounded per-tab caches.
- A resizable, toggleable heading outline supporting duplicate and Setext headings.
- Document tabs with independent scroll/search state, close/cycle shortcuts, and multiple-file drops.
- Drag tabs outside a window to create a new native window, preserving document state; a tab context-menu action provides the same operation.
- Ctrl+F toggles Find, Ctrl+H toggles headings, and the empty-window page lists shortcuts.
- On-demand Windows font fallbacks for East Asian scripts and Arabic/Hebrew glyphs.
- Automated reading-tool regressions and a real-framebuffer visual-check example.

### Changed

- Opening an invalid file preserves existing documents.
- Fenced code language hints are preserved; fenced math still renders as math.

### Limitations

- Moving tabs into existing windows and reordering tabs are not yet supported.
- Native accessibility in detached child windows is limited by the current eframe backend; separate application launches retain accessibility.
- Complete bidirectional paragraph layout still depends on future renderer support.

## [0.1.0-beta.2] - 2026-09-07

### Added

- A compact File menu with Open and Exit actions.
- A Settings menu with per-window system, light, and dark themes plus text zoom.
- Ctrl+mouse-wheel zoom with a 50% to 300% range.
- A bundled monochrome Noto Emoji fallback font.

### Fixed

- The empty landing view now paints the complete window instead of leaving a
  black lower region.

## [0.1.0-beta.1] - 2026-09-06

### Changed

- Errors can be dismissed with the visible Dismiss button or Escape.
- Release automation now distinguishes prerelease tags from stable tags instead
  of marking every release as a prerelease.
- The release bar was simplified around the product's core open, render, scroll,
  install, and safety behavior.

## [0.1.0-alpha.3] - 2026-09-05

The first public alpha of the Windows x64 viewer.

### Added

- Windows-first read-only Markdown viewer foundation
- CommonMark/GFM rendering, lazy RaTeX math, and bounded asynchronous images
- Portable and per-user installer release automation
- No-JavaScript GitHub Pages project site
- Permanent UI regressions for scrolling, drag-and-drop, Ctrl+O, links,
  selection/copy, theme changes, and common DPI scales
- Native Windows executable smoke gate for scroll keys and independent windows

### Fixed

- Replaced the crash-prone hidden `egui_commonmark` paginated renderer with its
  stable renderer inside an egui scroll area
- Clamped End-key scrolling to the measured document range to prevent invalid
  geometry

## [0.1.0-alpha.2] - 2026-09-05

Release automation reached packaging but failed before publishing because the
runner already contained a newer Inno Setup than the pinned install command.

## [0.1.0-alpha.1] - 2026-09-05

Release automation preflight failed before building or publishing binaries.
