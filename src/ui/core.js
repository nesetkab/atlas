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

