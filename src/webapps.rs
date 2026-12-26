use crate::app::App;
use crate::state::Id;
use crate::util::{host_of, nsurl, percent_encode, user_home};
use block2::RcBlock;
use objc2_foundation::{NSData, NSError, NSURLResponse, NSURLSession};
use std::path::{Path, PathBuf};

const SCHEME: &str = "atlas-app://open?u=";

pub fn apps_dir() -> PathBuf {
    user_home().join("Applications").join("Atlas Apps")
}

pub fn app_name(name: &str, url: &str) -> String {
    let clean: String = name.chars().filter(|c| !matches!(c, '/' | ':' | '\\' | '\n' | '\t' | '.')).take(40).collect();
    let clean = clean.trim();
    if clean.is_empty() { host_of(url).split('.').next().unwrap_or("Web App").to_string() } else { clean.to_string() }
}

pub fn launch_url(url: &str) -> String {
    format!("{SCHEME}{}", percent_encode(url).replace('+', "%20"))
}

pub fn decode_launch(url: &str) -> Option<String> {
    let encoded = url.strip_prefix(SCHEME)?;
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok().filter(|u| u.starts_with("http"))
}

fn plist(name: &str, id: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>{}</string>
  <key>CFBundleDisplayName</key>
  <string>{}</string>
  <key>CFBundleIdentifier</key>
  <string>dev.atlas.webapp.{}</string>
  <key>CFBundleExecutable</key>
  <string>launch</string>
  <key>CFBundleIconFile</key>
  <string>icon</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
</dict>
</plist>
"#,
        esc(name),
        esc(name),
        id
    )
}

fn write_bundle(dir: &Path, name: &str, url: &str) -> std::io::Result<()> {
    let id: String = host_of(url).chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let macos = dir.join("Contents/MacOS");
    std::fs::create_dir_all(&macos)?;
    std::fs::create_dir_all(dir.join("Contents/Resources"))?;
    std::fs::write(dir.join("Contents/Info.plist"), plist(name, &id))?;
    let script = format!("#!/bin/sh\nexec /usr/bin/open '{}'\n", launch_url(url).replace('\'', "%27"));
    let exe = macos.join("launch");
    std::fs::write(&exe, script)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))
}

fn tile(bytes: &[u8]) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSCompositingOperation, NSImage};
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize};
    let source = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))?;
    let size = 512.0;
    let canvas = NSImage::initWithSize(NSImage::alloc(), NSSize::new(size, size));
    #[allow(deprecated)]
    canvas.lockFocus();
    let inset = 50.0;
    let card = NSRect::new(NSPoint::new(inset, inset), NSSize::new(size - inset * 2.0, size - inset * 2.0));
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(card, 92.0, 92.0);
    NSColor::whiteColor().setFill();
    path.fill();
    path.addClip();
    let full = big_enough(bytes);
    let side = if full { size - inset * 2.0 } else { (size - inset * 2.0) * 0.6 };
    let target = NSRect::new(NSPoint::new((size - side) / 2.0, (size - side) / 2.0), NSSize::new(side, side));
    source.drawInRect_fromRect_operation_fraction(target, NSRect::ZERO, NSCompositingOperation::SourceOver, 1.0);
    #[allow(deprecated)]
    canvas.unlockFocus();
    let tiff = canvas.TIFFRepresentation()?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(png.to_vec())
}

fn make_icon(png: &Path, icns: &Path) -> bool {
    std::process::Command::new("/usr/bin/sips")
        .args(["-z", "512", "512", "-s", "format", "icns"])
        .arg(png)
        .arg("--out")
        .arg(icns)
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn create(app: &mut App, win: Id, tab: Id) {
    let Some(t) = app.session.tabs.get(&tab).filter(|t| t.url.starts_with("http") && !app.is_private(tab)) else {
        crate::hud::toast(app, win, "Open a website first");
        return;
    };
    let url = t.url.clone();
    let title = t.name.clone().unwrap_or_else(|| crate::livefolders::site_name(&t.title));
    let name = app_name(&title, &url);
    let dir = apps_dir().join(format!("{name}.app"));
    if let Err(e) = write_bundle(&dir, &name, &url) {
        crate::hud::toast(app, win, &format!("Couldn't create the app: {e}"));
        return;
    }
    crate::hud::toast(app, win, &format!("Created {name} in Applications › Atlas Apps"));
    let root = crate::favicons::origin(&url).map(|o| format!("{o}/")).unwrap_or(url.clone());
    fetch_icon(root, dir.clone(), t.favicon.clone());
    if !crate::dev::background() {
        let ws = objc2_app_kit::NSWorkspace::sharedWorkspace();
        ws.activateFileViewerSelectingURLs(&objc2_foundation::NSArray::from_retained_slice(&[objc2_foundation::NSURL::fileURLWithPath(&crate::util::ns(&dir.to_string_lossy()))]));
    }
}

fn get(url: &str, done: impl Fn(Option<Vec<u8>>, String) + 'static) {
    let Some(u) = nsurl(url) else { return done(None, String::new()) };
    let handler = RcBlock::new(move |data: *mut NSData, resp: *mut NSURLResponse, err: *mut NSError| {
        let base = crate::util::url_string(unsafe { resp.as_ref() }.and_then(|r| r.URL()));
        done(unsafe { data.as_ref() }.filter(|_| err.is_null()).map(|d| d.to_vec()), base);
    });
    let task = unsafe { NSURLSession::sharedSession().dataTaskWithURL_completionHandler(&u, &handler) };
    task.resume();
}

fn big_enough(bytes: &[u8]) -> bool {
    use objc2::AnyThread;
    let Some(image) = objc2_app_kit::NSImage::initWithData(objc2_app_kit::NSImage::alloc(), &NSData::with_bytes(bytes)) else { return false };
    let pixels = image.representations().iter().map(|r| r.pixelsWide().min(r.pixelsHigh())).max().unwrap_or(0) as f64;
    let size = image.size();
    pixels.max(size.width.min(size.height)) >= 120.0
}

fn install_icon(dir: PathBuf, bytes: Vec<u8>) {
    crate::util::on_main(Box::new(move || {
        let Some(bytes) = tile(&bytes) else { return };
        std::thread::spawn(move || {
            let png = dir.join("Contents/Resources/icon-source.png");
            let icns = dir.join("Contents/Resources/icon.icns");
            if std::fs::write(&png, bytes).is_ok() && make_icon(&png, &icns) {
                let _ = std::process::Command::new("/usr/bin/touch").arg(&dir).status();
            }
            let _ = std::fs::remove_file(&png);
        });
    }));
}

fn fetch_icon(root: String, dir: PathBuf, fallback: Option<String>) {
    let touch = format!("{}apple-touch-icon.png", root);
    get(&touch, move |bytes, _| {
        let dir = dir.clone();
        let (root, fallback) = (root.clone(), fallback.clone());
        crate::util::on_main(Box::new(move || {
            match bytes.filter(|b| big_enough(b)) {
                Some(bytes) => install_icon(dir, bytes),
                None => fetch_page_icon(root, dir, fallback),
            }
        }));
    });
}

fn fetch_page_icon(root: String, dir: PathBuf, fallback: Option<String>) {
    get(&root.clone(), move |html, base| {
        let html = html.map(|b| String::from_utf8_lossy(&b[..b.len().min(256 * 1024)]).into_owned()).unwrap_or_default();
        let icon = crate::favicons::ranked_icon(&html, if base.is_empty() { &root } else { &base }, true).or(fallback.clone());
        let Some(icon) = icon.filter(|i| i.starts_with("http")) else { return };
        let dir = dir.clone();
        get(&icon, move |bytes, _| {
            if let Some(bytes) = bytes {
                install_icon(dir.clone(), bytes);
            }
        });
    });
}

thread_local! {
    static WINDOWS: std::cell::RefCell<std::collections::HashMap<Id, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn remember(app: &mut App, w: &crate::window::BrowserWindow) {
    let Some(host) = WINDOWS.with(|m| m.borrow().get(&w.id).cloned()) else { return };
    let f = w.window.frame();
    app.session.settings.app_frames.insert(host, [f.origin.x, f.origin.y, f.size.width, f.size.height]);
    app.request_save();
}

pub fn remember_all(app: &mut App) {
    let frames: Vec<(String, [f64; 4])> = app
        .windows
        .iter()
        .filter_map(|w| {
            let host = WINDOWS.with(|m| m.borrow().get(&w.id).cloned())?;
            let f = w.window.frame();
            Some((host, [f.origin.x, f.origin.y, f.size.width, f.size.height]))
        })
        .collect();
    for (host, frame) in frames {
        app.session.settings.app_frames.insert(host, frame);
    }
}

pub fn open(app: &mut App, launch: &str) {
    let Some(url) = decode_launch(launch) else { return };
    let host = host_of(&url).to_string();
    let existing = app.windows.iter().find(|w| w.kind == crate::window::WindowKind::Little && w.active.and_then(|t| app.session.tabs.get(&t)).is_some_and(|t| host_of(&t.url) == host)).map(|w| w.id);
    let win = match existing {
        Some(win) => win,
        None => {
            let saved = app.session.settings.app_frames.get(&host).copied().and_then(|f| crate::views::frame_if_visible(f, app.mtm));
            let win = match saved {
                Some(frame) => crate::views::open_little_at(app, &url, Some(frame)),
                None => crate::views::open_little(app, &url),
            };
            WINDOWS.with(|m| m.borrow_mut().insert(win, host.clone()));
            win
        }
    };
    if let Some(w) = app.window(win) {
        if w.window.isMiniaturized() {
            w.window.deminiaturize(None);
        }
        w.window.makeKeyAndOrderFront(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_urls_round_trip() {
        let url = "https://teams.microsoft.com/v2/?a=1&b=two words";
        assert_eq!(decode_launch(&launch_url(url)).as_deref(), Some(url));
        assert_eq!(decode_launch("atlas-app://open?u=javascript%3Aalert(1)"), None);
        assert_eq!(app_name("Microsoft Teams", "https://teams.microsoft.com"), "Microsoft Teams");
        assert_eq!(app_name("", "https://mail.google.com"), "mail");
        assert_eq!(app_name("a/b: c.d", "https://x.com"), "ab cd");
    }
}
