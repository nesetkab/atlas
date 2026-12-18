'use strict';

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


post({ t: 'ready' });
