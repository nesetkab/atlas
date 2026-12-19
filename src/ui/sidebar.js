'use strict';

const tabEls = new Map();
const favEls = new Map();
const folderEls = new Map();
const SB = { track: $('track'), pinned: $('pinned'), divider: $('divider'), unpinned: $('unpinned') };
const UI = { drag: null, deferred: false, renaming: null, pendingRename: null, pop: null, suppressClick: false, painted: false };
const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)');

const mk = (tag, cls) => { const e = document.createElement(tag); if (cls) e.className = cls; return e; };

function sync(parent, els) {
  let cur = parent.firstChild;
  for (const el of els) {
    if (el === cur) cur = cur.nextSibling;
    else parent.insertBefore(el, cur);
  }
  while (cur) { const n = cur.nextSibling; cur.remove(); cur = n; }
}

function releaseOverlay(linger) {
  if (S.palette || UI.pop || UI.renaming || document.body.classList.contains('peek') || (window.extrasBusy && extrasBusy()) || (window.libraryOpen && libraryOpen())) return;
  setOverlay(false, linger);
}

function tabIcon(t) {
  return t.loading && t.loaded ? '<span class="spinner"></span>' : faviconHTML(t);
}

function tabRow(id, opts = {}) {
  const t = S.data.tabs[id];
  if (!t) return null;
  let el = tabEls.get(id);
  if (!el) {
    el = mk('div', 'tab');
    el.dataset.id = id;
    tabEls.set(id, el);
  }
  if (opts.pinned !== undefined) el._pinned = opts.pinned;
  const pinned = !!el._pinned;
  const active = S.win?.active === id;
  const split = (S.win?.split || []).length > 1 && S.win.split.includes(id);
  const drifted = pinned && t.pinnedUrl && t.url && hostOf(t.pinnedUrl) !== hostOf(t.url);
  const keep = ['enter'].filter((c) => el.classList.contains(c)).map((c) => ' ' + c).join('');
  el.className = 'tab' + (active ? ' active' : '') + (t.loaded ? '' : ' unloaded') + (t.audio ? ' playing' : '') + (t.muted ? ' muted' : '') + (split ? ' split-member' : '') + (drifted ? ' drifted' : '') + (t.private ? ' private' : '') + keep;
  const icon = tabIcon(t);
  const title = tabTitle(t);
  const sig = [icon, title, t.muted, pinned, drifted].join('|');
  if (el._sig !== sig) {
    el._sig = sig;
    el.innerHTML = `<span class="ico">${icon}${drifted ? `<button class="reset" data-act="reset" title="Back to ${esc(displayUrl(t.pinnedUrl))}">${ICONS.undo}</button>` : ''}</span>` +
      `<span class="title">${esc(title)}</span>` +
      `<button class="icon-btn small audio" data-act="mute" title="${t.muted ? 'Unmute' : 'Mute'} Tab">${t.muted ? ICONS.muted : ICONS.speaker}</button>` +
      `<button class="icon-btn small close" data-act="close" title="${pinned ? 'Unload Tab' : 'Close Tab'}">${pinned ? ICONS.minus : ICONS.close}</button>`;
  }
  el.title = title + (t.url && t.url !== title ? '\n' + displayUrl(t.url) : '');
  if (el.style.display && !UI.drag) el.style.display = '';
  return el;
}

function favTile(id) {
  const t = S.data.tabs[id];
  if (!t) return null;
  let el = favEls.get(id);
  if (!el) {
    el = mk('div', 'fav');
    el.dataset.id = id;
    favEls.set(id, el);
  }
  const keep = el.classList.contains('enter') ? ' enter' : '';
  el.className = 'fav' + (S.win?.active === id ? ' active' : '') + (t.loaded ? '' : ' unloaded') + keep;
  const icon = tabIcon(t);
  const sig = icon + (t.audio ? '|a' : '');
  if (el._sig !== sig) {
    el._sig = sig;
    el.innerHTML = icon + (t.audio ? '<span class="dot"></span>' : '');
  }
  el.title = tabTitle(t);
  if (el.style.display && !UI.drag) el.style.display = '';
  return el;
}

function collectTabIds(nodes, out = []) {
  for (const n of nodes) n.kind === 'folder' ? collectTabIds(n.children, out) : out.push(n.id);
  return out;
}

function folderFor(n, spaceId, skip, seen) {
  seen.add(n.id);
  let f = folderEls.get(n.id);
  if (!f) {
    const wrap = mk('div', 'folder');
    const head = mk('div', 'tab folder-head');
    const kidsWrap = mk('div', 'kids-wrap');
    const kids = mk('div', 'children list');
    const peek = mk('div', 'peek');
    kidsWrap.append(kids);
    wrap.append(head, kidsWrap, peek);
    f = { wrap, head, kids, peek };
    folderEls.set(n.id, f);
  }
  f.wrap.dataset.folder = n.id;
  f.head.dataset.folder = n.id;
  f.head.dataset.space = spaceId;
  f.kids.dataset.container = JSON.stringify({ in: 'pinned', space: spaceId, folder: n.id });
  f.wrap.classList.toggle('open', !!n.open);
  const ids = collectTabIds(n.children);
  const active = S.win.active;
  const hold = skip == null && !n.open && ids.includes(active) ? active : null;
  f.name = n.name || 'Untitled';
  const sig = f.name + '|' + ids.length;
  if (f.head._sig !== sig && !(UI.renaming && UI.renaming.id === n.id)) {
    f.head._sig = sig;
    f.head.innerHTML = `<span class="ico">${ICONS.folder.replace('<svg', '<svg class="f-closed"')}${ICONS.folderOpen.replace('<svg', '<svg class="f-open"')}</span><span class="title">${esc(f.name)}</span><span class="count">${ids.length || ''}</span>`;
  }
  f.head.title = f.name;
  sync(f.kids, buildNodes(n.children, spaceId, hold ?? skip, seen));
  const peekRow = hold != null ? tabRow(hold, { pinned: true }) : null;
  sync(f.peek, peekRow ? [peekRow] : []);
  return f.wrap;
}

function buildNodes(nodes, spaceId, skip, seen) {
  const out = [];
  for (const n of nodes) {
    if (n.kind === 'folder') out.push(folderFor(n, spaceId, skip, seen));
    else if (n.id !== skip) {
      const r = tabRow(n.id, { pinned: true });
      if (r) out.push(r);
    }
  }
  return out;
}

function layoutFavorites() {
  const favs = $('favorites');
  const n = favs.children.length;
  const max = Math.max(3, Math.floor(((S.data.settings.sidebarWidth || 250) - 14) / 62));
  favs.style.gridTemplateColumns = `repeat(${Math.max(1, Math.min(n, max))}, minmax(0, 1fr))`;
}

function renderTop() {
  const active = S.data.tabs[S.win?.active];
  $('urltext').textContent = active ? displayUrl(active.url) || tabTitle(active) : '';
  $('btn-back').disabled = !active?.back;
  $('btn-forward').disabled = !active?.forward;
  const prog = $('progress');
  const loading = !!active?.loading;
  if (loading) {
    if (!prog.classList.contains('on')) {
      prog.style.transition = 'none';
      prog.style.transform = 'scaleX(0)';
      prog.offsetWidth;
      prog.style.transition = '';
    }
    prog.classList.remove('done');
    prog.classList.add('on');
    prog.style.transform = `scaleX(${Math.max(0.08, active.progress || 0)})`;
  } else if (prog.classList.contains('on')) {
    prog.classList.remove('on');
    prog.classList.add('done');
    prog.style.transform = 'scaleX(1)';
  }
}

const FLIP_SEL = '#sidebar .tab, #sidebar .fav, #sidebar .divider';

function motionOn() {
  return UI.painted && !reduceMotion.matches && !UI.drag && (S.win?.sidebarVisible || document.body.classList.contains('peek'));
}

function settle(el) {
  clearTimeout(el._flipT);
  el._flipT = setTimeout(() => { el.style.transition = ''; el.style.transform = ''; el.style.willChange = ''; }, 260);
}

function leaveGhost(el, r) {
  const track = SB.track.getBoundingClientRect();
  const inTrack = SB.track.contains(el._lastParent || null);
  if (!r.width || (inTrack && (r.bottom < track.top || r.top > track.bottom))) return;
  const g = el.cloneNode(true);
  g.classList.remove('enter');
  g.classList.add('leaving');
  Object.assign(g.style, { position: 'fixed', left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px', margin: '0', transform: '', transition: '' });
  document.body.appendChild(g);
  setTimeout(() => g.remove(), 220);
}

function withMotion(mutate) {
  if (!motionOn()) { mutate(); return; }
  const before = [...document.querySelectorAll(FLIP_SEL)];
  const first = new Map();
  for (const el of before) {
    if (el.dataset.ph !== undefined) continue;
    el._lastParent = el.parentElement;
    first.set(el, el.getBoundingClientRect());
  }
  mutate();
  const after = [...document.querySelectorAll(FLIP_SEL)];
  for (const el of after) if (el.style.transform) { el.style.transition = 'none'; el.style.transform = ''; }
  const moved = [];
  for (const el of after) {
    if (el.dataset.ph !== undefined) continue;
    const a = first.get(el);
    const b = el.getBoundingClientRect();
    if (!a) {
      if (b.height && b.width) {
        el.classList.remove('enter');
        el.offsetWidth;
        el.classList.add('enter');
        clearTimeout(el._enterT);
        el._enterT = setTimeout(() => el.classList.remove('enter'), 260);
      }
      continue;
    }
    if (!b.height || !a.height) continue;
    const dx = a.left - b.left, dy = a.top - b.top;
    if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) moved.push([el, dx, dy]);
  }
  for (const [el, r] of first) if (!el.isConnected) leaveGhost(el, r);
  for (const [el, dx, dy] of moved) {
    el.style.transition = 'none';
    el.style.willChange = 'transform';
    el.style.transform = `translate(${dx}px, ${dy}px)`;
  }
  if (moved.length) document.body.offsetWidth;
  for (const [el] of moved) {
    el.style.transition = 'transform 0.22s var(--ease)';
    el.style.transform = '';
    settle(el);
  }
}

function render() {
  if (!S.win) return;
  if (UI.drag?.active) { UI.deferred = true; return; }
  UI.deferred = false;
  const body = document.body;
  body.classList.toggle('sidebar-hidden', !S.win.sidebarVisible);
  if (S.win.sidebarVisible) hidePeek();
  body.classList.toggle('little', S.win.kind === 'little');
  body.classList.toggle('fullscreen', !!S.win.fullscreen);
  body.classList.toggle('right', !!S.data.settings.sidebarRight);
  body.classList.toggle('has-tab', S.win.active != null);
  applyTheme(UI.pop?.theme);
  layoutFrame();
  renderTop();

  const sp = currentSpace();
  withMotion(() => {
    sync($('favorites'), S.data.favorites.map(favTile).filter(Boolean));
    layoutFavorites();
    const seen = new Set();
    if (sp) {
      SB.pinned.dataset.container = JSON.stringify({ in: 'pinned', space: sp.id, folder: null });
      SB.unpinned.dataset.container = JSON.stringify({ in: 'unpinned', space: sp.id });
      SB.divider.classList.toggle('has-tabs', sp.unpinned.length > 0);
      sync(SB.pinned, buildNodes(sp.pinned, sp.id, null, seen));
      sync(SB.unpinned, sp.unpinned.map((id) => tabRow(id, { pinned: false })).filter(Boolean));
    }
    for (const id of folderEls.keys()) if (!seen.has(id)) folderEls.delete(id);
    for (const id of tabEls.keys()) if (!S.data.tabs[id]) tabEls.delete(id);
    for (const id of favEls.keys()) if (!S.data.favorites.includes(id)) favEls.delete(id);
  });

  if (UI.pendingRename != null && folderEls.has(UI.pendingRename)) {
    const id = UI.pendingRename;
    UI.pendingRename = null;
    startRename(id);
  }
  if (!UI.painted) requestAnimationFrame(() => { UI.painted = true; });
  sendDragRects();
}

function patchTabs(tabs) {
  let needFull = false;
  for (const [id, t] of Object.entries(tabs)) {
    if (!S.data.tabs[id]) needFull = true;
    S.data.tabs[id] = t;
  }
  if (needFull) return render();
  for (const id of Object.keys(tabs)) {
    const n = Number(id);
    if (tabEls.has(n)) tabRow(n);
    if (favEls.has(n)) favTile(n);
  }
  renderTop();
}

function startRename(id) {
  finishRename(true);
  const f = folderEls.get(id);
  if (!f) return;
  const holder = f.head.querySelector('.title');
  if (!holder) return;
  const input = mk('input');
  input.type = 'text';
  input.value = f.name;
  input.spellcheck = false;
  holder.style.display = 'none';
  holder.after(input);
  UI.renaming = { id, input, holder, value: f.name };
  setOverlay(true);
  input.focus();
  input.select();
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); finishRename(true); }
    else if (e.key === 'Escape') { e.preventDefault(); finishRename(false); }
    e.stopPropagation();
  });
  input.addEventListener('blur', () => finishRename(true));
  input.addEventListener('pointerdown', (e) => e.stopPropagation());
}

function finishRename(commit) {
  const r = UI.renaming;
  if (!r) return;
  UI.renaming = null;
  const name = r.input.value.trim();
  if (commit && name && name !== r.value) {
    r.holder.textContent = name;
    post({ t: 'setFolderName', id: r.id, name });
  }
  r.input.remove();
  r.holder.style.display = '';
  const f = folderEls.get(r.id);
  if (f) f.head._sig = '';
  releaseOverlay();
}

function sidebarMessage(msg) {
  const id = msg.id;
  switch (msg.action) {
    case 'editTheme': openThemePop(); break;
    case 'renameFolder':
      if (folderEls.has(id)) startRename(id);
      else UI.pendingRename = id;
      break;
  }
}

const PRESETS = ['#8fa4c4', '#e8776f', '#eda36a', '#d9bf6e', '#8cbf8a', '#5fb0a6', '#6aa5e0', '#a395e3', '#d98fb8', '#86888e'];
const MODES = [['auto', 'Auto'], ['light', 'Light'], ['dark', 'Dark']];

function shiftHue(hex, deg) {
  const [r, g, b] = hexToRgb(hex).map((v) => v / 255);
  const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2, d = max - min;
  let h = 0, s = 0;
  if (d) {
    s = d / (1 - Math.abs(2 * l - 1));
    h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h *= 60;
  }
  h = (h + deg + 360) % 360;
  const c = (1 - Math.abs(2 * l - 1)) * s, x = c * (1 - Math.abs(((h / 60) % 2) - 1)), m = l - c / 2;
  const [rr, gg, bb] = h < 60 ? [c, x, 0] : h < 120 ? [x, c, 0] : h < 180 ? [0, c, x] : h < 240 ? [0, x, c] : h < 300 ? [x, 0, c] : [c, 0, x];
  return rgbHex([(rr + m) * 255, (gg + m) * 255, (bb + m) * 255]);
}

function openThemePop() {
  finishRename(true);
  if (S.win?.kind !== 'normal') return;
  const sp = currentSpace();
  UI.pop = { theme: { color: PRESETS[0], secondary: null, mode: 'auto', intensity: 0.6, ...(sp?.theme || {}) } };
  setOverlay(true);
  drawThemePop(true);
  applyTheme(UI.pop.theme);
}

function drawThemePop(first) {
  const th = UI.pop.theme;
  const layer = $('pop');
  const swatches = PRESETS.map((c) => `<button class="swatch${th.color === c ? ' on' : ''}" data-color="${c}" style="background:${c}" title="${c}"></button>`).join('') +
    `<label class="swatch custom${PRESETS.includes(th.color) ? '' : ' on'}" title="Custom Color"><input type="color" id="th-custom" value="${th.color}"></label>`;
  const secondary = th.secondary || shiftHue(th.color, 40);
  layer.innerHTML = `<div class="pop${first ? '' : ' still'}" id="themepop">
    <h3>Sidebar Theme</h3>
    <div class="label">Color</div>
    <div class="swatches" style="grid-template-columns:repeat(${PRESETS.length + 1},1fr)">${swatches}</div>
    <div class="second">
      <button class="toggle" data-pop="second" title="${th.secondary ? 'Remove' : 'Add'} Gradient">
        <span class="chip" style="background:${th.secondary ? secondary : 'transparent'};${th.secondary ? '' : 'box-shadow:inset 0 0 0 1.5px currentColor;opacity:.5'}">${th.secondary ? `<input type="color" id="th-second" value="${secondary}">` : ''}</span>
        ${th.secondary ? 'Gradient' : 'Add gradient'}
      </button>
      <div class="preview" id="th-preview"></div>
    </div>
    <div class="label">Intensity <span id="th-int-label">${Math.round((th.intensity ?? 0.6) * 100)}%</span></div>
    <input type="range" id="th-intensity" min="0" max="100" value="${Math.round((th.intensity ?? 0.6) * 100)}">
    <div class="seg">${MODES.map(([m, label]) => `<button data-mode="${m}" class="${(th.mode || 'auto') === m ? 'on' : ''}">${ICONS[m === 'auto' ? 'auto' : m === 'light' ? 'sun' : 'moon']}${label}</button>`).join('')}</div>
    <div class="actions"><button class="btn" data-pop="cancel">Cancel</button><button class="btn primary" data-pop="save">Done</button></div>
  </div>`;
  layer.classList.add('on');
  placePop($('themepop'));
  updatePreview();
}

function updatePreview() {
  const th = UI.pop?.theme;
  if (!th) return;
  const pv = $('th-preview');
  if (pv) pv.style.background = themeColors({ ...th, mode: themeIsDark(th) ? 'dark' : 'light' }).bg;
  const range = $('th-intensity');
  if (range) range.style.setProperty('--track', `linear-gradient(90deg, ${themeIsDark(th) ? '#2a2b2f' : '#ececee'}, ${th.color})`);
  const label = $('th-int-label');
  if (label) label.textContent = Math.round((th.intensity ?? 0.6) * 100) + '%';
  applyTheme(th);
}

function placePop(pop) {
  if (!pop || !S.win) return;
  const sw = S.data.settings.sidebarWidth || 250;
  const docked = S.win.sidebarVisible || document.body.classList.contains('peek');
  const edge = docked ? sw + 2 : 14;
  pop.style.bottom = '12px';
  pop.style.maxHeight = innerHeight - 24 + 'px';
  pop.style.overflowY = 'auto';
  if (S.data.settings.sidebarRight) { pop.style.right = edge + 'px'; pop.style.transformOrigin = '100% 100%'; }
  else pop.style.left = edge + 'px';
}

function dismissPop() {
  const layer = $('pop');
  const pop = layer.firstElementChild;
  layer.classList.remove('on');
  if (pop && !reduceMotion.matches) {
    const ghost = pop.cloneNode(true);
    ghost.classList.add('closing');
    ghost.removeAttribute('id');
    layer.after(ghost);
    ghost.style.position = 'fixed';
    ghost.style.zIndex = '25';
    setTimeout(() => ghost.remove(), 150);
  }
  layer.textContent = '';
  releaseOverlay(150);
}

function closePop() {
  if (!UI.pop) return;
  UI.pop = null;
  applyTheme();
  dismissPop();
}

function savePop() {
  const st = UI.pop;
  if (!st) return;
  post({ t: 'setTheme', theme: st.theme });
  const sp = currentSpace();
  if (sp) sp.theme = st.theme;
  UI.pop = null;
  dismissPop();
}

$('pop').addEventListener('click', (e) => {
  const st = UI.pop;
  if (!st) return;
  if (e.target === $('pop')) { closePop(); return; }
  const act = e.target.closest('[data-pop]')?.dataset.pop;
  if (act === 'cancel') return closePop();
  if (act === 'save') return savePop();
  if (act === 'second') {
    if (e.target.closest('input')) return;
    st.theme.secondary = st.theme.secondary ? null : shiftHue(st.theme.color, 40);
    drawThemePop();
    return;
  }
  const sw = e.target.closest('[data-color]');
  if (sw) { st.theme.color = sw.dataset.color; drawThemePop(); return; }
  const m = e.target.closest('[data-mode]');
  if (m) { st.theme.mode = m.dataset.mode; drawThemePop(); }
});

$('pop').addEventListener('input', (e) => {
  const st = UI.pop;
  if (!st) return;
  const id = e.target.id;
  if (id === 'th-intensity') { st.theme.intensity = Number(e.target.value) / 100; updatePreview(); }
  else if (id === 'th-custom') {
    st.theme.color = e.target.value;
    document.querySelectorAll('#themepop .swatch').forEach((s) => s.classList.toggle('on', s.classList.contains('custom')));
    updatePreview();
  } else if (id === 'th-second') {
    st.theme.secondary = e.target.value;
    e.target.parentElement.style.background = e.target.value;
    updatePreview();
  }
});

function toggleFolder(id, open) {
  const f = folderEls.get(id);
  if (!f) return;
  f.wrap.classList.toggle('open', open);
  post({ t: 'setFolderOpen', id, open });
}

document.addEventListener('click', (e) => {
  if (UI.suppressClick) { UI.suppressClick = false; e.stopPropagation(); return; }
  if (e.target.closest('#pop, #palette-wrap')) return;
  const btn = e.target.closest('[data-cmd]');
  if (btn) { cmd(btn.dataset.cmd); return; }
  const act = e.target.closest('[data-act]');
  const row = e.target.closest('.tab[data-id], .fav[data-id]');
  if (act && row) {
    const id = Number(row.dataset.id);
    if (act.dataset.act === 'close') post({ t: 'closeTab', id });
    else if (act.dataset.act === 'mute') cmd('muteTab', id);
    else if (act.dataset.act === 'reset') cmd('resetPinned', id);
    return;
  }
  const fhead = e.target.closest('.folder-head');
  if (fhead && e.detail <= 1) {
    const id = Number(fhead.dataset.folder);
    toggleFolder(id, !folderEls.get(id)?.wrap.classList.contains('open'));
  }
});

document.addEventListener('dblclick', (e) => {
  if (UI.renaming || e.target.closest('#pop, #palette-wrap')) return;
  const fhead = e.target.closest('.folder-head');
  if (!fhead) return;
  const id = Number(fhead.dataset.folder);
  toggleFolder(id, !folderEls.get(id)?.wrap.classList.contains('open'));
  startRename(id);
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

function hidePeek() {
  if (!document.body.classList.contains('peek')) return;
  document.body.classList.remove('peek');
  clearTimeout(UI.peekCard);
  UI.peekCard = setTimeout(() => { if (!document.body.classList.contains('peek')) document.body.classList.remove('peek-card'); }, 240);
  releaseOverlay(240);
}

$('peekzone').addEventListener('mouseenter', () => {
  clearTimeout(UI.peekOut);
  if (document.body.classList.contains('peek')) return;
  clearTimeout(UI.peekCard);
  setOverlay(true);
  document.body.classList.add('peek-card');
  document.body.offsetWidth;
  document.body.classList.add('peek');
});
$('sidebar').addEventListener('mouseenter', () => clearTimeout(UI.peekOut));
document.addEventListener('pointerdown', (e) => {
  if (document.body.classList.contains('peek') && !e.target.closest('#sidebar, #peekzone, #lib')) hidePeek();
}, true);
$('sidebar').addEventListener('mouseleave', () => {
  if (!document.body.classList.contains('peek') || UI.drag || UI.pop || UI.renaming || (window.libraryOpen && libraryOpen())) return;
  clearTimeout(UI.peekOut);
  UI.peekOut = setTimeout(hidePeek, 280);
});

let resizing = null;
$('resizer').addEventListener('mousedown', (e) => {
  resizing = { x: e.clientX, w: S.data.settings.sidebarWidth || 250, raf: 0 };
  e.preventDefault();
});
addEventListener('mousemove', (e) => {
  if (!resizing) return;
  const dx = (S.data.settings.sidebarRight ? -1 : 1) * (e.clientX - resizing.x);
  const w = Math.max(180, Math.min(480, resizing.w + dx));
  document.documentElement.style.setProperty('--sidebar', w + 'px');
  S.data.settings.sidebarWidth = w;
  if (!resizing.raf) resizing.raf = requestAnimationFrame(() => { if (resizing) resizing.raf = 0; post({ t: 'sidebarWidth', width: S.data.settings.sidebarWidth }); });
});
addEventListener('mouseup', () => {
  if (resizing) post({ t: 'sidebarWidth', width: S.data.settings.sidebarWidth });
  resizing = null;
});

document.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || UI.drag || UI.renaming) return;
  if (e.target.closest('[data-act], input, #pop, #palette-wrap')) return;
  const src = e.target.closest('.tab[data-id], .fav[data-id], .folder-head');
  if (!src) return;
  if (src.matches('[data-id]')) {
    const id = Number(src.dataset.id);
    if (S.win?.active !== id) post({ t: 'selectTab', id });
  }
  UI.drag = { src, x0: e.clientX, y0: e.clientY, active: false };
});

addEventListener('pointermove', (e) => {
  const d = UI.drag;
  if (!d) return;
  if (!d.active) {
    if (Math.hypot(e.clientX - d.x0, e.clientY - d.y0) < 5) return;
    startDrag(e);
  }
  d.x = e.clientX;
  d.y = e.clientY;
  moveDrag();
});

addEventListener('pointerup', () => {
  const d = UI.drag;
  if (!d) return;
  if (!d.active) { UI.drag = null; return; }
  UI.suppressClick = true;
  setTimeout(() => { UI.suppressClick = false; }, 0);
  endDrag(false);
});

addEventListener('pointercancel', () => { if (UI.drag?.active) endDrag(true); else UI.drag = null; });

function makePlaceholder(grid) {
  const p = mk('div', grid ? 'fav placeholder' : 'tab placeholder');
  p.dataset.ph = '';
  return p;
}

function startDrag(e) {
  const d = UI.drag;
  d.active = true;
  const src = d.src;
  d.kind = src.matches('.folder-head') ? 'folder' : src.matches('.fav') ? 'fav' : 'tab';
  d.id = Number(d.kind === 'folder' ? src.dataset.folder : src.dataset.id);
  d.private = d.kind === 'tab' && !!S.data.tabs[d.id]?.private;
  document.body.classList.add('dragging');
  clearTimeout(UI.peekOut);
  const r = src.getBoundingClientRect();
  d.ox = d.ox0 = e.clientX - r.left;
  d.oy = d.oy0 = e.clientY - r.top;
  const ghost = src.cloneNode(true);
  ghost.classList.add('ghost');
  ghost.classList.remove('active', 'drop-into', 'enter');
  Object.assign(ghost.style, { width: r.width + 'px', height: r.height + 'px', left: r.left + 'px', top: r.top + 'px', display: '', transform: '', transition: '', transformOrigin: `${d.ox}px ${d.oy}px` });
  document.body.appendChild(ghost);
  d.ghost = ghost;
  d.overlay = !S.overlayLocal;
  if (d.overlay) setOverlay(true);
  d.moving = d.kind === 'folder' ? src.parentElement : src;
  d.ph = makePlaceholder(d.kind === 'fav');
  d.moving.before(d.ph);
  d.moving.style.display = 'none';
  d.target = { type: d.kind === 'fav' ? 'grid' : 'list', container: d.ph.parentElement };
  d.scroll = requestAnimationFrame(autoScroll);
}

function logicalChildren(container) {
  return [...container.children].filter((c) => c.dataset.ph === undefined && c.style.display !== 'none' && !c.classList.contains('ghost'));
}

function hitTest(x, y) {
  const d = UI.drag;
  const sidebar = $('sidebar').getBoundingClientRect();
  if (x < sidebar.left - 30 || x > sidebar.right + 30) return d.target;
  const favs = $('favorites');
  const fr = favs.getBoundingClientRect();
  const hasFav = favs.children.length > 0;
  const zoneTop = hasFav ? fr.top - 4 : $('urlbar').getBoundingClientRect().bottom - 8;
  const zoneBottom = hasFav ? fr.bottom + 4 : SB.track.getBoundingClientRect().top + 2;
  if ((d.kind === 'tab' || d.kind === 'fav') && !d.private && y >= zoneTop && y <= zoneBottom) {
    const tiles = logicalChildren(favs);
    let index = tiles.length;
    for (let i = 0; i < tiles.length; i++) {
      const t = tiles[i];
      const top = fr.top + t.offsetTop, left = fr.left + t.offsetLeft;
      if (y < top + t.offsetHeight + 4 && (x < left + t.offsetWidth / 2 || y < top - 4)) { index = i; break; }
    }
    return { type: 'grid', container: favs, index };
  }
  if (d.kind === 'fav' && y < fr.bottom + 6 && fr.height) return d.target;
  const pr = SB.track.getBoundingClientRect();
  const py = y - pr.top + SB.track.scrollTop;
  const divMid = SB.divider.offsetTop + SB.divider.offsetHeight / 2;
  if ((py >= divMid || d.private) && d.kind !== 'folder') {
    const rows = logicalChildren(SB.unpinned);
    let index = rows.length;
    for (let i = 0; i < rows.length; i++) if (py < rows[i].offsetTop + rows[i].offsetHeight / 2) { index = i; break; }
    return { type: 'list', container: SB.unpinned, index };
  }
  const entries = [];
  const walk = (container) => {
    logicalChildren(container).forEach((c, i) => {
      if (c.classList.contains('folder')) {
        const f = folderEls.get(Number(c.dataset.folder));
        if (!f) return;
        entries.push({ el: f.head, folder: f, container, index: i });
        if (c.classList.contains('open')) walk(f.kids);
      } else if (c.dataset.id) entries.push({ el: c, container, index: i });
    });
  };
  walk(SB.pinned);
  for (const en of entries) {
    const top = en.el.offsetTop, h = en.el.offsetHeight;
    if (py >= top + h) continue;
    const rel = (py - top) / h;
    if (en.folder) {
      const open = en.folder.wrap.classList.contains('open');
      if (open && rel >= 0.5) return { type: 'list', container: en.folder.kids, index: 0 };
      if (!open && rel >= 0.28 && rel <= 0.72) return { type: 'into', el: en.el, folder: en.folder, container: en.folder.kids, index: Infinity };
      return { type: 'list', container: en.container, index: rel < 0.5 ? en.index : en.index + 1 };
    }
    return { type: 'list', container: en.container, index: rel < 0.5 ? en.index : en.index + 1 };
  }
  return { type: 'list', container: SB.pinned, index: logicalChildren(SB.pinned).length };
}

function sameTarget(a, b) {
  return a && b && a.type === b.type && a.container === b.container && a.index === b.index && a.el === b.el;
}

function flipEls() {
  return [...document.querySelectorAll(FLIP_SEL)].filter((el) => el.dataset.ph === undefined && !el.classList.contains('ghost'));
}

function flip(mutate) {
  const els = flipEls();
  const first = els.map((el) => el.getBoundingClientRect());
  mutate();
  layoutFavorites();
  for (const el of els) { el.style.transition = 'none'; el.style.transform = ''; }
  const moved = [];
  els.forEach((el, i) => {
    const a = first[i];
    if (!a.width) return;
    const b = el.getBoundingClientRect();
    const dx = a.left - b.left, dy = a.top - b.top;
    if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) { el.style.transform = `translate(${dx}px, ${dy}px)`; moved.push(el); }
  });
  document.body.offsetWidth;
  for (const el of moved) { el.style.transition = 'transform 0.2s var(--ease)'; el.style.transform = ''; }
}

function clearHighlights() {
  document.querySelectorAll('.drop-into').forEach((n) => n.classList.remove('drop-into'));
}

function applyTarget(t) {
  const d = UI.drag;
  if (sameTarget(t, d.target)) return;
  d.target = t;
  clearHighlights();
  if (t.type === 'into') {
    t.el.classList.add('drop-into');
    flip(() => d.ph.remove());
    return;
  }
  const grid = t.type === 'grid';
  if (d.kind === 'tab') {
    d.ghost.classList.toggle('as-tile', grid);
    d.ox = grid ? 28 : d.ox0;
    d.oy = grid ? 24 : d.oy0;
    d.ghost.style.left = d.x - d.ox + 'px';
    d.ghost.style.top = d.y - d.oy + 'px';
  }
  flip(() => {
    if (d.ph.classList.contains('fav') !== grid) { d.ph.remove(); d.ph = makePlaceholder(grid); }
    const kids = logicalChildren(t.container);
    t.container.insertBefore(d.ph, kids[t.index] || null);
  });
}

function moveDrag() {
  const d = UI.drag;
  d.ghost.style.left = d.x - d.ox + 'px';
  d.ghost.style.top = d.y - d.oy + 'px';
  applyTarget(hitTest(d.x, d.y));
}

function autoScroll() {
  const d = UI.drag;
  if (!d?.active) return;
  if (d.y != null) {
    const r = SB.track.getBoundingClientRect();
    const edge = 36;
    const v = d.y < r.top + edge && d.y > r.top - 20 ? -(r.top + edge - d.y) / 3 : d.y > r.bottom - edge && d.y < r.bottom + 40 ? (d.y - (r.bottom - edge)) / 3 : 0;
    if (v) {
      SB.track.scrollTop += v;
      applyTarget(hitTest(d.x, d.y));
    }
  }
  d.scroll = requestAnimationFrame(autoScroll);
}

function containerLoc(container) {
  if (container.id === 'favorites') return { in: 'favorites' };
  const c = JSON.parse(container.dataset.container);
  return c.in === 'unpinned' ? { in: 'unpinned', space: c.space } : { in: 'pinned', space: c.space, folder: c.folder };
}

function domIndex(container, el) {
  let i = 0;
  for (const c of container.children) {
    if (c === el) return i;
    if (c.dataset.ph === undefined && !c.classList.contains('ghost')) i++;
  }
  return i;
}

function endDrag(cancel) {
  const d = UI.drag;
  cancelAnimationFrame(d.scroll);
  clearHighlights();
  document.body.classList.remove('dragging');
  const t = d.target;
  let sent = false;
  if (!cancel && t) {
    if (t.type === 'into') {
      if (d.kind === 'folder') post({ t: 'moveFolder', id: d.id, parent: Number(t.folder.wrap.dataset.folder), index: 1e6 });
      else post({ t: 'moveTab', id: d.id, to: { ...containerLoc(t.container), index: 1e6 } });
      sent = true;
    } else if (d.ph.parentElement) {
      const container = d.ph.parentElement;
      const index = domIndex(container, d.ph);
      const loc = containerLoc(container);
      if (d.kind === 'folder') {
        if (loc.in === 'pinned') post({ t: 'moveFolder', id: d.id, parent: loc.folder, index });
      } else {
        post({ t: 'moveTab', id: d.id, to: { ...loc, index } });
      }
      sent = true;
    }
  }
  const ghost = d.ghost;
  const ph = d.ph;
  const sameKind = ph.parentElement && (ph.classList.contains('fav') === (d.kind === 'fav'));
  if (!cancel && sent && sameKind) {
    const r = ph.getBoundingClientRect();
    ghost.style.animation = 'none';
    ghost.style.transition = 'left 0.18s var(--ease), top 0.18s var(--ease), transform 0.18s var(--ease), box-shadow 0.18s, opacity 0.18s';
    ghost.style.left = r.left + 'px';
    ghost.style.top = r.top + 'px';
    ghost.style.transform = 'scale(1)';
    ghost.style.boxShadow = 'none';
    ph.replaceWith(d.moving);
    d.moving.style.visibility = 'hidden';
    d.moving.style.display = '';
    setTimeout(() => { ghost.remove(); d.moving.style.visibility = ''; }, 180);
  } else {
    ghost.style.animation = 'none';
    ghost.style.transition = 'opacity 0.15s, transform 0.15s';
    ghost.style.opacity = '0';
    ghost.style.transform = 'scale(0.94)';
    setTimeout(() => ghost.remove(), 160);
    ph.remove();
    if (cancel || !sent || d.kind === 'folder') d.moving.style.display = '';
  }
  UI.drag = null;
  if (d.overlay) releaseOverlay();
  if (document.body.classList.contains('peek') && !$('sidebar').matches(':hover')) UI.peekOut = setTimeout(hidePeek, 280);
  const els = flipEls();
  setTimeout(() => { for (const el of els) { el.style.transition = ''; el.style.transform = ''; } }, 220);
  if (UI.deferred || cancel) render();
}

document.addEventListener('contextmenu', (e) => {
  if (e.target.closest('input, textarea')) return;
  e.preventDefault();
  if (!e.target.closest('#sidebar')) return;
  const row = e.target.closest('.tab[data-id], .fav[data-id]');
  const folder = e.target.closest('.folder-head');
  const target = row ? { kind: 'tab', id: Number(row.dataset.id) }
    : folder ? { kind: 'folder', id: Number(folder.dataset.folder) }
    : { kind: 'sidebar' };
  post({ t: 'contextMenu', target, x: e.clientX, y: e.clientY });
});

document.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape') return;
  if (UI.drag?.active) { endDrag(true); return; }
  if (UI.pop) { closePop(); return; }
  hidePeek();
});

addEventListener('resize', () => {
  layoutFrame();
  sendDragRects();
  if (UI.pop) placePop($('pop').firstElementChild);
});
