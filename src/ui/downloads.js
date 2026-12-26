'use strict';

(() => {
  const btn = document.getElementById('btn-library');
  if (!btn) return;
  const base = btn.innerHTML;
  const R = 6.2;
  const C = 2 * Math.PI * R;
  let seen = new Set();
  let unseen = false;
  let primed = false;

  function render(items) {
    const active = items.filter((d) => d.state === 'starting' || d.state === 'downloading');
    btn.classList.toggle('dl-active', active.length > 0);
    btn.classList.toggle('dl-unseen', unseen && !active.length);
    if (active.length) {
      const p = active.reduce((a, d) => a + (d.progress || 0), 0) / active.length;
      const off = C * (1 - Math.max(0.04, Math.min(1, p)));
      const bar = btn.querySelector('.dl-bar');
      if (bar) bar.setAttribute('stroke-dashoffset', off);
      else btn.innerHTML = `<svg viewBox="0 0 16 16" class="dl-ring"><circle cx="8" cy="8" r="${R}" class="dl-track"/><circle cx="8" cy="8" r="${R}" class="dl-bar" stroke-dasharray="${C}" stroke-dashoffset="${off}"/><path d="M8 5.2v5M5.9 8.3 8 10.4l2.1-2.1" class="dl-arrow"/></svg>`;
      btn.title = active.length === 1 ? `Downloading ${active[0].filename || 'file'} (${Math.round(p * 100)}%)` : `Downloading ${active.length} files`;
    } else {
      if (!btn.querySelector('.dl-dot')) btn.innerHTML = base + '<span class="dl-dot"></span>';
      btn.title = unseen ? 'Library (download finished)' : 'Library';
    }
  }

  window.dlBadge = (items) => {
    const done = items.filter((d) => d.state === 'done');
    if (primed && done.some((d) => !seen.has(d.id))) {
      unseen = true;
      btn.classList.remove('dl-bump');
      void btn.offsetWidth;
      btn.classList.add('dl-bump');
    }
    seen = new Set(done.map((d) => d.id));
    primed = true;
    const cur = S.win && S.data.tabs ? S.data.tabs[S.win.active] : null;
    if (cur && (cur.url || '').startsWith('atlas://library')) unseen = false;
    render(items);
  };

  btn.addEventListener('click', () => {
    unseen = false;
    render(S.downloads || []);
  });
})();
