'use strict';

const COMMANDS = [
  { name: 'New Window', cmd: 'newWindow', k: '⌘N' },
  { name: 'New Private Tab', cmd: 'newPrivateTab', k: '⇧⌘N' },
  { name: 'New Little Atlas', cmd: 'littleArc', k: '⌥⌘N' },
  { name: 'Show or Hide Little Atlas', cmd: 'toggleLittle' },
  { name: 'Keep Window on Top', cmd: 'toggleOnTop' },
  { name: 'Copy URL', cmd: 'copyUrl', k: '⇧⌘C' },
  { name: 'Toggle Sidebar', cmd: 'toggleSidebar', k: '⌘S' },
  { name: 'Pin / Unpin Tab', cmd: 'togglePin', k: '⌘D' },
  { name: 'Reopen Closed Tab', cmd: 'reopenClosed', k: '⇧⌘T' },
  { name: 'Reload', cmd: 'reload', k: '⌘R' },
  { name: 'Split View', cmd: 'splitView', k: '⌃⌘=' },
  { name: 'Find in Page', cmd: 'find', k: '⌘F' },
  { name: 'Clear Unpinned Tabs', cmd: 'clearUnpinned', k: '⇧⌘K' },
  { name: 'Close Duplicate Tabs', cmd: 'closeDuplicates' },
  { name: 'History', cmd: 'history', k: '⌘Y' },
  { name: 'Tab Memory', cmd: 'tabMemory' },
  { name: 'Downloads', cmd: 'downloads', k: '⇧⌘J' },
  { name: 'Archived Tabs', cmd: 'archive' },
  { name: 'Passwords', cmd: 'passwords' },
  { name: 'Settings', cmd: 'settings', k: '⌘,' },
  { name: 'Developer Tools', cmd: 'inspector', k: '⌥⌘I' },
  { name: 'Reader Mode', cmd: 'reader' },
  { name: 'Summarize This Page', cmd: 'summarizePage' },
  { name: 'Ask About This Page', cmd: 'askPage' },
  { name: 'Tidy Tab Titles', cmd: 'tidyTitles' },
  { name: 'Darken This Site', cmd: 'toggleDarken' },
  { name: 'Clear Site Data and Reload', cmd: 'clearSiteData' },
  { name: 'Keep Site Awake', cmd: 'toggleAwake' },
  { name: 'Open in Safari', cmd: 'openInSafari' },
  { name: 'Picture in Picture', cmd: 'pip' },
  { name: 'Mute Tab', cmd: 'muteTab' },
  { name: 'Mute Other Tabs', cmd: 'muteOthers' },
  { name: 'Duplicate Tab', cmd: 'duplicateTab' },
  { name: 'Rename Tab', cmd: 'renameTab' },
  { name: 'Archive Tab', cmd: 'archiveTab' },
  { name: 'Zoom In', cmd: 'zoomIn', k: '⌘+' },
  { name: 'Zoom Out', cmd: 'zoomOut', k: '⌘−' },
  { name: 'Actual Size', cmd: 'zoomReset', k: '⌘0' },
  { name: 'New Note', cmd: 'newNote' },
  { name: 'New Document', cmd: 'newDocument' },
  { name: 'New Live Folder from This Site', cmd: 'newLiveFolder' },
  { name: 'Make App for This Site', cmd: 'makeWebApp' },
  { name: 'Save Page As…', cmd: 'save', k: '⇧⌘S' },
  { name: 'Share…', cmd: 'share' },
  { name: 'Print', cmd: 'print', k: '⌘P' },
  { name: 'Boost This Site', cmd: 'newBoost', k: '⌥⌘B' },
  { name: 'Toggle Boost', cmd: 'toggleBoost' },
  { name: 'Zap Elements', cmd: 'zap', k: '⇧⌥⌘Z' },
  { name: 'All Boosts', cmd: 'boosts' },
  { name: 'Capture', cmd: 'capture', k: '⇧⌘2' },
  { name: 'Air Traffic Control', cmd: 'atc' },
];

const ENGINES = {
  google: { name: 'Google', url: 'https://www.google.com/search?q=%s' },
  duckduckgo: { name: 'DuckDuckGo', url: 'https://duckduckgo.com/?q=%s' },
  bing: { name: 'Bing', url: 'https://www.bing.com/search?q=%s' },
  kagi: { name: 'Kagi', url: 'https://kagi.com/search?q=%s' },
  brave: { name: 'Brave', url: 'https://search.brave.com/search?q=%s' },
  perplexity: { name: 'Perplexity', url: 'https://www.perplexity.ai/search?q=%s' },
  ecosia: { name: 'Ecosia', url: 'https://www.ecosia.org/search?q=%s' },
};

const SITES = [
  { name: 'YouTube', keys: ['yt'], at: ['youtube'], url: 'https://www.youtube.com/results?search_query=%s', home: 'https://www.youtube.com/' },
  { name: 'Wikipedia', keys: ['w', 'wiki'], at: ['wikipedia'], url: 'https://en.wikipedia.org/w/index.php?search=%s', home: 'https://en.wikipedia.org/' },
  { name: 'GitHub', keys: ['gh'], at: ['github'], url: 'https://github.com/search?q=%s', home: 'https://github.com/' },
  { name: 'Google Maps', keys: [], at: ['maps'], url: 'https://www.google.com/maps/search/%s', home: 'https://www.google.com/maps' },
  { name: 'Amazon', keys: ['amz'], at: ['amazon'], url: 'https://www.amazon.com/s?k=%s', home: 'https://www.amazon.com/' },
  { name: 'Google', keys: ['g'], at: ['google'], url: 'https://www.google.com/search?q=%s', home: 'https://www.google.com/' },
  { name: 'DuckDuckGo', keys: ['ddg'], at: ['duckduckgo'], url: 'https://duckduckgo.com/?q=%s', home: 'https://duckduckgo.com/' },
  { name: 'Google Scholar', keys: ['gs', 'scholar'], at: ['scholar'], url: 'https://scholar.google.com/scholar?q=%s', home: 'https://scholar.google.com/' },
  { name: 'Wolfram Alpha', keys: ['wa'], at: ['wolfram'], url: 'https://www.wolframalpha.com/input?i=%s', home: 'https://www.wolframalpha.com/' },
  { name: 'Stack Overflow', keys: [], at: ['stackoverflow'], url: 'https://stackoverflow.com/search?q=%s', home: 'https://stackoverflow.com/' },
  { name: 'MDN', keys: ['mdn'], at: ['mdn'], url: 'https://developer.mozilla.org/en-US/search?q=%s', home: 'https://developer.mozilla.org/' },
  { name: 'Google Images', keys: ['img'], at: ['images'], url: 'https://www.google.com/search?tbm=isch&q=%s', home: 'https://images.google.com/' },
];

const PICONS = {
  clock: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.75"/><path d="M8 5v3.25l2 1.25"/></svg>',
  book: '<svg viewBox="0 0 16 16"><path d="M3 3.5A1.5 1.5 0 0 1 4.5 2H13v10.5H4.5A1.5 1.5 0 0 0 3 14z"/><path d="M3 14a1.5 1.5 0 0 1 1.5-1.5H13V14"/></svg>',
  calc: '<svg viewBox="0 0 16 16"><rect x="3" y="2" width="10" height="12" rx="2"/><path d="M5.5 5h5M5.5 8.5h1M9.5 8.5h1M5.5 11h1M9.5 11h1"/></svg>',
  arrow: '<svg viewBox="0 0 16 16" class="parrow"><path d="M3.5 8h9M9 4.5 12.5 8 9 11.5"/></svg>',
  enter: '<svg viewBox="0 0 16 16" class="parrow"><path d="M12.5 3.5v4a2 2 0 0 1-2 2h-7M6 7 3.5 9.5 6 12"/></svg>',
};

const P = { typed: '', inline: null, local: null, noComplete: false, site: null, hist: null, sugg: null, untouched: false, url: '', timer: 0, rows: new Map(), mouse: null };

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

const PALETTE_FILE_EXTS = new Set('js mjs cjs jsx ts tsx html htm css scss json txt yml yaml toml lock exe dll dmg png jpg jpeg gif svg webp heic pdf doc docx xls xlsx ppt pptx csv cpp hpp php vue sql ini cfg conf tmp tar'.split(' '));

function looksLikeUrl(s) {
  s = s.trim();
  if (/^[a-z][a-z0-9+.-]*:\/\/[^/?#\s]*([/?#].*)?$/is.test(s)) return true;
  if (/\s/.test(s)) return false;
  if (/^(about|atlas|data):/i.test(s) || /^localhost/.test(s)) return true;
  if (/^\d{1,3}(\.\d{1,3}){3}([:/?#].*)?$/.test(s)) return true;
  const m = s.match(/^[^/?#\s]+\.([a-z]{2,})([:/?#].*)?$/i);
  return !!m && (!!m[2] || !PALETTE_FILE_EXTS.has(m[1].toLowerCase()));
}

function bareUrl(url) {
  return (url || '').replace(/^[a-z]+:\/\//i, '').replace(/^www\./i, '').replace(/^([^/?#]*)\/$/, '$1');
}

function engine() {
  return ENGINES[S.data.settings.searchEngine] || ENGINES.google;
}

const PALETTE_UNITS = (() => {
  const groups = {
    length: { mm: 0.001, millimeter: 0.001, cm: 0.01, centimeter: 0.01, m: 1, meter: 1, metre: 1, km: 1000, kilometer: 1000, in: 0.0254, inch: 0.0254, ft: 0.3048, foot: 0.3048, feet: 0.3048, yd: 0.9144, yard: 0.9144, mi: 1609.344, mile: 1609.344 },
    mass: { mg: 1e-6, milligram: 1e-6, g: 0.001, gram: 0.001, kg: 1, kilogram: 1, lb: 0.45359237, lbs: 0.45359237, pound: 0.45359237, oz: 0.028349523125, ounce: 0.028349523125, stone: 6.35029318, tonne: 1000 },
    volume: { ml: 0.001, milliliter: 0.001, l: 1, liter: 1, litre: 1, gal: 3.785411784, gallon: 3.785411784, qt: 0.946352946, quart: 0.946352946, pt: 0.473176473, pint: 0.473176473, cup: 0.2365882365, floz: 0.0295735295625, tbsp: 0.01478676478125, tsp: 0.00492892159375 },
    data: { b: 1, byte: 1, kb: 1e3, kilobyte: 1e3, mb: 1e6, megabyte: 1e6, gb: 1e9, gigabyte: 1e9, tb: 1e12, terabyte: 1e12, kib: 1024, mib: 1048576, gib: 1073741824, tib: 1099511627776 },
    time: { ms: 0.001, millisecond: 0.001, s: 1, sec: 1, second: 1, min: 60, minute: 60, h: 3600, hr: 3600, hour: 3600, day: 86400, week: 604800, year: 31557600 },
    speed: { mph: 0.44704, kph: 1 / 3.6, kmh: 1 / 3.6, 'km/h': 1 / 3.6, 'm/s': 1, knot: 0.514444, knots: 0.514444 },
  };
  const table = {};
  for (const [group, units] of Object.entries(groups)) for (const [name, factor] of Object.entries(units)) table[name] = { group, factor };
  for (const t of ['c', 'celsius', 'f', 'fahrenheit', 'k', 'kelvin']) table[t] = { group: 'temp', factor: t[0] };
  return table;
})();

function paletteUnit(word) {
  const w = word.toLowerCase().replace(/^°/, '').trim();
  return PALETTE_UNITS[w] || PALETTE_UNITS[w.replace(/s$/, '')] ? { name: PALETTE_UNITS[w] ? w : w.replace(/s$/, ''), ...(PALETTE_UNITS[w] || PALETTE_UNITS[w.replace(/s$/, '')]) } : null;
}

function paletteConvert(src) {
  const m = src.trim().match(/^(-?[\d.,]+)\s*([a-z°/]+)\s+(?:to|in|as)\s+([a-z°/]+)$/i);
  if (!m) return null;
  const n = parseFloat(m[1].replace(/,/g, ''));
  const from = paletteUnit(m[2]);
  const to = paletteUnit(m[3]);
  if (!isFinite(n) || !from || !to || from.group !== to.group) return null;
  let v;
  if (from.group === 'temp') {
    const c = from.factor === 'c' ? n : from.factor === 'f' ? (n - 32) * 5 / 9 : n - 273.15;
    v = to.factor === 'c' ? c : to.factor === 'f' ? c * 9 / 5 + 32 : c + 273.15;
  } else {
    v = n * from.factor / to.factor;
  }
  const out = Number(v.toPrecision(8));
  const label = from.group === 'temp' ? { c: '°C', f: '°F', k: 'K' }[to.factor] : m[3];
  const text = out !== 0 && Math.abs(out) < 1e-4 ? String(Number(out.toPrecision(4))) : out.toLocaleString('en-US', { maximumFractionDigits: 6 });
  return `${text} ${label}`;
}

const PALETTE_ZONES = { est: 'America/New_York', edt: 'America/New_York', et: 'America/New_York', eastern: 'America/New_York', cst: 'America/Chicago', cdt: 'America/Chicago', ct: 'America/Chicago', mst: 'America/Denver', mdt: 'America/Denver', pst: 'America/Los_Angeles', pdt: 'America/Los_Angeles', pt: 'America/Los_Angeles', pacific: 'America/Los_Angeles', gmt: 'Europe/London', bst: 'Europe/London', uk: 'Europe/London', cet: 'Europe/Paris', cest: 'Europe/Paris', ist: 'Asia/Kolkata', jst: 'Asia/Tokyo', kst: 'Asia/Seoul', aest: 'Australia/Sydney', utc: 'UTC', trt: 'Europe/Istanbul' };

function paletteZoneOffset(zone, date) {
  const parts = new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric' }).formatToParts(date);
  const get = (t) => Number(parts.find((p) => p.type === t).value);
  return (Date.UTC(get('year'), get('month') - 1, get('day'), get('hour'), get('minute')) - date.getTime()) / 60000;
}

function paletteZoneConvert(src) {
  const m = src.trim().match(/^(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\s+([a-z]{2,8})\s+(?:to|in)\s+([a-z]{2,8})$/i);
  if (!m) return null;
  const from = PALETTE_ZONES[m[4].toLowerCase()];
  const to = PALETTE_ZONES[m[5].toLowerCase()];
  let hour = Number(m[1]);
  const minute = Number(m[2] || 0);
  if (!from || !to || hour > 23 || minute > 59) return null;
  const mer = (m[3] || '').toLowerCase();
  if (mer === 'pm' && hour < 12) hour += 12;
  if (mer === 'am' && hour === 12) hour = 0;
  const now = new Date();
  const guess = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate(), hour, minute));
  const instant = new Date(guess.getTime() - paletteZoneOffset(from, guess) * 60000);
  const time = instant.toLocaleTimeString('en-US', { timeZone: to, hour: 'numeric', minute: '2-digit' });
  return { time: `${time} ${m[5].toUpperCase()}`, zone: `${m[1]}${m[2] ? ':' + m[2] : ''}${mer ? ' ' + mer : ''} ${m[4].toUpperCase()}` };
}

function paletteTime(src) {
  const converted = paletteZoneConvert(src);
  if (converted) return converted;
  const m = src.trim().match(/^(?:time|clock)\s+(?:in|at)\s+([a-z .'-]{2,40})$/i);
  if (!m) return null;
  const want = m[1].trim().toLowerCase().replace(/\s+/g, '_');
  const alias = { nyc: 'new_york', 'new_york_city': 'new_york', boston: 'new_york', sf: 'los_angeles', 'san_francisco': 'los_angeles', seattle: 'los_angeles', la: 'los_angeles', london: 'london', uk: 'london', india: 'kolkata', mumbai: 'kolkata', delhi: 'kolkata', beijing: 'shanghai', china: 'shanghai', japan: 'tokyo', korea: 'seoul', turkey: 'istanbul', ankara: 'istanbul', germany: 'berlin', france: 'paris', utc: 'utc' };
  const city = alias[want] || want;
  const zones = typeof Intl.supportedValuesOf === 'function' ? Intl.supportedValuesOf('timeZone') : [];
  const zone = city === 'utc' ? 'UTC' : zones.find((z) => z.toLowerCase().split('/').pop() === city);
  if (!zone) return null;
  const time = new Date().toLocaleTimeString('en-US', { timeZone: zone, hour: 'numeric', minute: '2-digit', weekday: 'short' });
  return { time, zone: zone.replace(/_/g, ' ') };
}

function calc(src) {
  const s = src.replace(/,/g, '').replace(/×/g, '*').replace(/÷/g, '/').replace(/(\d)\s*x\s*(?=[\d(])/gi, '$1*').replace(/\*\*/g, '^');
  if (!/^[\d\s.+\-*/^%()]+$/.test(s) || !/\d/.test(s) || !/[\d)]\s*[+\-*/^%]\s*[\d(.-]/.test(s)) return null;
  const toks = s.match(/\d*\.?\d+(e[+-]?\d+)?|[+\-*/^%()]/gi);
  if (!toks || toks.join('') !== s.replace(/\s+/g, '')) return null;
  let i = 0;
  const peek = () => toks[i];
  const expr = () => {
    let v = term();
    while (peek() === '+' || peek() === '-') v = toks[i++] === '+' ? v + term() : v - term();
    return v;
  };
  const term = () => {
    let v = unary();
    while (peek() === '*' || peek() === '/' || peek() === '%') {
      const op = toks[i++], r = unary();
      v = op === '*' ? v * r : op === '/' ? v / r : v % r;
    }
    return v;
  };
  const unary = () => (peek() === '-' ? (i++, -unary()) : peek() === '+' ? (i++, unary()) : power());
  const power = () => {
    const b = atom();
    return peek() === '^' ? (i++, Math.pow(b, unary())) : b;
  };
  const atom = () => {
    const t = toks[i++];
    if (t === '(') {
      const v = expr();
      if (toks[i++] !== ')') throw 0;
      return v;
    }
    if (t === undefined || !/\d/.test(t)) throw 0;
    return parseFloat(t);
  };
  try {
    const v = expr();
    if (i !== toks.length || !isFinite(v)) return null;
    return String(Number(v.toPrecision(12)));
  } catch {
    return null;
  }
}

function siteFor(word, at) {
  const w = word.toLowerCase();
  return SITES.find((s) => s.at.includes(w) || (at ? s.at.some((a) => a.startsWith(w)) && w.length >= 2 : s.keys.includes(w)));
}

function openPalette(mode, url) {
  setOverlay(true);
  S.palette = { mode };
  P.hist = P.sugg = P.inline = P.local = P.site = null;
  P.untouched = mode === 'current' && !!url;
  P.url = url;
  P.noComplete = false;
  P.mouse = null;
  clearTimeout(P.closing);
  const wrap = $('palette-wrap');
  wrap.classList.remove('closing');
  $('presults').textContent = '';
  P.rows.clear();
  $('palette').classList.toggle('private', mode === 'private');
  document.body.classList.toggle('locating', mode === 'current');
  $('picon').innerHTML = mode === 'private' ? ICONS.private : ICONS.search;
  wrap.classList.add('on');
  post({ t: 'palette', on: true });
  const input = $('pinput');
  input.value = P.untouched ? url : '';
  P.typed = input.value;
  setSite(null);
  input.focus();
  input.select();
  onQuery();
}

function closePalette() {
  if (!S.palette) return;
  S.palette = null;
  post({ t: 'palette', on: false });
  clearTimeout(P.timer);
  const wrap = $('palette-wrap');
  document.body.classList.remove('locating');
  wrap.classList.add('closing');
  clearTimeout(P.closing);
  P.closing = setTimeout(() => {
    wrap.classList.remove('on', 'closing');
    $('presults').textContent = '';
    P.rows.clear();
  }, 130);
  if (!document.body.classList.contains('peek')) setOverlay(false, 140);
}

function setSite(site) {
  P.site = site;
  const chip = $('pchip');
  chip.textContent = site ? site.name : '';
  chip.classList.toggle('on', !!site);
  $('picon').classList.toggle('off', !!site);
  $('pinput').placeholder = site ? `Search ${site.name}…` : S.palette?.mode === 'private' ? 'Private Tab — Search or Enter URL…' : 'Search or Enter URL…';
}

function onInput(e) {
  const input = $('pinput');
  P.untouched = false;
  P.noComplete = (e.inputType || '').startsWith('delete');
  if (!P.site) {
    const m = input.value.match(/^(@?)([a-z]+)\s(.*)$/i);
    const site = m && siteFor(m[2], m[1] === '@');
    if (site) {
      setSite(site);
      input.value = m[3];
    }
  }
  P.typed = input.value;
  onQuery();
}

function onQuery() {
  S.seq++;
  S.sel = 0;
  const q = P.typed;
  const query = q.trim();
  P.inline = null;
  if (!P.site && !P.untouched && !P.noComplete && query && !/\s/.test(q)) applyInline(localInline(q));
  renderResults();
  clearTimeout(P.timer);
  if (!query || P.untouched) return;
  post({ t: 'query', q, seq: S.seq });
  if (/^[a-z]+:\/\//i.test(query) || calc(query) !== null || paletteConvert(query) !== null || paletteTime(query)) return;
  const seq = S.seq;
  P.timer = setTimeout(() => post({ t: 'suggest', q: query, seq }), 80);
}

function localInline(q) {
  const lq = q.toLowerCase().replace(/^https?:\/\//, '').replace(/^www\./, '');
  if (!lq) return null;
  let best = null;
  for (const t of Object.values(S.data.tabs)) {
    if (!t.url || !/^https?:/.test(t.url)) continue;
    const host = hostOf(t.url).toLowerCase();
    if (host.startsWith(lq) && host.length > lq.length && (!best || (t.lastActive || 0) > (best.t.lastActive || 0))) best = { t, host };
  }
  if (!best) return null;
  const prefix = q.slice(0, q.length - lq.length);
  const u = new URL(best.t.url);
  return { text: prefix + q.slice(prefix.length) + best.host.slice(lq.length), url: u.origin + '/' };
}

function applyInline(cand) {
  const input = $('pinput');
  const typed = P.typed;
  if (!cand || P.noComplete || P.site || P.untouched) return;
  if (!cand.text.toLowerCase().startsWith(typed.toLowerCase()) || cand.text.length <= typed.length) return;
  const caretAtEnd = input.selectionEnd === input.value.length;
  if (!caretAtEnd || (input.value !== typed && input.value.slice(0, typed.length) !== typed)) return;
  P.inline = { text: typed + cand.text.slice(typed.length), url: cand.url };
  input.value = P.inline.text;
  input.setSelectionRange(typed.length, input.value.length, 'backward');
}

function acceptInline() {
  if (!P.inline) return false;
  const input = $('pinput');
  input.setSelectionRange(input.value.length, input.value.length);
  P.typed = input.value;
  P.noComplete = true;
  onQuery();
  P.noComplete = false;
  return true;
}

function onResults(msg) {
  if (!S.palette || msg.seq !== S.seq) return;
  if (msg.history) P.hist = { q: msg.q, list: msg.history, definition: msg.definition || null };
  if (msg.suggestions) P.sugg = { q: msg.q, list: msg.suggestions };
  if (msg.inline && !P.noComplete && msg.q === P.typed) {
    const prev = P.inline;
    if (!prev || prev.url !== msg.inline.url) {
      P.inline = null;
      applyInline(msg.inline);
    }
  }
  renderResults();
}

function matchesAll(text, words) {
  text = text.toLowerCase();
  return words.every((w) => text.includes(w));
}

function paletteTabRow(t, act) {
  return { kind: 'tab', key: 'tab:' + t.id, id: t.id, title: tabTitle(t), sub: displayUrl(t.url), tab: t, act: act || 'Switch to Tab' };
}

function urlRow(url, title, favicon, key) {
  return { kind: 'url', key: key || 'url:' + url, url, title: title || displayUrl(url), sub: title ? displayUrl(url) : '', tab: { url, favicon }, act: 'Open' };
}

function buildResults() {
  const raw = P.typed;
  const query = raw.trim();
  const q = query.toLowerCase();
  const sections = [];
  const panes = S.palette?.pick ? S.win?.split || [] : [];
  const tabs = Object.values(S.data.tabs).filter((t) => !panes.includes(t.id));
  const active = S.win?.active;

  if (P.site) {
    const top = query
      ? { kind: 'go', key: 'site', url: P.site.url.replace('%s', encodeURIComponent(query)), title: query, sub: P.site.name, tab: { url: P.site.home }, act: 'Search' }
      : { kind: 'go', key: 'site', url: P.site.home, title: P.site.name, sub: displayUrl(P.site.home), tab: { url: P.site.home }, act: 'Open' };
    sections.push({ items: [top] });
    if (query && P.sugg && P.sugg.list.length) {
      const items = P.sugg.list
        .filter((s) => s.toLowerCase() !== q && s.toLowerCase().startsWith(q.slice(0, Math.min(q.length, 2))))
        .slice(0, 5)
        .map((s) => ({ kind: 'go', key: 'ss:' + s, url: P.site.url.replace('%s', encodeURIComponent(s)), title: s, sub: '', icon: ICONS.search, act: 'Search' }));
      sections.push({ title: 'Suggestions', items });
    }
    return sections;
  }

  if (!q || P.untouched) {
    const items = [];
    if (P.untouched) {
      const cur = tabs.find((t) => t.id === active);
      items.push({ kind: 'open', key: 'cur', input: P.url, title: cur ? tabTitle(cur) : P.url, sub: displayUrl(P.url), tab: cur || { url: P.url }, act: 'Open' });
    }
    sections.push({ items });
    const recent = tabs
      .filter((t) => t.id !== active && t.url)
      .sort((a, b) => (b.lastActive || 0) - (a.lastActive || 0))
      .slice(0, 7)
      .map((t) => paletteTabRow(t));
    sections.push({ title: 'Tabs', items: recent });
    return sections;
  }

  const words = q.split(/\s+/);
  const used = new Set();
  const top = [];
  const result = calc(query);
  if (result !== null) {
    top.push({ kind: 'calc', key: 'calc', value: result, title: result, sub: query + ' =', icon: PICONS.calc, act: 'Copy' });
  }
  const definition = P.hist && P.hist.q === query ? P.hist.definition : null;
  if (definition) {
    const word = query.trim().replace(/^define\s+/i, '');
    top.push({ kind: 'calc', key: 'define', value: definition, title: word, sub: definition, icon: PICONS.book, act: 'Copy' });
  }
  const clock = paletteTime(query);
  if (clock) top.push({ kind: 'calc', key: 'time', value: clock.time, title: clock.time, sub: clock.zone, icon: PICONS.clock, act: 'Copy' });
  const converted = result === null ? paletteConvert(query) : null;
  if (converted !== null) {
    top.push({ kind: 'calc', key: 'calc', value: converted.replace(/,/g, '').split(' ')[0], title: converted, sub: query.trim() + ' =', icon: PICONS.calc, act: 'Copy' });
  }
  const kw = query.match(/^@([a-z]+)$/i);
  const kwSite = kw && siteFor(kw[1], true);
  if (kwSite) top.push({ kind: 'site', key: 'kw', site: kwSite, title: kwSite.name, sub: `Search ${kwSite.name}`, tab: { url: kwSite.home }, act: 'Tab' });

  if (P.inline) {
    const ib = bareUrl(P.inline.url).toLowerCase();
    const ihost = ib.split(/[/?#]/)[0];
    const tab = tabs.find((t) => t.url && /^https?:/.test(t.url) && bareUrl(t.url).split(/[/?#]/)[0].toLowerCase() === ihost && t.id !== active);
    if (tab && !ib.includes('/')) {
      top.push(paletteTabRow(tab));
      used.add(tab.id);
    } else {
      const h = P.hist?.list.find((x) => bareUrl(x.url).toLowerCase() === ib);
      top.push(urlRow(P.inline.url, h?.title, h?.favicon, 'inline'));
    }
    used.add(P.inline.url);
  }
  const searchRow = { kind: 'open', key: 'search', input: query, search: true, title: query, sub: `Search ${engine().name}`, icon: ICONS.search, act: 'Search' };
  if (looksLikeUrl(query) && !P.inline) {
    top.push({ kind: 'open', key: 'typed', input: query, title: query, sub: 'Open URL', icon: ICONS.globe, act: 'Open' });
    if (!/^[a-z]+:\/\//i.test(query)) top.push(searchRow);
  } else {
    top.push(searchRow);
  }
  sections.push({ items: top });

  const cmds = COMMANDS.map((c) => ({ c, s: score(c.name, q) }))
    .filter((x) => x.s >= 2 || (x.s >= 1 && q.length >= 3))
    .sort((a, b) => b.s - a.s)
    .slice(0, 3)
    .map(({ c }) => ({ kind: 'cmd', key: 'cmd:' + c.cmd, cmd: c.cmd, title: c.name, sub: '', icon: ICONS.bolt, keys: c.k, act: 'Run' }));
  const strongCmd = cmds.length && score(cmds[0].title, q) === 3 && q.length >= 2;
  if (strongCmd) sections.push({ title: 'Commands', items: cmds });

  const tabHits = tabs
    .filter((t) => !used.has(t.id) && t.id !== active)
    .map((t) => ({ t, s: matchesAll((t.name || '') + ' ' + (t.title || '') + ' ' + bareUrl(t.url), words) ? Math.max(score(t.name || '', q), score(t.title, q), score(bareUrl(t.url), q)) + 0.5 : 0 }))
    .filter((x) => x.s > 0)
    .sort((a, b) => b.s - a.s || (b.t.lastActive || 0) - (a.t.lastActive || 0))
    .slice(0, 4)
    .map(({ t }) => paletteTabRow(t));
  for (const r of tabHits) used.add(r.tab.url);
  sections.push({ title: 'Tabs', items: tabHits });

  if (P.hist) {
    const items = [];
    for (const h of P.hist.list) {
      if (used.has(h.url) || !matchesAll((h.title || '') + ' ' + bareUrl(h.url), words)) continue;
      used.add(h.url);
      items.push(urlRow(h.url, h.title, h.favicon));
      if (items.length >= 5) break;
    }
    sections.push({ title: 'History', items });
  }

  if (P.sugg) {
    const items = [];
    for (const s of P.sugg.list) {
      const ls = s.toLowerCase();
      if (ls === q || !ls.startsWith(q.slice(0, Math.min(q.length, 3)))) continue;
      items.push({ kind: 'open', key: 'sug:' + s, input: s, title: s, sub: '', icon: ICONS.search, act: 'Search', hint: q });
      if (items.length >= 4) break;
    }
    sections.push({ title: `${engine().name} Suggestions`, items });
  }

  if (!strongCmd) sections.push({ title: 'Commands', items: cmds });
  return sections;
}

function rowHTML(r) {
  const icon = r.tab ? faviconHTML(r.tab, 'favicon') : r.icon;
  let title = esc(r.title);
  if (r.hint && r.title.toLowerCase().startsWith(r.hint)) title = esc(r.title.slice(0, r.hint.length)) + '<b>' + esc(r.title.slice(r.hint.length)) + '</b>';
  const keys = r.keys ? `<span class="pkeys">${[...r.keys].map((k) => `<kbd>${esc(k)}</kbd>`).join('')}</span>` : '';
  return `<span class="pico">${icon}</span><span class="ptitle${r.hint ? ' psug' : ''}">${title}</span>${r.sub ? `<span class="psub">${esc(r.sub)}</span>` : '<span class="psub"></span>'}${keys}<span class="pact">${esc(r.act || '')}${PICONS.enter}</span>`;
}

function renderResults() {
  if (!S.palette) return;
  const sections = buildResults();
  const box = $('presults');
  const results = [];
  const nodes = [];
  const next = new Map();
  const take = (key, html, cls) => {
    let el = P.rows.get(key);
    if (!el || el.dataset.h !== html) {
      const fresh = !el && box.children.length > 0;
      el = document.createElement('div');
      el.className = cls + (fresh ? ' pfresh' : '');
      el.innerHTML = html;
      el.dataset.h = html;
    }
    next.set(key, el);
    nodes.push(el);
    return el;
  };
  for (const sec of sections) {
    if (!sec.items.length) continue;
    if (sec.title) take('h:' + sec.title, esc(sec.title), 'psection');
    for (const r of sec.items) {
      const el = take(r.key, rowHTML(r), r.kind === 'calc' ? 'prow pcalc' : 'prow');
      el.dataset.i = results.length;
      el.classList.toggle('sel', results.length === S.sel);
      results.push(r);
    }
  }
  S.results = results;
  P.rows = next;
  const cur = box.children;
  if (cur.length !== nodes.length || nodes.some((n, i) => cur[i] !== n)) box.replaceChildren(...nodes);
  $('palette').classList.toggle('has-results', nodes.length > 0);
}

function select(i) {
  const n = S.results.length;
  if (!n) return;
  i = (i + n) % n;
  const rows = $('presults').querySelectorAll('.prow');
  rows[S.sel]?.classList.remove('sel');
  S.sel = i;
  const el = rows[i];
  if (el) {
    el.classList.add('sel');
    el.scrollIntoView({ block: 'nearest' });
  }
}

function runResult(r, alt) {
  if (!r) return;
  const newTab = S.palette?.mode !== 'current' || alt;
  const priv = S.palette?.mode === 'private';
  if (r.kind === 'site') {
    setSite(r.site);
    $('pinput').value = '';
    P.typed = '';
    onQuery();
    return;
  }
  if (r.kind === 'calc') {
    post({ t: 'copyText', text: r.value, toast: `Copied ${r.value}` });
    closePalette();
    return;
  }
  closePalette();
  if (r.kind === 'tab') post({ t: 'selectTab', id: r.id });
  else if (r.kind === 'cmd') cmd(r.cmd);
  else if (r.kind === 'url' || r.kind === 'go') post({ t: 'navigate', input: r.url, newTab, private: priv });
  else post({ t: 'navigate', input: r.input, newTab, private: priv, search: !!r.search });
}

const pinput = $('pinput');
pinput.addEventListener('input', onInput);
pinput.addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  const k = e.key;
  if (k === 'ArrowDown' || (e.ctrlKey && k === 'n')) { select(S.sel + 1); e.preventDefault(); }
  else if (k === 'ArrowUp' || (e.ctrlKey && k === 'p')) { select(S.sel - 1); e.preventDefault(); }
  else if (k === 'Enter') { runResult(S.results[S.sel], e.metaKey); e.preventDefault(); }
  else if (k === 'Escape') { closePalette(); e.preventDefault(); }
  else if (k === 'Tab') {
    e.preventDefault();
    if (acceptInline()) return;
    const r = S.results[S.sel];
    if (r?.kind === 'site') runResult(r);
    else if (!e.shiftKey) select(S.sel + 1);
    else select(S.sel - 1);
  }
  else if ((k === 'ArrowRight' || k === 'End') && P.inline && pinput.selectionStart !== pinput.selectionEnd) { acceptInline(); }
  else if (k === 'Backspace' && P.site && pinput.selectionStart === 0 && pinput.selectionEnd === 0) {
    e.preventDefault();
    setSite(null);
    P.typed = pinput.value;
    onQuery();
  }
});
$('presults').addEventListener('mousedown', (e) => {
  const row = e.target.closest('.prow');
  if (row) { runResult(S.results[Number(row.dataset.i)], e.metaKey); e.preventDefault(); }
});
$('presults').addEventListener('mousemove', (e) => {
  if (P.mouse && P.mouse[0] === e.screenX && P.mouse[1] === e.screenY) return;
  P.mouse = [e.screenX, e.screenY];
  const row = e.target.closest('.prow');
  if (row && Number(row.dataset.i) !== S.sel) select(Number(row.dataset.i));
});
$('palette-wrap').addEventListener('mousedown', (e) => { if (e.target.id === 'palette-wrap') closePalette(); });

post({ t: 'ready' });
