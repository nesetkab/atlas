(() => {
  if (window.top !== window || !/json/i.test(document.contentType || '')) return;
  const body = document.body;
  if (!body) return;
  const raw = body.textContent || '';
  if (!raw.trim() || raw.length > 8e6) return;
  let data;
  try { data = JSON.parse(raw); } catch { return; }
  const el = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined) n.textContent = text;
    return n;
  };
  let budget = 40000;
  const value = (v, depth) => {
    budget--;
    if (v === null) return el('span', 'aj-null', 'null');
    if (typeof v === 'string') {
      const s = el('span', 'aj-str', JSON.stringify(v));
      if (/^https?:\/\//.test(v)) {
        const a = el('a', 'aj-str', JSON.stringify(v));
        a.href = v;
        return a;
      }
      return s;
    }
    if (typeof v === 'number') return el('span', 'aj-num', String(v));
    if (typeof v === 'boolean') return el('span', 'aj-bool', String(v));
    const list = Array.isArray(v);
    const entries = list ? v.map((x, i) => [i, x]) : Object.entries(v);
    const open = list ? '[' : '{';
    const close = list ? ']' : '}';
    if (!entries.length) return el('span', 'aj-punct', open + close);
    const box = el('details', 'aj-box');
    box.open = depth < 3 && budget > 0;
    const sum = el('summary', 'aj-punct', open);
    sum.append(el('span', 'aj-count', ` ${entries.length} ${list ? (entries.length === 1 ? 'item' : 'items') : (entries.length === 1 ? 'key' : 'keys')} `), el('span', 'aj-punct', close));
    box.append(sum);
    const rows = el('div', 'aj-rows');
    for (const [i, [k, x]] of entries.entries()) {
      if (budget <= 0) {
        rows.append(el('div', 'aj-row aj-count', `… ${entries.length - i} more`));
        break;
      }
      const row = el('div', 'aj-row');
      if (!list) row.append(el('span', 'aj-key', JSON.stringify(k)), el('span', 'aj-punct', ': '));
      row.append(value(x, depth + 1));
      rows.append(row);
    }
    box.append(rows, el('div', 'aj-punct aj-close', close));
    return box;
  };
  const style = el('style');
  style.textContent = `
    :root { color-scheme: light dark; --aj-bg: #ffffff; --aj-fg: #1b1c1f; --aj-mute: #85818f; --aj-key: #6e39c1; --aj-str: #1a7f4b; --aj-num: #b4530b; --aj-bool: #1d5fc4; --aj-bar: #f7f7f8; --aj-line: rgba(0, 0, 0, 0.075); }
    @media (prefers-color-scheme: dark) { :root { --aj-bg: #1d1e21; --aj-fg: #ececee; --aj-mute: #8d8899; --aj-key: #c4a8f0; --aj-str: #7fd6a4; --aj-num: #f2b072; --aj-bool: #8fb7ff; --aj-bar: #242528; --aj-line: rgba(255, 255, 255, 0.075); } }
    html, body { margin: 0; background: var(--aj-bg); color: var(--aj-fg); }
    .aj-bar { position: sticky; top: 0; display: flex; gap: 6px; padding: 8px 16px; background: var(--aj-bar); border-bottom: 1px solid var(--aj-line); font: 500 12px -apple-system, system-ui, sans-serif; z-index: 1; }
    .aj-bar button { font: inherit; height: 24px; padding: 0 11px; border-radius: 6px; border: 0; background: transparent; color: var(--aj-mute); cursor: default; }
    .aj-bar button:hover { color: var(--aj-fg); }
    .aj-bar button.on { background: var(--aj-bg); color: var(--aj-fg); box-shadow: 0 0 0 0.5px var(--aj-line), 0 1px 2px rgba(0, 0, 0, 0.08); }
    .aj-view, .aj-raw { padding: 14px 18px 40px; font: 12.5px/1.6 ui-monospace, SFMono-Regular, Menlo, monospace; white-space: pre-wrap; word-break: break-word; }
    .aj-rows { padding-left: 18px; border-left: 1px solid color-mix(in oklab, var(--aj-mute) 25%, transparent); margin-left: 3px; }
    .aj-box > summary { cursor: pointer; list-style: none; display: inline; }
    .aj-box > summary::-webkit-details-marker { display: none; }
    .aj-box:not([open]) > .aj-close { display: none; }
    .aj-box[open] > summary .aj-count, .aj-box[open] > summary > .aj-punct:last-child { display: none; }
    .aj-row > .aj-box { display: inline; }
    .aj-key { color: var(--aj-key); } .aj-str { color: var(--aj-str); } .aj-num { color: var(--aj-num); } .aj-bool, .aj-null { color: var(--aj-bool); }
    .aj-punct, .aj-count { color: var(--aj-mute); } a.aj-str { text-decoration: underline; text-decoration-color: color-mix(in oklab, currentColor 40%, transparent); }
  `;
  const bar = el('div', 'aj-bar');
  const prettyBtn = el('button', 'on', 'Pretty');
  const rawBtn = el('button', '', 'Raw');
  bar.append(prettyBtn, rawBtn);
  const view = el('div', 'aj-view');
  view.append(value(data, 0));
  const rawView = el('pre', 'aj-raw', raw);
  rawView.hidden = true;
  const show = (pretty) => {
    view.hidden = !pretty;
    rawView.hidden = pretty;
    prettyBtn.classList.toggle('on', pretty);
    rawBtn.classList.toggle('on', !pretty);
  };
  prettyBtn.onclick = () => show(true);
  rawBtn.onclick = () => show(false);
  (document.head || document.documentElement).append(style);
  body.replaceChildren(bar, view, rawView);
})();
