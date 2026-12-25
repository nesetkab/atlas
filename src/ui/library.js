'use strict';

(() => {
  const btn = $('btn-library');
  if (!btn) return;
  btn.removeAttribute('data-cmd');
  btn.title = 'Library';

  const LI = {
    folder: '<svg viewBox="0 0 16 16"><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z"/></svg>',
    close: '<svg viewBox="0 0 16 16"><path d="m4.5 4.5 7 7m0-7-7 7"/></svg>',
    file: '<svg viewBox="0 0 16 16"><path d="M4 2.5h5L12.5 6v7.5H4z"/><path d="M9 2.5V6h3.5"/></svg>',
    down: '<svg viewBox="0 0 16 16"><path d="M8 2.5v8m-3.5-3.5L8 10.5 11.5 7M3 13.5h10"/></svg>',
    shot: '<svg viewBox="0 0 16 16"><path d="M2.5 5.5v-2a1 1 0 0 1 1-1h2M10.5 2.5h2a1 1 0 0 1 1 1v2M13.5 10.5v2a1 1 0 0 1-1 1h-2M5.5 13.5h-2a1 1 0 0 1-1-1v-2"/></svg>',
    arrow: '<svg viewBox="0 0 16 16"><path d="M6 3.5 10.5 8 6 12.5"/></svg>',
  };
  const MAX = 30;
  const L = { open: false, sec: 'downloads', shots: [], files: [], sizes: {}, unseen: false, dir: '', hover: null, press: null, dragging: false, closing: 0, sig: '', lastSec: '' };

  const root = document.createElement('div');
  root.id = 'lib';
  root.className = 'lib';
  root.innerHTML = `<div class="lib-panel">
    <div class="lib-seg"><span class="lib-pill"></span><button data-sec="downloads">Downloads</button><button data-sec="shots">Screenshots</button></div>
    <div class="lib-body"></div>
    <div class="lib-foot"><span class="lib-note"></span><button class="lib-all" data-lib="all">Show All${LI.arrow}</button></div>
  </div>`;
  document.body.appendChild(root);
  const panel = root.firstElementChild;
  const body = panel.querySelector('.lib-body');
  const note = panel.querySelector('.lib-note');

  const thumbUrl = (path, size, m) => `atlas://thumb?s=${size}&m=${encodeURIComponent(m)}&p=${encodeURIComponent(path)}`;

  const lazy = new IntersectionObserver((entries) => {
    for (const e of entries) {
      if (!e.isIntersecting) continue;
      const img = e.target;
      lazy.unobserve(img);
      img.src = img.dataset.src;
    }
  }, { root: body, rootMargin: '120px' });

  function libSize(n) {
    if (n == null) return '';
    if (n < 1024) return `${n} B`;
    const u = ['KB', 'MB', 'GB'];
    let v = n / 1024, i = 0;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
    return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${u[i]}`;
  }

  function libAgo(ms) {
    if (!ms) return '';
    const d = (Date.now() - ms) / 1000;
    if (d < 45) return 'Just now';
    if (d < 3600) return `${Math.max(1, Math.round(d / 60))}m ago`;
    const t = new Date(ms), now = new Date();
    const time = t.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
    if (t.toDateString() === now.toDateString()) return d < 3 * 3600 ? `${Math.round(d / 3600)}h ago` : time;
    const y = new Date(now); y.setDate(now.getDate() - 1);
    if (t.toDateString() === y.toDateString()) return `Yesterday ${time}`;
    if (d < 6 * 86400) return t.toLocaleDateString([], { weekday: 'long' });
    return t.toLocaleDateString([], { month: 'short', day: 'numeric', year: t.getFullYear() === now.getFullYear() ? undefined : 'numeric' });
  }

  const extOf = (name) => { const m = /\.([a-z0-9]{1,5})$/i.exec(name || ''); return m ? m[1].toUpperCase() : ''; };
  const isActive = (d) => d.state === 'starting' || d.state === 'downloading';

  function libFallback(img) {
    const ext = img.dataset.ext || '';
    const span = document.createElement('span');
    span.className = 'lib-generic';
    span.innerHTML = LI.file + (ext ? `<b>${esc(ext)}</b>` : '');
    img.replaceWith(span);
  }

  function downloads() {
    const mine = (S.downloads || []).filter((d) => d.filename);
    const known = new Set(mine.map((d) => d.path).filter(Boolean));
    const folder = L.files.filter((f) => !known.has(f.path)).map((f) => ({ path: f.path, filename: f.name, started: f.mtime, size: f.size, state: 'done', folder: true }));
    const time = (d) => (isActive(d) ? Infinity : d.started || 0);
    return mine.concat(folder).sort((a, b) => time(b) - time(a)).slice(0, MAX);
  }

  function dlSub(d) {
    if (isActive(d)) return `Downloading · ${Math.round((d.progress || 0) * 100)}%`;
    if (d.state === 'failed') return 'Failed';
    if (d.state === 'cancelled') return 'Cancelled';
    if (d.missing) return 'Moved or deleted';
    return [libSize(d.folder ? d.size || null : L.sizes[d.path]), libAgo(d.started)].filter(Boolean).join(' · ');
  }

  function dlRow(d) {
    const active = isActive(d);
    const live = d.state === 'done' && !d.missing;
    const icon = active
      ? `<span class="lib-ring" style="--p:${Math.max(0.04, d.progress || 0)}">${LI.down}</span>`
      : live
        ? `<img draggable="false" data-ext="${esc(extOf(d.filename))}" data-src="${esc(thumbUrl(d.path, 96, d.started))}">`
        : `<span class="lib-generic">${LI.file}</span>`;
    const act = active
      ? `<button class="lib-act" data-lib="cancel" title="Cancel">${LI.close}</button>`
      : live ? `<button class="lib-act" data-lib="reveal" title="Show in Finder">${LI.folder}</button>` : '';
    return `<div class="lib-row${active ? ' active' : ''}${live ? '' : ' dead'}"${d.id != null ? ` data-id="${d.id}"` : ''} ${live ? `data-path="${esc(d.path)}"` : ''} title="${esc(d.filename)}">
      <span class="lib-icon">${icon}</span>
      <div class="lib-text"><div class="lib-name">${esc(d.filename)}</div><div class="lib-sub">${esc(dlSub(d))}</div>${active ? `<div class="lib-bar"><i style="transform:scaleX(${(d.progress || 0).toFixed(3)})"></i></div>` : ''}</div>
      ${act}
    </div>`;
  }

  function shotTile(s, i) {
    return `<div class="lib-tile" data-path="${esc(s.path)}" data-i="${i}" title="${esc(s.name)}">
      <div class="lib-thumb"><img draggable="false" data-ext="${esc(extOf(s.name))}" data-src="${esc(thumbUrl(s.path, 320, s.mtime))}"></div>
      <div class="lib-cap">${esc(libAgo(s.mtime))}</div>
    </div>`;
  }

  function empty(title, hint, icon) {
    return `<div class="lib-empty"><span class="lib-empty-icon">${icon}</span><b>${esc(title)}</b><span>${esc(hint)}</span></div>`;
  }

  function folderName() {
    return (L.dir || '').split('/').filter(Boolean).pop() || 'Desktop';
  }

  function dlSig(items) {
    return items.map((d) => `${d.id ?? d.path}:${d.state}:${d.missing ? 1 : 0}:${L.sizes[d.path] ?? ''}`).join(',');
  }

  function render(force) {
    if (!L.open) return;
    panel.dataset.sec = L.sec;
    for (const b of panel.querySelectorAll('button[data-sec]')) b.classList.toggle('on', b.dataset.sec === L.sec);
    let sig, html;
    if (L.sec === 'downloads') {
      const items = downloads();
      sig = 'd|' + dlSig(items);
      if (!force && sig === L.sig) { patchProgress(items); return; }
      html = items.length ? `<div class="lib-list">${items.map(dlRow).join('')}</div>` : empty('No downloads yet', 'Files you download and your Downloads folder show up here.', LI.down);
      note.textContent = items.length ? 'From Downloads' : '';
    } else {
      sig = 's|' + L.shots.map((s) => s.path + s.mtime).join(',');
      if (!force && sig === L.sig) { refreshCaptions(); return; }
      html = L.shots.length ? `<div class="lib-grid">${L.shots.map(shotTile).join('')}</div>` : empty('No screenshots', `Screenshots saved to ${folderName()} will show up here.`, LI.shot);
      const dirs = new Set(L.shots.map((s) => s.path.slice(0, s.path.lastIndexOf('/'))));
      note.textContent = !L.shots.length ? '' : dirs.size > 1 ? `From ${folderName()} and Downloads` : `From ${[...dirs][0].split('/').pop()}`;
    }
    const switched = L.lastSec !== L.sec;
    L.sig = sig;
    L.lastSec = L.sec;
    L.hover = null;
    body.innerHTML = html;
    if (switched) {
      body.scrollTop = 0;
      body.classList.remove('swap');
      void body.offsetWidth;
      body.classList.add('swap');
    }
    for (const img of body.querySelectorAll('img[data-src]')) lazy.observe(img);
  }

  function patchProgress(items) {
    for (const d of items.filter(isActive)) {
      const row = body.querySelector(`.lib-row[data-id="${d.id}"]`);
      if (!row) continue;
      const p = d.progress || 0;
      row.querySelector('.lib-sub').textContent = dlSub(d);
      const bar = row.querySelector('.lib-bar i');
      if (bar) bar.style.transform = `scaleX(${p.toFixed(3)})`;
      const ring = row.querySelector('.lib-ring');
      if (ring) ring.style.setProperty('--p', Math.max(0.04, p));
    }
  }

  function refreshCaptions() {
    body.querySelectorAll('.lib-tile').forEach((t) => {
      const s = L.shots[Number(t.dataset.i)];
      if (s) t.querySelector('.lib-cap').textContent = libAgo(s.mtime);
    });
  }

  function place() {
    const r = btn.getBoundingClientRect();
    const w = 320;
    const right = document.body.classList.contains('right');
    let left = right ? r.right + 4 - w : r.left - 4;
    left = Math.max(8, Math.min(innerWidth - w - 8, left));
    panel.style.left = `${Math.round(left)}px`;
    panel.style.bottom = `${Math.round(innerHeight - r.top + 6)}px`;
    panel.style.maxHeight = `${Math.max(220, Math.min(500, r.top - 16))}px`;
    panel.style.transformOrigin = right ? '100% 100%' : '0 100%';
  }

  function openLib() {
    if (L.open) return;
    clearTimeout(L.closing);
    L.open = true;
    const dlFresh = L.dlFresh || (S.downloads || []).some(isActive);
    if (L.unseen && !dlFresh) L.sec = 'shots';
    else if (dlFresh) L.sec = 'downloads';
    L.sig = '';
    L.lastSec = '';
    btn.classList.add('lib-on');
    btn.classList.remove('lib-unseen');
    setOverlay(true);
    place();
    render(true);
    root.classList.add('on');
    void panel.offsetWidth;
    root.classList.add('show');
    post({ t: 'library', op: 'open' });
  }

  function closeLib(now) {
    if (!L.open) return;
    L.open = false;
    L.press = null;
    btn.classList.remove('lib-on');
    root.classList.remove('show');
    clearTimeout(L.closing);
    L.closing = setTimeout(() => {
      L.closing = 0;
      root.classList.remove('on');
      body.innerHTML = '';
      if (typeof releaseOverlay === 'function') releaseOverlay();
      else setOverlay(false);
    }, now ? 0 : 150);
  }

  window.libraryOpen = () => L.open || !!L.closing;

  btn.addEventListener('pointerdown', () => { L.dlFresh = btn.classList.contains('dl-unseen'); });
  btn.addEventListener('click', () => (L.open ? closeLib() : openLib()));

  panel.addEventListener('click', (e) => {
    if (L.dragging) return;
    const sec = e.target.closest('button[data-sec]');
    if (sec) {
      if (sec.dataset.sec !== L.sec) { L.sec = sec.dataset.sec; render(true); }
      return;
    }
    const act = e.target.closest('[data-lib]');
    const item = e.target.closest('.lib-row, .lib-tile');
    if (act) {
      const op = act.dataset.lib;
      if (op === 'all') { post({ t: 'library', op: 'showAll' }); closeLib(); return; }
      if (op === 'cancel' && item) { post({ t: 'library', op: 'cancel', id: Number(item.dataset.id) }); return; }
      if (op === 'reveal' && item?.dataset.path) { post({ t: 'library', op: 'reveal', path: item.dataset.path }); closeLib(); }
      return;
    }
    if (item?.dataset.path) {
      post({ t: 'library', op: 'launch', path: item.dataset.path });
      closeLib();
    }
  });

  panel.addEventListener('error', (e) => { if (e.target.tagName === 'IMG') libFallback(e.target); }, true);
  panel.addEventListener('load', (e) => { if (e.target.tagName === 'IMG') e.target.classList.add('in'); }, true);

  panel.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    const item = e.target.closest('.lib-row, .lib-tile');
    if (!item) return;
    post({ t: 'library', op: 'menu', path: item.dataset.path || '', id: item.dataset.id ? Number(item.dataset.id) : null, x: e.clientX, y: e.clientY });
  });

  panel.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || e.target.closest('[data-lib], button[data-sec]')) return;
    const item = e.target.closest('.lib-row[data-path], .lib-tile');
    if (item) L.press = { item, x: e.clientX, y: e.clientY };
  });

  addEventListener('pointermove', (e) => {
    const p = L.press;
    if (!p || L.dragging || !(e.buttons & 1)) return;
    if (Math.hypot(e.clientX - p.x, e.clientY - p.y) < 5) return;
    L.dragging = true;
    L.press = null;
    post({ t: 'library', op: 'drag', path: p.item.dataset.path, x: e.clientX, y: e.clientY });
    closeLib(true);
  });

  addEventListener('pointerup', () => {
    L.press = null;
    if (L.dragging) setTimeout(() => { L.dragging = false; }, 0);
  });

  panel.addEventListener('mouseover', (e) => {
    const item = e.target.closest('.lib-row[data-path], .lib-tile');
    if (item) L.hover = item;
  });
  panel.addEventListener('mouseleave', () => { L.hover = null; });

  function previewItems() {
    return L.sec === 'shots' ? L.shots.map((s) => s.path) : downloads().filter((d) => d.state === 'done' && !d.missing).map((d) => d.path);
  }

  document.addEventListener('pointerdown', (e) => {
    if (L.open && !e.target.closest('#lib, #btn-library')) closeLib();
  }, true);

  document.addEventListener('keydown', (e) => {
    if (!L.open) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeLib();
      return;
    }
    if (e.key === ' ' || e.key === 'Enter') {
      const paths = previewItems();
      const path = L.hover?.dataset.path || paths[0];
      if (!path) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Enter') { post({ t: 'library', op: 'launch', path }); closeLib(); return; }
      post({ t: 'library', op: 'preview', paths, index: Math.max(0, paths.indexOf(path)) });
      return;
    }
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.preventDefault();
      const next = e.key === 'ArrowLeft' ? 'downloads' : 'shots';
      if (next !== L.sec) { L.sec = next; render(true); }
    }
  }, true);

  addEventListener('resize', () => { if (L.open) place(); });

  const prevBadge = window.dlBadge;
  window.dlBadge = (items) => {
    if (prevBadge) prevBadge(items);
    if (L.open && L.sec === 'downloads') render();
  };

  window.atlasExt = window.atlasExt || {};
  Object.assign(atlasExt, {
    library(msg) {
      L.shots = msg.shots || [];
      L.files = msg.files || [];
      L.sizes = msg.sizes || {};
      L.dir = msg.dir || '';
      L.unseen = !!msg.unseen;
      btn.classList.toggle('lib-unseen', L.unseen && !L.open);
      if (L.open) render();
    },
    libraryDragEnd() {
      L.press = null;
      L.dragging = false;
    },
  });

  post({ t: 'library', op: 'hello' });
})();
