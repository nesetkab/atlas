'use strict';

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

