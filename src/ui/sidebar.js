'use strict';

const tabEls = new Map();
const favEls = new Map();
const folderEls = new Map();
const panelEls = new Map();
const dotEls = new Map();
const UI = { drag: null, deferred: false, idx: 0, railReady: false, wheel: null, renaming: null, pendingRename: null, pop: null, suppressClick: false };

const mk = (tag, cls) => { const e = document.createElement(tag); if (cls) e.className = cls; return e; };

function sync(parent, els) {
  let cur = parent.firstChild;
  for (const el of els) {
    if (el === cur) cur = cur.nextSibling;
    else parent.insertBefore(el, cur);
  }
  while (cur) { const n = cur.nextSibling; cur.remove(); cur = n; }
}

const visibleSpaces = () => S.data.spaces.filter((s) => (S.win.kind !== 'normal' ? s.id === S.win.space : !s.ephemeral));

function releaseOverlay() {
  if (S.palette || UI.pop || UI.renaming || document.body.classList.contains('peek') || (window.extrasBusy && extrasBusy()) || (window.libraryOpen && libraryOpen())) return;
  setOverlay(false);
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
  el.className = 'tab' + (active ? ' active' : '') + (t.loaded ? '' : ' unloaded') + (t.audio ? ' playing' : '') + (t.muted ? ' muted' : '') + (split ? ' split-member' : '') + (drifted ? ' drifted' : '');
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
  el.className = 'fav' + (S.win?.active === id ? ' active' : '') + (t.loaded ? '' : ' unloaded');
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
  if (f.head._sig !== sig && !(UI.renaming?.kind === 'folder' && UI.renaming.id === n.id)) {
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

function panelFor(sp, seen) {
  let p = panelEls.get(sp.id);
  if (!p) {
    const panel = mk('section', 'space');
    panel.dataset.space = sp.id;
    const head = mk('div', 'space-head');
    head.dataset.spaceHead = sp.id;
    const pinned = mk('div', 'list pinned');
    pinned.dataset.container = JSON.stringify({ in: 'pinned', space: sp.id, folder: null });
    const divider = mk('div', 'divider');
    divider.innerHTML = `<span class="line"></span><button data-cmd="clearUnpinned" title="Archive Today’s Tabs (⇧⌘K)">${ICONS.arrowDown}Clear</button>`;
    const nt = mk('div', 'tab newtab');
    nt.dataset.cmd = 'newTab';
    nt.innerHTML = `<span class="ico">${ICONS.plus}</span><span class="title">New Tab</span>`;
    const unpinned = mk('div', 'list unpinned');
    unpinned.dataset.container = JSON.stringify({ in: 'unpinned', space: sp.id });
    const filler = mk('div', 'filler');
    filler.dataset.drag = '';
    panel.append(head, pinned, divider, nt, unpinned, filler);
    p = { panel, head, pinned, divider, unpinned };
    panelEls.set(sp.id, p);
  }
  const icon = spaceIconHTML(sp);
  const sig = icon + '|' + sp.name;
  if (p.head._sig !== sig && !(UI.renaming?.kind === 'space' && UI.renaming.id === sp.id)) {
    p.head._sig = sig;
    p.head.innerHTML = (icon ? `<span class="space-icon">${icon}</span>` : '') + `<span class="name">${esc(sp.name)}</span><button class="icon-btn" data-space-menu="${sp.id}" title="Space Options">${ICONS.dots}</button>`;
  }
  p.divider.querySelector('button').style.display = sp.unpinned.length ? '' : 'none';
  sync(p.pinned, buildNodes(sp.pinned, sp.id, null, seen));
  sync(p.unpinned, sp.unpinned.map((id) => tabRow(id, { pinned: false })).filter(Boolean));
  return p.panel;
}

function layoutFavorites() {
  const favs = $('favorites');
  const n = favs.children.length;
  const max = Math.max(3, Math.floor(((S.data.settings.sidebarWidth || 250) - 14) / 62));
  favs.style.gridTemplateColumns = `repeat(${Math.max(1, Math.min(n, max))}, minmax(0, 1fr))`;
}

function setRail(idx, animate, dx = 0) {
  const rail = $('rail');
  rail.classList.toggle('snap', !!animate);
  rail.style.willChange = dx ? 'transform' : '';
  rail.style.transform = `translateX(calc(${-idx * 100}% + ${dx}px))`;
}

function swiping() {
  return UI.wheel && UI.wheel.axis === 'x' && !UI.wheel.done;
}

function renderTop() {
  const active = S.data.tabs[S.win?.active];
  $('urltext').textContent = active ? displayUrl(active.url) || tabTitle(active) : '';
  $('btn-back').disabled = !active?.back;
  $('btn-forward').disabled = !active?.forward;
  const prog = $('progress');
  prog.classList.toggle('on', !!active?.loading);
  prog.style.width = active?.loading ? Math.max(8, (active.progress || 0) * 100) + '%' : '100%';
}

function renderDots(spaces) {
  const dots = $('spacedots');
  if (S.win.kind !== 'normal') { sync(dots, []); return; }
  const els = spaces.map((sp) => {
    let d = dotEls.get(sp.id);
    if (!d) {
      d = mk('button', 'space-dot');
      d.dataset.switch = sp.id;
      dotEls.set(sp.id, d);
    }
    d.classList.toggle('active', sp.id === S.win.space);
    const html = spaceIconHTML(sp) || '<span class="dot"></span>';
    if (d._sig !== html) { d._sig = html; d.innerHTML = html; }
    d.title = sp.name;
    return d;
  });
  sync(dots, els);
  for (const id of dotEls.keys()) if (!spaces.some((s) => s.id === id)) dotEls.delete(id);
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

  const favs = S.data.favorites.map(favTile).filter(Boolean);
  sync($('favorites'), favs);
  layoutFavorites();

  const spaces = visibleSpaces();
  const seen = new Set();
  sync($('rail'), spaces.map((sp) => panelFor(sp, seen)));
  for (const id of panelEls.keys()) if (!spaces.some((s) => s.id === id)) panelEls.delete(id);
  for (const id of folderEls.keys()) if (!seen.has(id)) folderEls.delete(id);
  for (const id of tabEls.keys()) if (!S.data.tabs[id]) tabEls.delete(id);
  for (const id of favEls.keys()) if (!S.data.favorites.includes(id)) favEls.delete(id);

  const idx = Math.max(0, spaces.findIndex((s) => s.id === S.win.space));
  if (!swiping()) {
    UI.idx = idx;
    setRail(idx, UI.railReady);
    UI.railReady = true;
  }
  renderDots(spaces);
  if (UI.pendingRename != null && folderEls.has(UI.pendingRename)) {
    const id = UI.pendingRename;
    UI.pendingRename = null;
    startRename('folder', id);
  }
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

function localSwitch(id, from = 1) {
  const spaces = visibleSpaces();
  const i = spaces.findIndex((s) => s.id === id);
  if (i < 0) return;
  if (id !== S.win.space) {
    S.win.space = id;
    S.bgFrom = from;
    applyTheme(UI.pop?.theme);
    post({ t: 'switchSpace', id });
  } else {
    cancelPreviewBg();
  }
  UI.idx = i;
  setRail(i, true);
  renderDots(spaces);
}

function onWheel(e) {
  if (UI.drag || !S.win || S.win.kind !== 'normal') return;
  const now = performance.now();
  if (!UI.wheel || now - UI.wheel.last > 160) {
    UI.wheel = { axis: Math.abs(e.deltaX) > Math.abs(e.deltaY) ? 'x' : 'y', last: now, dx: 0, done: false };
  }
  const w = UI.wheel;
  w.last = now;
  if (w.axis !== 'x') return;
  e.preventDefault();
  if (w.done) return;
  const spaces = visibleSpaces();
  const W = $('track').clientWidth || 1;
  w.dx -= e.deltaX;
  const dir = w.dx < 0 ? 1 : -1;
  const next = spaces[UI.idx + dir];
  const dx = next ? w.dx : Math.sign(w.dx) * Math.min(W * 0.2, Math.abs(w.dx) * 0.28);
  setRail(UI.idx, false, dx);
  w.p = Math.min(1, Math.abs(dx) / W);
  if (next) previewBg(next.theme, w.p);
  if (next && Math.abs(w.dx) > W * 0.5) {
    w.done = true;
    localSwitch(next.id, 1 - w.p);
    return;
  }
  clearTimeout(w.timer);
  w.timer = setTimeout(endSwipe, 90);
}

function endSwipe() {
  const w = UI.wheel;
  if (!w || w.axis !== 'x' || w.done) return;
  w.done = true;
  const spaces = visibleSpaces();
  const W = $('track').clientWidth || 1;
  const next = spaces[UI.idx + (w.dx < 0 ? 1 : -1)];
  if (next && Math.abs(w.dx) > W * 0.16) localSwitch(next.id, 1 - (w.p || 0));
  else localSwitch(S.win.space);
}

$('track').addEventListener('wheel', onWheel, { passive: false });
$('rail').addEventListener('transitionend', (e) => { if (e.target === $('rail')) sendDragRects(); });

function startRename(kind, id) {
  finishRename(true);
  let holder, value;
  if (kind === 'folder') {
    const f = folderEls.get(id);
    if (!f) return;
    holder = f.head.querySelector('.title');
    value = f.name;
    if (Number(f.head.dataset.space) !== S.win.space) localSwitch(Number(f.head.dataset.space));
  } else {
    const p = panelEls.get(id);
    if (!p) return;
    holder = p.head.querySelector('.name');
    value = S.data.spaces.find((s) => s.id === id)?.name || '';
  }
  if (!holder) return;
  const input = mk('input');
  input.type = 'text';
  input.value = value;
  input.spellcheck = false;
  holder.style.display = 'none';
  holder.after(input);
  UI.renaming = { kind, id, input, holder, value };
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
    if (r.kind === 'folder') post({ t: 'setFolderName', id: r.id, name });
    else post({ t: 'updateSpace', id: r.id, name });
  }
  r.input.remove();
  r.holder.style.display = '';
  if (r.kind === 'folder') { const f = folderEls.get(r.id); if (f) f.head._sig = ''; }
  else { const p = panelEls.get(r.id); if (p) p.head._sig = ''; }
  releaseOverlay();
}

function sidebarMessage(msg) {
  const id = msg.id;
  switch (msg.action) {
    case 'newSpace': openSpacePop('new'); break;
    case 'editSpace': openSpacePop('edit', id); break;
    case 'renameSpace':
      if (id === S.win.space && S.win.sidebarVisible) startRename('space', id);
      else openSpacePop('edit', id);
      break;
    case 'deleteSpace': openDeletePop(id); break;
    case 'renameFolder':
      if (folderEls.has(id)) startRename('folder', id);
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

function iconPreview(icon) {
  if (!icon) return ICONS.plus;
  return icon.startsWith('svg:') ? glyph(icon.slice(4)) : esc(icon);
}

function openSpacePop(mode, id) {
  finishRename(true);
  const space = mode === 'edit' ? S.data.spaces.find((s) => s.id === (id ?? S.win.space)) : null;
  if (mode === 'edit' && !space) return;
  const used = new Set(S.data.spaces.map((s) => s.theme?.color));
  const fresh = PRESETS.find((c) => !used.has(c)) || PRESETS[0];
  UI.pop = {
    kind: 'space',
    mode,
    id: space?.id,
    name: space?.name || '',
    icon: space?.icon || '',
    theme: { color: fresh, secondary: null, mode: 'auto', intensity: 0.6, ...(space?.theme || {}) },
    profile: space?.profile ?? S.data.profiles[0]?.id,
    newProfile: '',
    glyphs: false,
  };
  setOverlay(true);
  drawSpacePop();
  applyTheme(UI.pop.theme);
  setTimeout(() => $('sp-name')?.focus(), 0);
}

function drawSpacePop() {
  const st = UI.pop;
  const th = st.theme;
  const layer = $('pop');
  const profiles = S.data.profiles.map((p) => `<option value="${p.id}"${p.id === st.profile ? ' selected' : ''}>${esc(p.name)}</option>`).join('');
  const glyphs = st.glyphs
    ? `<div class="glyphs">${Object.keys(GLYPHS).map((g) => `<button data-glyph="${g}" class="${st.icon === 'svg:' + g ? 'on' : ''}" title="${g}">${glyph(g)}</button>`).join('')}</div>`
    : '';
  const swatches = PRESETS.map((c) => `<button class="swatch${th.color === c ? ' on' : ''}" data-color="${c}" style="background:${c}"></button>`).join('') +
    `<label class="swatch custom${PRESETS.includes(th.color) ? '' : ' on'}" title="Custom Color"><input type="color" id="sp-custom" value="${th.color}"></label>`;
  const secondary = th.secondary || shiftHue(th.color, 40);
  layer.innerHTML = `<div class="pop" id="spacepop">
    <h3>${st.mode === 'new' ? 'New Space' : 'Edit Space'}</h3>
    <div class="row">
      <button class="icon-pick${st.glyphs ? ' on' : ''}" data-pop="glyphs" title="Choose Icon">${iconPreview(st.icon)}</button>
      <input type="text" id="sp-name" placeholder="Space name" maxlength="40" value="${esc(st.name)}">
    </div>
    ${st.glyphs ? `<div class="row"><input type="text" id="sp-icon" placeholder="Or type a letter or emoji" maxlength="4" value="${st.icon.startsWith('svg:') ? '' : esc(st.icon)}"><button class="btn" data-pop="noicon">None</button></div>` : ''}
    ${glyphs}
    <div class="label">Color</div>
    <div class="swatches" style="grid-template-columns:repeat(${PRESETS.length + 1},1fr)">${swatches}</div>
    <div class="second">
      <button class="toggle" data-pop="second" title="${th.secondary ? 'Remove' : 'Add'} Gradient">
        <span class="chip" style="background:${th.secondary ? secondary : 'transparent'};${th.secondary ? '' : 'box-shadow:inset 0 0 0 1.5px currentColor;opacity:.5'}">${th.secondary ? `<input type="color" id="sp-second" value="${secondary}">` : ''}</span>
        ${th.secondary ? 'Gradient' : 'Add gradient'}
      </button>
      <div class="preview" id="sp-preview"></div>
    </div>
    <div class="label">Intensity <span id="sp-int-label">${Math.round((th.intensity ?? 0.6) * 100)}%</span></div>
    <input type="range" id="sp-intensity" min="0" max="100" value="${Math.round((th.intensity ?? 0.6) * 100)}">
    <div class="seg">${MODES.map(([m, label]) => `<button data-mode="${m}" class="${(th.mode || 'auto') === m ? 'on' : ''}">${ICONS[m === 'auto' ? 'auto' : m === 'light' ? 'sun' : 'moon']}${label}</button>`).join('')}</div>
    <div class="label">Profile</div>
    <div class="row"><select id="sp-profile">${profiles}<option value="new"${st.profile === 'new' ? ' selected' : ''}>New Profile…</option></select></div>
    ${st.profile === 'new' ? `<div class="row"><input type="text" id="sp-newprofile" placeholder="Profile name" value="${esc(st.newProfile)}"></div>` : ''}
    <div class="actions"><button class="btn" data-pop="cancel">Cancel</button><button class="btn primary" data-pop="save">${st.mode === 'new' ? 'Create Space' : 'Done'}</button></div>
  </div>`;
  layer.classList.add('on');
  placePop($('spacepop'), 'side');
  updatePreview();
}

function updatePreview() {
  const st = UI.pop;
  if (!st || st.kind !== 'space') return;
  const th = st.theme;
  const pv = $('sp-preview');
  if (pv) pv.style.background = themeColors({ ...th, mode: themeIsDark(th) ? 'dark' : 'light' }).bg;
  const range = $('sp-intensity');
  if (range) range.style.setProperty('--track', `linear-gradient(90deg, ${themeIsDark(th) ? '#2a2b2f' : '#ececee'}, ${th.color})`);
  const label = $('sp-int-label');
  if (label) label.textContent = Math.round((th.intensity ?? 0.6) * 100) + '%';
  applyTheme(th);
}

function placePop(pop, anchor) {
  if (!pop || !S.win) return;
  const [x, y, w, h] = S.win.content;
  if (anchor === 'center') {
    pop.style.left = Math.round(x + w / 2 - pop.offsetWidth / 2) + 'px';
    pop.style.top = Math.round(y + Math.min(h * 0.25, 180)) + 'px';
    pop.style.transformOrigin = '50% 0';
    return;
  }
  const sw = S.data.settings.sidebarWidth || 250;
  const docked = S.win.sidebarVisible || document.body.classList.contains('peek');
  const edge = docked ? sw + 2 : 14;
  pop.style.bottom = '12px';
  pop.style.maxHeight = innerHeight - 24 + 'px';
  pop.style.overflowY = 'auto';
  if (S.data.settings.sidebarRight) { pop.style.right = edge + 'px'; pop.style.transformOrigin = '100% 100%'; }
  else pop.style.left = edge + 'px';
}

function closePop() {
  if (!UI.pop) return;
  UI.pop = null;
  const layer = $('pop');
  layer.classList.remove('on');
  layer.textContent = '';
  applyTheme();
  releaseOverlay();
}

function savePop() {
  const st = UI.pop;
  if (!st) return;
  if (st.kind === 'delete') {
    post({ t: 'deleteSpace', id: st.id });
    closePop();
    return;
  }
  const name = ($('sp-name')?.value || st.name).trim();
  const msg = { name, icon: st.icon, theme: st.theme };
  if (st.profile === 'new') msg.newProfile = (st.newProfile || name || 'Profile').trim();
  else msg.profile = Number(st.profile);
  if (st.mode === 'new') post({ t: 'createSpace', ...msg, name: name || 'Untitled' });
  else post({ t: 'updateSpace', id: st.id, ...msg });
  if (st.mode === 'edit') {
    const sp = S.data.spaces.find((s) => s.id === st.id);
    if (sp) Object.assign(sp, { name: name || sp.name, icon: st.icon, theme: st.theme });
  }
  UI.pop = null;
  closePopSilently();
}

function closePopSilently() {
  const layer = $('pop');
  layer.classList.remove('on');
  layer.textContent = '';
  releaseOverlay();
}

function openDeletePop(id) {
  const sp = S.data.spaces.find((s) => s.id === id);
  if (!sp || S.data.spaces.length < 2) return;
  finishRename(true);
  const count = collectTabIds(sp.pinned).length + sp.unpinned.length;
  UI.pop = { kind: 'delete', id };
  setOverlay(true);
  const layer = $('pop');
  layer.innerHTML = `<div class="pop" id="delpop">
    <h3>Delete “${esc(sp.name)}”?</h3>
    <p>${count ? `Its ${count} tab${count === 1 ? '' : 's'} will be moved to the archive.` : 'This space has no tabs.'} This can’t be undone.</p>
    <div class="actions"><button class="btn" data-pop="cancel">Cancel</button><button class="btn danger" data-pop="save">Delete Space</button></div>
  </div>`;
  layer.classList.add('on');
  placePop($('delpop'), 'center');
  setTimeout(() => layer.querySelector('.danger')?.focus(), 0);
}

$('pop').addEventListener('click', (e) => {
  const st = UI.pop;
  if (!st) return;
  if (e.target === $('pop')) { closePop(); return; }
  const act = e.target.closest('[data-pop]')?.dataset.pop;
  if (act === 'cancel') return closePop();
  if (act === 'save') return savePop();
  if (st.kind !== 'space') return;
  st.name = $('sp-name')?.value ?? st.name;
  if (act === 'glyphs') { st.glyphs = !st.glyphs; drawSpacePop(); return; }
  if (act === 'noicon') { st.icon = ''; drawSpacePop(); return; }
  if (act === 'second') {
    if (e.target.closest('input')) return;
    st.theme.secondary = st.theme.secondary ? null : shiftHue(st.theme.color, 40);
    drawSpacePop();
    return;
  }
  const g = e.target.closest('[data-glyph]');
  if (g) { st.icon = 'svg:' + g.dataset.glyph; drawSpacePop(); return; }
  const sw = e.target.closest('[data-color]');
  if (sw) { st.theme.color = sw.dataset.color; drawSpacePop(); return; }
  const m = e.target.closest('[data-mode]');
  if (m) { st.theme.mode = m.dataset.mode; drawSpacePop(); }
});

$('pop').addEventListener('input', (e) => {
  const st = UI.pop;
  if (!st || st.kind !== 'space') return;
  const id = e.target.id;
  if (id === 'sp-name') st.name = e.target.value;
  else if (id === 'sp-icon') {
    st.icon = [...e.target.value.trim()].slice(0, 2).join('');
    const pick = document.querySelector('#spacepop .icon-pick');
    if (pick) pick.innerHTML = iconPreview(st.icon);
  } else if (id === 'sp-intensity') { st.theme.intensity = Number(e.target.value) / 100; updatePreview(); }
  else if (id === 'sp-custom') {
    st.theme.color = e.target.value;
    document.querySelectorAll('#spacepop .swatch').forEach((s) => s.classList.toggle('on', s.classList.contains('custom')));
    updatePreview();
  } else if (id === 'sp-second') {
    st.theme.secondary = e.target.value;
    e.target.parentElement.style.background = e.target.value;
    updatePreview();
  } else if (id === 'sp-newprofile') st.newProfile = e.target.value;
});

$('pop').addEventListener('change', (e) => {
  const st = UI.pop;
  if (!st || st.kind !== 'space' || e.target.id !== 'sp-profile') return;
  st.name = $('sp-name')?.value ?? st.name;
  st.profile = e.target.value === 'new' ? 'new' : Number(e.target.value);
  drawSpacePop();
  if (st.profile === 'new') $('sp-newprofile')?.focus();
});

$('pop').addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.tagName === 'INPUT' && e.target.type === 'text') { e.preventDefault(); savePop(); }
});

document.addEventListener('click', (e) => {
  if (UI.suppressClick) { UI.suppressClick = false; e.stopPropagation(); return; }
  if (e.target.closest('#pop, #palette-wrap')) return;
  const menuBtn = e.target.closest('[data-space-menu]');
  if (menuBtn) {
    const r = menuBtn.getBoundingClientRect();
    post({ t: 'contextMenu', target: { kind: 'space', id: Number(menuBtn.dataset.spaceMenu) }, x: r.left, y: r.bottom + 4 });
    return;
  }
  const btn = e.target.closest('[data-cmd]');
  if (btn) {
    if (btn.dataset.cmd === 'newSpace') openSpacePop('new');
    else cmd(btn.dataset.cmd);
    return;
  }
  const sw = e.target.closest('[data-switch]');
  if (sw) { localSwitch(Number(sw.dataset.switch)); return; }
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
    const f = folderEls.get(id);
    const open = !f.wrap.classList.contains('open');
    f.wrap.classList.toggle('open', open);
    post({ t: 'setFolderOpen', id, open });
  }
});

document.addEventListener('dblclick', (e) => {
  if (UI.renaming || e.target.closest('#pop, #palette-wrap')) return;
  const fhead = e.target.closest('.folder-head');
  if (fhead) {
    const id = Number(fhead.dataset.folder);
    const f = folderEls.get(id);
    if (f) { f.wrap.classList.toggle('open'); post({ t: 'setFolderOpen', id, open: f.wrap.classList.contains('open') }); }
    startRename('folder', id);
    return;
  }
  const head = e.target.closest('.space-head');
  if (head && !e.target.closest('button')) startRename('space', Number(head.dataset.spaceHead));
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
  releaseOverlay();
}

$('peekzone').addEventListener('mouseenter', () => {
  clearTimeout(UI.peekOut);
  if (document.body.classList.contains('peek')) return;
  document.body.classList.add('peek');
  setOverlay(true);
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
  if (e.target.closest('[data-act], input, #pop, #palette-wrap, [data-space-menu]')) return;
  const src = e.target.closest('.tab[data-id], .fav[data-id], .folder-head, .space-dot[data-switch]');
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
  d.kind = src.matches('.space-dot') ? 'space' : src.matches('.folder-head') ? 'folder' : src.matches('.fav') ? 'fav' : 'tab';
  d.id = Number(d.kind === 'folder' ? src.dataset.folder : d.kind === 'space' ? src.dataset.switch : src.dataset.id);
  document.body.classList.add('dragging');
  clearTimeout(UI.peekOut);
  if (d.kind === 'space') { src.style.opacity = '1'; return; }
  const r = src.getBoundingClientRect();
  d.ox = d.ox0 = e.clientX - r.left;
  d.oy = d.oy0 = e.clientY - r.top;
  const ghost = src.cloneNode(true);
  ghost.classList.add('ghost');
  ghost.classList.remove('active', 'drop-into');
  Object.assign(ghost.style, { width: r.width + 'px', height: r.height + 'px', left: r.left + 'px', top: r.top + 'px', display: '', transformOrigin: `${d.ox}px ${d.oy}px` });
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

function currentPanel() {
  const sp = visibleSpaces()[UI.idx];
  return sp && panelEls.get(sp.id);
}

function hitTest(x, y) {
  const d = UI.drag;
  const hit = document.elementFromPoint(x, y);
  const dot = hit?.closest('.space-dot[data-switch]');
  if (dot && (d.kind === 'tab' || d.kind === 'folder')) return { type: 'dot', el: dot, space: Number(dot.dataset.switch) };
  const sidebar = $('sidebar').getBoundingClientRect();
  if (x < sidebar.left - 30 || x > sidebar.right + 30) return d.target;
  const favs = $('favorites');
  const fr = favs.getBoundingClientRect();
  const hasFav = favs.children.length > 0;
  const zoneTop = hasFav ? fr.top - 4 : $('urlbar').getBoundingClientRect().bottom - 8;
  const zoneBottom = hasFav ? fr.bottom + 4 : $('track').getBoundingClientRect().top + 2;
  if ((d.kind === 'tab' || d.kind === 'fav') && y >= zoneTop && y <= zoneBottom) {
    const tiles = logicalChildren(favs);
    let index = tiles.length;
    for (let i = 0; i < tiles.length; i++) {
      const t = tiles[i];
      const top = fr.top + t.offsetTop, left = fr.left + t.offsetLeft;
      if (y < top + t.offsetHeight + 4 && (x < left + t.offsetWidth / 2 || y < top - 4)) { index = i; break; }
    }
    return { type: 'grid', container: favs, index };
  }
  const p = currentPanel();
  if (!p) return d.target;
  if (d.kind === 'fav' && y < fr.bottom + 6 && fr.height) return d.target;
  const pr = p.panel.getBoundingClientRect();
  const py = y - pr.top + p.panel.scrollTop;
  const divMid = p.divider.offsetTop + p.divider.offsetHeight / 2;
  if (py >= divMid && d.kind !== 'folder') {
    const rows = logicalChildren(p.unpinned);
    let index = rows.length;
    for (let i = 0; i < rows.length; i++) if (py < rows[i].offsetTop + rows[i].offsetHeight / 2) { index = i; break; }
    return { type: 'list', container: p.unpinned, index };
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
  walk(p.pinned);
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
  return { type: 'list', container: p.pinned, index: logicalChildren(p.pinned).length };
}

function sameTarget(a, b) {
  return a && b && a.type === b.type && a.container === b.container && a.index === b.index && a.el === b.el;
}

function flipEls() {
  const p = currentPanel();
  const els = [...$('favorites').children];
  if (p) els.push(...p.panel.querySelectorAll('.tab, .fav'));
  return els.filter((el) => el.dataset.ph === undefined);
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
  for (const el of moved) { el.style.transition = 'transform 0.22s var(--ease)'; el.style.transform = ''; }
}

function clearHighlights() {
  document.querySelectorAll('.drop-into').forEach((n) => n.classList.remove('drop-into'));
  document.querySelectorAll('.space-dot.drop').forEach((n) => n.classList.remove('drop'));
  UI.drag?.ghost?.classList.remove('over-dot');
  clearTimeout(UI.drag?.dotTimer);
}

function applyTarget(t) {
  const d = UI.drag;
  if (sameTarget(t, d.target)) return;
  d.target = t;
  clearHighlights();
  if (t.type === 'dot') {
    t.el.classList.add('drop');
    d.ghost.classList.add('over-dot');
    if (t.space !== S.win.space) d.dotTimer = setTimeout(() => { if (UI.drag === d) localSwitch(t.space); }, 650);
    return;
  }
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
  if (d.kind === 'space') return moveDot();
  d.ghost.style.left = d.x - d.ox + 'px';
  d.ghost.style.top = d.y - d.oy + 'px';
  applyTarget(hitTest(d.x, d.y));
}

function moveDot() {
  const d = UI.drag;
  const dots = [...$('spacedots').children];
  const others = dots.filter((x) => x !== d.src);
  let index = others.length;
  for (let i = 0; i < others.length; i++) {
    const r = others[i].getBoundingClientRect();
    if (d.x < r.left + r.width / 2) { index = i; break; }
  }
  if (dots.indexOf(d.src) === index) return;
  const first = dots.map((x) => x.getBoundingClientRect().left);
  $('spacedots').insertBefore(d.src, others[index] || null);
  dots.forEach((x, i) => {
    const dx = first[i] - x.getBoundingClientRect().left;
    if (!dx) return;
    x.style.transition = 'none';
    x.style.transform = `translateX(${dx}px)`;
    x.offsetWidth;
    x.style.transition = '';
    x.style.transform = '';
  });
}

function autoScroll() {
  const d = UI.drag;
  if (!d?.active) return;
  const p = currentPanel();
  if (p && d.y != null) {
    const r = p.panel.getBoundingClientRect();
    const edge = 36;
    const v = d.y < r.top + edge && d.y > r.top - 20 ? -(r.top + edge - d.y) / 3 : d.y > r.bottom - edge && d.y < r.bottom + 40 ? (d.y - (r.bottom - edge)) / 3 : 0;
    if (v) {
      p.panel.scrollTop += v;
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
  if (d.kind === 'space') {
    UI.drag = null;
    const index = [...$('spacedots').children].indexOf(d.src);
    if (!cancel) post({ t: 'moveSpace', id: d.id, index });
    if (UI.deferred || cancel) render();
    return;
  }
  const t = d.target;
  let sent = false;
  if (!cancel && t) {
    if (t.type === 'dot') {
      if (d.kind === 'folder') post({ t: 'moveFolder', id: d.id, space: t.space, parent: null, index: 0 });
      else cmd('moveToSpace', { tab: d.id, space: t.space });
      sent = true;
    } else if (t.type === 'into') {
      if (d.kind === 'folder') post({ t: 'moveFolder', id: d.id, space: Number(t.folder.head.dataset.space), parent: Number(t.folder.wrap.dataset.folder), index: 1e6 });
      else post({ t: 'moveTab', id: d.id, to: { ...containerLoc(t.container), index: 1e6 } });
      sent = true;
    } else if (d.ph.parentElement) {
      const container = d.ph.parentElement;
      const index = domIndex(container, d.ph);
      const loc = containerLoc(container);
      if (d.kind === 'folder') {
        if (loc.in === 'pinned') post({ t: 'moveFolder', id: d.id, space: loc.space, parent: loc.folder, index });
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
    ghost.style.transition = 'left 0.18s var(--ease), top 0.18s var(--ease), transform 0.18s var(--ease), opacity 0.18s';
    ghost.style.left = r.left + 'px';
    ghost.style.top = r.top + 'px';
    ghost.style.transform = 'scale(1)';
    ph.replaceWith(d.moving);
    d.moving.style.visibility = 'hidden';
    d.moving.style.display = '';
    setTimeout(() => { ghost.remove(); d.moving.style.visibility = ''; }, 180);
  } else {
    ghost.style.animation = 'none';
    ghost.style.transition = 'opacity 0.15s, transform 0.15s';
    ghost.style.opacity = '0';
    ghost.style.transform = 'scale(0.9)';
    setTimeout(() => ghost.remove(), 160);
    ph.remove();
    if (cancel || !sent || d.kind === 'folder') d.moving.style.display = '';
  }
  UI.drag = null;
  if (d.overlay) releaseOverlay();
  if (document.body.classList.contains('peek') && !$('sidebar').matches(':hover')) UI.peekOut = setTimeout(hidePeek, 280);
  const els = flipEls();
  setTimeout(() => { for (const el of els) { el.style.transition = ''; el.style.transform = ''; } }, 260);
  if (UI.deferred || cancel) render();
}

document.addEventListener('contextmenu', (e) => {
  if (e.target.closest('input, textarea')) return;
  e.preventDefault();
  if (!e.target.closest('#sidebar')) return;
  const row = e.target.closest('.tab[data-id], .fav[data-id]');
  const folder = e.target.closest('.folder-head');
  const dot = e.target.closest('.space-dot[data-switch]');
  const head = e.target.closest('.space-head');
  const target = row ? { kind: 'tab', id: Number(row.dataset.id) }
    : folder ? { kind: 'folder', id: Number(folder.dataset.folder), space: Number(folder.dataset.space) }
    : dot ? { kind: 'space', id: Number(dot.dataset.switch) }
    : head ? { kind: 'space', id: Number(head.dataset.spaceHead) }
    : { kind: 'sidebar', space: S.win?.space };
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
  if (UI.pop) placePop($('pop').firstElementChild, UI.pop.kind === 'delete' ? 'center' : 'side');
});
