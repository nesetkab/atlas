(() => {
  if (window.top !== window) return 'frame';
  if (window.__atlasZap) { window.__atlasZap.stop(true); return 'off'; }
  const post = (m) => { try { webkit.messageHandlers.atlasTab.postMessage(JSON.stringify({ t: 'extra', payload: m })); } catch (e) {} };
  const Z = 2147483646;
  const root = document.createElement('div');
  root.setAttribute('style', `all:initial;position:fixed;inset:0;z-index:${Z};pointer-events:none;`);
  const shadow = root.attachShadow({ mode: 'closed' });
  shadow.innerHTML = `<style>
    .box{position:fixed;pointer-events:none;border-radius:4px;background:rgba(226,73,61,.16);box-shadow:0 0 0 2px #e2493d;transition:all .06s ease-out;display:none}
    .tag{position:fixed;pointer-events:none;font:600 11px/1 -apple-system,system-ui,sans-serif;color:#fff;background:#e2493d;padding:4px 6px;border-radius:4px;white-space:nowrap;max-width:60vw;overflow:hidden;text-overflow:ellipsis;display:none}
    .bar{position:fixed;left:50%;bottom:18px;transform:translateX(-50%);display:flex;align-items:center;gap:10px;padding:8px 8px 8px 14px;border-radius:12px;background:#1d1f24;color:#fff;font:500 12.5px -apple-system,system-ui,sans-serif;box-shadow:0 10px 40px rgba(0,0,0,.3);pointer-events:auto}
    .bar b{font-weight:600}
    .bar span{opacity:.6}
    .bar button{all:unset;cursor:default;padding:5px 10px;border-radius:7px;background:rgba(255,255,255,.12);font-weight:500}
    .bar button:hover{background:rgba(255,255,255,.2)}
    .bar button:disabled{opacity:.35}
    .count{font-variant-numeric:tabular-nums}
  </style><div class="box"></div><div class="tag"></div><div class="bar"><b>Zap</b><span class="count">Click an element to hide it</span><button data-a="undo" disabled>Undo</button><button data-a="done">Done</button></div>`;
  const box = shadow.querySelector('.box');
  const tag = shadow.querySelector('.tag');
  const bar = shadow.querySelector('.bar');
  const count = shadow.querySelector('.count');
  const undoBtn = shadow.querySelector('[data-a="undo"]');
  document.documentElement.appendChild(root);
  const stack = [];
  let cur = null;

  const cssEsc = (s) => (window.CSS && CSS.escape ? CSS.escape(s) : String(s).replace(/[^a-zA-Z0-9_-]/g, (c) => '\\' + c));
  const volatile = (s) => /\d{4,}|[a-f0-9]{8,}|^[a-z]{1,3}-[A-Za-z0-9]{5,}$|^(css|sc|jsx|emotion|styled|svelte)-|__[A-Za-z0-9_-]{5,}$|^_[A-Za-z0-9]{4,}$/i.test(s);
  const stateful = (s) => /^(is-|has-)?(hover|active|focus|focused|open|opened|show|shown|visible|selected|current|expanded|collapsed|loading|loaded|animate|animated|fade|in|out)$/i.test(s);
  const stableClass = (c) => c.length > 1 && c.length < 48 && !volatile(c) && !stateful(c);
  const unique = (sel) => { try { return document.querySelectorAll(sel).length === 1; } catch (e) { return false; } };
  const goodId = (id) => id && !volatile(id) && !/^\d/.test(id) && id.length < 64;

  function attrPart(el) {
    for (const a of ['data-testid', 'data-test', 'data-qa', 'data-component', 'aria-label', 'role', 'name']) {
      const v = el.getAttribute(a);
      if (v && v.length < 60 && !volatile(v)) return `[${a}="${v.replace(/"/g, '\\"')}"]`;
    }
    return '';
  }

  function partFor(el) {
    const t = el.tagName.toLowerCase();
    if (goodId(el.id)) return '#' + cssEsc(el.id);
    const cls = [...el.classList].filter(stableClass).slice(0, 2).map((c) => '.' + cssEsc(c)).join('');
    return t + (cls || attrPart(el));
  }

  function nth(el, part) {
    const p = el.parentElement;
    if (!p) return part;
    const sibs = [...p.children].filter((c) => c.tagName === el.tagName);
    if (sibs.length < 2) return part;
    let same;
    try { same = [...p.children].filter((c) => c.matches(part)); } catch (e) { same = sibs; }
    if (same.length < 2) return part;
    return part + `:nth-of-type(${sibs.indexOf(el) + 1})`;
  }

  function selectorFor(el) {
    if (goodId(el.id) && unique('#' + cssEsc(el.id))) return '#' + cssEsc(el.id);
    const parts = [];
    let node = el;
    while (node && node.nodeType === 1 && node !== document.documentElement) {
      let part = partFor(node);
      parts.unshift(part);
      let sel = parts.join(' > ');
      if (unique(sel)) return sel;
      parts[0] = nth(node, part);
      sel = parts.join(' > ');
      if (unique(sel)) return sel;
      if (part.startsWith('#')) break;
      node = node.parentElement;
    }
    return parts.join(' > ');
  }

  function pick(e) {
    let el = document.elementFromPoint(e.clientX, e.clientY);
    if (!el || el === root || el === document.documentElement || el === document.body) return null;
    const r = el.getBoundingClientRect();
    if (r.width >= innerWidth * 0.98 && r.height >= innerHeight * 0.98) return null;
    return el;
  }

  function show(el) {
    cur = el;
    if (!el) { box.style.display = tag.style.display = 'none'; return; }
    const r = el.getBoundingClientRect();
    Object.assign(box.style, { display: 'block', left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
    const name = el.tagName.toLowerCase() + (goodId(el.id) ? '#' + el.id : '') + [...el.classList].filter(stableClass).slice(0, 2).map((c) => '.' + c).join('');
    tag.textContent = name + `  ${Math.round(r.width)}×${Math.round(r.height)}`;
    tag.style.display = 'block';
    tag.style.left = Math.max(4, r.left) + 'px';
    tag.style.top = (r.top > 26 ? r.top - 24 : Math.min(innerHeight - 24, r.bottom + 4)) + 'px';
  }

  function refresh() {
    count.textContent = stack.length ? `${stack.length} hidden` : 'Click an element to hide it';
    undoBtn.disabled = !stack.length;
  }

  function undo() {
    const last = stack.pop();
    if (!last) return;
    last.el.style.removeProperty('display');
    if (last.prev) last.el.style.setProperty('display', last.prev, last.prio);
    post({ kind: 'unzap', sel: last.sel });
    refresh();
  }

  const inBar = (e) => e.composedPath().includes(bar);
  const block = (e) => {
    if (inBar(e)) return;
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
  };
  const onMove = (e) => { if (inBar(e)) { show(null); return; } show(pick(e)); };
  const onClick = (e) => {
    if (inBar(e)) {
      const a = e.composedPath().find((n) => n.dataset && n.dataset.a);
      if (a && a.dataset.a === 'undo') undo();
      if (a && a.dataset.a === 'done') stop(false);
      return;
    }
    block(e);
    const el = cur || pick(e);
    if (!el) return;
    const sel = selectorFor(el);
    stack.push({ el, sel, prev: el.style.getPropertyValue('display'), prio: el.style.getPropertyPriority('display') });
    el.style.setProperty('display', 'none', 'important');
    show(null);
    post({ kind: 'zap', sel });
    refresh();
  };
  const onKey = (e) => {
    if (e.key === 'Escape') { block(e); stop(false); return; }
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'z') { block(e); undo(); }
  };
  const onScroll = () => { if (cur) show(cur); };
  const opts = { capture: true };
  const blockers = ['mousedown', 'mouseup', 'pointerdown', 'pointerup', 'dblclick', 'contextmenu', 'auxclick', 'touchstart'];
  addEventListener('mousemove', onMove, opts);
  addEventListener('click', onClick, opts);
  addEventListener('keydown', onKey, opts);
  addEventListener('scroll', onScroll, opts);
  blockers.forEach((t) => addEventListener(t, block, opts));
  document.documentElement.style.setProperty('cursor', 'crosshair', 'important');

  function stop(silent) {
    removeEventListener('mousemove', onMove, opts);
    removeEventListener('click', onClick, opts);
    removeEventListener('keydown', onKey, opts);
    removeEventListener('scroll', onScroll, opts);
    blockers.forEach((t) => removeEventListener(t, block, opts));
    document.documentElement.style.removeProperty('cursor');
    root.remove();
    delete window.__atlasZap;
    post({ kind: 'zapEnd', silent: !!silent });
  }

  window.__atlasZapUndo = () => {
    const last = stack.pop();
    if (last) { last.el.style.removeProperty('display'); refresh(); }
  };
  window.__atlasZap = { stop };
  post({ kind: 'zapStart' });
  return 'on';
})();
