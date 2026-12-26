use crate::util::on_main;
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_foundation::{NSData, NSError, NSJSONReadingOptions, NSJSONSerialization, NSJSONWritingOptions, NSString};
use objc2_web_kit::{WKWebExtensionContext, WKWebExtensionMessagePort};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Sender};

const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const BROWSER_DIRS: [&str; 6] = ["Google/Chrome", "Chromium", "BraveSoftware/Brave-Browser", "Microsoft Edge", "Vivaldi", "Arc/User Data"];

struct Conn {
    port: Retained<WKWebExtensionMessagePort>,
    tx: Sender<Vec<u8>>,
    child: Child,
}

thread_local! {
    static CONNS: RefCell<HashMap<usize, Conn>> = RefCell::new(HashMap::new());
    static REPLIES: RefCell<HashMap<usize, RcBlock<dyn Fn(*mut AnyObject, *mut NSError)>>> = RefCell::new(HashMap::new());
    static NEXT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Host {
    path: PathBuf,
    origin: String,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
}

fn manifest_paths(name: &str) -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let user = BROWSER_DIRS.iter().map(|d| PathBuf::from(&home).join("Library/Application Support").join(d).join("NativeMessagingHosts").join(format!("{name}.json")));
    let system = ["Google/Chrome", "Chromium"].iter().map(|d| PathBuf::from("/Library").join(d).join("NativeMessagingHosts").join(format!("{name}.json")));
    user.chain(system).collect()
}

fn resolve(name: &str, extension_id: &str) -> Result<Host, String> {
    if !valid_name(name) {
        return Err(format!("Invalid native host name {name}"));
    }
    let origin = format!("chrome-extension://{extension_id}/");
    for path in manifest_paths(name) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let allowed = manifest["allowed_origins"].as_array().is_some_and(|list| list.iter().any(|o| o.as_str() == Some(&origin)));
        let host = PathBuf::from(manifest["path"].as_str().unwrap_or(""));
        if manifest["name"].as_str() == Some(name) && manifest["type"].as_str() == Some("stdio") && allowed && host.is_absolute() {
            return Ok(Host { path: host, origin });
        }
    }
    Err(format!("Specified native messaging host not found or not allowed: {name}"))
}

fn spawn(host: &Host) -> Result<Child, String> {
    Command::new(&host.path)
        .arg(&host.origin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Native host failed to start: {e}"))
}

pub fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32).to_ne_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

fn read_frame(out: &mut ChildStdout) -> Option<Vec<u8>> {
    let mut len = [0u8; 4];
    out.read_exact(&mut len).ok()?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_MESSAGE {
        return None;
    }
    let mut body = vec![0u8; len];
    out.read_exact(&mut body).ok()?;
    Some(body)
}

fn to_json(message: &AnyObject) -> Option<Vec<u8>> {
    let data = unsafe { NSJSONSerialization::dataWithJSONObject_options_error(message, NSJSONWritingOptions::FragmentsAllowed) }.ok()?;
    Some(data.to_vec())
}

fn from_json(bytes: &[u8]) -> Option<Retained<AnyObject>> {
    let data = NSData::with_bytes(bytes);
    NSJSONSerialization::JSONObjectWithData_options_error(&data, NSJSONReadingOptions::FragmentsAllowed).ok()
}

fn error(text: &str) -> Retained<NSError> {
    let domain = NSString::from_str("AtlasNativeMessaging");
    let info = objc2_foundation::NSDictionary::from_retained_objects(&[unsafe { objc2_foundation::NSLocalizedDescriptionKey }], &[Retained::into_super(Retained::into_super(NSString::from_str(text)))]);
    unsafe { NSError::initWithDomain_code_userInfo(NSError::alloc(), &domain, 1, Some(&info)) }
}

fn next_key() -> usize {
    NEXT.with(|n| {
        n.set(n.get() + 1);
        n.get()
    })
}

fn extension_id(context: &WKWebExtensionContext) -> String {
    unsafe { context.uniqueIdentifier() }.to_string()
}

pub fn send_once(app_id: Option<&NSString>, message: &AnyObject, context: &WKWebExtensionContext, reply: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>) {
    let reply = reply.copy();
    let fail = |text: &str| {
        let e = error(text);
        reply.call((std::ptr::null_mut(), Retained::as_ptr(&e) as *mut NSError));
    };
    let name = app_id.map(|s| s.to_string()).unwrap_or_default();
    let host = match resolve(&name, &extension_id(context)) {
        Ok(h) => h,
        Err(e) => return fail(&e),
    };
    let Some(body) = to_json(message) else { return fail("Message is not JSON") };
    let mut child = match spawn(&host) {
        Ok(c) => c,
        Err(e) => return fail(&e),
    };
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else { return fail("Native host has no pipes") };
    let key = next_key();
    REPLIES.with(|r| r.borrow_mut().insert(key, reply));
    let child = std::sync::Arc::new(std::sync::Mutex::new(child));
    let watched = child.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(120));
        if let Ok(mut c) = watched.lock() {
            if matches!(c.try_wait(), Ok(None)) {
                let _ = c.kill();
            }
        }
    });
    std::thread::spawn(move || {
        let _ = stdin.write_all(&frame(&body));
        drop(stdin);
        let answer = read_frame(&mut stdout);
        if let Ok(mut c) = child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
        on_main(Box::new(move || finish_once(key, answer)));
    });
}

fn finish_once(key: usize, answer: Option<Vec<u8>>) {
    let Some(reply) = REPLIES.with(|r| r.borrow_mut().remove(&key)) else { return };
    match answer.as_deref().and_then(from_json) {
        Some(obj) => reply.call((Retained::as_ptr(&obj) as *mut AnyObject, std::ptr::null_mut())),
        None => {
            let e = error("Native host has exited");
            reply.call((std::ptr::null_mut(), Retained::as_ptr(&e) as *mut NSError));
        }
    }
}

pub fn connect(port: &WKWebExtensionMessagePort, context: &WKWebExtensionContext, done: &DynBlock<dyn Fn(*mut NSError)>) {
    let name = unsafe { port.applicationIdentifier() }.map(|s| s.to_string()).unwrap_or_default();
    let started = resolve(&name, &extension_id(context)).and_then(|host| spawn(&host));
    let mut child = match started {
        Ok(c) => c,
        Err(e) => {
            let e = error(&e);
            done.call((Retained::as_ptr(&e) as *mut NSError,));
            return;
        }
    };
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else { return };
    let key = next_key();
    let (tx, rx) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        for body in rx {
            if stdin.write_all(&frame(&body)).and_then(|_| stdin.flush()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Some(body) = read_frame(&mut stdout) {
            on_main(Box::new(move || deliver(key, &body)));
        }
        on_main(Box::new(move || close(key, true)));
    });
    let outgoing = tx.clone();
    let on_message = RcBlock::new(move |message: *mut AnyObject, _err: *mut NSError| {
        if let Some(body) = unsafe { message.as_ref() }.and_then(to_json) {
            let _ = outgoing.send(body);
        }
    });
    let on_disconnect = RcBlock::new(move |_err: *mut NSError| close(key, false));
    unsafe {
        port.setMessageHandler(Some(&on_message));
        port.setDisconnectHandler(Some(&on_disconnect));
    }
    CONNS.with(|c| c.borrow_mut().insert(key, Conn { port: port.retain(), tx, child }));
    done.call((std::ptr::null_mut(),));
}

fn deliver(key: usize, body: &[u8]) {
    let port = CONNS.with(|c| c.borrow().get(&key).map(|c| c.port.clone()));
    let (Some(port), Some(obj)) = (port, from_json(body)) else { return };
    unsafe { port.sendMessage_completionHandler(Some(&obj), None) };
}

fn close(key: usize, from_host: bool) {
    let Some(mut conn) = CONNS.with(|c| c.borrow_mut().remove(&key)) else { return };
    drop(conn.tx);
    let _ = conn.child.kill();
    std::thread::spawn(move || {
        let _ = conn.child.wait();
    });
    if from_host && !unsafe { conn.port.isDisconnected() } {
        unsafe { conn.port.disconnect() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_frames() {
        assert!(valid_name("com.arcforclaude.bridge"));
        assert!(!valid_name("../evil"));
        assert!(!valid_name("Com.Upper"));
        assert_eq!(frame(b"{}"), [2u32.to_ne_bytes().to_vec(), b"{}".to_vec()].concat());
    }
}
