use crate::util::{ns, nsurl};
use objc2_app_kit::{NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::NSArray;

const BROWSERS: [(&str, &str); 9] = [
    ("Safari", "com.apple.Safari"),
    ("Arc", "company.thebrowser.Browser"),
    ("Google Chrome", "com.google.Chrome"),
    ("Search", "com.officecommun.search"),
    ("Firefox", "org.mozilla.firefox"),
    ("Microsoft Edge", "com.microsoft.edgemac"),
    ("Brave", "com.brave.Browser"),
    ("Zen", "app.zen-browser.zen"),
    ("Dia", "company.thebrowser.dia"),
];

pub fn installed() -> Vec<(&'static str, &'static str)> {
    let ws = NSWorkspace::sharedWorkspace();
    BROWSERS.iter().copied().filter(|(_, id)| ws.URLForApplicationWithBundleIdentifier(&ns(id)).is_some()).collect()
}

pub fn open(url: &str, bundle: &str) {
    let ws = NSWorkspace::sharedWorkspace();
    let (Some(app), Some(u)) = (ws.URLForApplicationWithBundleIdentifier(&ns(bundle)), nsurl(url)) else { return };
    let urls = NSArray::from_retained_slice(&[u]);
    ws.openURLs_withApplicationAtURL_configuration_completionHandler(&urls, &app, &NSWorkspaceOpenConfiguration::configuration(), None);
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_safari() {
        assert!(super::installed().iter().any(|(name, _)| *name == "Safari"));
    }
}
