//! Main-thread Apple-event adapter. The viewer consumes only safe Rust messages.
//!
//! Open-documents events accept single-file and list descriptors. The adapter
//! can preserve a bookmark's recorded spelling when it points to the same file,
//! or recover an existing path when Foundation cannot resolve the bookmark.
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
use std::{cell::RefCell, io::ErrorKind, os::unix::fs::MetadataExt, path::PathBuf, rc::Rc};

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
            let direct: Option<Retained<NSAppleEventDescriptor>> = unsafe {
                msg_send![event, paramDescriptorForKeyword: u32::from_be_bytes(*b"----")]
            };
            let Some(direct) = direct else { return; };
            let paths = odoc_paths(&direct);
            if !paths.is_empty() { self.ivars().push(Event::Open(paths)); }
        }

        // SAFETY: Apple-event selectors take two NSAppleEventDescriptor objects and return void.
        #[unsafe(method(getURL:withReplyEvent:))]
        fn get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // SAFETY: keyDirectObject ('----') is an AEKeyword/u32; Cocoa returns a nullable descriptor.
            let direct: Option<Retained<NSAppleEventDescriptor>> = unsafe {
                msg_send![event, paramDescriptorForKeyword: u32::from_be_bytes(*b"----")]
            };
            if let Some(url) = direct.as_deref().and_then(event_url) {
                self.ivars().push(Event::Url(url));
            }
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

fn odoc_paths(direct: &NSAppleEventDescriptor) -> Vec<PathBuf> {
    let count = direct.numberOfItems();
    if count == 0 {
        return document_path(direct).into_iter().collect();
    }

    (1..=count)
        .filter_map(|index| {
            direct
                .descriptorAtIndex(index)
                .as_deref()
                .and_then(document_path)
        })
        .collect()
}

fn document_path(item: &NSAppleEventDescriptor) -> Option<PathBuf> {
    let resolved = item
        .fileURLValue()
        .filter(|url| url.isFileURL())
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()));

    // SAFETY: descriptorType returns a DescType, a four-character code with a u32 ABI.
    let descriptor_type: u32 = unsafe { msg_send![item, descriptorType] };
    if descriptor_type != u32::from_be_bytes(*b"bmrk") {
        return resolved;
    }
    let data = item.data();
    if data.length() > odoc_path::MAX_BOOKMARK_BYTES {
        return resolved;
    }
    let Some(recorded) = odoc_path::bookmark_chain(&data.to_vec()) else {
        return resolved;
    };
    let Some(resolved) = resolved else {
        return Some(recorded);
    };
    if resolved == recorded {
        return Some(resolved);
    }

    // A bookmark can resolve a moved file. Keep Foundation's choice if the
    // recorded path now names a different file.
    let use_recorded = match (resolved.metadata(), recorded.metadata()) {
        (Ok(resolved), Ok(recorded)) => {
            resolved.dev() == recorded.dev() && resolved.ino() == recorded.ino()
        }
        (Err(error), Ok(recorded)) => error.kind() == ErrorKind::NotFound && recorded.is_file(),
        _ => false,
    };
    Some(if use_recorded { recorded } else { resolved })
}

fn event_url(direct: &NSAppleEventDescriptor) -> Option<String> {
    let url = direct.stringValue()?.to_string();
    (!url.is_empty() && url.len() <= MAX_URL_BYTES).then_some(url)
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
