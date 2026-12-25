(() => {
  if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
  const pending = new Map();
  let seq = 0;

  function request(payload) {
    return new Promise((resolve) => {
      const reqId = ++seq;
      pending.set(reqId, resolve);
      try {
        window.webkit.messageHandlers.atlasTab.postMessage(JSON.stringify({ t: 'pw', payload: { ...payload, reqId } }));
      } catch (e) {
        pending.delete(reqId);
        resolve(null);
      }
    });
  }

  window.__atlasPwRecv = (msg) => {
    const resolve = pending.get(msg.reqId);
    if (!resolve) return;
    pending.delete(msg.reqId);
    resolve(msg);
  };

  function fire(el, value) {
    const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, 'value');
    if (setter && setter.set) setter.set.call(el, value);
    else el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  }

  const USER_RE = /user|email|login|account|phone|mobile/i;

  function isUsername(el) {
    if (el.type === 'email' || el.type === 'tel') return true;
    if (el.type !== 'text') return false;
    const hay = [el.name, el.id, el.autocomplete, el.placeholder, el.getAttribute('aria-label')].join(' ');
    return USER_RE.test(hay);
  }

  function partnerUsername(passwordEl) {
    const fields = [...document.querySelectorAll('input')];
    const idx = fields.indexOf(passwordEl);
    for (let i = idx - 1; i >= 0; i--) if (isUsername(fields[i])) return fields[i];
    for (const f of fields) if (isUsername(f)) return f;
    return null;
  }

  function partnerPassword(userEl) {
    const fields = [...document.querySelectorAll('input[type=password]')];
    return fields[0] || null;
  }

  let host = '';
  try { host = location.hostname; } catch (e) {}

  let box = null;
  let anchor = null;

  function close() {
    if (box) { box.remove(); box = null; }
    anchor = null;
    window.removeEventListener('scroll', reposition, true);
    window.removeEventListener('resize', reposition, true);
  }

  function reposition() {
    if (!box || !anchor || !anchor.isConnected) { close(); return; }
    const r = anchor.getBoundingClientRect();
    const d = box.__shadow.querySelector('.pw-drop');
    d.style.left = r.left + 'px';
    d.style.top = (r.bottom + 4) + 'px';
    d.style.minWidth = Math.max(220, r.width) + 'px';
  }

  const CSS = `
    .pw-drop { position: fixed; z-index: 2147483647; background: #ffffff; color: #1d1d1f;
      border: 1px solid rgba(0,0,0,0.12); border-radius: 12px; box-shadow: 0 12px 34px rgba(0,0,0,0.18);
      padding: 6px; font: 13px/1.3 -apple-system, system-ui, sans-serif; overflow: hidden; max-height: 280px; overflow-y: auto; }
    .pw-head { font-size: 11px; font-weight: 600; letter-spacing: 0.04em; text-transform: uppercase;
      color: #86868b; padding: 6px 8px 4px; }
    .pw-row { display: flex; align-items: center; gap: 10px; padding: 8px; border-radius: 8px; cursor: pointer; }
    .pw-row:hover, .pw-row[aria-selected=true] { background: #f1f1f4; }
    .pw-key { width: 18px; height: 18px; flex: none; color: #86868b; }
    .pw-user { font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
    .pw-sub { font-size: 11px; color: #86868b; }
    @media (prefers-color-scheme: dark) {
      .pw-drop { background: #2a2a2d; color: #f5f5f7; border-color: rgba(255,255,255,0.12); box-shadow: 0 12px 34px rgba(0,0,0,0.5); }
      .pw-row:hover, .pw-row[aria-selected=true] { background: #3a3a3e; }
    }`;

  const KEY_SVG = '<svg class="pw-key" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4"><circle cx="5" cy="8" r="3"/><path d="M8 8h6M12 8v2.5M14 8v3"/></svg>';

  async function openDropdown(el, kind) {
    const res = await request({ op: 'query', host });
    if (!res || !res.items || !res.items.length) { close(); return; }
    close();
    anchor = el;
    const holder = document.createElement('div');
    holder.style.cssText = 'all: initial; position: fixed; inset: 0; pointer-events: none;';
    const shadow = holder.attachShadow({ mode: 'closed' });
    holder.__shadow = shadow;
    const style = document.createElement('style');
    style.textContent = CSS;
    const drop = document.createElement('div');
    drop.className = 'pw-drop';
    drop.style.pointerEvents = 'auto';
    const head = document.createElement('div');
    head.className = 'pw-head';
    head.textContent = 'Saved Passwords';
    drop.appendChild(head);
    res.items.forEach((it) => {
      const row = document.createElement('div');
      row.className = 'pw-row';
      row.innerHTML = `${KEY_SVG}<div><div class="pw-user"></div><div class="pw-sub">Password for ${host}</div></div>`;
      row.querySelector('.pw-user').textContent = it.username;
      row.addEventListener('mousedown', (e) => { e.preventDefault(); choose(el, kind, it.id); });
      drop.appendChild(row);
    });
    shadow.appendChild(style);
    shadow.appendChild(drop);
    (document.body || document.documentElement).appendChild(holder);
    box = holder;
    reposition();
    window.addEventListener('scroll', reposition, true);
    window.addEventListener('resize', reposition, true);
  }

  async function choose(el, kind, id) {
    const res = await request({ op: 'fill', id });
    close();
    if (!res || res.op !== 'credential') return;
    let userEl = kind === 'username' ? el : partnerUsername(el);
    let passEl = kind === 'password' ? el : partnerPassword(el);
    if (userEl && res.username) fire(userEl, res.username);
    if (passEl && res.password) fire(passEl, res.password);
  }

  document.addEventListener('focusin', (e) => {
    const el = e.target;
    if (!(el instanceof HTMLInputElement)) return;
    if (el.type === 'password') openDropdown(el, 'password');
    else if (isUsername(el)) openDropdown(el, 'username');
  }, true);

  document.addEventListener('focusout', () => setTimeout(() => { if (box && !box.contains(document.activeElement)) close(); }, 150), true);
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') close(); }, true);

  let lastOffer = '';

  function captureSubmit(scope) {
    const root = scope && scope.querySelector ? scope : document;
    const pass = [...root.querySelectorAll('input[type=password]')].find((p) => p.value) || null;
    if (!pass) return;
    const userEl = partnerUsername(pass);
    const username = userEl && userEl.value ? userEl.value.trim() : '';
    const password = pass.value;
    if (!username || !password) return;
    const sig = username + '\u0000' + password;
    if (sig === lastOffer) return;
    lastOffer = sig;
    request({ op: 'offer', host, username, password });
  }

  document.addEventListener('submit', (e) => captureSubmit(e.target), true);
  document.addEventListener('click', (e) => {
    const b = e.target instanceof Element ? e.target.closest('button, input[type=submit], input[type=button], [role=button]') : null;
    if (!b || (b.form && b.type !== 'submit')) return;
    const scope = b.closest('form') || document;
    setTimeout(() => captureSubmit(scope), 0);
  }, true);
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && e.target instanceof HTMLInputElement && (e.target.type === 'password' || isUsername(e.target))) {
      captureSubmit(e.target.form || document);
    }
  }, true);
  window.addEventListener('pagehide', () => captureSubmit(document), true);
})();
