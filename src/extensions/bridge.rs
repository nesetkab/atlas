use super::{context, is_extension_url, prompts, ui};
use crate::app::{dispatch, App, Event};
use crate::chrome::ChromeView;
use crate::state::{Id, Location, Node};
use crate::util::{ns, nsurl, url_string};
use crate::window::WindowKind;
use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSApplication, NSWindow};
use objc2_foundation::{NSArray, NSDate, NSError, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSet, NSSize, NSString, NSURL};
use objc2_web_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;

#[derive(Clone)]
pub struct TabInfo {
    pub window: Option<Id>,
    pub index: usize,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub audio: bool,
    pub muted: bool,
    pub pinned: bool,
    pub selected: bool,
    pub zoom: f64,
    pub webview: Option<Retained<WKWebView>>,
    pub closing: bool,
}

#[derive(Clone)]
pub struct WinInfo {
    pub id: Id,
    pub tabs: Vec<Id>,
    pub active: Option<Id>,
    pub kind: WindowKind,
    pub ready: bool,
    pub fullscreen: bool,
    pub window: Retained<NSWindow>,
    pub chrome: Retained<ChromeView>,
    pub closing: bool,
}

#[derive(Default)]
pub struct Mirror {
    pub tabs: HashMap<Id, TabInfo>,
    pub windows: Vec<WinInfo>,
    pub focused: Option<Id>,
}

thread_local! {
    static MIRROR: RefCell<Mirror> = RefCell::new(Mirror::default());
    static TAB_OBJS: RefCell<HashMap<Id, Retained<ExtTab>>> = RefCell::new(HashMap::new());
    static WIN_OBJS: RefCell<HashMap<Id, Retained<ExtWindow>>> = RefCell::new(HashMap::new());
}

pub fn mirror<R>(f: impl FnOnce(&Mirror) -> R) -> Option<R> {
    MIRROR.with(|m| m.try_borrow().ok().map(|m| f(&m)))
}

fn tab_info(id: Id) -> Option<TabInfo> {
    mirror(|m| m.tabs.get(&id).cloned()).flatten()
}

fn win_info(id: Id) -> Option<WinInfo> {
    mirror(|m| m.windows.iter().find(|w| w.id == id).cloned()).flatten()
}

pub fn reset() {
    MIRROR.with(|m| *m.borrow_mut() = Mirror::default());
}

pub struct TabIvars {
    id: Id,
}

pub struct WinIvars {
    id: Id,
}

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("main thread")
}

pub fn tab_obj(id: Id) -> Retained<ExtTab> {
    TAB_OBJS.with(|t| {
        t.borrow_mut()
            .entry(id)
            .or_insert_with(|| unsafe { msg_send![super(ExtTab::alloc(mtm()).set_ivars(TabIvars { id })), init] })
            .clone()
    })
}

pub fn win_obj(id: Id) -> Retained<ExtWindow> {
    WIN_OBJS.with(|t| {
        t.borrow_mut()
            .entry(id)
            .or_insert_with(|| unsafe { msg_send![super(ExtWindow::alloc(mtm()).set_ivars(WinIvars { id })), init] })
            .clone()
    })
}

pub fn tab_proto(id: Id) -> Retained<ProtocolObject<dyn WKWebExtensionTab>> {
    ProtocolObject::from_retained(tab_obj(id))
}

fn win_proto(id: Id) -> Retained<ProtocolObject<dyn WKWebExtensionWindow>> {
    ProtocolObject::from_retained(win_obj(id))
}

pub fn tab_id_of(t: &ProtocolObject<dyn WKWebExtensionTab>) -> Option<Id> {
    let obj: &AnyObject = t.as_ref();
    obj.downcast_ref::<ExtTab>().map(|t| t.ivars().id)
}

fn win_id_of(w: &ProtocolObject<dyn WKWebExtensionWindow>) -> Option<Id> {
    let obj: &AnyObject = w.as_ref();
    obj.downcast_ref::<ExtWindow>().map(|w| w.ivars().id)
}

type ErrBlock = DynBlock<dyn Fn(*mut NSError)>;

fn done(handler: &ErrBlock) {
    handler.call((std::ptr::null_mut(),));
}

fn later(f: impl FnOnce(&mut App) + 'static) {
    dispatch(Event::Async(Box::new(f)));
}

fn with_webview(id: Id, f: impl FnOnce(&WKWebView)) {
    if let Some(wv) = tab_info(id).and_then(|t| t.webview) {
        f(&wv);
    }
}

fn wake(app: &mut App, id: Id) -> Option<Retained<WKWebView>> {
    let win = tab_info(id).and_then(|t| t.window).or(app.target_window())?;
    let wv = app.ensure_webview(id, win)?;
    if let Some(rt) = app.runtime.get_mut(&id) {
        rt.last_shown = Some(std::time::Instant::now());
    }
    Some(wv)
}

fn with_awake_webview(id: Id, f: impl FnOnce(&WKWebView) + 'static) {
    match tab_info(id).and_then(|t| t.webview) {
        Some(wv) => f(&wv),
        None => later(move |app| {
            if let Some(wv) = wake(app, id) {
                f(&wv);
            }
        }),
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasExtTab"]
    #[ivars = TabIvars]
    pub struct ExtTab;

    unsafe impl NSObjectProtocol for ExtTab {}

    unsafe impl WKWebExtensionTab for ExtTab {
        #[unsafe(method_id(windowForWebExtensionContext:))]
        fn window_for(&self, _c: &WKWebExtensionContext) -> Option<Retained<ProtocolObject<dyn WKWebExtensionWindow>>> {
            tab_info(self.ivars().id).and_then(|t| t.window).map(win_proto)
        }

        #[unsafe(method(indexInWindowForWebExtensionContext:))]
        fn index_in_window(&self, _c: &WKWebExtensionContext) -> usize {
            tab_info(self.ivars().id).map(|t| t.index).unwrap_or(usize::MAX)
        }

        #[unsafe(method_id(webViewForWebExtensionContext:))]
        fn web_view(&self, _c: &WKWebExtensionContext) -> Option<Retained<WKWebView>> {
            tab_info(self.ivars().id).and_then(|t| t.webview)
        }

        #[unsafe(method_id(titleForWebExtensionContext:))]
        fn title(&self, _c: &WKWebExtensionContext) -> Option<Retained<NSString>> {
            tab_info(self.ivars().id).map(|t| ns(&t.title))
        }

        #[unsafe(method_id(urlForWebExtensionContext:))]
        fn url(&self, _c: &WKWebExtensionContext) -> Option<Retained<NSURL>> {
            tab_info(self.ivars().id).filter(|t| !t.url.is_empty()).and_then(|t| nsurl(&t.url))
        }

        #[unsafe(method(isPinnedForWebExtensionContext:))]
        fn is_pinned(&self, _c: &WKWebExtensionContext) -> bool {
            tab_info(self.ivars().id).is_some_and(|t| t.pinned)
        }

        #[unsafe(method(isPlayingAudioForWebExtensionContext:))]
        fn is_playing_audio(&self, _c: &WKWebExtensionContext) -> bool {
            tab_info(self.ivars().id).is_some_and(|t| t.audio)
        }

        #[unsafe(method(isMutedForWebExtensionContext:))]
        fn is_muted(&self, _c: &WKWebExtensionContext) -> bool {
            tab_info(self.ivars().id).is_some_and(|t| t.muted)
        }

        #[unsafe(method(isSelectedForWebExtensionContext:))]
        fn is_selected(&self, _c: &WKWebExtensionContext) -> bool {
            tab_info(self.ivars().id).is_some_and(|t| t.selected)
        }

        #[unsafe(method(isLoadingCompleteForWebExtensionContext:))]
        fn is_loading_complete(&self, _c: &WKWebExtensionContext) -> bool {
            tab_info(self.ivars().id).is_some_and(|t| !t.loading)
        }

        #[unsafe(method(zoomFactorForWebExtensionContext:))]
        fn zoom_factor(&self, _c: &WKWebExtensionContext) -> f64 {
            tab_info(self.ivars().id).map(|t| if t.zoom > 0.0 { t.zoom } else { 1.0 }).unwrap_or(1.0)
        }

        #[unsafe(method(sizeForWebExtensionContext:))]
        fn size(&self, _c: &WKWebExtensionContext) -> NSSize {
            tab_info(self.ivars().id).and_then(|t| t.webview).map(|w| w.frame().size).unwrap_or(NSSize::new(0.0, 0.0))
        }

        #[unsafe(method(shouldGrantPermissionsOnUserGestureForWebExtensionContext:))]
        fn grant_on_gesture(&self, _c: &WKWebExtensionContext) -> bool {
            true
        }

        #[unsafe(method(activateForWebExtensionContext:completionHandler:))]
        fn activate(&self, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            let win = tab_info(id).and_then(|t| t.window);
            later(move |app| {
                if let Some(w) = win.or(app.windows.first().map(|w| w.id)) {
                    app.select_tab(w, id);
                }
            });
            done(handler);
        }

        #[unsafe(method(setSelected:forWebExtensionContext:completionHandler:))]
        fn set_selected(&self, selected: bool, c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            let win = tab_info(id).and_then(|t| t.window);
            if selected {
                later(move |app| {
                    if let Some(w) = win.or(app.windows.first().map(|w| w.id)) {
                        app.select_tab(w, id);
                    }
                });
            }
            let _ = c;
            done(handler);
        }

        #[unsafe(method(closeForWebExtensionContext:completionHandler:))]
        fn close(&self, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            later(move |app| app.close_tab_quietly(id));
            done(handler);
        }

        #[unsafe(method(loadURL:forWebExtensionContext:completionHandler:))]
        fn load_url(&self, url: &NSURL, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            let url = url_string(Some(url.retain()));
            let current = tab_info(id).map(|t| t.url).unwrap_or_default();
            later(move |app| {
                if is_extension_url(&url) != is_extension_url(&current) {
                    app.unload_tab(id);
                }
                app.navigate(id, &url);
                wake(app, id);
            });
            done(handler);
        }

        #[unsafe(method(reloadFromOrigin:forWebExtensionContext:completionHandler:))]
        fn reload(&self, from_origin: bool, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            match tab_info(id).and_then(|t| t.webview) {
                Some(wv) => unsafe {
                    if from_origin {
                        wv.reloadFromOrigin();
                    } else {
                        wv.reload();
                    }
                },
                None => later(move |app| {
                    wake(app, id);
                }),
            }
            done(handler);
        }

        #[unsafe(method(goBackForWebExtensionContext:completionHandler:))]
        fn go_back(&self, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            with_awake_webview(self.ivars().id, |wv| unsafe {
                wv.goBack();
            });
            done(handler);
        }

        #[unsafe(method(goForwardForWebExtensionContext:completionHandler:))]
        fn go_forward(&self, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            with_awake_webview(self.ivars().id, |wv| unsafe {
                wv.goForward();
            });
            done(handler);
        }

        #[unsafe(method(setZoomFactor:forWebExtensionContext:completionHandler:))]
        fn set_zoom(&self, zoom: f64, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            with_webview(id, |wv| unsafe { wv.setPageZoom(zoom) });
            later(move |app| {
                if let Some(rt) = app.runtime.get_mut(&id) {
                    rt.zoom = zoom;
                }
            });
            done(handler);
        }

        #[unsafe(method(setPinned:forWebExtensionContext:completionHandler:))]
        fn set_pinned(&self, pinned: bool, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            let id = self.ivars().id;
            later(move |app| {
                if app.session.is_pinned(id) != pinned {
                    app.toggle_pin(id);
                }
            });
            done(handler);
        }

        #[unsafe(method(duplicateUsingConfiguration:forWebExtensionContext:completionHandler:))]
        fn duplicate(&self, config: &WKWebExtensionTabConfiguration, _c: &WKWebExtensionContext, handler: &DynBlock<dyn Fn(*mut ProtocolObject<dyn WKWebExtensionTab>, *mut NSError)>) {
            let id = self.ivars().id;
            let info = tab_info(id);
            let active = unsafe { config.shouldBeActive() };
            let handler = handler.copy();
            later(move |app| {
                let url = app.session.tabs.get(&id).map(|t| t.url.clone()).unwrap_or_default();
                let win = info.and_then(|t| t.window).or(app.windows.first().map(|w| w.id));
                let Some(win) = win else {
                    handler.call((std::ptr::null_mut(), std::ptr::null_mut()));
                    return;
                };
                let new = app.open_in_new_tab(win, &url, active);
                super::sync(app);
                handler.call((Retained::as_ptr(&tab_proto(new)) as *mut _, std::ptr::null_mut()));
            });
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasExtWindow"]
    #[ivars = WinIvars]
    pub struct ExtWindow;

    unsafe impl NSObjectProtocol for ExtWindow {}

    unsafe impl WKWebExtensionWindow for ExtWindow {
        #[unsafe(method_id(tabsForWebExtensionContext:))]
        fn tabs(&self, _c: &WKWebExtensionContext) -> Retained<NSArray<ProtocolObject<dyn WKWebExtensionTab>>> {
            let ids = win_info(self.ivars().id).filter(|w| !w.closing).map(|w| w.tabs).unwrap_or_default();
            let objs: Vec<_> = ids.into_iter().map(tab_proto).collect();
            NSArray::from_retained_slice(&objs)
        }

        #[unsafe(method_id(activeTabForWebExtensionContext:))]
        fn active_tab(&self, _c: &WKWebExtensionContext) -> Option<Retained<ProtocolObject<dyn WKWebExtensionTab>>> {
            win_info(self.ivars().id).and_then(|w| w.active).map(tab_proto)
        }

        #[unsafe(method(windowTypeForWebExtensionContext:))]
        fn window_type(&self, _c: &WKWebExtensionContext) -> WKWebExtensionWindowType {
            match win_info(self.ivars().id).map(|w| w.kind) {
                Some(WindowKind::Little) => WKWebExtensionWindowType::Popup,
                _ => WKWebExtensionWindowType::Normal,
            }
        }

        #[unsafe(method(windowStateForWebExtensionContext:))]
        fn window_state(&self, _c: &WKWebExtensionContext) -> WKWebExtensionWindowState {
            let Some(w) = win_info(self.ivars().id) else { return WKWebExtensionWindowState::Normal };
            if w.fullscreen {
                WKWebExtensionWindowState::Fullscreen
            } else if w.window.isMiniaturized() {
                WKWebExtensionWindowState::Minimized
            } else if w.window.isZoomed() {
                WKWebExtensionWindowState::Maximized
            } else {
                WKWebExtensionWindowState::Normal
            }
        }

        #[unsafe(method(setWindowState:forWebExtensionContext:completionHandler:))]
        fn set_window_state(&self, state: WKWebExtensionWindowState, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            if let Some(w) = win_info(self.ivars().id) {
                let win = &w.window;
                if state == WKWebExtensionWindowState::Minimized {
                    win.miniaturize(None);
                } else {
                    if win.isMiniaturized() {
                        win.deminiaturize(None);
                    }
                    let want_full = state == WKWebExtensionWindowState::Fullscreen;
                    if want_full != w.fullscreen {
                        win.toggleFullScreen(None);
                    }
                    if state == WKWebExtensionWindowState::Maximized && !win.isZoomed() {
                        win.zoom(None);
                    }
                }
            }
            done(handler);
        }

        #[unsafe(method(frameForWebExtensionContext:))]
        fn frame(&self, _c: &WKWebExtensionContext) -> NSRect {
            win_info(self.ivars().id).map(|w| w.window.frame()).unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)))
        }

        #[unsafe(method(screenFrameForWebExtensionContext:))]
        fn screen_frame(&self, _c: &WKWebExtensionContext) -> NSRect {
            win_info(self.ivars().id)
                .and_then(|w| w.window.screen())
                .map(|s| s.frame())
                .unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)))
        }

        #[unsafe(method(setFrame:forWebExtensionContext:completionHandler:))]
        fn set_frame(&self, frame: NSRect, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            if let Some(w) = win_info(self.ivars().id) {
                w.window.setFrame_display(frame, true);
            }
            done(handler);
        }

        #[unsafe(method(focusForWebExtensionContext:completionHandler:))]
        fn focus(&self, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            if let Some(w) = win_info(self.ivars().id) {
                w.window.makeKeyAndOrderFront(None);
                if !crate::dev::background() {
                    #[allow(deprecated)]
                    NSApplication::sharedApplication(mtm()).activateIgnoringOtherApps(true);
                }
            }
            done(handler);
        }

        #[unsafe(method(closeForWebExtensionContext:completionHandler:))]
        fn close(&self, _c: &WKWebExtensionContext, handler: &ErrBlock) {
            if let Some(w) = win_info(self.ivars().id) {
                w.window.performClose(None);
            }
            done(handler);
        }
    }
);

type TabReply = DynBlock<dyn Fn(*mut ProtocolObject<dyn WKWebExtensionTab>, *mut NSError)>;
type WinReply = DynBlock<dyn Fn(*mut ProtocolObject<dyn WKWebExtensionWindow>, *mut NSError)>;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AtlasExtControllerDelegate"]
    pub struct ControllerDelegate;

    unsafe impl NSObjectProtocol for ControllerDelegate {}

    unsafe impl WKWebExtensionControllerDelegate for ControllerDelegate {
        #[unsafe(method(webExtensionController:sendMessage:toApplicationWithIdentifier:forExtensionContext:replyHandler:))]
        fn native_message(&self, _c: &WKWebExtensionController, message: &AnyObject, app_id: Option<&NSString>, ctx: &WKWebExtensionContext, reply: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>) {
            super::native::send_once(app_id, message, ctx, reply);
        }

        #[unsafe(method(webExtensionController:connectUsingMessagePort:forExtensionContext:completionHandler:))]
        fn native_connect(&self, _c: &WKWebExtensionController, port: &WKWebExtensionMessagePort, ctx: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
            super::native::connect(port, ctx, done);
        }

        #[unsafe(method_id(webExtensionController:openWindowsForExtensionContext:))]
        fn open_windows(&self, _c: &WKWebExtensionController, _ctx: &WKWebExtensionContext) -> Retained<NSArray<ProtocolObject<dyn WKWebExtensionWindow>>> {
            let ids = mirror(|m| {
                let mut ids: Vec<Id> = m.windows.iter().filter(|w| !w.closing).map(|w| w.id).collect();
                if let Some(f) = m.focused {
                    ids.sort_by_key(|id| *id != f);
                }
                ids
            })
            .unwrap_or_default();
            let objs: Vec<_> = ids.into_iter().map(win_proto).collect();
            NSArray::from_retained_slice(&objs)
        }

        #[unsafe(method_id(webExtensionController:focusedWindowForExtensionContext:))]
        fn focused_window(&self, _c: &WKWebExtensionController, _ctx: &WKWebExtensionContext) -> Option<Retained<ProtocolObject<dyn WKWebExtensionWindow>>> {
            mirror(|m| m.focused).flatten().map(win_proto)
        }

        #[unsafe(method(webExtensionController:openNewTabUsingConfiguration:forExtensionContext:completionHandler:))]
        fn open_new_tab(&self, _c: &WKWebExtensionController, config: &WKWebExtensionTabConfiguration, _ctx: &WKWebExtensionContext, handler: &TabReply) {
            let url = unsafe { url_string(config.url()) };
            let win = unsafe { config.window() }.and_then(|w| win_id_of(&w));
            let active = unsafe { config.shouldBeActive() };
            let pinned = unsafe { config.shouldBePinned() };
            let handler = handler.copy();
            later(move |app| {
                let win = win.filter(|w| app.window(*w).is_some()).or_else(|| focused_or_first(app));
                let win = win.unwrap_or_else(|| app.open_window(WindowKind::Normal, app.session.main_space()));
                let id = app.open_in_new_tab(win, &url, active);
                if pinned {
                    app.toggle_pin(id);
                }
                super::sync(app);
                handler.call((Retained::as_ptr(&tab_proto(id)) as *mut _, std::ptr::null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:openNewWindowUsingConfiguration:forExtensionContext:completionHandler:))]
        fn open_new_window(&self, _c: &WKWebExtensionController, config: &WKWebExtensionWindowConfiguration, _ctx: &WKWebExtensionContext, handler: &WinReply) {
            let urls: Vec<String> = unsafe { config.tabURLs() }.iter().map(|u| url_string(Some(u))).collect();
            let moved: Vec<Id> = unsafe { config.tabs() }.iter().filter_map(|t| tab_id_of(&t)).collect();
            let frame = unsafe { config.frame() };
            let focused = unsafe { config.shouldBeFocused() };
            let handler = handler.copy();
            later(move |app| {
                let win = app.open_window(WindowKind::Normal, app.session.main_space());
                for (i, url) in urls.iter().enumerate() {
                    app.open_in_new_tab(win, url, i == 0);
                }
                if let Some(t) = moved.first() {
                    app.select_tab(win, *t);
                }
                if let Some(w) = app.window(win) {
                    let f = frame;
                    if f.size.width.is_finite() && f.size.height.is_finite() && f.size.width > 0.0 && f.size.height > 0.0 {
                        let mut r = w.window.frame();
                        r.size = f.size;
                        if f.origin.x.is_finite() && f.origin.y.is_finite() {
                            r.origin = f.origin;
                        }
                        w.window.setFrame_display(r, true);
                    }
                    if !focused {
                        w.window.orderBack(None);
                    }
                }
                super::sync(app);
                handler.call((Retained::as_ptr(&win_proto(win)) as *mut _, std::ptr::null_mut()));
            });
        }

        #[unsafe(method(webExtensionController:openOptionsPageForExtensionContext:completionHandler:))]
        fn open_options(&self, _c: &WKWebExtensionController, ctx: &WKWebExtensionContext, handler: &ErrBlock) {
            let url = unsafe { url_string(ctx.optionsPageURL()) };
            if !url.is_empty() {
                later(move |app| {
                    if let Some(w) = focused_or_first(app) {
                        app.open_in_new_tab(w, &url, true);
                    }
                });
            }
            done(handler);
        }

        #[unsafe(method(webExtensionController:promptForPermissions:inTab:forExtensionContext:completionHandler:))]
        fn prompt_permissions(&self, _c: &WKWebExtensionController, perms: &NSSet<NSString>, _tab: Option<&ProtocolObject<dyn WKWebExtensionTab>>, ctx: &WKWebExtensionContext, handler: &DynBlock<dyn Fn(NonNull<NSSet<NSString>>, *mut NSDate)>) {
            prompts::permissions(ctx, perms, handler.copy());
        }

        #[unsafe(method(webExtensionController:promptForPermissionToAccessURLs:inTab:forExtensionContext:completionHandler:))]
        fn prompt_urls(&self, _c: &WKWebExtensionController, urls: &NSSet<NSURL>, _tab: Option<&ProtocolObject<dyn WKWebExtensionTab>>, ctx: &WKWebExtensionContext, handler: &DynBlock<dyn Fn(NonNull<NSSet<NSURL>>, *mut NSDate)>) {
            prompts::urls(ctx, urls, handler.copy());
        }

        #[unsafe(method(webExtensionController:promptForPermissionMatchPatterns:inTab:forExtensionContext:completionHandler:))]
        fn prompt_patterns(&self, _c: &WKWebExtensionController, patterns: &NSSet<WKWebExtensionMatchPattern>, _tab: Option<&ProtocolObject<dyn WKWebExtensionTab>>, ctx: &WKWebExtensionContext, handler: &DynBlock<dyn Fn(NonNull<NSSet<WKWebExtensionMatchPattern>>, *mut NSDate)>) {
            prompts::patterns(ctx, patterns, handler.copy());
        }

        #[unsafe(method(webExtensionController:didUpdateAction:forExtensionContext:))]
        fn did_update_action(&self, _c: &WKWebExtensionController, _action: &WKWebExtensionAction, ctx: &WKWebExtensionContext) {
            ui::invalidate(&unsafe { ctx.uniqueIdentifier() }.to_string());
            ui::schedule_push();
        }

        #[unsafe(method(webExtensionController:presentPopupForAction:forExtensionContext:completionHandler:))]
        fn present_popup(&self, _c: &WKWebExtensionController, action: &WKWebExtensionAction, _ctx: &WKWebExtensionContext, handler: &ErrBlock) {
            ui::present_popup(action);
            done(handler);
        }
    }
);

impl ControllerDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

fn focused_or_first(app: &App) -> Option<Id> {
    app.windows.iter().find(|w| w.is_key()).or(app.windows.iter().find(|w| w.kind == WindowKind::Normal)).or(app.windows.first()).map(|w| w.id)
}

pub fn perform_action(app: &App, win: Id, id: &str) {
    let Some(ctx) = context(id) else { return };
    let tab = app.window(win).and_then(|w| w.active).map(tab_proto);
    unsafe { ctx.performActionForTab(tab.as_deref()) };
}

fn space_tabs(app: &App, space: &crate::state::Space, out: &mut Vec<Id>) {
    fn walk(nodes: &[Node], out: &mut Vec<Id>) {
        for n in nodes {
            match n {
                Node::Tab { id } => out.push(*id),
                Node::Folder(f) => walk(&f.children, out),
            }
        }
    }
    out.extend(app.session.favorites.iter().copied());
    walk(&space.pinned, out);
    out.extend(space.unpinned.iter().copied());
}

fn snapshot(app: &App) -> Mirror {
    let mut lists: Vec<Vec<Id>> = vec![Vec::new(); app.windows.len()];
    let mut owner: HashMap<Id, usize> = HashMap::new();
    let place = |t: Id, wi: Option<usize>, lists: &mut Vec<Vec<Id>>, owner: &mut HashMap<Id, usize>, loose: &mut Vec<Id>| {
        if !app.session.tabs.get(&t).is_some_and(|d| !d.private) || owner.contains_key(&t) || loose.contains(&t) {
            return;
        }
        match wi {
            Some(i) => {
                owner.insert(t, i);
                lists[i].push(t);
            }
            None => loose.push(t),
        }
    };
    let mut loose = Vec::new();
    for (i, w) in app.windows.iter().enumerate() {
        let mut ids = Vec::new();
        if let Some(space) = app.session.space(w.space) {
            space_tabs(app, space, &mut ids);
        }
        ids.extend(w.visible_tabs());
        for t in ids {
            place(t, Some(i), &mut lists, &mut owner, &mut loose);
        }
    }
    let fallback = app.windows.iter().position(|w| w.kind == WindowKind::Normal);
    for space in &app.session.spaces {
        let mut ids = Vec::new();
        space_tabs(app, space, &mut ids);
        for t in ids {
            place(t, fallback, &mut lists, &mut owner, &mut loose);
        }
    }
    let mut tabs = HashMap::new();
    let mut add = |t: Id, window: Option<&crate::window::BrowserWindow>, index: usize| {
        let Some(d) = app.session.tabs.get(&t) else { return };
        let rt = app.runtime.get(&t);
        tabs.insert(
            t,
            TabInfo {
                window: window.map(|w| w.id),
                index,
                title: d.title.clone(),
                url: d.url.clone(),
                loading: rt.is_some_and(|r| r.loading),
                audio: rt.is_some_and(|r| r.audio),
                muted: rt.is_some_and(|r| r.muted),
                pinned: matches!(app.session.locate(t), Some(Location::Pinned { .. } | Location::Favorites { .. })),
                selected: window.is_some_and(|w| w.visible_tabs().contains(&t)),
                zoom: rt.map_or(1.0, |r| r.zoom),
                webview: rt.and_then(|r| r.webview.clone()),
                closing: false,
            },
        );
    };
    for (i, list) in lists.iter().enumerate() {
        for (index, t) in list.iter().enumerate() {
            add(*t, app.windows.get(i), index);
        }
    }
    for (index, t) in loose.iter().enumerate() {
        add(*t, None, index);
    }
    let windows = app
        .windows
        .iter()
        .zip(lists)
        .map(|(w, list)| WinInfo {
            id: w.id,
            tabs: list,
            active: w.active.filter(|a| app.session.tabs.get(a).is_some_and(|d| !d.private)),
            kind: w.kind,
            ready: w.ready,
            fullscreen: w.is_fullscreen(),
            window: w.window.clone(),
            chrome: w.chrome.clone(),
            closing: false,
        })
        .collect();
    let focused = app.windows.iter().find(|w| w.is_key()).map(|w| w.id);
    Mirror { tabs, windows, focused }
}

enum Ev {
    OpenWin(Id),
    OpenTab(Id),
    Move(Id, usize, Option<Id>),
    Props(Id, WKWebExtensionTabChangedProperties),
    Activate(Id, Option<Id>),
    CloseTab(Id, bool),
    CloseWin(Id),
    Focus(Option<Id>),
}

fn diff(old: &Mirror, new: &Mirror) -> Vec<Ev> {
    let mut evs = Vec::new();
    let live_old = |id: &Id| old.tabs.get(id).filter(|t| !t.closing);
    let old_win = |id: Id| old.windows.iter().find(|w| w.id == id && !w.closing);
    for w in &new.windows {
        if old_win(w.id).is_none() {
            evs.push(Ev::OpenWin(w.id));
        }
    }
    let mut ids: Vec<&Id> = new.tabs.keys().collect();
    ids.sort();
    for id in ids {
        let t = &new.tabs[id];
        let Some(o) = live_old(id) else {
            evs.push(Ev::OpenTab(*id));
            continue;
        };
        if o.window != t.window {
            evs.push(Ev::Move(*id, o.index, o.window));
        }
        let mut p = WKWebExtensionTabChangedProperties::None;
        if o.title != t.title {
            p |= WKWebExtensionTabChangedProperties::Title;
        }
        if o.url != t.url {
            p |= WKWebExtensionTabChangedProperties::URL;
        }
        if o.loading != t.loading {
            p |= WKWebExtensionTabChangedProperties::Loading;
        }
        if o.audio != t.audio {
            p |= WKWebExtensionTabChangedProperties::PlayingAudio;
        }
        if o.muted != t.muted {
            p |= WKWebExtensionTabChangedProperties::Muted;
        }
        if o.pinned != t.pinned {
            p |= WKWebExtensionTabChangedProperties::Pinned;
        }
        if (o.zoom - t.zoom).abs() > f64::EPSILON {
            p |= WKWebExtensionTabChangedProperties::ZoomFactor;
        }
        if !p.is_empty() {
            evs.push(Ev::Props(*id, p));
        }
    }
    for w in &new.windows {
        let prev = old_win(w.id).and_then(|o| o.active);
        if let Some(a) = w.active {
            if prev != Some(a) {
                evs.push(Ev::Activate(a, prev.filter(|p| new.tabs.contains_key(p))));
            }
        }
    }
    for (id, t) in &old.tabs {
        if !t.closing && !new.tabs.contains_key(id) {
            let closing = t.window.is_some_and(|w| !new.windows.iter().any(|n| n.id == w));
            evs.push(Ev::CloseTab(*id, closing));
        }
    }
    for w in &old.windows {
        if !w.closing && !new.windows.iter().any(|n| n.id == w.id) {
            evs.push(Ev::CloseWin(w.id));
        }
    }
    if old.focused != new.focused {
        evs.push(Ev::Focus(new.focused));
    }
    evs
}

pub fn sync(app: &App, controller: Option<&WKWebExtensionController>) {
    let new = snapshot(app);
    let Ok(evs) = MIRROR.with(|m| {
        let mut m = m.try_borrow_mut().map_err(|_| ())?;
        let evs = if controller.is_some() { diff(&m, &new) } else { Vec::new() };
        let mut merged = new;
        for (id, info) in m.tabs.drain() {
            if !info.closing && !merged.tabs.contains_key(&id) {
                merged.tabs.insert(id, TabInfo { closing: true, ..info });
            }
        }
        for w in m.windows.drain(..) {
            if !w.closing && !merged.windows.iter().any(|x| x.id == w.id) {
                merged.windows.push(WinInfo { closing: true, ..w });
            }
        }
        *m = merged;
        Ok::<_, ()>(evs)
    }) else {
        return;
    };
    if let Some(c) = controller {
        fire(c, &evs);
    }
    let gone = MIRROR.with(|m| {
        let mut m = m.borrow_mut();
        let tabs: Vec<Id> = m.tabs.iter().filter(|(_, t)| t.closing).map(|(id, _)| *id).collect();
        let wins: Vec<Id> = m.windows.iter().filter(|w| w.closing).map(|w| w.id).collect();
        m.tabs.retain(|_, t| !t.closing);
        m.windows.retain(|w| !w.closing);
        (tabs, wins)
    });
    TAB_OBJS.with(|o| {
        let mut o = o.borrow_mut();
        for t in &gone.0 {
            o.remove(t);
        }
    });
    WIN_OBJS.with(|o| {
        let mut o = o.borrow_mut();
        for w in &gone.1 {
            o.remove(w);
        }
    });
}

fn fire(c: &WKWebExtensionController, evs: &[Ev]) {
    unsafe {
        for ev in evs {
            match ev {
                Ev::OpenWin(w) => c.didOpenWindow(&win_proto(*w)),
                Ev::OpenTab(t) => c.didOpenTab(&tab_proto(*t)),
                Ev::Move(t, from, old) => c.didMoveTab_fromIndex_inWindow(&tab_proto(*t), *from, old.map(win_proto).as_deref()),
                Ev::Props(t, p) => c.didChangeTabProperties_forTab(*p, &tab_proto(*t)),
                Ev::Activate(t, prev) => c.didActivateTab_previousActiveTab(&tab_proto(*t), prev.map(tab_proto).as_deref()),
                Ev::CloseTab(t, closing) => c.didCloseTab_windowIsClosing(&tab_proto(*t), *closing),
                Ev::CloseWin(w) => c.didCloseWindow(&win_proto(*w)),
                Ev::Focus(w) => c.didFocusWindow(w.map(win_proto).as_deref()),
            }
        }
    }
}

pub fn chrome_of(win: Id) -> Option<Retained<ChromeView>> {
    win_info(win).map(|w| w.chrome)
}

pub fn ns_window_of(win: Option<Id>) -> Option<Retained<NSWindow>> {
    mirror(|m| {
        let id = win.or(m.focused).or(m.windows.first().map(|w| w.id))?;
        m.windows.iter().find(|w| w.id == id).map(|w| w.window.clone())
    })
    .flatten()
}

pub fn active_tab(win: Id) -> Option<Id> {
    win_info(win).and_then(|w| w.active)
}

pub fn focused() -> Option<Id> {
    mirror(|m| m.focused.or(m.windows.first().map(|w| w.id))).flatten()
}

