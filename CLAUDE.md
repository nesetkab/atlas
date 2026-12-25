# Atlas

An Arc-style browser for macOS written in Rust on top of Apple WebKit (WKWebView) via the `objc2` crates. Goals in priority order: feels like Arc, fast, low memory.

## Hard rules

- Never write code comments. Keep code simple and idiomatic; match the surrounding style.
- No emoji as UI icons. Icons are inline SVG with `stroke="currentColor"`, 16px grid, 1.4 stroke width (see `ICONS` in `src/ui/core.js`).
- No generic "AI-looking" design (purple/blue gradients, glassmorphism cards). Reference is Arc itself: calm, tinted sidebar, white content card, one accent.
- There is one fixed theme, the user's Arc theme, following the system appearance. Light: lavender #AC8ADF to pink #E787DE gradient, denim #85A6DF wash toward the bottom, visible grain, dark plum #21113A text, translucent white wells and pills, white content cards. Dark (the user's default): deep violet #3A2666 to plum #5E285A with a dark denim wash, light #F2ECFA text, dark panels. Native colors live in `backdrop.rs::palette(Tone)`, chrome tokens in `app.css` `:root` / `:root[data-dark]`; keep them in sync. Windows follow the system appearance; `BrowserWindow::sync_appearance` repaints on change. No theme editor.
- Traffic lights are placed by `BrowserWindow::place_traffic_lights` (centered on the 40px top bar, hidden while the sidebar is hidden, shown in the peek card, untouched in full screen). Keep `TOPBAR`/`LIGHTS_INSET` in `window.rs` in sync with `.topbar`/`.lights` in `app.css`.
- Everything runs on the main thread. Never block it (no sync network or long disk IO on main; use NSURLSession or a background thread + `Event::Async`).
- Memory matters: tabs get a WKWebView only when shown or loading; background tabs hibernate (webview destroyed, state kept).
- Commit messages: all lowercase, no punctuation except a `feat:`/`fix:`/`chore:` colon, max 10 words, no body, no co-author trailer.

## Layout

- `src/app.rs` – `App` state + event loop. All input becomes an `Event` passed to `dispatch()`; handlers mutate `App` and call `mark_full()` (full UI sync) or `mark_tab(id)` (tab patch). `flush()` pushes JSON to each window's chrome. Never hold a `RefCell` borrow across AppKit calls that can re-enter; use `dispatch` (queued while busy) instead of calling `App` directly from delegates.
- `src/state.rs` – persisted model (`Session`: spaces, pinned tree with folders, unpinned "today" tabs, favorites, profiles, settings, archive, closed-tab stack). Saved to `~/Library/Application Support/Atlas/session.json`.
- `src/window.rs` – `BrowserWindow`: NSWindow, flipped root view, chrome webview at the bottom, tab webviews mounted above it inside the content rect. Overlay mode raises the chrome above content (command bar, sidebar peek).
- `src/chrome.rs` – `ChromeView` (WKWebView subclass) hosting the sidebar UI from `atlas://ui/index.html`; handles window dragging via rects reported by JS (`[data-drag]` elements).
- `src/tab.rs` – content WKWebView creation, shared delegate (navigation, UI, KVO, script messages, downloads), per-profile data stores, the injected `src/ui/tab.js` (runs in the isolated `atlas` content world).
- `src/scheme.rs` – `atlas://` scheme handler; `ui/*` serves chrome assets, everything else goes to `pages.rs`.
- `src/menu.rs` – main menu and every keyboard shortcut. Menu items dispatch `Event::Command { name, arg }`; `"name:arg"` encodes a numeric arg.
- `src/features.rs` – routes unknown UI messages and commands to feature modules in order: `spaces`, `content`, `views`, `pages`. Each exposes `init()`, `on_ui(app, win, t, msg) -> bool`, `command(app, win, name, arg) -> bool` (return true when handled).
- `src/ui/` – chrome UI: `index.html`, `app.css`, `core.js` (state, appearance, layout, IPC), `sidebar.js` (sidebar render + interaction), `palette.js` (command bar). Plain JS, no build step, no frameworks. New assets must be added to `scheme.rs::asset`. All UI scripts share ONE global scope: never declare a top-level name that another script already uses (prefix file-specific helpers, e.g. `paletteTabRow`). JS errors in the chrome are forwarded to stderr as `[chrome N] ...` — check the log after every UI change.

## IPC

- JS → Rust: `post({ t: 'name', ...})` (JSON string over `webkit.messageHandlers.atlas`). Commands: `cmd('name', arg)` → `{t:'command', name, arg}`.
- Rust → JS: `atlas.recv({ type, ... })`. Types: `state` (full), `tabs` (patch), `window`, `palette`, `results`, `toast`, `hover`, `downloads`. Unknown types go to `window.atlasExt[type]` if defined.
- Tab pages → Rust: `tab.js` posts to `atlasTab` (isolated world). Internal `atlas://` pages post to `atlasInternal` (page world, origin-checked) → `pages::handle_internal`.

## Build, run, test

- `cargo build` (debug) / `cargo build --release`. `cargo test` for pure logic. `scripts/smoke.sh` runs a ~40s hidden end-to-end check (pin, live folder, download, save page, Little Atlas restore, relaunch); run it before bundling bigger changes.
- Run: `ATLAS_DEV=/path/to/cmdfile ./target/debug/atlas https://example.com`. Use a scratch data dir to avoid clobbering the real session: set `HOME` is NOT safe (WebKit uses it); instead set `ATLAS_DATA_DIR=/some/dir` (see `util::data_dir`) and `ATLAS_HOME=/some/dir` so Downloads, Desktop screenshots and captures use that folder instead of the real home (`util::user_home`).
- Dev channel: append JSON lines to the `ATLAS_DEV` file; polled every second. `{"cmd":"newTab"}`, `{"cmd":"selectIndex","arg":2}`, `{"open":"github.com"}`, `{"ui":{"t":"selectTab","id":5}}`, `{"chromeEval":"js in sidebar"}`, `{"windowId":"/path/out"}` (writes CGWindowID), `{"dumpState":"/path/out.json"}`.
- Background testing: `ATLAS_BACKGROUND=1` makes every window invisible (alpha 0, parked off-screen, click-through) and never activates the app, so the user never sees test windows. It also mutes every tab and disables picture in picture and element full screen, which would otherwise escape onto the user's screen. Copy commands write to a private pasteboard named `dev.atlas.test` instead of the user's clipboard. Screenshot with `{"shot":"/path.png"}` (optional `"kind"`): it reveals the window only for the capture. Plain `screencapture -l` of a hidden window comes out blank. `{"quit":true}` runs the normal terminate path. `{"webPid":"/path"}` writes the active tab's WebContent pid (kill it to test crash recovery). `{"promptChoice":0}` presses a button on the in-page permission prompt. `{"pressure":"warn|critical","idle":0}` runs the memory-pressure hibernation path. `{"windows":"/path"}` writes each window's kind, visibility and minimized state. `{"menus":"/path"}` writes the main menu tree as JSON. `{"tabMenu":"/path","tab":5}` writes a tab's sidebar right-click menu (default: active tab). `{"extUpdates":true}` runs the Chrome Web Store update check now. `{"sheet":"Button Title"}` presses a button on an open NSAlert sheet (extension prompts, confirmations). `{"keyEquiv":"t","shift":false}` sends a ⌘-key equivalent through the main menu. `{"sendAction":"selector:"}` sends an action to the key window's first responder. `{"hit":"/path","x":..,"y":..}` writes which view is under a point. `{"pids":"/path"}` writes the WebContent process map. `{"pdf":...}` drives the PDF editor (see `pdfedit::dev`). `{"openUrls":["..."]}` acts like links opened from another app (including `atlas-app://` web app launches). `{"savePage":"/path","format":0|1|2}` saves the active tab as web archive, PDF or page source without the save panel. `{"menuOpen":"tab|window|split|little"}` makes the next window.open act like that link context-menu item.
- Dev channel extras: add `"kind":"little|popup|normal"` to `windowId`, `chromeEval` or `mouse` to target the newest window of that kind. `{"mouse":"click","x":..,"y":..}` / `{"mouse":"drag","path":[[x,y],..]}` / `{"mouse":"escape"}` inject real NSEvents (root view coords, top-left origin; add `"shift":true` for shift-click). From chrome JS, `post({t:'devLog',v:...})` prints `DEVLOG` to stderr. `{"appearance":"light|dark|system"}` forces the app appearance; `{"lights":"/path/out.json"}` dumps each window's traffic-light rects in root coords.
- On-device AI: `helpers/atlas-ai.swift` (Apple FoundationModels) is compiled by `scripts/bundle.sh` into `Contents/Helpers/atlas-ai`; debug builds use `target/atlas-ai` (`swiftc -O helpers/atlas-ai.swift -o target/atlas-ai`) or `ATLAS_AI_HELPER`. `src/ai.rs` drives it (Summarize Page / Ask About This Page, commands `summarizePage` and `askPage` with an optional question arg). It reads JSON `{instructions, prompt}` on stdin and prints `{"delta"}`, `{"done"}` or `{"error"}` lines. Page text is capped at ~9000 chars because the model context is small.
- App bundle: `scripts/bundle.sh` builds release and writes a signed `dist/Atlas.app` (icon drawn by `scripts/icon.swift`). Launch it against scratch data with `open -n --env ATLAS_DATA_DIR=/some/dir dist/Atlas.app --args https://example.com`.
- Screenshot a window: write `{"windowId":"$OUT"}`, wait, then `screencapture -x -o -l $(cat $OUT) shot.png` and look at it. Always verify UI work visually before calling it done.
- Kill only your own instance (`kill <pid>`), never `pkill atlas` when other agents may be running theirs.

## Real keyboard input
Real keystrokes DO reach the app via System Events once the app is frontmost:
`osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is PID) to true' -e 'delay 0.3' -e 'tell application "System Events" to keystroke "t" using command down'`.
Use `key down control` / `key code 48` (Tab) / `key up control` for held modifiers. Always test shortcuts this way, not only through the dev channel: pages can swallow keys before the menu sees them.

## Real mouse input
`swiftc -O scripts/mouse.swift -o /tmp/atlas-mouse` once, then `/tmp/atlas-mouse click X Y`, `double X Y`, `right X Y`, `drag X0 Y0 X1 Y1` (global screen points). Get window positions with `osascript -e 'tell application "System Events" to get {name, position, size} of windows of (first process whose unix id is PID)'`. Bring the app frontmost first. Injected NSEvents (`{"mouse":...}`) do NOT exercise window dragging, tracking areas or hover correctly — every interactive UI change must be verified with this real mouse helper and a screenshot. The user tests by hand; "verified" means you clicked it for real.
