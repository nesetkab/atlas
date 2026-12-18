'use strict';

window.atlasPage = {
  handlers: {},
  recv(m) {
    const h = this.handlers[m.type];
    if (h) h(m);
  },
};

const on = (type, fn) => { atlasPage.handlers[type] = fn; };

const send = (op, data = {}) => {
  try {
    webkit.messageHandlers.atlasInternal.postMessage(JSON.stringify({ t: 'internal', payload: { op, ...data } }));
  } catch (e) {
    console.log('send', op, data);
  }
};

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

const ICONS = {
  search: '<svg viewBox="0 0 16 16"><circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3 3"/></svg>',
  close: '<svg viewBox="0 0 16 16"><path d="m4.5 4.5 7 7m0-7-7 7"/></svg>',
  trash: '<svg viewBox="0 0 16 16"><path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.2a1 1 0 0 0 1 .8h3.8a1 1 0 0 0 1-.8l.6-8.2"/></svg>',
  folder: '<svg viewBox="0 0 16 16"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>',
  external: '<svg viewBox="0 0 16 16"><path d="M9 3h4v4M13 3 7.5 8.5M11.5 9.5v2a1.5 1.5 0 0 1-1.5 1.5H4.5A1.5 1.5 0 0 1 3 11.5V6a1.5 1.5 0 0 1 1.5-1.5h2"/></svg>',
  restore: '<svg viewBox="0 0 16 16"><path d="M4 7h6.5a3 3 0 0 1 0 6H8M6.5 4.5 4 7l2.5 2.5"/></svg>',
  download: '<svg viewBox="0 0 16 16"><path d="M8 2.5v8m-3.5-3.5L8 10.5 11.5 7M3 13.5h10"/></svg>',
  archive: '<svg viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="3" rx="1"/><path d="M3 6v6.5a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V6M6.5 8.5h3"/></svg>',
  clock: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M8 5v3l2 1.5"/></svg>',
  gear: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="2"/><path d="M8 1.8v1.6M8 12.6v1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M1.8 8h1.6M12.6 8h1.6M3.6 12.4l1.1-1.1M11.3 4.7l1.1-1.1"/><circle cx="8" cy="8" r="4.3"/></svg>',
  globe: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.6 1.7 2.4 3.5 2.4 5.5S9.6 11.8 8 13.5C6.4 11.8 5.6 10 5.6 8S6.4 4.2 8 2.5z"/></svg>',
  tabs: '<svg viewBox="0 0 16 16"><rect x="2" y="4" width="10" height="9" rx="1.5"/><path d="M5 2.5h7.5A1.5 1.5 0 0 1 14 4v7"/></svg>',
  shield: '<svg viewBox="0 0 16 16"><path d="M8 2 3 4v4c0 3 2.2 5.2 5 6 2.8-.8 5-3 5-6V4z"/><path d="m6 8 1.5 1.5L10.5 6.5"/></svg>',
  sidebar: '<svg viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M6 3v10"/></svg>',
  user: '<svg viewBox="0 0 16 16"><circle cx="8" cy="5.5" r="2.5"/><path d="M3 13.5c.6-2.4 2.6-4 5-4s4.4 1.6 5 4"/></svg>',
  import: '<svg viewBox="0 0 16 16"><path d="M8 2v7.5M5 6.5l3 3 3-3"/><path d="M2.5 10v2A1.5 1.5 0 0 0 4 13.5h8a1.5 1.5 0 0 0 1.5-1.5v-2"/></svg>',
  keyboard: '<svg viewBox="0 0 16 16"><rect x="1.5" y="4" width="13" height="8" rx="1.5"/><path d="M4 6.5h.01M6.5 6.5h.01M9 6.5h.01M11.5 6.5h.01M5 9.5h6"/></svg>',
  info: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M8 7.5v3M8 5.3v.01"/></svg>',
  doc: '<svg viewBox="0 0 16 16"><path d="M4 2h5l3.5 3.5V13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z"/><path d="M9 2v3.5h3.5"/></svg>',
  chevron: '<svg viewBox="0 0 16 16"><path d="m5 6.5 3 3 3-3"/></svg>',
  check: '<svg viewBox="0 0 16 16"><path d="m3.5 8.5 3 3 6-7"/></svg>',
  key: '<svg viewBox="0 0 16 16"><circle cx="5" cy="8" r="3"/><path d="M8 8h6M12 8v2.5M14 8v3"/></svg>',
  eye: '<svg viewBox="0 0 16 16"><path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z"/><circle cx="8" cy="8" r="2"/></svg>',
  eyeOff: '<svg viewBox="0 0 16 16"><path d="M6.6 3.7A6.5 6.5 0 0 1 8 3.5c4 0 6.5 4.5 6.5 4.5a11 11 0 0 1-1.7 2.2M4.2 4.9C2.5 6 1.5 8 1.5 8S4 12.5 8 12.5c1.3 0 2.4-.4 3.4-1M2.5 2.5l11 11M6.6 6.7a2 2 0 0 0 2.7 2.7"/></svg>',
  copy: '<svg viewBox="0 0 16 16"><rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M3.5 10.5v-7a1 1 0 0 1 1-1h7"/></svg>',
  edit: '<svg viewBox="0 0 16 16"><path d="M10.5 2.5 13.5 5.5 6 13H3v-3z"/><path d="m9 4 3 3"/></svg>',
};

const icon = (n) => ICONS[n] || '';

const INTERNAL = { note: ['doc', 'Note'], settings: ['gear', 'Settings'], history: ['clock', 'History'], library: ['archive', 'Library'], newtab: ['globe', 'New Tab'] };

const internalOf = (url) => (/^atlas:\/\/([a-z]+)/.exec(url || '') || [])[1];

function hostOf(url) {
  const page = internalOf(url);
  if (page) return INTERNAL[page] ? INTERNAL[page][1] : 'Atlas';
  try { return new URL(url).hostname.replace(/^www\./, '') || url; } catch { return url || ''; }
}

function faviconHTML(url, src) {
  const page = internalOf(url);
  if (page) return `<span class="fav letter">${icon((INTERNAL[page] || ['globe'])[0])}</span>`;
  const letter = esc((hostOf(url)[0] || '?').toUpperCase());
  const fallback = `<span class="fav letter">${letter}</span>`;
  let s = src;
  if (!s && /^https?:/.test(url || '')) {
    try { s = new URL(url).origin + '/favicon.ico'; } catch {}
  }
  if (!s) return fallback;
  return `<img class="fav" loading="lazy" src="${esc(s)}" onerror="this.outerHTML='${fallback.replace(/"/g, '&quot;')}'">`;
}

const startOfDay = (ms) => { const d = new Date(ms); d.setHours(0, 0, 0, 0); return d.getTime(); };

function timeOf(ms) {
  return new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
}

function dayTitle(ms) {
  const today = startOfDay(Date.now());
  const day = startOfDay(ms);
  const d = new Date(ms);
  const full = d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric', year: d.getFullYear() === new Date().getFullYear() ? undefined : 'numeric' });
  if (day === today) return ['Today', full];
  if (day === today - 86400000) return ['Yesterday', full];
  return [full, ''];
}

function ago(ms) {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return 'just now';
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
  if (s < 86400 * 7) return `${Math.floor(s / 86400)}d ago`;
  return new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' });
}

function groupByDay(items, timeKey) {
  const groups = [];
  let cur = null;
  for (const it of items) {
    const key = startOfDay(it[timeKey]);
    if (!cur || cur.key !== key) {
      cur = { key, items: [] };
      groups.push(cur);
    }
    cur.items.push(it);
  }
  return groups;
}

function debounce(fn, ms) {
  let t;
  return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); };
}

function toast(text, action) {
  $$('.toast').forEach((t) => t.remove());
  const el = document.createElement('div');
  el.className = 'toast';
  el.innerHTML = `<span>${esc(text)}</span>`;
  if (action) {
    const b = document.createElement('button');
    b.textContent = action.label;
    b.onclick = () => { el.remove(); action.run(); };
    el.append(b);
  }
  document.body.append(el);
  setTimeout(() => el.remove(), action ? 5000 : 2400);
}

function closeMenus() {
  $$('.menu').forEach((m) => m.remove());
}

function openMenu(anchor, items) {
  closeMenus();
  const m = document.createElement('div');
  m.className = 'menu';
  for (const it of items) {
    if (it === '-') { m.append(document.createElement('hr')); continue; }
    if (it.label && !it.run) {
      const l = document.createElement('div');
      l.className = 'label';
      l.textContent = it.label;
      m.append(l);
      continue;
    }
    const b = document.createElement('button');
    b.textContent = it.name;
    if (it.danger) b.className = 'danger';
    b.onclick = (e) => { e.stopPropagation(); closeMenus(); it.run(); };
    m.append(b);
  }
  document.body.append(m);
  const r = anchor.getBoundingClientRect();
  const w = m.offsetWidth;
  m.style.top = `${r.bottom + 6}px`;
  m.style.left = `${Math.max(8, Math.min(r.right - w, innerWidth - w - 8))}px`;
}

document.addEventListener('mousedown', (e) => { if (!e.target.closest('.menu')) closeMenus(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeMenus(); });
