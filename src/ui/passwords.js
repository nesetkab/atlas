window.atlasExt = window.atlasExt || {};

(() => {
  let wrap = null;

  function close() {
    if (wrap) { wrap.remove(); wrap = null; }
    document.removeEventListener('keydown', onKey, true);
    setOverlay(false);
  }

  function onKey(e) {
    if (e.key === 'Escape') { e.preventDefault(); close(); }
  }

  const KEY = '<svg viewBox="0 0 16 16"><circle cx="5" cy="8" r="3"/><path d="M8 8h6M12 8v2.5M14 8v3"/></svg>';
  const COPY = '<svg viewBox="0 0 16 16"><rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M3.5 10.5v-7a1 1 0 0 1 1-1h7"/></svg>';

  function render(host, accounts) {
    close();
    wrap = document.createElement('div');
    wrap.className = 'pwlist-wrap';
    wrap.addEventListener('mousedown', (e) => { if (e.target === wrap) close(); });
    const panel = document.createElement('div');
    panel.className = 'pwlist';
    const head = document.createElement('div');
    head.className = 'pwlist-head';
    head.textContent = host ? `Passwords for ${host}` : 'Passwords';
    panel.appendChild(head);
    const input = document.createElement('input');
    input.className = 'pwlist-search';
    input.placeholder = 'Search accounts…';
    input.spellcheck = false;
    panel.appendChild(input);
    const list = document.createElement('div');
    list.className = 'pwlist-rows';
    panel.appendChild(list);

    function draw(filter) {
      list.innerHTML = '';
      const rows = accounts.filter((a) => a.username.toLowerCase().includes(filter));
      if (!rows.length) {
        const empty = document.createElement('div');
        empty.className = 'pwlist-empty';
        empty.textContent = host ? 'No saved passwords for this site.' : 'No saved passwords.';
        list.appendChild(empty);
        return;
      }
      rows.forEach((a) => {
        const row = document.createElement('div');
        row.className = 'pwlist-row';
        row.innerHTML = `<span class="pwlist-key">${KEY}</span><span class="pwlist-user"></span>`;
        row.querySelector('.pwlist-user').textContent = a.username;
        const copyUser = document.createElement('button');
        copyUser.className = 'pwlist-btn';
        copyUser.title = 'Copy username';
        copyUser.textContent = 'User';
        copyUser.addEventListener('click', () => post({ t: 'pwCopy', id: a.id, field: 'username' }));
        const copyPass = document.createElement('button');
        copyPass.className = 'pwlist-btn primary';
        copyPass.title = 'Copy password';
        copyPass.innerHTML = COPY;
        copyPass.addEventListener('click', () => { post({ t: 'pwCopy', id: a.id, field: 'password' }); close(); });
        row.appendChild(copyUser);
        row.appendChild(copyPass);
        list.appendChild(row);
      });
    }

    input.addEventListener('input', () => draw(input.value.trim().toLowerCase()));
    draw('');
    wrap.appendChild(panel);
    document.body.appendChild(wrap);
    document.addEventListener('keydown', onKey, true);
    setOverlay(true);
    input.focus();
  }

  window.atlasExt.passwords = (msg) => render(msg.host || '', msg.accounts || []);
})();
