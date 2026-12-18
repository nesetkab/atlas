'use strict';

(() => {
  const XI = {
    play: '<svg viewBox="0 0 16 16"><path d="M5 3.5v9l7-4.5z" fill="currentColor"/></svg>',
    pause: '<svg viewBox="0 0 16 16"><path d="M5.5 3.5v9M10.5 3.5v9"/></svg>',
    next: '<svg viewBox="0 0 16 16"><path d="M4 3.5v9l6-4.5z" fill="currentColor"/><path d="M12 3.5v9"/></svg>',
    speaker: '<svg viewBox="0 0 16 16"><path d="M3 6.5h2L8 4v8L5 9.5H3z"/><path d="M10.5 6a3 3 0 0 1 0 4M12 4.5a5 5 0 0 1 0 7"/></svg>',
    muted: '<svg viewBox="0 0 16 16"><path d="M3 6.5h2L8 4v8L5 9.5H3z"/><path d="m10.5 6.5 3 3m0-3-3 3"/></svg>',
    close: '<svg viewBox="0 0 16 16"><path d="m4.5 4.5 7 7m0-7-7 7"/></svg>',
    zap: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M4.2 11.8l7.6-7.6"/></svg>',
    boost: '<svg viewBox="0 0 16 16"><path d="M3 13 13 3M9.5 3H13v3.5"/><path d="M3 8.5V13h4.5"/></svg>',
    list: '<svg viewBox="0 0 16 16"><path d="M5.5 4.5h7.5M5.5 8h7.5M5.5 11.5h7.5M3 4.5h.01M3 8h.01M3 11.5h.01"/></svg>',
    trash: '<svg viewBox="0 0 16 16"><path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.2a1 1 0 0 0 1 .8h3.8a1 1 0 0 0 1-.8l.6-8.2"/></svg>',
    run: '<svg viewBox="0 0 16 16"><path d="M5 3.5v9l7-4.5z"/></svg>',
    capture: '<svg viewBox="0 0 16 16"><path d="M2.5 5.5v-2a1 1 0 0 1 1-1h2M10.5 2.5h2a1 1 0 0 1 1 1v2M13.5 10.5v2a1 1 0 0 1-1 1h-2M5.5 13.5h-2a1 1 0 0 1-1-1v-2"/></svg>',
    check: '<svg viewBox="0 0 16 16"><path d="m3.5 8.5 3 3 6-7"/></svg>',
    arc: '<svg viewBox="0 0 16 16"><path d="M8 2v7.5M5 6.5l3 3 3-3"/><path d="M2.5 10v2A1.5 1.5 0 0 0 4 13.5h8a1.5 1.5 0 0 0 1.5-1.5v-2"/></svg>',
    globe: '<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.6 1.7 2.4 3.5 2.4 5.5S9.6 11.8 8 13.5C6.4 11.8 5.6 10 5.6 8S6.4 4.2 8 2.5z"/></svg>',
  };

  const X = { boost: null, mini: null, mru: null, mruTimer: 0, cap: null, onboard: null, pendingPalette: null };
  const el = (tag, cls, html) => { const e = document.createElement(tag); if (cls) e.className = cls; if (html != null) e.innerHTML = html; return e; };

  const layer = el('div', 'x-layer');
  document.body.appendChild(layer);

  window.extrasBusy = () => !!(X.boost || X.mru || X.cap || X.onboard);

  function release() {
    if (typeof releaseOverlay === 'function') releaseOverlay();
    else setOverlay(false);
  }

  function contentRect() {
    if (!S.win) return [0, 0, innerWidth, innerHeight];
    return S.win.content;
  }

  const FONTS = [['', 'Default'], ['serif', 'Serif'], ['sans', 'Sans'], ['mono', 'Mono'], ['rounded', 'Rounded']];
  const COLORS = [['', 'Off'], ['dark', 'Dark'], ['sepia', 'Sepia'], ['dim', 'Dim'], ['mono', 'Gray']];

  function boostFav(src, host) {
    const letter = esc((host[0] || '?').toUpperCase());
    if (!src) return `<span class="x-fav letter">${letter}</span>`;
    return `<img class="x-fav" src="${esc(src)}" onerror="this.outerHTML='<span class=&quot;x-fav letter&quot;>${letter}</span>'">`;
  }

  function openBoost(msg) {
    if (!msg.host) return;
    closeAll();
    const b = msg.boost || { host: msg.host, enabled: false, css: '', js: '', font: '', color: '', zaps: [] };
    X.boost = { host: b.host, b: { ...b, zaps: b.zaps || [] }, favicon: msg.favicon, exists: !!(msg.boost && msg.boost.created) };
    setOverlay(true);
    drawBoost();
    layer.classList.add('on');
  }

  function drawBoost() {
    const st = X.boost;
    const b = st.b;
    const seg = (list, key) => `<div class="seg x-seg" data-key="${key}">${list.map(([v, l]) => `<button data-v="${v}" class="${(b[key] || '') === v ? 'on' : ''}">${l}</button>`).join('')}</div>`;
    const zaps = b.zaps.length;
    layer.innerHTML = `<div class="x-boost" id="x-boost">
      <div class="x-head">
        ${boostFav(st.favicon, st.host)}
        <div class="x-title"><b>Boost</b><span>${esc(st.host)}</span></div>
        <label class="x-switch" title="${b.enabled ? 'Turn off' : 'Turn on'}"><input type="checkbox" id="x-enabled"${b.enabled ? ' checked' : ''}><span></span></label>
      </div>
      <div class="x-body${b.enabled ? '' : ' off'}">
        <div class="x-label">Font</div>
        ${seg(FONTS, 'font')}
        <div class="x-label">Page color</div>
        ${seg(COLORS, 'color')}
        <div class="x-zap">
          <button class="x-btn" data-x="zap">${XI.zap}<span>Zap elements</span></button>
          <span class="x-muted">${zaps ? `${zaps} hidden` : 'Nothing hidden'}</span>
          ${zaps ? '<button class="x-link" data-x="unzap">Undo last</button><button class="x-link" data-x="clearzaps">Clear</button>' : ''}
        </div>
        <div class="x-label">CSS</div>
        <textarea id="x-css" spellcheck="false" placeholder="body { max-width: 760px; margin: auto; }">${esc(b.css || '')}</textarea>
        <div class="x-label">JavaScript <span>Runs when the page loads</span></div>
        <textarea id="x-js" spellcheck="false" placeholder="document.title = 'Focus';">${esc(b.js || '')}</textarea>
      </div>
      <div class="x-actions">
        <button class="x-icon" data-x="delete" title="Delete Boost"${st.exists || b.created ? '' : ' disabled'}>${XI.trash}</button>
        <button class="x-icon" data-x="list" title="All Boosts">${XI.list}</button>
        <span class="x-grow"></span>
        <button class="x-btn" data-x="run" title="Run JavaScript now"${b.js ? '' : ' disabled'}>${XI.run}<span>Run</span></button>
        <button class="btn primary" data-x="done">Done</button>
      </div>
    </div>`;
    placeBoost();
  }

  function placeBoost() {
    const pop = document.getElementById('x-boost');
    if (!pop || !S.win) return;
    const sw = S.data.settings.sidebarWidth || 250;
    const docked = S.win.sidebarVisible;
    const edge = docked ? sw + 10 : 14;
    pop.style.maxHeight = innerHeight - 24 + 'px';
    if (S.data.settings.sidebarRight) pop.style.right = edge + 'px';
    else pop.style.left = edge + 'px';
  }

  let boostTimer = 0;
  let boostPending = null;
  function flushBoost() {
    clearTimeout(boostTimer);
    if (boostPending) post({ t: 'boostSet', host: boostPending.host, patch: boostPending.patch });
    boostPending = null;
  }
  function patchBoost(patch, now) {
    const st = X.boost;
    if (!st) return;
    Object.assign(st.b, patch);
    st.b.created = st.b.created || Date.now();
    const merged = boostPending && boostPending.host === st.host ? { ...boostPending.patch, ...patch } : { ...patch };
    if (boostPending && boostPending.host !== st.host) flushBoost();
    boostPending = { host: st.host, patch: merged };
    clearTimeout(boostTimer);
    if (now) flushBoost();
    else boostTimer = setTimeout(flushBoost, 280);
  }

  function closeBoost() {
    if (!X.boost) return;
    flushBoost();
    X.boost = null;
    layer.classList.remove('on');
    layer.textContent = '';
    release();
  }

  layer.addEventListener('click', (e) => {
    if (X.boost) {
      if (e.target === layer) { closeBoost(); return; }
      const seg = e.target.closest('.x-seg button');
      if (seg) {
        const key = seg.parentElement.dataset.key;
        patchBoost({ [key]: seg.dataset.v, enabled: true }, true);
        drawBoost();
        return;
      }
      const a = e.target.closest('[data-x]')?.dataset.x;
      const st = X.boost;
      if (a === 'done') closeBoost();
      else if (a === 'zap') { closeBoost(); post({ t: 'boostZap' }); }
      else if (a === 'unzap') { cmd('unzap'); st.b.zaps = st.b.zaps.slice(0, -1); drawBoost(); }
      else if (a === 'clearzaps') { patchBoost({ zaps: [] }, true); drawBoost(); }
      else if (a === 'delete') { const host = st.host; clearTimeout(boostTimer); boostPending = null; X.boost = null; layer.classList.remove('on'); layer.textContent = ''; release(); post({ t: 'boostDelete', host }); }
      else if (a === 'list') { closeBoost(); post({ t: 'boostOpenList' }); }
      else if (a === 'run') {
        patchBoost({ js: document.getElementById('x-js')?.value ?? '', enabled: true }, true);
        post({ t: 'boostRunJs', host: st.host });
      }
      return;
    }
    if (X.onboard) onboardClick(e);
  });

  layer.addEventListener('input', (e) => {
    if (!X.boost) return;
    if (e.target.id === 'x-css') patchBoost({ css: e.target.value });
    else if (e.target.id === 'x-js') {
      X.boost.b.js = e.target.value;
      const run = layer.querySelector('[data-x="run"]');
      if (run) run.disabled = !e.target.value;
      patchBoost({ js: e.target.value });
    }
  });

  layer.addEventListener('change', (e) => {
    if (X.boost && e.target.id === 'x-enabled') {
      patchBoost({ enabled: e.target.checked }, true);
      layer.querySelector('.x-body')?.classList.toggle('off', !e.target.checked);
    }
  });

  layer.addEventListener('keydown', (e) => {
    if (e.key === 'Tab' && e.target.tagName === 'TEXTAREA') {
      e.preventDefault();
      document.execCommand('insertText', false, '  ');
    }
  });

  function boostState(msg) {
    const st = X.boost;
    if (!st || !msg.boost || msg.boost.host !== st.host) return;
    const zaps = msg.boost.zaps || [];
    if (zaps.length !== st.b.zaps.length) {
      st.b.zaps = zaps;
      const css = document.getElementById('x-css')?.value;
      const js = document.getElementById('x-js')?.value;
      drawBoost();
      if (css != null) document.getElementById('x-css').value = css;
      if (js != null) document.getElementById('x-js').value = js;
    }
  }

  const mini = el('div', 'x-mini');
  const bottom = document.querySelector('#sidebar .bottombar');
  if (bottom) bottom.before(mini); else document.getElementById('sidebar')?.appendChild(mini);

  function renderMini(msg) {
    X.mini = msg.tab == null ? null : msg;
    document.body.classList.toggle('x-has-mini', !!X.mini);
    if (!X.mini) {
      if (mini.classList.contains('on') && !mini.classList.contains('leaving')) {
        mini.classList.add('leaving');
        setTimeout(() => { if (!X.mini) mini.classList.remove('on', 'leaving'); }, 170);
      }
      return;
    }
    mini.classList.remove('leaving');
    const m = X.mini;
    const art = m.art
      ? `<img class="x-art" src="${esc(m.art)}" onerror="this.replaceWith(Object.assign(document.createElement('span'),{className:'x-art none'}))">`
      : `<span class="x-art fav">${faviconHTML({ url: m.url, favicon: m.favicon })}</span>`;
    mini.innerHTML = `<div class="x-mini-card${m.playing ? ' playing' : ''}" data-m="open" title="Go to tab">
      ${art}
      <div class="x-mini-text"><div class="x-mini-title">${esc(m.title || 'Playing')}</div><div class="x-mini-sub">${esc(m.artist || '')}</div></div>
      <div class="x-mini-ctl">
        <button data-m="toggle" title="${m.playing ? 'Pause' : 'Play'}">${m.playing ? XI.pause : XI.play}</button>
        ${m.next ? `<button data-m="next" title="Next">${XI.next}</button>` : ''}
        <button data-m="mute" title="${m.muted ? 'Unmute' : 'Mute'}">${m.muted ? XI.muted : XI.speaker}</button>
      </div>
      <button class="x-mini-x" data-m="close" title="Stop">${XI.close}</button>
    </div>`;
    mini.classList.add('on');
  }

  mini.addEventListener('click', (e) => {
    const m = X.mini;
    if (!m) return;
    e.stopPropagation();
    const a = e.target.closest('[data-m]')?.dataset.m;
    if (a === 'open') post({ t: 'miniOpen', tab: m.tab });
    else if (a === 'mute') cmd('muteTab', m.tab);
    else if (a) {
      if (a === 'toggle') { m.playing = !m.playing; renderMini(m); }
      post({ t: 'miniControl', tab: m.tab, action: a });
    }
  });

  const mru = el('div', 'x-mru');
  document.body.appendChild(mru);

  function renderMru(msg) {
    clearTimeout(X.mruTimer);
    if (!msg.tabs) {
      X.mru = null;
      mru.classList.remove('on');
      mru.textContent = '';
      release();
      return;
    }
    const first = !X.mru;
    X.mru = msg;
    setOverlay(true);
    mru.innerHTML = `<div class="x-mru-panel">${msg.tabs.map((t, i) => `
      <div class="x-mru-row${i === msg.index ? ' sel' : ''}" data-i="${i}">
        ${faviconHTML(t, 'favicon')}
        <div class="x-mru-text"><div class="x-mru-title">${esc(t.title || displayUrl(t.url) || 'New Tab')}</div><div class="x-mru-host">${esc(displayUrl(t.url))}</div></div>
        ${t.audio ? `<span class="x-mru-audio">${XI.speaker}</span>` : ''}
      </div>`).join('')}</div>`;
    const [x, y, w, h] = contentRect();
    const panel = mru.firstElementChild;
    panel.style.left = Math.round(x + w / 2) + 'px';
    panel.style.top = Math.round(y + h / 2) + 'px';
    if (first) X.mruTimer = setTimeout(() => X.mru && mru.classList.add('on'), 90);
  }

  mru.addEventListener('click', (e) => {
    const row = e.target.closest('[data-i]');
    if (row) post({ t: 'mruPick', index: Number(row.dataset.i) });
    else post({ t: 'mruCancel' });
  });

  const cap = el('div', 'x-cap');
  document.body.appendChild(cap);

  function openCapture() {
    closeAll();
    const [x, y, w, h] = contentRect();
    X.cap = { x, y, w, h, start: null, rect: null };
    setOverlay(true);
    cap.innerHTML = `<div class="x-shade"></div><div class="x-shade"></div><div class="x-shade"></div><div class="x-shade"></div><div class="x-sel"><span class="x-dim"></span></div>
      <div class="x-cap-bar"><span>${XI.capture}</span><b>Capture</b><span class="x-muted">Drag to select an area</span><button data-c="full">Visible page</button><button data-c="cancel">Cancel</button></div>`;
    const bar = cap.querySelector('.x-cap-bar');
    bar.style.left = Math.round(x + w / 2) + 'px';
    bar.style.top = Math.round(y + 14) + 'px';
    layoutCapture();
    cap.classList.add('on');
  }

  function layoutCapture() {
    const c = X.cap;
    if (!c) return;
    const r = c.rect || [c.x, c.y, 0, 0];
    const [sx, sy, sw, sh] = r;
    const shades = cap.querySelectorAll('.x-shade');
    const full = !c.rect;
    const set = (e, l, t, w, h) => Object.assign(e.style, { left: l + 'px', top: t + 'px', width: Math.max(0, w) + 'px', height: Math.max(0, h) + 'px' });
    if (full) {
      set(shades[0], c.x, c.y, c.w, c.h);
      [1, 2, 3].forEach((i) => set(shades[i], 0, 0, 0, 0));
    } else {
      set(shades[0], c.x, c.y, c.w, sy - c.y);
      set(shades[1], c.x, sy + sh, c.w, c.y + c.h - sy - sh);
      set(shades[2], c.x, sy, sx - c.x, sh);
      set(shades[3], sx + sw, sy, c.x + c.w - sx - sw, sh);
    }
    const sel = cap.querySelector('.x-sel');
    sel.style.display = full ? 'none' : 'block';
    set(sel, sx, sy, sw, sh);
    sel.firstElementChild.textContent = `${Math.round(sw)} × ${Math.round(sh)}`;
  }

  function closeCapture(cancel) {
    if (!X.cap) return;
    X.cap = null;
    cap.classList.remove('on');
    cap.textContent = '';
    if (cancel) post({ t: 'captureCancel' });
    release();
  }

  function finishCapture(rect) {
    closeCapture(false);
    requestAnimationFrame(() => post({ t: 'captureRect', rect }));
  }

  const clampTo = (v, a, b) => Math.max(a, Math.min(b, v));
  cap.addEventListener('mousedown', (e) => {
    const c = X.cap;
    if (!c || e.target.closest('.x-cap-bar')) return;
    e.preventDefault();
    c.start = [clampTo(e.clientX, c.x, c.x + c.w), clampTo(e.clientY, c.y, c.y + c.h)];
    c.rect = [c.start[0], c.start[1], 0, 0];
    layoutCapture();
  });
  addEventListener('mousemove', (e) => {
    const c = X.cap;
    if (!c || !c.start) return;
    const px = clampTo(e.clientX, c.x, c.x + c.w), py = clampTo(e.clientY, c.y, c.y + c.h);
    c.rect = [Math.min(px, c.start[0]), Math.min(py, c.start[1]), Math.abs(px - c.start[0]), Math.abs(py - c.start[1])];
    layoutCapture();
  });
  addEventListener('mouseup', () => {
    const c = X.cap;
    if (!c || !c.start) return;
    c.start = null;
    if (c.rect && c.rect[2] > 4 && c.rect[3] > 4) finishCapture(c.rect.map(Math.round));
    else { c.rect = null; layoutCapture(); }
  });
  cap.addEventListener('click', (e) => {
    const a = e.target.closest('[data-c]')?.dataset.c;
    if (a === 'full') finishCapture(null);
    else if (a === 'cancel') closeCapture(true);
  });

  const SWATCHES = typeof PRESETS !== 'undefined' ? PRESETS : ['#8fa4c4', '#e8776f', '#eda36a', '#d9bf6e', '#8cbf8a', '#5fb0a6', '#6aa5e0', '#a395e3', '#d98fb8', '#86888e'];

  function openOnboard(msg) {
    closeAll();
    if (S.palette && typeof closePalette === 'function') closePalette();
    const space = currentSpace();
    X.onboard = { arc: !!msg.arc, isDefault: !!msg.isDefault, color: space?.theme?.color || SWATCHES[0], imported: false, madeDefault: false };
    setOverlay(true);
    drawOnboard();
    layer.classList.add('on', 'x-scrim');
  }

  function drawOnboard() {
    const o = X.onboard;
    const step = (icon, title, sub, btn, done) => `<div class="x-ob-row">
      <span class="x-ob-ico">${icon}</span>
      <div class="x-ob-text"><b>${title}</b><span>${sub}</span></div>
      ${done ? `<span class="x-ob-done">${XI.check}Done</span>` : btn}
    </div>`;
    layer.innerHTML = `<div class="x-ob" id="x-ob">
      <div class="x-ob-mark" style="background:${esc(o.color)}"></div>
      <h2>Welcome to Atlas</h2>
      <p class="x-ob-lead">A calm browser that keeps your tabs tidy. A few quick choices and you're set.</p>
      <div class="x-ob-label">Pick a color for your sidebar</div>
      <div class="x-ob-swatches">${SWATCHES.map((c) => `<button class="x-ob-sw${c === o.color ? ' on' : ''}" data-color="${c}" style="background:${c}" title="${c}"></button>`).join('')}</div>
      ${o.arc ? step(XI.arc, 'Import from Arc', 'Bring over your pinned tabs, folders and favorites.', '<button class="btn" data-o="import">Import</button>', o.imported) : ''}
      ${step(XI.globe, 'Make Atlas your default browser', 'Links from other apps will open here.', '<button class="btn" data-o="default">Set Default</button>', o.isDefault || o.madeDefault)}
      <div class="x-ob-actions"><button class="btn primary" data-o="done">Get Started</button></div>
    </div>`;
    const card = document.getElementById('x-ob');
    card.style.left = Math.round(innerWidth / 2) + 'px';
    card.style.top = Math.round(innerHeight / 2) + 'px';
  }

  addEventListener('resize', () => {
    const card = document.getElementById('x-ob');
    if (!card) return;
    card.style.left = Math.round(innerWidth / 2) + 'px';
    card.style.top = Math.round(innerHeight / 2) + 'px';
  });

  function onboardClick(e) {
    const o = X.onboard;
    const sw = e.target.closest('[data-color]');
    if (sw) {
      o.color = sw.dataset.color;
      const space = currentSpace();
      if (space) {
        const theme = { ...(space.theme || {}), color: o.color };
        space.theme = theme;
        post({ t: 'setTheme', theme });
        applyTheme(theme);
      }
      drawOnboard();
      return;
    }
    const a = e.target.closest('[data-o]')?.dataset.o;
    if (a === 'import') { cmd('importArc'); o.imported = true; drawOnboard(); }
    else if (a === 'default') { cmd('setDefaultBrowser'); o.madeDefault = true; drawOnboard(); }
    else if (a === 'done') closeOnboard();
  }

  function closeOnboard() {
    if (!X.onboard) return;
    X.onboard = null;
    layer.classList.remove('on', 'x-scrim');
    layer.textContent = '';
    post({ t: 'onboardDone' });
    release();
    if (S.win && S.win.active == null) setTimeout(() => cmd('newTab'), 60);
  }

  function closeAll() {
    if (X.boost) closeBoost();
    if (X.cap) closeCapture(true);
  }

  addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' && e.key !== 'Enter') return;
    if (X.mru && e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); post({ t: 'mruCancel' }); return; }
    if (X.mru && e.key === 'Enter') { e.preventDefault(); e.stopImmediatePropagation(); post({ t: 'mruPick', index: X.mru.index }); return; }
    if (X.cap) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === 'Escape') closeCapture(true);
      else finishCapture(null);
      return;
    }
    if (X.boost && e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); closeBoost(); return; }
    if (X.onboard && e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); closeOnboard(); }
  }, true);

  window.atlasExt = window.atlasExt || {};
  Object.assign(atlasExt, {
    boost: openBoost,
    boostState,
    boostClose: () => closeBoost(),
    miniPlayer: renderMini,
    mru: renderMru,
    capture: openCapture,
    onboard: openOnboard,
  });

  const recv = atlas.recv;
  atlas.recv = (msg) => {
    if (X.onboard && msg.type === 'palette') return;
    recv(msg);
    if (msg.type === 'window' || msg.type === 'state') {
      if (X.boost) placeBoost();
      if (X.onboard) drawOnboard();
    }
  };

  post({ t: 'xHello' });
})();
