use crate::app::App;
use crate::util::{ns, nsurl};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_foundation::{NSUserActivity, NSUserActivityTypeBrowsingWeb};
use std::cell::RefCell;

thread_local! {
    static CURRENT: RefCell<Option<(String, Retained<NSUserActivity>)>> = const { RefCell::new(None) };
}

fn page(app: &App) -> Option<(String, String)> {
    if !app.session.settings.handoff {
        return None;
    }
    let win = app.windows.iter().find(|w| w.is_key())?;
    let tab = win.active?;
    let data = app.session.tabs.get(&tab).filter(|_| !app.is_private(tab))?;
    data.url.starts_with("http").then(|| (data.url.clone(), data.title.clone()))
}

pub fn sync(app: &App) {
    let next = page(app);
    let same = CURRENT.with(|c| c.borrow().as_ref().map(|(u, _)| u.clone()) == next.as_ref().map(|(u, _)| u.clone()));
    if same {
        return;
    }
    CURRENT.with(|c| {
        if let Some((_, old)) = c.borrow_mut().take() {
            old.invalidate();
        }
    });
    let Some((url, title)) = next else { return };
    let Some(u) = nsurl(&url) else { return };
    let activity = NSUserActivity::initWithActivityType(NSUserActivity::alloc(), unsafe { NSUserActivityTypeBrowsingWeb });
    activity.setWebpageURL(Some(&u));
    if !title.is_empty() {
        activity.setTitle(Some(&ns(&title)));
    }
    activity.becomeCurrent();
    CURRENT.with(|c| *c.borrow_mut() = Some((url, activity)));
}
