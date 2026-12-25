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

  const blockOf = (el, cache) => {
    const seen = [];
    let e = el;
    while (e && e !== document.body) {
      if (cache.has(e)) break;
      seen.push(e);
      const d = getComputedStyle(e).display;
      if (!d.startsWith('inline') && d !== 'contents') break;
      e = e.parentElement;
    }
    const b = (e && cache.get(e)) || e || document.body;
    for (const x of seen) cache.set(x, b);
    return b;
  };

  const collect = (q) => {
    const ranges = [];
    const needle = q.replace(/\s+/g, ' ').toLocaleLowerCase();
    const scope = (window.atlasReader && atlasReader.root()) || document.body;
    if (!needle.trim() || !scope) return ranges;
    const cache = new Map();
    const blocks = new Map();
    const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT, {
      acceptNode(n) {
        const p = n.parentElement;
        if (!p || SKIP.test(p.tagName.toUpperCase())) return NodeFilter.FILTER_REJECT;
        return visible(p, cache) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
      },
    });
    const nodes = [];
    const owner = [];
    const offset = [];
    const chars = [];
    let space = true;
    let block = null;
    let node;
    while ((node = walker.nextNode())) {
      const data = node.data;
      const b = blockOf(node.parentElement, blocks);
      if (b !== block && !space) {
        chars.push(' ');
        owner.push(owner[owner.length - 1]);
        offset.push(offset[offset.length - 1]);
        space = true;
      }
      block = b;
      const k = nodes.push(node) - 1;
      const lower = data.toLocaleLowerCase();
      const same = lower.length === data.length;
      for (let i = 0; i < data.length; i++) {
        const c = data[i];
        const ws = c === ' ' || c === '\n' || c === '\t' || c === '\r' || c === '\f' || c === '\u00a0';
        if (ws && space) continue;
        chars.push(ws ? ' ' : same ? lower[i] : c.toLocaleLowerCase()[0]);
        owner.push(k);
        offset.push(i);
        space = ws;
      }
    }
    const text = chars.join('');
    let i = text.indexOf(needle);
    while (i >= 0 && ranges.length < LIMIT) {
      const last = i + needle.length - 1;
      const r = new Range();
      r.setStart(nodes[owner[i]], offset[i]);
      r.setEnd(nodes[owner[last]], Math.min(offset[last] + 1, nodes[owner[last]].length));
      ranges.push(r);
      i = text.indexOf(needle, i + needle.length);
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
