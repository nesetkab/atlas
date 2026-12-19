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
  private: '<svg viewBox="0 0 16 16"><path d="M1.75 7.75h12.5M3.75 7.75l1.1-3.9a.9.9 0 0 1 1.1-.62L8 3.75l2.05-.52a.9.9 0 0 1 1.1.62l1.1 3.9"/><circle cx="5" cy="11.25" r="1.75"/><circle cx="11" cy="11.25" r="1.75"/><path d="M6.75 11.1c.8-.45 1.7-.45 2.5 0"/></svg>',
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
  if (t.private) return `<span class="${cls} private-ico" title="Private tab">${ICONS.private}</span>`;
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
  return th.mode === 'dark' || (th.mode !== 'light' && systemDark.matches);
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

function paintBg(theme, dark) {
  const key = JSON.stringify([theme, dark]);
  if (key === BG.cur) return;
  BG.cur = key;
  post({ t: 'backdrop', theme, dark });
}

function applyTheme(override) {
  const space = currentSpace();
  if (!space) return;
  const t = themeColors(override || space.theme);
  const root = document.documentElement;
  root.toggleAttribute('data-dark', t.dark);
  root.style.setProperty('--accent', t.accent);
  root.style.setProperty('--side-bg', t.bg);
  paintBg(override || space.theme, t.dark);
}

function layoutFrame() {
  if (!S.win) return;
  const [x, y, w, h] = S.win.content;
  const f = $('frame');
  Object.assign(f.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px' });
  const sw = S.data.settings.sidebarWidth || 250;
  document.documentElement.style.setProperty('--sidebar', sw + 'px');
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
        openPalette(msg.mode, msg.url || '');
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
