# Mac document-event adapter

This small local crate registers handlers for standard open-documents and quit
Apple events. It keeps winit's NSApplication delegate intact. Registration occurs
before the event loop and again at will-finish-launching so Finder's cold launch
event reaches the queue. Later events wake the root egui viewport; the viewer
uses its existing loading, deduplication, and normal-exit paths.

Open-documents items are decoded from their raw descriptor bytes before
`fileURLValue()` is tried. On macOS 13 a Finder open delivers a binary bookmark
whose full path is stored NFD-normalized; when an on-disk name is NFC-precomposed the
bookmark does not resolve and the item was dropped without an error. The bookmark's
per-component records keep the exact on-disk bytes and are delivered when they name an
existing file. An item that nothing verifies is still delivered as an unverified path,
so the viewer's own load error reports it instead of the open doing nothing. A direct
object that is not a list is decoded as the one item.

The adapter also adds standard responder-chain Edit shortcuts for native file
dialog text fields. An Apple-event quit aborts an active modal panel before
queuing the viewer's normal exit, so the nested dialog loop cannot strand it.

Objective-C interoperation requires unsafe declarations and message sends. They
are isolated here behind a safe main-thread-only API, with safety comments at
each boundary. The application crate still forbids unsafe Rust. Retained handlers
outlive the event loop and unregister before release. No polling, socket, helper
process, or persistent event queue is introduced.

Native packaged-app checks in scripts/test-macos-package.py cover actual
LaunchServices delivery rather than substituting CLI arguments for Finder
events. This crate uses the existing objc2 stack and is MIT OR Apache-2.0 licensed.

Published as fmv-macos-events. Requires macOS; other targets intentionally expose no API.

GetURL events (`GURL`/`GURL`) arrive as `Event::Url`, for apps whose bundle lists
URL schemes in `CFBundleURLTypes`. The adapter passes the text on unchecked except
for its length (`MAX_URL_BYTES`); the app must accept only the schemes it expects.
`Event` is `#[non_exhaustive]`: match with a wildcard arm.
