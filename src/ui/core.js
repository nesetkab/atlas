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
  chev: '<svg viewBox="0 0 16 16" class="chev"><path d="m6 4 4 4-4 4"/></svg>',
  folder: '<svg viewBox="0 0 16 16"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>',
  arrowDown: '<svg viewBox="0 0 16 16"><path d="M8 3v10m-4-4 4 4 4-4"/></svg>',
  undo: '<svg viewBox="0 0 16 16"><path d="M4 7h6.5a3 3 0 0 1 0 6H8M6.5 4.5 4 7l2.5 2.5"/></svg>',
  dots: '<svg viewBox="0 0 16 16"><circle cx="4" cy="8" r=".6"/><circle cx="8" cy="8" r=".6"/><circle cx="12" cy="8" r=".6"/></svg>',
  folderOpen: '<svg viewBox="0 0 16 16"><path d="M2 11.5v-7A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4A1.5 1.5 0 0 1 13.5 6v.5"/><path d="M2 11.5 3.6 7.6A1.5 1.5 0 0 1 5 6.5h8.6a.9.9 0 0 1 .84 1.23L13 11.6a2 2 0 0 1-1.86 1.4H3.5A1.5 1.5 0 0 1 2 11.5z"/></svg>',
  minus: '<svg viewBox="0 0 16 16"><path d="M4.5 8h7"/></svg>',
  sun: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="2.75"/><path d="M8 1.75v1.5M8 12.75v1.5M1.75 8h1.5M12.75 8h1.5M3.6 3.6l1.05 1.05M11.35 11.35l1.05 1.05M3.6 12.4l1.05-1.05M11.35 4.65l1.05-1.05"/></svg>',
  moon: '<svg viewBox="0 0 16 16"><path d="M13 9.5A5.5 5.5 0 0 1 6.5 3a5.5 5.5 0 1 0 6.5 6.5z"/></svg>',
  auto: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M8 2.5a5.5 5.5 0 0 1 0 11z" fill="currentColor"/></svg>',
};

const GLYPHS = {
  home: '<path d="M2.5 7.5 8 3l5.5 4.5"/><path d="M4 6.5V13h8V6.5"/><path d="M6.75 13V9.5h2.5V13"/>',
  briefcase: '<rect x="2" y="5" width="12" height="8" rx="1.8"/><path d="M5.75 5V3.75A.75.75 0 0 1 6.5 3h3a.75.75 0 0 1 .75.75V5M2 8.5h12"/>',
  code: '<path d="m5.5 4.5-3.5 3.5 3.5 3.5M10.5 4.5l3.5 3.5-3.5 3.5"/>',
  book: '<path d="M3.5 12.5v-9A1.5 1.5 0 0 1 5 2h7.5v9.5H5a1.5 1.5 0 0 0 0 3h7.5"/>',
  star: '<path d="m8 2.2 1.75 3.6 3.95.55-2.87 2.77.7 3.93L8 11.2l-3.53 1.85.7-3.93L2.3 6.35l3.95-.55z"/>',
  heart: '<path d="M8 13.2S2.5 10 2.5 6.1A2.9 2.9 0 0 1 8 4.6a2.9 2.9 0 0 1 5.5 1.5C13.5 10 8 13.2 8 13.2z"/>',
  bolt: '<path d="M9 2 3.5 9H8l-1 5 5.5-7H8l1-5z"/>',
  leaf: '<path d="M3 13c0-6 3.5-9.5 10-10-.3 6.5-4 10-10 10z"/><path d="M3 13 9 7"/>',
  globe: '<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.6 1.7 2.4 3.5 2.4 5.5S9.6 11.8 8 13.5C6.4 11.8 5.6 10 5.6 8S6.4 4.2 8 2.5z"/>',
  music: '<path d="M6 12V3.5l7-1.5v8.5"/><circle cx="4.5" cy="12" r="1.5"/><circle cx="11.5" cy="10.5" r="1.5"/>',
  camera: '<rect x="2" y="4.5" width="12" height="8.5" rx="1.8"/><path d="M5.5 4.5 6.5 3h3l1 1.5"/><circle cx="8" cy="8.75" r="2.25"/>',
  flag: '<path d="M3.5 14V2.5M3.5 3h8l-1.75 3 1.75 3h-8"/>',
  cup: '<path d="M3 5.5h8v4a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z"/><path d="M11 6.5h.75a1.75 1.75 0 0 1 0 3.5H11M5.5 2.5v1M8 2.5v1"/>',
  game: '<rect x="1.75" y="4.5" width="12.5" height="7.5" rx="3.75"/><path d="M5 7v2.5M3.75 8.25h2.5"/><circle cx="10.5" cy="7.5" r=".5"/><circle cx="11.5" cy="9.25" r=".5"/>',
  chat: '<path d="M2.5 4.5a2 2 0 0 1 2-2h7a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2H7l-3 2.5v-2.5a2 2 0 0 1-1.5-2z"/>',
  flask: '<path d="M6.5 2.5h3M7 2.5v4l-3.5 5.8a1 1 0 0 0 .9 1.2h7.2a1 1 0 0 0 .9-1.2L9 6.5v-4"/><path d="M5 10h6"/>',
};

function glyph(name) {
  return GLYPHS[name] ? `<svg viewBox="0 0 16 16">${GLYPHS[name]}</svg>` : '';
}

function spaceIconHTML(space) {
  const icon = space?.icon || '';
  if (icon.startsWith('svg:')) return glyph(icon.slice(4));
  return icon ? esc(icon) : '';
}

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
  const h = String(hex || '#888888').replace('#', '');
  const n = parseInt(h.length === 3 ? h.split('').map((c) => c + c).join('') : h, 16) || 0;
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

const rgbHex = (c) => '#' + c.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
const mixRgb = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);

function luminance(c) {
  const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
}

function isDarkColor(hex) {
  return luminance(hexToRgb(hex)) < 0.22;
}

const systemDark = matchMedia('(prefers-color-scheme: dark)');
systemDark.addEventListener('change', () => applyTheme());

function currentSpace() {
  return S.data.spaces.find((s) => s.id === S.win?.space) || S.data.spaces[0];
}

function themeIsDark(th) {
  return th.mode === 'dark' || (th.mode !== 'light' && (S.win?.kind === 'incognito' || systemDark.matches));
}

function themeColors(th) {
  th = th || {};
  const dark = themeIsDark(th);
  const i = Math.max(0, Math.min(1, th.intensity ?? 0.6));
  const base = hexToRgb(dark ? '#1c1d20' : '#f3f3f4');
  const amt = dark ? 0.1 + i * 0.46 : 0.2 + i * 0.72;
  const tone = (hex) => {
    let c = mixRgb(base, hexToRgb(hex), amt);
    for (let n = 0; n < 12 && (dark ? luminance(c) > 0.055 : luminance(c) < 0.42); n++) c = mixRgb(c, dark ? [0, 0, 0] : [255, 255, 255], 0.14);
    return c;
  };
  const a = tone(th.color || '#8fa4c4');
  const b = th.secondary ? tone(th.secondary) : mixRgb(a, dark ? [0, 0, 0] : [255, 255, 255], dark ? 0.22 : 0.3);
  const bg = th.secondary
    ? `linear-gradient(160deg, ${rgbHex(a)} 0%, ${rgbHex(b)} 100%)`
    : `linear-gradient(160deg, ${rgbHex(b)} 0%, ${rgbHex(a)} 55%, ${rgbHex(a)} 100%)`;
  return { dark, bg, accent: th.color || '#8fa4c4' };
}

const BG = { cur: '' };

function paintBg(bg, from = 1) {
  if (bg === BG.cur) return;
  const a = $('bg-a'), b = $('bg-b');
  if (BG.cur && from > 0) {
    b.style.transition = 'none';
    b.style.background = BG.cur;
    b.style.opacity = String(from);
    b.offsetWidth;
    b.style.transition = '';
    b.style.opacity = '0';
  }
  a.style.background = bg;
  BG.cur = bg;
}

function previewBg(bg, p) {
  const b = $('bg-b');
  b.style.transition = 'none';
  b.style.background = bg;
  b.style.opacity = String(Math.max(0, Math.min(1, p)));
}

function applyTheme(override) {
  const space = currentSpace();
  if (!space) return;
  const t = themeColors(override || space.theme);
  const root = document.documentElement;
  root.toggleAttribute('data-dark', t.dark);
  root.style.setProperty('--accent', t.accent);
  root.style.setProperty('--side-bg', t.bg);
  paintBg(t.bg, S.bgFrom ?? 1);
  S.bgFrom = null;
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
        openPalette(msg.mode, msg.url || '');
        break;
      case 'results':
        onResults(msg);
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
      case 'sidebar':
        sidebarMessage(msg);
        break;
      default:
        if (window.atlasExt && atlasExt[msg.type]) atlasExt[msg.type](msg);
    }
  },
};

