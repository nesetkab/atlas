'use strict';

const EXT = { items: [], store: null };

const EXT_ICONS = {
  puzzle: '<svg viewBox="0 0 16 16"><path d="M3.5 4.75h2.75a1.25 1.25 0 1 1 2.5 0h2.75V7.5a1.25 1.25 0 1 1 0 2.5v2.75h-8z"/></svg>',
  add: '<svg viewBox="0 0 16 16"><path d="M8 4v8M4 8h8"/></svg>',
};

function extRect(el) {
  const r = el.getBoundingClientRect();
  return [r.left, r.top, r.width, r.height];
}

function extButton(item) {
  const b = document.createElement('button');
  b.className = 'icon-btn small ext-btn';
  b.dataset.ext = item.id;
  b.title = item.label || item.name;
  if (item.actionEnabled === false) b.classList.add('dim');
  b.innerHTML = item.icon ? `<img src="${esc(item.icon)}" alt="">` : `<span class="ext-letter">${esc((item.name || '?').trim().charAt(0).toUpperCase() || '?')}</span>`;
  if (item.badge) {
    const badge = document.createElement('span');
    badge.className = 'ext-badge';
    badge.textContent = item.badge.slice(0, 4);
    b.appendChild(badge);
  }
  return b;
}

function renderExtensions() {
  const bar = $('extbar');
  if (!bar) return;
  const pinned = EXT.items.filter((i) => i.enabled && i.loaded && i.pinned);
  const offer = EXT.store && !EXT.store.installed;
  const els = pinned.map(extButton);
  if (EXT.items.length || offer) {
    const more = document.createElement('button');
    more.className = 'icon-btn small ext-more' + (offer ? ' offer' : '');
    more.id = 'ext-more';
    more.title = 'Extensions';
    more.innerHTML = EXT_ICONS.puzzle;
    els.push(more);
  }
  bar.replaceChildren(...els);
  bar.classList.toggle('on', els.length > 0);
  const chip = $('extinstall');
  if (chip) {
    chip.classList.toggle('on', !!offer);
    if (offer) {
      const s = EXT.store;
      const label = s.installing ? 'Adding to Atlas…' : `Add ${s.name ? '“' + s.name + '”' : 'Extension'} to Atlas`;
      chip.innerHTML = `<button class="ext-chip${s.installing ? ' busy' : ''}" data-store="${esc(s.id)}">${s.installing ? '<span class="spinner"></span>' : EXT_ICONS.add}<span>${esc(label)}</span></button>`;
    } else {
      chip.textContent = '';
    }
  }
  fitExtensions();
  if (typeof sendDragRects === 'function') sendDragRects();
}

function fitExtensions() {
  const bar = $('extbar');
  const host = bar?.parentElement;
  if (!bar || !host) return;
  const buttons = [...bar.querySelectorAll('.ext-btn')];
  const slot = 23;
  const room = host.getBoundingClientRect().width - 150 - slot;
  const fit = Math.max(0, Math.floor(room / slot));
  buttons.forEach((b, i) => (b.hidden = i >= fit));
}

addEventListener('resize', fitExtensions);
if (typeof ResizeObserver === 'function') new ResizeObserver(() => fitExtensions()).observe($('sidebar'));

window.atlasExt = Object.assign(window.atlasExt || {}, {
  extensions(msg) {
    EXT.items = msg.items || [];
    EXT.store = msg.store || null;
    renderExtensions();
  },
});

$('extbar')?.addEventListener('click', (e) => {
  e.stopPropagation();
  const btn = e.target.closest('button');
  if (!btn) return;
  if (btn.dataset.ext) post({ t: 'extAction', id: btn.dataset.ext, rect: extRect(btn) });
  else if (btn.id === 'ext-more') post({ t: 'extMenu', rect: extRect(btn) });
});

$('extbar')?.addEventListener('contextmenu', (e) => {
  const btn = e.target.closest('button[data-ext]');
  e.preventDefault();
  e.stopPropagation();
  if (btn) post({ t: 'extMenu', id: btn.dataset.ext, rect: extRect(btn) });
});

$('extinstall')?.addEventListener('click', (e) => {
  const btn = e.target.closest('[data-store]');
  if (btn && !btn.classList.contains('busy')) cmd('extInstallStore', btn.dataset.store);
});

if (typeof COMMANDS !== 'undefined') {
  COMMANDS.push(
    { name: 'Add Extension to Atlas', cmd: 'extInstallStore' },
    { name: 'Extensions', cmd: 'extMenu' },
    { name: 'Load Unpacked Extension', cmd: 'extLoadUnpacked' },
    { name: 'Get Extensions', cmd: 'extGetMore' },
  );
}

post({ t: 'extHello' });
