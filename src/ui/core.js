'use strict';

const $ = (id) => document.getElementById(id);
const post = (m) => { try { webkit.messageHandlers.atlas.postMessage(JSON.stringify(m)); } catch (e) { console.log('post', m); } };
addEventListener('error', (e) => post({ t: 'log', msg: `${e.message} @ ${(e.filename || '').split('/').pop()}:${e.lineno}` }));
addEventListener('unhandledrejection', (e) => post({ t: 'log', msg: `rejection: ${e.reason}` }));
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
  live: '<svg viewBox="0 0 16 16"><path d="M3.5 3.5a9 9 0 0 1 9 9M3.5 7a5.5 5.5 0 0 1 5.5 5.5"/><circle cx="4.25" cy="11.75" r="1"/></svg>',
  camera: '<svg viewBox="0 0 16 16"><rect x="2" y="4.5" width="8.5" height="7" rx="1.5"/><path d="m10.5 7 3.5-2v6l-3.5-2"/></svg>',
  mic: '<svg viewBox="0 0 16 16"><rect x="6" y="2" width="4" height="7.5" rx="2"/><path d="M4 7.5a4 4 0 0 0 8 0M8 11.5V14"/></svg>',
  chev: '<svg viewBox="0 0 16 16" class="chev"><path d="m6 4 4 4-4 4"/></svg>',
  folder: '<svg viewBox="0 0 16 16"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>',
  arrowDown: '<svg viewBox="0 0 16 16"><path d="M8 3v10m-4-4 4 4 4-4"/></svg>',
  undo: '<svg viewBox="0 0 16 16"><path d="M4 7h6.5a3 3 0 0 1 0 6H8M6.5 4.5 4 7l2.5 2.5"/></svg>',
  dots: '<svg viewBox="0 0 16 16"><circle cx="4" cy="8" r=".6"/><circle cx="8" cy="8" r=".6"/><circle cx="12" cy="8" r=".6"/></svg>',
  folderOpen: '<svg viewBox="0 0 16 16"><path d="M2 11.5v-7A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4A1.5 1.5 0 0 1 13.5 6v.5"/><path d="M2 11.5 3.6 7.6A1.5 1.5 0 0 1 5 6.5h8.6a.9.9 0 0 1 .84 1.23L13 11.6a2 2 0 0 1-1.86 1.4H3.5A1.5 1.5 0 0 1 2 11.5z"/></svg>',
  minus: '<svg viewBox="0 0 16 16"><path d="M4.5 8h7"/></svg>',
  private: '<svg viewBox="0 0 16 16"><path d="M1.75 7.75h12.5M3.75 7.75l1.1-3.9a.9.9 0 0 1 1.1-.62L8 3.75l2.05-.52a.9.9 0 0 1 1.1.62l1.1 3.9"/><circle cx="5" cy="11.25" r="1.75"/><circle cx="11" cy="11.25" r="1.75"/><path d="M6.75 11.1c.8-.45 1.7-.45 2.5 0"/></svg>',
};

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

function hostOf(url) {
  try { const u = new URL(url); return u.hostname.replace(/^www\./, '') || url; } catch { return url || ''; }
}

function displayUrl(url) {
  if (!url) return '';
  if (url.startsWith('atlas://doc')) {
    const path = new URLSearchParams(url.split('?')[1] || '').get('path');
    return path ? path.split('/').pop() : 'New Document';
  }
  if (url.startsWith('atlas://')) {
    const [, page = '', hash = ''] = /^atlas:\/\/([a-z]*)[^#]*#?(.*)$/.exec(url) || [];
    const names = { settings: 'Settings', history: 'History', note: '', newtab: 'New Tab', boosts: 'Boosts', atc: 'Air Traffic Control', memory: 'Tab Memory', library: { downloads: 'Downloads', archive: 'Archive', '': 'Library' }[hash] || 'Library' };
    return page in names ? names[page] : url;
  }
  if (url.startsWith('file://')) return decodeURIComponent(url.split('/').pop() || url);
  try {
    const u = new URL(url);
    return u.host.replace(/^www\./, '') + (u.pathname !== '/' ? u.pathname : '');
  } catch { return url; }
}

function isBlankTab(t) {
  return !t.url || t.url === 'about:blank';
}

const PAGE_ICONS = {
  settings: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="2"/><path d="M8 1.8v1.7M8 12.5v1.7M14.2 8h-1.7M3.5 8H1.8M12.4 3.6l-1.2 1.2M4.8 11.2l-1.2 1.2M12.4 12.4l-1.2-1.2M4.8 4.8 3.6 3.6"/><circle cx="8" cy="8" r="4.5"/></svg>',
  library: '<svg viewBox="0 0 16 16"><path d="M8 2.5v7m-3-3 3 3 3-3"/><path d="M2.5 10v1.5A1.5 1.5 0 0 0 4 13h8a1.5 1.5 0 0 0 1.5-1.5V10"/></svg>',
  note: '<svg viewBox="0 0 16 16"><path d="M4 2.5h5.5L12 5v8.5H4z"/><path d="M9.5 2.5V5H12M6 8h4M6 10.5h3"/></svg>',
  doc: '<svg viewBox="0 0 16 16"><rect x="3.5" y="2.5" width="9" height="11" rx="1.5"/><path d="M6 6h4M6 8.5h4M6 11h2.5"/></svg>',
  archive: '<svg viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="3" rx="1"/><path d="M3 6v6.5a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V6M6.5 8.5h3"/></svg>',
  atc: '<svg viewBox="0 0 16 16"><path d="M8 14V8.5L3.5 4M8 8.5 12.5 4M3.5 7.5V4H7M12.5 7.5V4H9"/></svg>',
  memory: '<svg viewBox="0 0 16 16"><rect x="4" y="4" width="8" height="8" rx="1.5"/><path d="M6.5 2v2M9.5 2v2M6.5 12v2M9.5 12v2M2 6.5h2M2 9.5h2M12 6.5h2M12 9.5h2"/></svg>',
};

function internalIcon(url) {
  const m = /^atlas:\/\/([a-z]+)/.exec(url || '');
  if (!m) return '';
  if (m[1] === 'history') return ICONS.clock;
  if (m[1] === 'boosts') return ICONS.bolt;
  if (m[1] === 'library' && url.endsWith('#archive')) return PAGE_ICONS.archive;
  return PAGE_ICONS[m[1]] || '';
}

function tabBadge(t) {
  const m = /^\((\d{1,4})\+?\)\s/.exec(t?.title || '');
  if (!m || Number(m[1]) === 0) return '';
  return Number(m[1]) > 99 ? '99+' : m[1];
}

function tabTitle(t) {
  if (!t) return '';
  if (t.name) return t.name;
  if (isBlankTab(t) && (!t.title || t.title === 'blank')) return 'New Tab';
  return t.title || displayUrl(t.url) || 'New Tab';
}

function faviconHTML(t, cls = 'favicon') {
  if (!t) return `<span class="${cls} letter">?</span>`;
  if (t.private) return `<span class="${cls} private-ico" title="Private tab">${ICONS.private}</span>`;
  if (isBlankTab(t)) return `<span class="${cls} blank-ico">${ICONS.globe}</span>`;
  const page = internalIcon(t.url);
  if (page) return `<span class="${cls} blank-ico">${page}</span>`;
  const letter = esc(((t.url?.startsWith('atlas:') && t.title?.replace(/^[•\s]+/, '')) || hostOf(t.url))[0]?.toUpperCase() || '•');
  if (t.favicon) return `<img class="${cls}" src="${esc(t.favicon)}" data-letter="${letter}" onerror="this.outerHTML='<span class=&quot;${cls} letter&quot;>${letter}</span>'">`;
  if (t.url && t.url.startsWith('http')) return `<img class="${cls}" src="${esc(new URL(t.url).origin)}/favicon.ico" onerror="this.outerHTML='<span class=&quot;${cls} letter&quot;>${letter}</span>'">`;
  return `<span class="${cls} letter">${letter}</span>`;
}


const systemDark = matchMedia('(prefers-color-scheme: dark)');
systemDark.addEventListener('change', () => applyAppearance());

function applyAppearance() {
  document.documentElement.toggleAttribute('data-dark', systemDark.matches);
}

applyAppearance();

function currentSpace() {
  return S.data.spaces.find((s) => s.id === S.win?.space) || S.data.spaces[0];
}

function layoutFrame() {
  if (!S.win) return;
  const [x, y, w, h] = S.win.content;
  const f = $('frame');
  Object.assign(f.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px' });
  const sw = S.data.settings.sidebarWidth || 250;
  document.documentElement.style.setProperty('--sidebar', sw + 'px');
  document.documentElement.style.setProperty('--lights', (S.win.lights || 72) + 'px');
  positionFloating();
}

function positionFloating() {
  if (!S.win) return;
  const [x, y, w, h] = S.win.content;
  const pal = $('palette');
  pal.style.left = Math.round(x + w / 2 - Math.min(640, innerWidth * 0.8) / 2) + 'px';
  pal.style.top = Math.round(y + Math.min(h * 0.18, 140)) + 'px';
}

function setOverlay(on, linger = 0) {
  if (S.overlayLocal === on) return;
  S.overlayLocal = on;
  document.body.classList.toggle('overlay', on);
  post({ t: 'overlay', on, linger: on || matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : linger });
}

let dragTimer = 0;
function sendDragRects() {
  clearTimeout(dragTimer);
  dragTimer = setTimeout(() => {
    const track = $('track').getBoundingClientRect();
    const rects = [...document.querySelectorAll('[data-drag]')]
      .filter((el) => el.offsetParent !== null)
      .map((el) => {
        const r = el.getBoundingClientRect();
        if (!el.closest('#track')) return [r.left, r.top, r.width, r.height];
        const l = Math.max(r.left, track.left), t = Math.max(r.top, track.top);
        return [l, t, Math.min(r.right, track.right) - l, Math.min(r.bottom, track.bottom) - t];
      })
      .filter((r) => r[2] > 0 && r[3] > 0);
    if (S.win && S.win.kind !== 'little' && S.win.kind !== 'popup') {
      const [x, y, w] = S.win.content;
      rects.push([x, 0, w, y]);
    }
    const holes = [...document.querySelectorAll('[data-drag] :is(button, a, input, [data-cmd], [data-switch])')]
      .filter((el) => el.offsetParent !== null)
      .map((el) => { const r = el.getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; });
    post({ t: 'dragRects', rects, holes });
  }, 30);
}

window.atlas = {
  recv(msg) {
    switch (msg.type) {
      case 'state':
        S.win = msg.window;
        S.data = msg.data;
        render();
        if (!S.painted) {
          S.painted = true;
          requestAnimationFrame(() => setTimeout(() => post({ t: 'painted' })));
        }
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
        if (msg.mode === 'close') closePalette();
        else openPalette(msg.mode, msg.url || '');
        break;
      case 'results':
        onResults(msg);
        break;
      case 'downloads':
        S.downloads = msg.items;
        if (window.dlBadge) dlBadge(msg.items);
        break;
      case 'sidebar':
        sidebarMessage(msg);
        break;
      default:
        if (window.atlasExt && atlasExt[msg.type]) atlasExt[msg.type](msg);
    }
  },
};

addEventListener('resize', () => {
  positionFloating();
  sendDragRects();
});
