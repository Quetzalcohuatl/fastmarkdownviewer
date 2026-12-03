//! Main-thread Apple-event adapter. The viewer consumes only safe Rust messages.
//!
//! Open-documents (`odoc`) items are decoded from their raw descriptor bytes before
//! `fileURLValue()` is tried (`odoc_paths`, `odoc_path`), so a path whose on-disk name is
//! NFC-precomposed is delivered byte-exact where resolving the bookmark fails. Delivery is
//! best-effort: an item of the event's direct object is delivered when its bytes or NSURL
//! yield a path, unverified when nothing could verify it, so its failure surfaces through
//! the viewer's own load error instead of the open doing nothing; an item that yields no
//! path is dropped, as before. A direct object that is not a list is decoded as the one
//! item.
#![deny(unsafe_op_in_unsafe_fn)]
#![cfg(target_os = "macos")]

/// Byte-level odoc decoding, independent of Objective-C.
mod odoc_path;

/// The open-documents handler's walk and decode on real `NSAppleEventDescriptor`s.
#[cfg(test)]
mod macos_tests;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSNotification,
    NSNotificationCenter, NSObject, NSObjectProtocol, ns_string,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

/// Longest URL, in bytes, that is queued. A longer one is dropped, not cut short.
pub const MAX_URL_BYTES: usize = 8192;

#[non_exhaustive]
pub enum Event {
    Open(Vec<PathBuf>),
    /// A GetURL event: a link the system handed to the app (`mailto:`, or any scheme the
    /// bundle declares in `CFBundleURLTypes`). The text is not checked beyond its length
    /// ([`MAX_URL_BYTES`]); the app decides which schemes it accepts.
    Url(String),
    Quit,
}

#[derive(Clone, Default)]
pub struct Inbox(Rc<RefCell<Pending>>);

#[derive(Default)]
struct Pending {
    events: Vec<Event>,
    wake: Option<Box<dyn Fn()>>,
}

impl Inbox {
    pub fn drain(&self) -> Vec<Event> {
        std::mem::take(&mut self.0.borrow_mut().events)
    }
    pub fn set_wake(&self, wake: impl Fn() + 'static) {
        self.0.borrow_mut().wake = Some(Box::new(wake));
    }
    fn push(&self, event: Event) {
        let mut pending = self.0.borrow_mut();
        pending.events.push(event);
        if let Some(wake) = &pending.wake {
            wake();
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; callbacks and ivars stay on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Inbox]
    struct Handler;
    unsafe impl NSObjectProtocol for Handler {}
    impl Handler {
        #[unsafe(method(installHandlers:))]
        fn will_finish(&self, _notification: &NSNotification) { self.register(); }

        // SAFETY: Apple-event selectors take two NSAppleEventDescriptor objects and return void.
        #[unsafe(method(openDocuments:withReplyEvent:))]
        fn open(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // SAFETY: keyDirectObject ('----') is an AEKeyword/u32; Cocoa returns a nullable descriptor.
            let list: Option<Retained<NSAppleEventDescriptor>> = unsafe {
                msg_send![event, paramDescriptorForKeyword: u32::from_be_bytes(*b"----")]
            };
            let Some(list) = list else { return; };
            // `fileURLValue()` returns nil for a bookmark whose path it cannot resolve (an
            // NFC-precomposed name on macOS 13); a `?` on it dropped the item without a word.
            let paths = odoc_paths(&list);
            if !paths.is_empty() { self.ivars().push(Event::Open(paths)); }
        }

        // SAFETY: Apple-event selectors take two NSAppleEventDescriptor objects and return void.
        #[unsafe(method(getURL:withReplyEvent:))]
        fn get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // SAFETY: keyDirectObject ('----') is an AEKeyword/u32; Cocoa returns a nullable descriptor.
            let direct: Option<Retained<NSAppleEventDescriptor>> = unsafe {
                msg_send![event, paramDescriptorForKeyword: u32::from_be_bytes(*b"----")]
            };
            let Some(url) = direct.and_then(|direct| direct.stringValue()) else { return; };
            let url = url.to_string();
            if !url.is_empty() && url.len() <= MAX_URL_BYTES { self.ivars().push(Event::Url(url)); }
        }

        #[unsafe(method(quitApplication:withReplyEvent:))]
        fn quit(&self, _event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // A synchronous file chooser runs a nested AppKit loop. End it so the
            // queued normal-exit request can reach the viewer's main UI loop.
            let app = NSApplication::sharedApplication(self.mtm());
            if app.modalWindow().is_some() { app.abortModal(); }
            self.ivars().push(Event::Quit);
        }
    }
);

/// The paths one `odoc` event delivers, from its direct object. On macOS 13 the items
/// arrive as `'bmrk'` binary bookmarks whose embedded full-path string is NFD-normalized
/// while the on-disk names may be NFC; `fileURLValue()` then returns nil, and the `?` on
/// it dropped the item, so the open showed nothing. Each item's raw bytes are decoded
/// instead (byte-exact components, gated on the result naming an existing file), with the
/// NSURL chain kept as the fallback. An item that nothing verifies but whose bytes decode
/// to a path is still delivered, unverified, so the viewer's own load error reports it.
/// A direct object that is not a list (AppleScript `open POSIX file "…"` without
/// braces) is decoded as the one item; a walk over list items alone queued nothing
/// for it.
fn odoc_paths(direct: &Retained<NSAppleEventDescriptor>) -> Vec<PathBuf> {
    use crate::odoc_path;

    let item_at = |index| direct.descriptorAtIndex(index);
    odoc_path::event_paths(direct.clone(), direct.numberOfItems(), item_at, |item| {
        // SAFETY: `descriptorType` takes no argument and returns a DescType
        // (a FourCharCode, whose ABI is u32).
        let descriptor_type: u32 = unsafe { msg_send![item, descriptorType] };
        odoc_path::item_path(descriptor_type, &item.data().to_vec(), || {
            let url = item.fileURLValue()?;
            if !url.isFileURL() {
                return None;
            }
            url.path().map(|path| path.to_string())
        })
    })
}

/// Add responder-chain shortcuts required by native text fields in file dialogs.
/// Disabled native items leave the viewer's own egui keyboard handling intact.
pub fn install_edit_menu() {
    let mtm = MainThreadMarker::new().expect("Menus require the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let Some(main_menu) = app.mainMenu() else {
        return;
    };
    let item = NSMenuItem::new(mtm);
    item.setTitle(ns_string!("Edit"));
    let menu = NSMenu::new(mtm);
    for (title, action, key) in [
        (ns_string!("Cut"), sel!(cut:), ns_string!("x")),
        (ns_string!("Copy"), sel!(copy:), ns_string!("c")),
        (ns_string!("Paste"), sel!(paste:), ns_string!("v")),
        (ns_string!("Select All"), sel!(selectAll:), ns_string!("a")),
    ] {
        // SAFETY: These are standard AppKit responder actions taking a nullable sender.
        // A nil target lets AppKit validate and dispatch to the active native text field.
        let command = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                title,
                Some(action),
                key,
            )
        };
        menu.addItem(&command);
    }
    item.setSubmenu(Some(&menu));
    main_menu.addItem(&item);
}

impl Handler {
    fn register(&self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: Both selectors above have Apple's required two-descriptor signature.
        // The owner retains self until after the event loop stops; four-character codes are u32.
        unsafe {
            let _: () = msg_send![&*manager, setEventHandler: self,
                andSelector: sel!(openDocuments:withReplyEvent:),
                forEventClass: u32::from_be_bytes(*b"aevt"), andEventID: u32::from_be_bytes(*b"odoc")];
            let _: () = msg_send![&*manager, setEventHandler: self,
                andSelector: sel!(getURL:withReplyEvent:),
                forEventClass: u32::from_be_bytes(*b"GURL"), andEventID: u32::from_be_bytes(*b"GURL")];
            let _: () = msg_send![&*manager, setEventHandler: self,
                andSelector: sel!(quitApplication:withReplyEvent:),
                forEventClass: u32::from_be_bytes(*b"aevt"), andEventID: u32::from_be_bytes(*b"quit")];
        }
    }
}

/// Retain this guard on the main thread until the native event loop returns.
pub struct Registration(Retained<Handler>);

impl Registration {
    pub fn install() -> (Self, Inbox) {
        let mtm = MainThreadMarker::new().expect("Apple events require the main thread");
        let inbox = Inbox::default();
        let allocated = Handler::alloc(mtm).set_ivars(inbox.clone());
        // SAFETY: NSObject init completes initialization of our allocated subclass.
        let handler: Retained<Handler> = unsafe { msg_send![super(allocated), init] };
        // Register at will-finish-launching, after AppKit setup but before Finder's launch event.
        // We do not replace winit's application delegate or its lifecycle callbacks.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &handler,
                sel!(installHandlers:),
                Some(ns_string!("NSApplicationWillFinishLaunchingNotification")),
                None,
            );
        }
        handler.register();
        (Self(handler), inbox)
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: unregister the exact retained observer and our own event selectors before release.
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver(&self.0);
            let manager = NSAppleEventManager::sharedAppleEventManager();
            for (class, id) in [
                (*b"aevt", *b"odoc"),
                (*b"GURL", *b"GURL"),
                (*b"aevt", *b"quit"),
            ] {
                let _: () = msg_send![&*manager, removeEventHandlerForEventClass: u32::from_be_bytes(class),
                    andEventID: u32::from_be_bytes(id)];
            }
        }
    }
}
