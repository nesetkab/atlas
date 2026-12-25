use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSMenu, NSMenuItem, NSUserInterfaceItemIdentification, NSView};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_web_kit::WKWebView;
use std::cell::{Cell, RefCell};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenIn {
    Tab,
    Window,
    Split,
    Little,
    Private,
}

pub struct RelayIvars {
    target: RefCell<Option<Retained<AnyObject>>>,
    action: Cell<Option<Sel>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasMenuRelay"]
    #[ivars = RelayIvars]
    struct Relay;

    unsafe impl NSObjectProtocol for Relay {}

    impl Relay {
        #[unsafe(method(openInTab:))]
        fn open_in_tab(&self, sender: &NSMenuItem) {
            self.forward(OpenIn::Tab, sender);
        }

        #[unsafe(method(openInWindow:))]
        fn open_in_window(&self, sender: &NSMenuItem) {
            self.forward(OpenIn::Window, sender);
        }

        #[unsafe(method(openInSplit:))]
        fn open_in_split(&self, sender: &NSMenuItem) {
            self.forward(OpenIn::Split, sender);
        }

        #[unsafe(method(openInLittle:))]
        fn open_in_little(&self, sender: &NSMenuItem) {
            self.forward(OpenIn::Little, sender);
        }

        #[unsafe(method(openInPrivate:))]
        fn open_in_private(&self, sender: &NSMenuItem) {
            self.forward(OpenIn::Private, sender);
        }
    }
);

impl Relay {
    fn forward(&self, mode: OpenIn, sender: &NSMenuItem) {
        let Some(action) = self.ivars().action.get() else { return };
        PENDING.with(|p| p.set(Some((mode, Instant::now()))));
        let target = self.ivars().target.borrow().clone();
        unsafe { NSApplication::sharedApplication(self.mtm()).sendAction_to_from(action, target.as_deref(), Some(sender)) };
    }
}

define_class!(
    #[unsafe(super(WKWebView, NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasTabWebView"]
    pub struct TabWebView;

    impl TabWebView {
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), willOpenMenu: menu, withEvent: event] };
            adjust(menu, self.mtm());
        }
    }
);

thread_local! {
    static PENDING: Cell<Option<(OpenIn, Instant)>> = const { Cell::new(None) };
    static RELAY: RefCell<Option<Retained<Relay>>> = const { RefCell::new(None) };
}

pub fn set_pending(mode: OpenIn) {
    PENDING.with(|p| p.set(Some((mode, Instant::now()))));
}

pub fn take_pending() -> Option<OpenIn> {
    PENDING.with(|p| p.take()).filter(|(_, at)| at.elapsed().as_secs() < 5).map(|(m, _)| m)
}

fn relay(mtm: MainThreadMarker) -> Retained<Relay> {
    RELAY.with(|r| {
        r.borrow_mut()
            .get_or_insert_with(|| {
                let ivars = RelayIvars { target: RefCell::new(None), action: Cell::new(None) };
                unsafe { msg_send![super(Relay::alloc(mtm).set_ivars(ivars)), init] }
            })
            .clone()
    })
}

fn reroute(item: &NSMenuItem, title: &str, action: Sel, relay: &Relay) {
    if item.action().is_none() {
        return;
    }
    relay.ivars().action.set(item.action());
    *relay.ivars().target.borrow_mut() = item.target();
    item.setTitle(&crate::util::ns(title));
    unsafe {
        item.setTarget(Some(relay));
        item.setAction(Some(action));
    }
}

fn adjust(menu: &NSMenu, mtm: MainThreadMarker) {
    let relay = relay(mtm);
    for item in menu.itemArray().iter() {
        let id = item.identifier().map(|s| s.to_string()).unwrap_or_default();
        match id.as_str() {
            "WKMenuItemIdentifierOpenLinkInNewWindow" => {
                let extra = [("Open Link in Split View", sel!(openInSplit:)), ("Open Link in Little Atlas", sel!(openInLittle:)), ("Open Link in Private Tab", sel!(openInPrivate:)), ("Open Link in New Window", sel!(openInWindow:))];
                let copies: Vec<(Retained<NSMenuItem>, &str, Sel)> = extra.iter().map(|(title, action)| (unsafe { msg_send![&*item, copy] }, *title, *action)).collect();
                reroute(&item, "Open Link in New Tab", sel!(openInTab:), &relay);
                let at = menu.indexOfItem(&item);
                for (i, (copy, title, action)) in copies.iter().enumerate() {
                    reroute(copy, title, *action, &relay);
                    menu.insertItem_atIndex(copy, at + 1 + i as isize);
                }
            }
            "WKMenuItemIdentifierOpenImageInNewWindow" => reroute(&item, "Open Image in New Tab", sel!(openInTab:), &relay),
            "WKMenuItemIdentifierOpenFrameInNewWindow" => reroute(&item, "Open Frame in New Tab", sel!(openInTab:), &relay),
            "WKMenuItemIdentifierOpenMediaInNewWindow" => reroute(&item, "Open Video in New Tab", sel!(openInTab:), &relay),
            _ => {}
        }
    }
}
