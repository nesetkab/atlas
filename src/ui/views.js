'use strict';

(() => {
  const VI = {
    back: '<svg viewBox="0 0 16 16"><path d="M10 3 5 8l5 5"/></svg>',
    forward: '<svg viewBox="0 0 16 16"><path d="m6 3 5 5-5 5"/></svg>',
    lock: '<svg viewBox="0 0 16 16" class="vlock"><rect x="3.5" y="7" width="9" height="6.5" rx="1.5"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/></svg>',
    expand: '<svg viewBox="0 0 16 16"><path d="M9.5 2.5h4v4M13.5 2.5 9 7M6.5 13.5h-4v-4M2.5 13.5 7 9"/></svg>',
    close: '<svg viewBox="0 0 16 16"><path d="m4.5 4.5 7 7m0-7-7 7"/></svg>',
    pin: '<svg viewBox="0 0 16 16"><path d="M6 2.5h4l-.5 4 2 2v1h-7v-1l2-2z"/><path d="M8 9.5V14"/></svg>',
  };

  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const host = (url) => {
    if (!url) return '';
    if (url.startsWith('atlas:') || url.startsWith('file:')) return displayUrl(url) || url;
    try { return new URL(url).hostname.replace(/^www\./, '') || url; } catch { return url; }
  };

  const panes = document.createElement('div');
  panes.className = 'vpanes';
  const frame = document.getElementById('frame');
  if (frame) frame.after(panes); else document.body.prepend(panes);

  const bar = document.createElement('div');
  bar.className = 'vbar';
  document.body.appendChild(bar);

  let prompted = false;
  let barSig = '';

  function kind() {
    return S.win?.kind || 'normal';
  }

  function renderPanes() {
    const list = S.win?.panes || [];
    document.body.classList.toggle('vsplit', list.length > 1);
    while (panes.children.length > list.length) panes.lastChild.remove();
    while (panes.children.length < list.length) {
      const d = document.createElement('div');
      d.className = 'vpane';
      panes.appendChild(d);
    }
    list.forEach(([id, x, y, w, h], i) => {
      const el = panes.children[i];
      Object.assign(el.style, { left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px' });
      el.classList.toggle('active', id === S.win.active);
    });
  }

  function renderBar() {
    const k = kind();
    for (const c of ['normal', 'little', 'popup']) document.body.classList.toggle('vk-' + c, c === k);
    if (k !== 'little' && k !== 'popup') {
      if (barSig) { bar.textContent = ''; barSig = ''; }
      return;
    }
    const t = S.data.tabs?.[S.win.active] || {};
    const h = host(t.url);
    const secure = (t.url || '').startsWith('https:');
    const onTop = !!S.win.onTop;
    const sig = [k, h, secure, t.back, t.forward, onTop].join('|');
    if (sig !== barSig) {
      barSig = sig;
      buildBar(k, t, h, secure, onTop);
      sendDragRects();
    }
    renderProgress(t);
  }

  function renderProgress(t) {
    const el = bar.querySelector('.vbar-progress');
    if (!el) return;
    const loading = !!t.loading;
    if (loading && !el.classList.contains('on')) {
      el.style.transition = 'none';
      el.style.width = '0%';
      el.offsetWidth;
      el.style.transition = '';
    }
    el.classList.toggle('on', loading);
    el.style.width = (loading ? Math.max(8, (t.progress || 0) * 100) : 100) + '%';
  }

  function buildBar(k, t, h, secure, onTop) {
    if (k === 'popup') {
      bar.innerHTML = `<div class="vbar-title" data-drag>${secure ? VI.lock : ''}<span>${esc(h || 'Loading…')}</span></div><div class="vbar-progress"></div>`;
      return;
    }
    bar.innerHTML =
      `<div class="vbar-lights" data-drag></div>` +
      `<button class="vbtn" data-vcmd="back" title="Back (⌘[)"${t.back ? '' : ' disabled'}>${VI.back}</button>` +
      `<button class="vbtn" data-vcmd="forward" title="Forward (⌘])"${t.forward ? '' : ' disabled'}>${VI.forward}</button>` +
      `<div class="vbar-grow" data-drag></div>` +
      `<button class="vbar-host" data-vcmd="openLocation" title="${esc(t.url || '')}">${secure ? VI.lock : ''}<span>${esc(h || 'Search or Enter URL')}</span></button>` +
      `<div class="vbar-grow" data-drag></div>` +
      `<button class="vbtn${onTop ? ' on' : ''}" data-vcmd="toggleOnTop" title="${onTop ? 'Stop keeping on top' : 'Keep on top of other windows'}">${VI.pin}</button>` +
      `<button class="vbar-open" data-vui="littleToMain" title="Move to the main window (⌘O)"${t.url ? '' : ' disabled'}>${VI.expand}<span>Open in Atlas</span></button>` +
      `<button class="vbtn" data-vcmd="closeWindow" title="Close (⌘W)">${VI.close}</button>` +
      `<div class="vbar-progress"></div>`;
  }

  function maybePrompt() {
    if (prompted || !S.win) return;
    const k = kind();
    const t = S.data.tabs?.[S.win.active];
    if (k === 'little' && t && !t.url) {
      prompted = true;
      setTimeout(() => cmd('openLocation'), 60);
    } else if (k === 'normal' && S.win.active == null) {
      prompted = true;
      setTimeout(() => {
        if (S.win && S.win.active == null && !S.palette) cmd('newTab');
      }, 400);
    } else if (S.win.active != null) {
      prompted = true;
    }
  }

  function update() {
    renderPanes();
    renderBar();
    maybePrompt();
  }

  bar.addEventListener('click', (e) => {
    const b = e.target.closest('[data-vcmd], [data-vui]');
    if (!b) return;
    e.stopPropagation();
    if (b.disabled) return;
    if (b.dataset.vcmd) cmd(b.dataset.vcmd);
    else post({ t: b.dataset.vui });
  });

  const recv = atlas.recv;
  atlas.recv = (msg) => {
    recv(msg);
    if (msg.type === 'state' || msg.type === 'window') update();
    else if (msg.type === 'tabs') renderBar();
  };

  window.atlasExt = window.atlasExt || {};
  atlasExt.splitPick = () => {
    const input = document.getElementById('pinput');
    if (input) input.placeholder = 'Add a tab to Split View…';
    if (S.palette) {
      S.palette.pick = true;
      renderResults();
    }
  };
})();
