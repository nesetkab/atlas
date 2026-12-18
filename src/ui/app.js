'use strict';

const $ = (id) => document.getElementById(id);
const post = (m) => { try { webkit.messageHandlers.atlas.postMessage(JSON.stringify(m)); } catch (e) { console.log('post', m); } };
const cmd = (name, arg) => post({ t: 'command', name, arg: arg ?? null });

const S = {
  win: null,
  data: { spaces: [], favorites: [], tabs: {}, settings: {}, profiles: [] },
  downloads: [],
  palette: null,
  seq: 0,
  sel: 0,
  results: [],
};

const ICONS = {
  close: '<svg viewBox="0 0 16 16"><path d="m4.5 4.5 7 7m0-7-7 7"/></svg>',
  plus: '<svg viewBox="0 0 16 16"><path d="M8 3v10M3 8h10"/></svg>',
  globe: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.6 1.7 2.4 3.5 2.4 5.5S9.6 11.8 8 13.5C6.4 11.8 5.6 10 5.6 8S6.4 4.2 8 2.5z"/></svg>',
  search: '<svg viewBox="0 0 16 16"><circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3 3"/></svg>',
  clock: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M8 5v3l2 1.5"/></svg>',
  tab: '<svg viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="10" rx="2"/><path d="M2 6h12"/></svg>',
  bolt: '<svg viewBox="0 0 16 16"><path d="M9 2 3.5 9H8l-1 5 5.5-7H8l1-5z"/></svg>',
  speaker: '<svg viewBox="0 0 16 16"><path d="M3 6.5h2L8 4v8L5 9.5H3z"/><path d="M10.5 6a3 3 0 0 1 0 4M12 4.5a5 5 0 0 1 0 7"/></svg>',
  muted: '<svg viewBox="0 0 16 16"><path d="M3 6.5h2L8 4v8L5 9.5H3z"/><path d="m10.5 6.5 3 3m0-3-3 3"/></svg>',
  chev: '<svg viewBox="0 0 16 16" class="chev"><path d="m6 4 4 4-4 4"/></svg>',
  folder: '<svg viewBox="0 0 16 16"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>',
  arrowDown: '<svg viewBox="0 0 16 16"><path d="M8 3v10m-4-4 4 4 4-4"/></svg>',
  undo: '<svg viewBox="0 0 16 16"><path d="M4 7h6.5a3 3 0 0 1 0 6H8M6.5 4.5 4 7l2.5 2.5"/></svg>',
  dots: '<svg viewBox="0 0 16 16"><circle cx="4" cy="8" r=".6"/><circle cx="8" cy="8" r=".6"/><circle cx="12" cy="8" r=".6"/></svg>',
};

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

function hostOf(url) {
  try { const u = new URL(url); return u.hostname.replace(/^www\./, '') || url; } catch { return url || ''; }
}

function displayUrl(url) {
  if (!url) return '';
  if (url.startsWith('atlas://')) return url;
  try {
    const u = new URL(url);
    return u.hostname.replace(/^www\./, '') + (u.pathname !== '/' ? u.pathname : '');
  } catch { return url; }
}

function tabTitle(t) {
  if (!t) return '';
  return t.title || displayUrl(t.url) || 'New Tab';
}

function faviconHTML(t, cls = 'favicon') {
  if (!t) return `<span class="${cls} letter">?</span>`;
  const letter = esc((hostOf(t.url)[0] || '•').toUpperCase());
  if (t.favicon) return `<img class="${cls}" src="${esc(t.favicon)}" data-letter="${letter}" onerror="this.outerHTML='<span class=&quot;${cls} letter&quot;>${letter}</span>'">`;
  if (t.url && t.url.startsWith('http')) return `<img class="${cls}" src="${esc(new URL(t.url).origin)}/favicon.ico" onerror="this.outerHTML='<span class=&quot;${cls} letter&quot;>${letter}</span>'">`;
  return `<span class="${cls} letter">${letter}</span>`;
}

function hexToRgb(hex) {
  const h = hex.replace('#', '');
  const n = parseInt(h.length === 3 ? h.split('').map((c) => c + c).join('') : h, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function isDarkColor(hex) {
  const [r, g, b] = hexToRgb(hex || '#888888');
  return (0.299 * r + 0.587 * g + 0.114 * b) / 255 < 0.5;
}

const systemDark = matchMedia('(prefers-color-scheme: dark)');
systemDark.addEventListener('change', () => applyTheme());

function currentSpace() {
  return S.data.spaces.find((s) => s.id === S.win?.space) || S.data.spaces[0];
}

function applyTheme() {
  const space = currentSpace();
  if (!space) return;
  const th = space.theme || {};
  const color = th.color || '#8fa4c4';
  const dark = th.mode === 'dark' || (th.mode !== 'light' && (S.win?.kind === 'incognito' || systemDark.matches));
  const root = document.documentElement;
  root.toggleAttribute('data-dark', dark);
  root.style.setProperty('--accent', color);
  root.style.setProperty('--accent-2', th.secondary || `color-mix(in oklab, ${color} 55%, white)`);
  const intensity = th.intensity ?? 0.6;
  root.style.setProperty('--tint', dark ? `rgba(18,18,22,${0.55 + (1 - intensity) * 0.35})` : `rgba(255,255,255,${0.15 + (1 - intensity) * 0.6})`);
}

function layoutFrame() {
  if (!S.win) return;
  const [x, y, w, h] = S.win.content;
  const f = $('frame');
  Object.assign(f.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px' });
  const sw = S.data.settings.sidebarWidth || 250;
  document.documentElement.style.setProperty('--sidebar', sw + 'px');
  updateHole();
  positionFloating();
}

function updateHole() {
  const bg = $('bg');
  if (!S.win || !document.body.classList.contains('overlay') || !document.body.classList.contains('has-tab')) {
    bg.style.clipPath = '';
    return;
  }
  const W = innerWidth, H = innerHeight;
  const [x, y, w, h] = S.win.content;
  const r = 8;
  const path = `M0 0H${W}V${H}H0Z M${x + r} ${y}H${x + w - r}A${r} ${r} 0 0 1 ${x + w} ${y + r}V${y + h - r}A${r} ${r} 0 0 1 ${x + w - r} ${y + h}H${x + r}A${r} ${r} 0 0 1 ${x} ${y + h - r}V${y + r}A${r} ${r} 0 0 1 ${x + r} ${y}Z`;
  bg.style.clipPath = `path(evenodd, "${path}")`;
  $('frame').style.visibility = 'hidden';
}

function positionFloating() {
  if (!S.win) return;
  const [x, y, w, h] = S.win.content;
  const pal = $('palette');
  pal.style.left = Math.round(x + w / 2 - Math.min(640, innerWidth * 0.8) / 2) + 'px';
  pal.style.top = Math.round(y + Math.min(h * 0.18, 140)) + 'px';
  const hover = $('hover');
  hover.style.left = x + 8 + 'px';
  hover.style.top = y + h - 32 + 'px';
  const toast = $('toast');
  toast.style.right = innerWidth - (x + w) + 16 + 'px';
  toast.style.top = y + h - 56 + 'px';
}

function setOverlay(on) {
  if (S.overlayLocal === on) return;
  S.overlayLocal = on;
  document.body.classList.toggle('overlay', on);
  $('frame').style.visibility = '';
  updateHole();
  post({ t: 'overlay', on });
}

let dragTimer = 0;
function sendDragRects() {
  clearTimeout(dragTimer);
  dragTimer = setTimeout(() => {
    const rects = [...document.querySelectorAll('[data-drag]')]
      .filter((el) => el.offsetParent !== null)
      .map((el) => { const r = el.getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })
      .filter((r) => r[2] > 0 && r[3] > 0);
    if (S.win) {
      const [x, y, w] = S.win.content;
      rects.push([x, 0, w, y]);
    }
    post({ t: 'dragRects', rects });
  }, 30);
}

const tabEls = new Map();

function tabRow(id, opts = {}) {
  const t = S.data.tabs[id];
  if (!t) return null;
  let el = tabEls.get(id);
  if (!el) {
    el = document.createElement('div');
    el.className = 'tab';
    el.dataset.id = id;
    el.draggable = true;
    tabEls.set(id, el);
  }
  const active = S.win?.active === id;
  const split = (S.win?.split || []).includes(id) && S.win.split.length > 1;
  const drifted = t.pinnedUrl && t.pinnedUrl !== t.url && hostOf(t.pinnedUrl) !== hostOf(t.url);
  el.className = 'tab' + (active ? ' active' : '') + (t.loaded ? '' : ' unloaded') + (t.audio ? ' playing' : '') + (split ? ' split-member' : '') + (drifted ? ' drifted' : '');
  const icon = t.loading && t.loaded ? '<span class="spinner"></span>' : faviconHTML(t);
  const sig = [icon, tabTitle(t), t.audio, t.muted, opts.pinned, drifted].join('|');
  if (el._sig !== sig) {
    el._sig = sig;
    el.innerHTML = `${icon}<span class="title">${esc(tabTitle(t))}</span>` +
      `<button class="icon-btn small audio" data-act="mute" title="Mute">${t.muted ? ICONS.muted : ICONS.speaker}</button>` +
      `<button class="icon-btn small back-pin" data-act="reset" title="Back to pinned URL">${ICONS.undo}</button>` +
      `<button class="icon-btn small close" data-act="close" title="${opts.pinned ? 'Unload' : 'Close'} (⌘W)">${ICONS.close}</button>`;
  }
  el.title = t.url || '';
  return el;
}

function folderEl(node, spaceId) {
  const wrap = document.createElement('div');
  wrap.className = 'folder' + (node.open ? ' open' : '');
  wrap.dataset.folder = node.id;
  const head = document.createElement('div');
  head.className = 'tab folder-head';
  head.dataset.folder = node.id;
  head.dataset.space = spaceId;
  head.draggable = true;
  head.innerHTML = `${ICONS.chev}${ICONS.folder}<span class="title">${esc(node.name || 'Untitled')}</span>`;
  wrap.appendChild(head);
  const kids = document.createElement('div');
  kids.className = 'children list';
  kids.dataset.container = JSON.stringify({ in: 'pinned', space: spaceId, folder: node.id });
  for (const c of node.children) kids.appendChild(nodeEl(c, spaceId));
  wrap.appendChild(kids);
  return wrap;
}

function nodeEl(node, spaceId) {
  if (node.kind === 'folder') return folderEl(node, spaceId);
  return tabRow(node.id, { pinned: true }) || document.createElement('div');
}

function render() {
  if (!S.win) return;
  const body = document.body;
  body.classList.toggle('sidebar-hidden', !S.win.sidebarVisible);
  body.classList.toggle('little', S.win.kind === 'little');
  body.classList.toggle('fullscreen', !!S.win.fullscreen);
  body.classList.toggle('right', !!S.data.settings.sidebarRight);
  body.classList.toggle('has-tab', S.win.active != null);
  applyTheme();
  layoutFrame();

  const active = S.data.tabs[S.win.active];
  $('urltext').textContent = active ? displayUrl(active.url) || tabTitle(active) : '';
  $('btn-back').disabled = !active?.back;
  $('btn-forward').disabled = !active?.forward;
  const prog = $('progress');
  prog.classList.toggle('on', !!active?.loading);
  prog.style.width = active?.loading ? Math.max(8, (active.progress || 0) * 100) + '%' : '0';

  const favs = $('favorites');
  favs.textContent = '';
  for (const id of S.data.favorites) {
    const t = S.data.tabs[id];
    if (!t) continue;
    const el = document.createElement('div');
    el.className = 'fav' + (S.win.active === id ? ' active' : '') + (t.loaded ? '' : ' unloaded');
    el.dataset.id = id;
    el.dataset.fav = '1';
    el.draggable = true;
    el.title = tabTitle(t);
    el.innerHTML = faviconHTML(t) + (t.audio ? '<span class="dot"></span>' : '');
    favs.appendChild(el);
  }

  const track = $('track');
  const spaces = S.data.spaces.filter((s) => S.win.kind !== 'normal' ? s.id === S.win.space : !s.ephemeral);
  const idx = Math.max(0, spaces.findIndex((s) => s.id === S.win.space));
  const used = new Set();
  track.textContent = '';
  for (const space of spaces) {
    const panel = document.createElement('div');
    panel.className = 'space';
    panel.dataset.space = space.id;
    panel.style.transform = `translateX(${-idx * 100}%)`;
    const iconHtml = space.icon ? `<span class="space-icon">${esc(space.icon)}</span>` : '';
    panel.innerHTML = `<div class="space-head" data-drag>${iconHtml}<span>${esc(space.name)}</span><span class="grow"></span><button class="icon-btn" data-space-menu="${space.id}">${ICONS.dots}</button></div>`;
    const pinned = document.createElement('div');
    pinned.className = 'list pinned';
    pinned.dataset.container = JSON.stringify({ in: 'pinned', space: space.id, folder: null });
    for (const n of space.pinned) pinned.appendChild(nodeEl(n, space.id));
    panel.appendChild(pinned);
    const div = document.createElement('div');
    div.className = 'divider';
    div.innerHTML = `<span class="line"></span>${space.unpinned.length ? `<button data-cmd="clearUnpinned">${ICONS.arrowDown}Clear</button>` : ''}`;
    panel.appendChild(div);
    const nt = document.createElement('div');
    nt.className = 'tab newtab';
    nt.dataset.cmd = 'newTab';
    nt.innerHTML = `${ICONS.plus}<span class="title">New Tab</span>`;
    panel.appendChild(nt);
    const unpinned = document.createElement('div');
    unpinned.className = 'list unpinned';
    unpinned.dataset.container = JSON.stringify({ in: 'unpinned', space: space.id });
    for (const id of space.unpinned) {
      const el = tabRow(id);
      if (el) { unpinned.appendChild(el); used.add(id); }
    }
    panel.appendChild(unpinned);
    const filler = document.createElement('div');
    filler.style.minHeight = '60px';
    filler.dataset.drag = '';
    panel.appendChild(filler);
    track.appendChild(panel);
  }
  for (const [id, el] of tabEls) if (!S.data.tabs[id]) tabEls.delete(id);

  const dots = $('spacedots');
  dots.textContent = '';
  if (S.win.kind === 'normal') {
    for (const space of spaces) {
      const d = document.createElement('button');
      d.className = 'space-dot' + (space.id === S.win.space ? ' active' : '') + (space.icon && space.icon.length <= 2 ? ' has-icon' : '');
      d.dataset.switch = space.id;
      d.title = space.name;
      if (space.icon && space.icon.length <= 2) d.textContent = space.icon;
      dots.appendChild(d);
    }
  }
  sendDragRects();
}

function patchTabs(tabs) {
  let needFull = false;
  for (const [id, t] of Object.entries(tabs)) {
    const prev = S.data.tabs[id];
    S.data.tabs[id] = t;
    if (!prev) needFull = true;
  }
  if (needFull) return render();
  for (const id of Object.keys(tabs)) {
    const n = Number(id);
    if (tabEls.has(n)) tabRow(n);
    const fav = document.querySelector(`.fav[data-id="${n}"]`);
    if (fav) {
      const t = S.data.tabs[n];
      fav.classList.toggle('unloaded', !t.loaded);
    }
  }
  const active = S.data.tabs[S.win?.active];
  if (active) {
    $('urltext').textContent = displayUrl(active.url) || tabTitle(active);
    $('btn-back').disabled = !active.back;
    $('btn-forward').disabled = !active.forward;
    const prog = $('progress');
    prog.classList.toggle('on', !!active.loading);
    prog.style.width = active.loading ? Math.max(8, (active.progress || 0) * 100) + '%' : '100%';
  }
}

let toastTimer = 0;
function toast(text) {
  const el = $('toast');
  el.textContent = text;
  el.classList.add('on');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('on'), 1800);
}

let hoverTimer = 0;
function showHover(url) {
  const el = $('hover');
  clearTimeout(hoverTimer);
  if (url) {
    el.textContent = url;
    el.style.opacity = '1';
  } else {
    hoverTimer = setTimeout(() => (el.style.opacity = '0'), 120);
  }
}

window.atlas = {
  recv(msg) {
    switch (msg.type) {
      case 'state':
        S.win = msg.window;
        S.data = msg.data;
        render();
        break;
      case 'window':
        S.win = msg.window;
        layoutFrame();
        sendDragRects();
        break;
      case 'tabs':
        patchTabs(msg.tabs);
        break;
      case 'palette':
        openPalette(msg.mode, msg.url || '');
        break;
      case 'results':
        if (S.palette && msg.seq === S.seq) {
          S.remote = msg;
          renderResults();
        }
        break;
      case 'toast':
        toast(msg.text);
        break;
      case 'hover':
        showHover(msg.url);
        break;
      case 'downloads':
        S.downloads = msg.items;
        break;
      default:
        if (window.atlasExt && atlasExt[msg.type]) atlasExt[msg.type](msg);
    }
  },
};

const COMMANDS = [
  { name: 'New Window', cmd: 'newWindow', k: '⌘N' },
  { name: 'New Incognito Window', cmd: 'newIncognito', k: '⇧⌘N' },
  { name: 'New Little Atlas', cmd: 'littleArc', k: '⌥⌘N' },
  { name: 'Copy URL', cmd: 'copyUrl', k: '⇧⌘C' },
  { name: 'Toggle Sidebar', cmd: 'toggleSidebar', k: '⌘S' },
  { name: 'Pin / Unpin Tab', cmd: 'togglePin', k: '⌘D' },
  { name: 'Reopen Closed Tab', cmd: 'reopenClosed', k: '⇧⌘T' },
  { name: 'Reload', cmd: 'reload', k: '⌘R' },
  { name: 'Split View', cmd: 'splitView', k: '⌃⌘=' },
  { name: 'Find in Page', cmd: 'find', k: '⌘F' },
  { name: 'Clear Unpinned Tabs', cmd: 'clearUnpinned', k: '⇧⌘K' },
  { name: 'New Space', cmd: 'newSpace' },
  { name: 'Edit Space Theme', cmd: 'editSpace' },
  { name: 'Next Space', cmd: 'nextSpace', k: '⌥⌘→' },
  { name: 'Previous Space', cmd: 'prevSpace', k: '⌥⌘←' },
  { name: 'History', cmd: 'history', k: '⌘Y' },
  { name: 'Downloads', cmd: 'downloads', k: '⇧⌘J' },
  { name: 'Archived Tabs', cmd: 'archive' },
  { name: 'Settings', cmd: 'settings', k: '⌘,' },
  { name: 'Developer Tools', cmd: 'inspector', k: '⌥⌘I' },
  { name: 'Reader Mode', cmd: 'reader' },
  { name: 'Picture in Picture', cmd: 'pip' },
  { name: 'Mute Tab', cmd: 'muteTab' },
  { name: 'Duplicate Tab', cmd: 'duplicateTab' },
  { name: 'Archive Tab', cmd: 'archiveTab' },
  { name: 'Zoom In', cmd: 'zoomIn', k: '⌘+' },
  { name: 'Zoom Out', cmd: 'zoomOut', k: '⌘−' },
  { name: 'Actual Size', cmd: 'zoomReset', k: '⌘0' },
  { name: 'New Note', cmd: 'newNote' },
  { name: 'Print', cmd: 'print', k: '⌘P' },
];

function score(text, q) {
  text = (text || '').toLowerCase();
  if (!q) return 0;
  const i = text.indexOf(q);
  if (i === 0) return 3;
  if (i > 0 && /[\s./-]/.test(text[i - 1])) return 2;
  if (i > 0) return 1;
  let j = 0;
  for (const c of text) if (c === q[j]) j++;
  return j === q.length ? 0.5 : 0;
}

function looksLikeUrl(s) {
  s = s.trim();
  if (/\s/.test(s)) return false;
  if (/^[a-z]+:\/\//i.test(s) || /^(about|atlas|data):/i.test(s) || /^localhost/.test(s)) return true;
  return /^[^/?#]+\.[a-z]{2,}([:/?#].*)?$/i.test(s);
}

function openPalette(mode, url) {
  setOverlay(true);
  S.palette = { mode };
  S.remote = null;
  const wrap = $('palette-wrap');
  wrap.classList.add('on');
  const input = $('pinput');
  input.value = mode === 'current' ? url : '';
  input.placeholder = mode === 'current' ? 'Search or Enter URL…' : 'Search or Enter URL…';
  input.focus();
  input.select();
  onQuery();
}

function closePalette() {
  if (!S.palette) return;
  S.palette = null;
  $('palette-wrap').classList.remove('on');
  $('presults').textContent = '';
  setOverlay(false);
}

function onQuery() {
  const q = $('pinput').value;
  S.seq++;
  S.sel = 0;
  renderResults();
  if (q.trim()) post({ t: 'query', q, seq: S.seq });
}

function buildResults() {
  const raw = $('pinput').value;
  const q = raw.trim().toLowerCase();
  const out = [];
  if (!q) {
    const recent = Object.values(S.data.tabs)
      .filter((t) => t.id !== S.win?.active && t.url)
      .sort((a, b) => (b.lastActive || 0) - (a.lastActive || 0))
      .slice(0, 6);
    for (const t of recent) out.push({ kind: 'tab', id: t.id, title: tabTitle(t), sub: displayUrl(t.url), tab: t, act: 'Switch to Tab' });
    return out;
  }
  const isUrl = looksLikeUrl(raw);
  out.push(isUrl
    ? { kind: 'open', input: raw, title: raw.trim(), sub: '', icon: ICONS.globe, act: S.palette.mode === 'current' ? 'Open' : 'Open' }
    : { kind: 'open', input: raw, title: raw.trim(), sub: '— Search', icon: ICONS.search, act: 'Search' });
  const tabs = Object.values(S.data.tabs)
    .map((t) => ({ t, s: Math.max(score(t.title, q), score(t.url, q) * 0.9) }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s)
    .slice(0, 4);
  for (const { t } of tabs) out.push({ kind: 'tab', id: t.id, title: tabTitle(t), sub: displayUrl(t.url), tab: t, act: 'Switch to Tab' });
  const cmds = COMMANDS.map((c) => ({ c, s: score(c.name, q) })).filter((x) => x.s >= 1).sort((a, b) => b.s - a.s).slice(0, 3);
  for (const { c } of cmds) out.push({ kind: 'cmd', cmd: c.cmd, title: c.name, sub: '', icon: ICONS.bolt, act: c.k || '' });
  const remote = S.remote;
  if (remote) {
    const seen = new Set(out.filter((r) => r.tab).map((r) => r.tab.url));
    for (const h of remote.history || []) {
      if (seen.has(h.url)) continue;
      seen.add(h.url);
      out.push({ kind: 'url', url: h.url, title: h.title || displayUrl(h.url), sub: displayUrl(h.url), tab: { url: h.url, favicon: null }, act: 'Open' });
    }
    for (const s of remote.suggestions || []) {
      if (s.toLowerCase() === q) continue;
      out.push({ kind: 'open', input: s, title: s, sub: '', icon: ICONS.search, act: 'Search' });
    }
  }
  return out.slice(0, 12);
}

function renderResults() {
  if (!S.palette) return;
  S.results = buildResults();
  S.sel = Math.min(S.sel, Math.max(0, S.results.length - 1));
  const box = $('presults');
  box.innerHTML = S.results.map((r, i) => {
    const icon = r.tab ? faviconHTML(r.tab) : r.icon;
    return `<div class="prow${i === S.sel ? ' sel' : ''}" data-i="${i}">${icon}<span class="ptitle">${esc(r.title)}</span><span class="psub">${r.sub ? esc(r.sub.startsWith('—') ? r.sub : '— ' + r.sub) : ''}</span><span class="pact">${esc(r.act || '')}</span></div>`;
  }).join('');
}

function runResult(r, alt) {
  if (!r) return;
  const newTab = S.palette?.mode !== 'current' || alt;
  closePalette();
  if (r.kind === 'tab') post({ t: 'selectTab', id: r.id });
  else if (r.kind === 'cmd') cmd(r.cmd);
  else if (r.kind === 'url') post({ t: 'navigate', input: r.url, newTab });
  else post({ t: 'navigate', input: r.input, newTab });
}

$('pinput').addEventListener('input', onQuery);
$('pinput').addEventListener('keydown', (e) => {
  const n = S.results.length;
  if (e.key === 'ArrowDown' || (e.ctrlKey && e.key === 'n')) { S.sel = (S.sel + 1) % Math.max(1, n); renderResults(); e.preventDefault(); }
  else if (e.key === 'ArrowUp' || (e.ctrlKey && e.key === 'p')) { S.sel = (S.sel - 1 + n) % Math.max(1, n); renderResults(); e.preventDefault(); }
  else if (e.key === 'Enter') { runResult(S.results[S.sel], e.metaKey); e.preventDefault(); }
  else if (e.key === 'Escape') { closePalette(); e.preventDefault(); }
});
$('presults').addEventListener('mousedown', (e) => {
  const row = e.target.closest('.prow');
  if (row) { runResult(S.results[Number(row.dataset.i)], e.metaKey); e.preventDefault(); }
});
$('presults').addEventListener('mousemove', (e) => {
  const row = e.target.closest('.prow');
  if (row && Number(row.dataset.i) !== S.sel) { S.sel = Number(row.dataset.i); renderResults(); }
});
$('palette-wrap').addEventListener('mousedown', (e) => { if (e.target.id === 'palette-wrap') closePalette(); });

document.addEventListener('click', (e) => {
  const btn = e.target.closest('[data-cmd]');
  if (btn) { cmd(btn.dataset.cmd); return; }
  const sw = e.target.closest('[data-switch]');
  if (sw) { post({ t: 'switchSpace', id: Number(sw.dataset.switch) }); return; }
  const act = e.target.closest('[data-act]');
  const row = e.target.closest('.tab[data-id], .fav[data-id]');
  if (act && row) {
    const id = Number(row.dataset.id);
    if (act.dataset.act === 'close') post({ t: 'closeTab', id });
    else if (act.dataset.act === 'mute') cmd('muteTab', id);
    else if (act.dataset.act === 'reset') cmd('resetPinned', id);
    e.stopPropagation();
    return;
  }
  const fhead = e.target.closest('.folder-head');
  if (fhead) { cmd('toggleFolder', Number(fhead.dataset.folder)); return; }
  if (row) post({ t: 'selectTab', id: Number(row.dataset.id) });
});

document.addEventListener('auxclick', (e) => {
  if (e.button !== 1) return;
  const row = e.target.closest('.tab[data-id]');
  if (row) post({ t: 'closeTab', id: Number(row.dataset.id) });
});

$('urlbar').addEventListener('click', (e) => {
  if (e.target.closest('[data-cmd]')) return;
  cmd('openLocation');
});

let wheelAcc = 0, wheelLock = 0;
$('track').addEventListener('wheel', (e) => {
  if (Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
  e.preventDefault();
  if (Date.now() < wheelLock) return;
  wheelAcc += e.deltaX;
  if (Math.abs(wheelAcc) > 60) {
    cmd(wheelAcc > 0 ? 'nextSpace' : 'prevSpace');
    wheelAcc = 0;
    wheelLock = Date.now() + 450;
  }
}, { passive: false });

$('peekzone').addEventListener('mouseenter', () => {
  document.body.classList.add('peek');
  setOverlay(true);
});
$('sidebar').addEventListener('mouseleave', (e) => {
  if (!document.body.classList.contains('peek')) return;
  if (e.clientX < 4) return;
  document.body.classList.remove('peek');
  if (!S.palette) setOverlay(false);
});

let resizing = null;
$('resizer').addEventListener('mousedown', (e) => {
  resizing = { x: e.clientX, w: S.data.settings.sidebarWidth || 250 };
  e.preventDefault();
});
addEventListener('mousemove', (e) => {
  if (!resizing) return;
  const dx = (S.data.settings.sidebarRight ? -1 : 1) * (e.clientX - resizing.x);
  const w = Math.max(180, Math.min(480, resizing.w + dx));
  document.documentElement.style.setProperty('--sidebar', w + 'px');
  S.data.settings.sidebarWidth = w;
  post({ t: 'sidebarWidth', width: w });
});
addEventListener('mouseup', () => { resizing = null; });

let dragId = null;
document.addEventListener('dragstart', (e) => {
  const el = e.target.closest('[data-id]');
  if (!el) return;
  dragId = Number(el.dataset.id);
  el.classList.add('dragging');
  e.dataTransfer.effectAllowed = 'move';
  e.dataTransfer.setData('text/plain', S.data.tabs[dragId]?.url || '');
});
document.addEventListener('dragend', (e) => {
  e.target.closest?.('[data-id]')?.classList.remove('dragging');
  dragId = null;
  clearDrop();
});

function clearDrop() {
  document.querySelectorAll('.drop-line').forEach((n) => n.remove());
  document.querySelectorAll('.drop-into').forEach((n) => n.classList.remove('drop-into'));
}

function dropTarget(e) {
  const fav = e.target.closest('.favorites');
  if (fav) {
    const items = [...fav.querySelectorAll('.fav')].filter((x) => Number(x.dataset.id) !== dragId);
    let index = items.length;
    for (let i = 0; i < items.length; i++) {
      const r = items[i].getBoundingClientRect();
      if (e.clientY < r.bottom && e.clientX < r.left + r.width / 2) { index = i; break; }
    }
    return { loc: { in: 'favorites', index }, el: fav };
  }
  const list = e.target.closest('[data-container]');
  if (!list) return null;
  const c = JSON.parse(list.dataset.container);
  const rows = [...list.children].filter((x) => !x.classList.contains('drop-line') && Number(x.dataset.id) !== dragId);
  let index = rows.length, before = null;
  for (let i = 0; i < rows.length; i++) {
    const r = rows[i].getBoundingClientRect();
    if (e.clientY < r.top + r.height / 2) { index = i; before = rows[i]; break; }
  }
  const loc = c.in === 'unpinned' ? { in: 'unpinned', space: c.space, index } : { in: 'pinned', space: c.space, folder: c.folder, index };
  return { loc, el: list, before };
}

document.addEventListener('dragover', (e) => {
  if (dragId == null) return;
  const t = dropTarget(e);
  if (!t) return;
  e.preventDefault();
  clearDrop();
  if (t.loc.in === 'favorites') { t.el.classList.add('drop-into'); return; }
  const line = document.createElement('div');
  line.className = 'drop-line';
  t.el.insertBefore(line, t.before);
});
document.addEventListener('drop', (e) => {
  if (dragId == null) return;
  const t = dropTarget(e);
  clearDrop();
  if (!t) return;
  e.preventDefault();
  post({ t: 'moveTab', id: dragId, to: t.loc });
});

document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  const row = e.target.closest('[data-id]');
  const folder = e.target.closest('.folder-head');
  const space = e.target.closest('[data-space-menu]') || e.target.closest('.space-head');
  const target = row ? { kind: 'tab', id: Number(row.dataset.id) }
    : folder ? { kind: 'folder', id: Number(folder.dataset.folder), space: Number(folder.dataset.space) }
    : space ? { kind: 'space', id: S.win.space }
    : { kind: 'sidebar', space: S.win?.space };
  post({ t: 'contextMenu', target, x: e.clientX, y: e.clientY });
});

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && document.body.classList.contains('peek')) {
    document.body.classList.remove('peek');
    setOverlay(false);
  }
});

addEventListener('resize', () => { layoutFrame(); sendDragRects(); });

post({ t: 'ready' });
