use crate::app::{dispatch, App, Event, TabEvent};
use crate::state::Id;
use crate::util::{host_of, ns, nsurl, percent_encode};
use objc2::AnyThread;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSFileManager, NSUserDefaults};

const QUIET: [&str; 4] = ["mailto", "tel", "facetime", "sms"];

pub fn scheme_of(url: &str) -> String {
    url.split(':').next().unwrap_or("").to_ascii_lowercase()
}

pub fn gmail_compose(mailto: &str) -> String {
    format!("https://mail.google.com/mail/?extsrc=mailto&url={}", percent_encode(mailto).replace('+', "%20"))
}

fn key(site: &str, scheme: &str) -> String {
    format!("{site} {scheme}")
}

pub fn open(app: &mut App, tab: Id, site_url: &str, url: &str, clicked: bool) {
    let scheme = scheme_of(url);
    if scheme == "mailto" && app.session.settings.mail_links == "gmail" {
        if !clicked {
            return;
        }
        let compose = gmail_compose(url);
        dispatch(Event::Tab { tab, ev: TabEvent::OpenUrl { url: compose, foreground: true } });
        return;
    }
    let Some(u) = nsurl(url) else { return };
    let ws = NSWorkspace::sharedWorkspace();
    let win = app.windows.iter().find(|w| w.visible_tabs().contains(&tab)).map(|w| w.id);
    let Some(handler) = ws.URLForApplicationToOpenURL(&u) else {
        if let Some(win) = win {
            crate::hud::toast(app, win, &format!("No app on this Mac opens {scheme} links"));
        }
        return;
    };
    let site = host_of(site_url).to_string();
    let allowed = app.session.settings.app_links.contains(&key(&site, &scheme));
    if (clicked && QUIET.contains(&scheme.as_str())) || allowed {
        ws.openURL(&u);
        return;
    }
    let Some(win) = win else { return };
    let name = handler.path().map(|p| NSFileManager::defaultManager().displayNameAtPath(&p).to_string()).unwrap_or_default();
    let name = name.trim_end_matches(".app").to_string();
    let title = format!("Open {name}?");
    let detail = if site.is_empty() { format!("This link opens in {name}.") } else { format!("{site} wants to open this link in {name}.") };
    let spec = crate::prompt::Spec {
        key: format!("applink:{tab}:{scheme}"),
        symbol: "arrow.up.forward.app",
        title: &title,
        detail: &detail,
        buttons: &["Open", "Cancel"],
    };
    let entry = key(&site, &scheme);
    crate::prompt::show(app, win, tab, spec, move |app, choice| {
        if choice != Some(0) {
            return;
        }
        if !site.is_empty() && !app.session.settings.app_links.contains(&entry) {
            app.session.settings.app_links.push(entry);
            app.request_save();
        }
        NSWorkspace::sharedWorkspace().openURL(&u);
    });
}

pub fn adopt_search_mail(app: &mut App) {
    if !app.session.settings.mail_links.is_empty() {
        return;
    }
    let search = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&ns("com.officecommun.search")));
    let webmail = search.and_then(|d| d.stringForKey(&ns("mail.webmail"))).map(|s| s.to_string());
    app.session.settings.mail_links = if webmail.as_deref() == Some("gmail") { "gmail" } else { "app" }.into();
    app.request_save();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose() {
        assert_eq!(scheme_of("MailTo:a@b.c"), "mailto");
        assert_eq!(gmail_compose("mailto:a@b.co?subject=Hi there&body=x"), "https://mail.google.com/mail/?extsrc=mailto&url=mailto%3Aa%40b.co%3Fsubject%3DHi%20there%26body%3Dx");
    }
}
