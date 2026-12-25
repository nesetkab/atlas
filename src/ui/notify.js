(() => {
  const handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.atlasNotify;
  if (!handler || !window.isSecureContext || window.__atlasNotifyPerm) return;
  const send = msg => handler.postMessage(JSON.stringify(msg));
  const origin = location.origin;
  let perms = {};
  let seq = 0;
  const waiting = new Map();
  const live = new Map();
  const state = () => perms[origin] || 'default';
  const hidden = { configurable: false, enumerable: false, writable: false };
  Object.defineProperty(window, '__atlasNotifyPerm', { ...hidden, value: map => { perms = Object.assign({}, map); } });
  Object.defineProperty(window, '__atlasNotifyEvent', {
    ...hidden,
    value: (id, kind, value) => {
      if (kind === 'permission') {
        if (value === 'granted' || value === 'denied') perms[origin] = value;
        const done = waiting.get(id);
        waiting.delete(id);
        if (done) done(value);
      } else if (kind === 'click') {
        const n = live.get(id);
        if (n) n._fire('click');
      }
    },
  });
  class Notification extends EventTarget {
    constructor(title, options = {}) {
      super();
      if (arguments.length === 0) throw new TypeError("Failed to construct 'Notification': 1 argument required.");
      this.title = String(title);
      this.body = options.body == null ? '' : String(options.body);
      this.tag = options.tag == null ? '' : String(options.tag);
      this.icon = options.icon == null ? '' : String(options.icon);
      this.data = options.data === undefined ? null : options.data;
      this.silent = !!options.silent;
      this.requireInteraction = !!options.requireInteraction;
      this.dir = options.dir || 'auto';
      this.lang = options.lang || '';
      this.onclick = null;
      this.onshow = null;
      this.onclose = null;
      this.onerror = null;
      this._id = ++seq;
      if (state() !== 'granted') {
        setTimeout(() => this._fire('error'));
        return;
      }
      live.set(this._id, this);
      send({ op: 'show', id: this._id, title: this.title, body: this.body, tag: this.tag });
      setTimeout(() => this._fire('show'));
    }
    close() {
      if (!live.has(this._id)) return;
      live.delete(this._id);
      send({ op: 'close', id: this._id });
      this._fire('close');
    }
    _fire(type) {
      const event = new Event(type, { cancelable: true });
      const fn = this['on' + type];
      if (typeof fn === 'function') fn.call(this, event);
      this.dispatchEvent(event);
      if (type === 'click' && !event.defaultPrevented) window.focus();
    }
    static get permission() {
      return state();
    }
    static get maxActions() {
      return 0;
    }
    static requestPermission(callback) {
      return new Promise(resolve => {
        const id = ++seq;
        waiting.set(id, value => {
          if (typeof callback === 'function') callback(value);
          resolve(value);
        });
        send({ op: 'request', id });
      });
    }
  }
  Object.defineProperty(window, 'Notification', { value: Notification, writable: true, configurable: true });
  const perms_api = navigator.permissions;
  if (perms_api && perms_api.query) {
    const query = perms_api.query.bind(perms_api);
    perms_api.query = desc => {
      if (desc && (desc.name === 'notifications' || desc.name === 'push')) {
        const s = state();
        const status = Object.assign(new EventTarget(), { name: desc.name, state: s === 'default' ? 'prompt' : s, onchange: null });
        return Promise.resolve(status);
      }
      return query(desc);
    };
  }
})();
