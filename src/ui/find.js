(() => {
  if (window.atlasFind) return;
  const LIMIT = 5000;
  const SKIP = /^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|OPTION|TEMPLATE|SVG|HEAD|TITLE)$/;
  const hasApi = typeof Highlight === 'function' && window.CSS && CSS.highlights;
  const state = { q: '', ranges: [], index: -1 };

  const ensureStyle = () => {
    if (document.getElementById('atlas-find-style')) return;
    const s = document.createElement('style');
    s.id = 'atlas-find-style';
    s.textContent = '::highlight(atlas-find){background-color:rgba(255,214,10,.45);color:inherit}::highlight(atlas-find-current){background-color:#ff9f0a;color:#000}';
    (document.head || document.documentElement).appendChild(s);
  };

  const visible = (el, cache) => {
    if (cache.has(el)) return cache.get(el);
    const v = el.checkVisibility ? el.checkVisibility({ visibilityProperty: true }) : el.getClientRects().length > 0;
    cache.set(el, v);
    return v;
  };

  const collect = (q) => {
    const ranges = [];
    if (!q || !document.body) return ranges;
    const needle = q.toLocaleLowerCase();
    const cache = new Map();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
      acceptNode(n) {
        const p = n.parentElement;
        if (!p || SKIP.test(p.tagName.toUpperCase()) || !n.data.trim()) return NodeFilter.FILTER_REJECT;
        return visible(p, cache) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
      },
    });
    let node;
    while ((node = walker.nextNode()) && ranges.length < LIMIT) {
      const hay = node.data.toLocaleLowerCase();
      let i = hay.indexOf(needle);
      while (i >= 0 && ranges.length < LIMIT) {
        const r = new Range();
        r.setStart(node, i);
        r.setEnd(node, i + needle.length);
        ranges.push(r);
        i = hay.indexOf(needle, i + needle.length);
      }
    }
    return ranges;
  };

  const paint = () => {
    const cur = state.ranges[state.index];
    if (hasApi) {
      ensureStyle();
      CSS.highlights.set('atlas-find', new Highlight(...state.ranges));
      if (cur) CSS.highlights.set('atlas-find-current', new Highlight(cur));
      else CSS.highlights.delete('atlas-find-current');
    } else if (cur) {
      const sel = getSelection();
      sel.removeAllRanges();
      sel.addRange(cur);
    }
    if (!cur) return;
    const rect = cur.getBoundingClientRect();
    if (rect.top < 60 || rect.bottom > innerHeight - 40 || rect.left < 0 || rect.right > innerWidth) {
      const el = cur.startContainer.parentElement;
      if (el) el.scrollIntoView({ block: 'center', inline: 'nearest' });
      const r2 = cur.getBoundingClientRect();
      if (r2.top < 0 || r2.bottom > innerHeight) window.scrollBy(0, r2.top - innerHeight / 2);
    }
  };

  const firstVisible = () => {
    for (let i = 0; i < state.ranges.length; i++) {
      const r = state.ranges[i].getBoundingClientRect();
      if (r.bottom >= 0 && (r.width || r.height)) return i;
    }
    return 0;
  };

  const result = () => JSON.stringify({ count: state.ranges.length, index: state.index });

  window.atlasFind = {
    run(q) {
      state.q = q;
      state.ranges = collect(q);
      state.index = state.ranges.length ? firstVisible() : -1;
      paint();
      return result();
    },
    step(dir) {
      if (!state.ranges.length || state.ranges.some((r) => !r.startContainer.isConnected)) {
        state.ranges = collect(state.q);
        if (state.index >= state.ranges.length) state.index = -1;
      }
      const n = state.ranges.length;
      if (n) state.index = state.index < 0 ? (dir > 0 ? 0 : n - 1) : (state.index + dir + n) % n;
      paint();
      return result();
    },
    go(q, dir) {
      return q === state.q ? this.step(dir) : this.run(q);
    },
    clear() {
      state.q = '';
      state.ranges = [];
      state.index = -1;
      if (hasApi) {
        CSS.highlights.delete('atlas-find');
        CSS.highlights.delete('atlas-find-current');
      }
      return result();
    },
    selection() {
      const s = String(getSelection() || '').trim();
      return s.length < 200 ? s : '';
    },
  };
})();
