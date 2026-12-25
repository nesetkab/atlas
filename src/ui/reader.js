(() => {
  if (window.atlasReader) return;
  const NEGATIVE = /(^|[\s_-])(ad|ads|advert|banner|breadcrumb|combx|comment|community|cover-wrap|disqus|extra|footer|gdpr|header|hidden|legends|menu|meta|modal|nav|newsletter|outbrain|pager|pagination|popup|promo|related|remark|replies|rss|share|shoutbox|sidebar|skyscraper|social|sponsor|subscribe|supplemental|tags|taboola|tool|toolbar|widget|cookie|consent|recirc|signup|paywall)([\s_-]|$)/i;
  const POSITIVE = /article|body|content|entry|hentry|h-entry|main|page|post|text|blog|story|prose|markdown/i;
  const DROP = 'script, style, noscript, iframe:not([src*="youtube"]):not([src*="vimeo"]), form, button, input, select, textarea, nav, aside, footer, dialog, svg:not(figure svg), [role="navigation"], [role="complementary"], [role="dialog"], [aria-hidden="true"], [hidden], link, meta, object, embed, canvas';
  const KEEP_ATTRS = new Set(['href', 'src', 'srcset', 'alt', 'title', 'colspan', 'rowspan', 'datetime', 'start', 'type', 'width', 'height']);
  let host = null;
  let saved = null;
  let size = 20;
  let shadowWrap = null;

  const meta = (...names) => {
    for (const n of names) {
      const el = document.querySelector(`meta[property="${n}"], meta[name="${n}"]`);
      if (el && el.content && el.content.trim()) return el.content.trim();
    }
    return '';
  };

  const textLen = (el) => (el.textContent || '').replace(/\s+/g, ' ').trim().length;
  const linkDensity = (el) => {
    const total = textLen(el) || 1;
    let links = 0;
    for (const a of el.querySelectorAll('a')) links += textLen(a);
    return links / total;
  };
  const classWeight = (el) => {
    const s = `${el.className && el.className.baseVal === undefined ? el.className : ''} ${el.id || ''}`;
    let w = 0;
    if (NEGATIVE.test(s)) w -= 25;
    if (POSITIVE.test(s)) w += 25;
    return w;
  };

  const pickRoot = () => {
    const direct = document.querySelector('[itemprop="articleBody"], .article-body, .post-content, .entry-content, .article__body, .story-body, #article-body');
    if (direct && textLen(direct) > 500) return direct;
    const articles = [...document.querySelectorAll('article')].filter((a) => textLen(a) > 500);
    if (articles.length === 1) return articles[0];
    const scores = new Map();
    const add = (el, s) => {
      if (!el || el === document.documentElement) return;
      if (!scores.has(el)) scores.set(el, classWeight(el) + (el.tagName === 'ARTICLE' ? 10 : el.tagName === 'MAIN' ? 5 : 0));
      scores.set(el, scores.get(el) + s);
    };
    for (const p of document.querySelectorAll('p, pre, blockquote, li > p, td')) {
      const len = textLen(p);
      if (len < 25) continue;
      const s = 1 + (p.textContent.match(/[,，、]/g) || []).length + Math.min(Math.floor(len / 100), 3);
      add(p.parentElement, s);
      add(p.parentElement && p.parentElement.parentElement, s / 2);
      add(p.parentElement && p.parentElement.parentElement && p.parentElement.parentElement.parentElement, s / 3);
    }
    let best = null;
    let bestScore = 0;
    for (const [el, s] of scores) {
      const score = s * (1 - linkDensity(el));
      if (score > bestScore) {
        best = el;
        bestScore = score;
      }
    }
    if (!best) return articles.sort((a, b) => textLen(b) - textLen(a))[0] || null;
    while (best.parentElement && best.parentElement !== document.body) {
      const parent = best.parentElement;
      const ps = parent.querySelectorAll(':scope > * p').length;
      if (ps > best.querySelectorAll('p').length * 1.4 && textLen(parent) < textLen(best) * 2.2 && linkDensity(parent) < 0.3) best = parent;
      else break;
    }
    return best;
  };

  const absolutize = (el) => {
    for (const img of el.querySelectorAll('img')) {
      const lazy = img.getAttribute('data-src') || img.getAttribute('data-lazy-src') || img.getAttribute('data-original') || img.getAttribute('data-url');
      if (lazy) img.setAttribute('src', lazy);
      const lazySet = img.getAttribute('data-srcset') || img.getAttribute('data-lazy-srcset');
      if (lazySet) img.setAttribute('srcset', lazySet);
      if (img.getAttribute('src')) img.setAttribute('src', new URL(img.getAttribute('src'), location.href).href);
    }
    for (const s of el.querySelectorAll('source[data-srcset]')) s.setAttribute('srcset', s.getAttribute('data-srcset'));
    for (const a of el.querySelectorAll('a[href]')) {
      try {
        a.setAttribute('href', new URL(a.getAttribute('href'), location.href).href);
      } catch (e) {}
    }
  };

  const clean = (root, title) => {
    const el = root.cloneNode(true);
    const originals = [root, ...root.querySelectorAll('*')];
    const copies = [el, ...el.querySelectorAll('*')];
    const hidden = new Set();
    originals.forEach((o, i) => {
      if (o.nodeType === 1 && o.checkVisibility && !o.checkVisibility() && !/^(IMG|PICTURE|SOURCE|BR|WBR)$/.test(o.tagName)) hidden.add(copies[i]);
      else if (o.tagName === 'IMG' && o.complete && o.getBoundingClientRect().width > 0 && o.getBoundingClientRect().width < 100 && o.getBoundingClientRect().height < 100) hidden.add(copies[i]);
    });
    for (const h of hidden) h.remove();
    absolutize(el);
    el.querySelectorAll(DROP).forEach((n) => n.remove());
    for (const n of [...el.querySelectorAll('*')]) {
      if (!el.contains(n)) continue;
      const tag = n.tagName;
      if (/^(P|IMG|PICTURE|SOURCE|FIGURE|FIGCAPTION|PRE|CODE|TABLE|THEAD|TBODY|TR|TD|TH|H[1-6]|BLOCKQUOTE|LI|A|EM|STRONG|B|I|SUP|SUB|BR|HR)$/.test(tag)) continue;
      if (n.querySelector('img, picture, video, figure')) continue;
      const weight = classWeight(n);
      const len = textLen(n);
      if (weight < 0 && !n.querySelector('p, img, pre') ) n.remove();
      else if (weight < 0 && len < 600 && linkDensity(n) > 0.2) n.remove();
      else if (/^(UL|OL|DIV|SECTION)$/.test(tag) && len < 300 && linkDensity(n) > 0.5) n.remove();
    }
    const top = (n) => {
      let cur = n;
      while (cur.parentElement && cur.parentElement !== el && textLen(cur.parentElement) < 160 && !cur.parentElement.querySelector('img, picture, video, figure')) cur = cur.parentElement;
      return cur;
    };
    for (const t of [...el.querySelectorAll('time')]) if (el.contains(t) && textLen(top(t)) < 160) top(t).remove();
    for (const a of [...el.querySelectorAll('a')]) if (el.contains(a) && /^\s*\d*\s*comments?\b/i.test(a.textContent) && textLen(top(a)) < 100) top(a).remove();
    for (const n of [...el.querySelectorAll('p, div, span')]) if (el.contains(n) && /^\s*by\s/i.test(n.textContent) && textLen(n) < 80) n.remove();
    for (const h of el.querySelectorAll('h1, h2')) {
      if (textLen(h) && h.textContent.trim().replace(/\s+/g, ' ') === title) h.remove();
    }
    for (const n of [el, ...el.querySelectorAll('*')]) {
      for (const a of [...n.attributes]) if (!KEEP_ATTRS.has(a.name)) n.removeAttribute(a.name);
      if (n.tagName === 'IMG') {
        n.removeAttribute('width');
        n.removeAttribute('height');
        n.setAttribute('loading', 'lazy');
      }
    }
    for (const n of [...el.querySelectorAll('div, section, span, li, ul, ol, p')]) {
      const text = n.tagName === 'SPAN' ? n.textContent : n.textContent.trim();
      if (!text && !n.querySelector('img, picture, video, iframe')) n.remove();
    }
    return el;
  };

  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

  const CSS_TEXT = `
:host { all: initial; }
.wrap { position: fixed; inset: 0; overflow-y: auto; overscroll-behavior: contain; outline: none;
  --bg: #fbfaf7; --fg: #1f1f1f; --fg2: #6b6b6b; --rule: rgba(0,0,0,.09); --link: #9a4b16; --code: #f1efe9; --size: 20px;
  background: var(--bg); color: var(--fg); -webkit-font-smoothing: antialiased; }
@media (prefers-color-scheme: dark) {
  .wrap { --bg: #1b1b1d; --fg: #e6e4df; --fg2: #9a9893; --rule: rgba(255,255,255,.1); --link: #f0a36b; --code: #26262a; }
}
.bar { position: sticky; top: 0; display: flex; align-items: center; gap: 4px; height: 44px; padding: 0 12px 0 20px;
  background: var(--bg);
  font: 500 12.5px -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif; color: var(--fg2); z-index: 1; }
.bar .site { flex: 1; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.bar button { all: unset; display: inline-flex; align-items: center; justify-content: center; height: 28px; min-width: 28px; padding: 0 6px;
  border-radius: 6px; color: var(--fg2); cursor: default; font: 500 13px -apple-system, sans-serif; }
.bar button:hover { background: var(--rule); color: var(--fg); }
.bar svg { width: 16px; height: 16px; }
article { max-width: 680px; margin: 0 auto; padding: 28px 28px 120px; font-family: ui-serif, "New York", "Iowan Old Style", Charter, Georgia, serif;
  font-size: var(--size); line-height: 1.62; letter-spacing: .003em; font-kerning: normal; hanging-punctuation: first; }
header { margin-bottom: 36px; padding-bottom: 28px; border-bottom: 1px solid var(--rule); }
.kicker { font: 600 12px -apple-system, sans-serif; letter-spacing: .06em; text-transform: uppercase; color: var(--link); margin-bottom: 14px; }
h1.title { font-size: 2.05em; line-height: 1.12; letter-spacing: -.015em; font-weight: 700; margin: 0 0 16px; text-wrap: balance; }
.byline { font: 14px/1.5 -apple-system, sans-serif; color: var(--fg2); }
.content p { margin: 0 0 1.05em; }
.content h2, .content h3, .content h4 { font-family: ui-serif, "New York", Georgia, serif; line-height: 1.25; margin: 1.8em 0 .55em; letter-spacing: -.01em; text-wrap: balance; }
.content h2 { font-size: 1.4em; } .content h3 { font-size: 1.18em; } .content h4 { font-size: 1em; }
.content a { color: inherit; text-decoration: underline; text-decoration-color: color-mix(in srgb, var(--link) 55%, transparent); text-decoration-thickness: 1px; text-underline-offset: 3px; }
.content a:hover { color: var(--link); }
.content img, .content picture, .content video { display: block; max-width: 100%; height: auto; margin: 1.6em auto; border-radius: 4px; }
.content figure { margin: 2em 0; }
.content figure img { margin: 0 auto; }
.content figcaption { font: 13.5px/1.45 -apple-system, sans-serif; color: var(--fg2); margin-top: 10px; }
.content blockquote { margin: 1.6em 0; padding: 0 0 0 1.1em; border-left: 3px solid var(--link); color: var(--fg); font-style: italic; }
.content pre { font: 14px/1.55 ui-monospace, SFMono-Regular, Menlo, monospace; background: var(--code); padding: 16px 18px; border-radius: 8px; overflow-x: auto; margin: 1.5em 0; }
.content code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: .84em; background: var(--code); padding: .1em .35em; border-radius: 4px; }
.content pre code { background: none; padding: 0; font-size: inherit; }
.content ul, .content ol { padding-left: 1.4em; margin: 0 0 1.1em; }
.content li { margin: .35em 0; }
.content hr { border: 0; border-top: 1px solid var(--rule); margin: 2.4em 0; }
.content table { border-collapse: collapse; width: 100%; font: 15px/1.45 -apple-system, sans-serif; margin: 1.6em 0; }
.content td, .content th { border-bottom: 1px solid var(--rule); padding: 8px 10px; text-align: left; vertical-align: top; }
.content iframe { width: 100%; aspect-ratio: 16 / 9; border: 0; border-radius: 6px; margin: 1.6em 0; }
::highlight(atlas-find) { background-color: rgba(255,214,10,.45); color: inherit; }
::highlight(atlas-find-current) { background-color: #ff9f0a; color: #000; }
`;

  const ICON_CLOSE = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M4 4l8 8M12 4l-8 8"/></svg>';

  const open = () => {
    const ogTitle = meta('og:title', 'twitter:title');
    const h1 = document.querySelector('article h1, main h1, h1');
    const title = ((h1 && textLen(h1) > 10 ? h1.textContent : '') || ogTitle || document.title).trim().replace(/\s+/g, ' ');
    const root = pickRoot();
    if (!root || textLen(root) < 400) return 'none';
    const body = clean(root, title);
    if (textLen(body) < 300) return 'none';
    const site = meta('og:site_name', 'application-name') || location.hostname.replace(/^www\./, '');
    const author = meta('author', 'article:author', 'parsely-author', 'sailthru.author');
    const authorText = author && !/^https?:/.test(author) ? author : (document.querySelector('[rel="author"], .byline, .author-name, [itemprop="author"]') || {}).textContent || '';
    const published = meta('article:published_time', 'datePublished', 'date', 'parsely-pub-date');
    let date = '';
    if (published) {
      const d = new Date(published);
      if (!isNaN(d)) date = d.toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' });
    }
    const words = (body.textContent || '').trim().split(/\s+/).length;
    const minutes = Math.max(1, Math.round(words / 230));
    const byline = [authorText.trim().replace(/\s+/g, ' ').slice(0, 80), date, `${minutes} min read`].filter(Boolean).join('  ·  ');

    host = document.createElement('atlas-reader');
    host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;display:block;';
    const shadow = host.attachShadow({ mode: 'closed' });
    shadow.innerHTML = `<style>${CSS_TEXT}</style><div class="wrap" tabindex="-1"><div class="bar"><span class="site">${esc(site)}</span><button data-act="smaller" title="Smaller text">A−</button><button data-act="larger" title="Larger text">A+</button><button data-act="close" title="Exit Reader">${ICON_CLOSE}</button></div><article><header><div class="kicker">${esc(site)}</div><h1 class="title">${esc(title)}</h1><div class="byline">${esc(byline)}</div></header><div class="content"></div></article></div>`;
    const content = shadow.querySelector('.content');
    while (body.firstChild) content.appendChild(body.firstChild);
    const wrap = shadow.querySelector('.wrap');
    shadowWrap = wrap;
    wrap.style.setProperty('--size', size + 'px');
    shadow.addEventListener('click', (e) => {
      const b = e.target.closest && e.target.closest('button[data-act]');
      if (!b) return;
      const act = b.dataset.act;
      if (act === 'close') return close();
      size = Math.min(28, Math.max(15, size + (act === 'larger' ? 1 : -1)));
      wrap.style.setProperty('--size', size + 'px');
    });
    saved = { overflow: document.documentElement.style.overflow, scroll: scrollY, key: (e) => { if (e.key === 'Escape') { e.preventDefault(); close(); } } };
    document.addEventListener('keydown', saved.key, true);
    document.documentElement.style.overflow = 'hidden';
    document.documentElement.appendChild(host);
    wrap.focus({ preventScroll: true });
    return 'on';
  };

  const close = () => {
    if (!host) return 'off';
    host.remove();
    host = null;
    shadowWrap = null;
    if (saved) {
      document.documentElement.style.overflow = saved.overflow;
      document.removeEventListener('keydown', saved.key, true);
      scrollTo(0, saved.scroll);
      saved = null;
    }
    return 'off';
  };

  window.atlasReader = {
    toggle() {
      return host ? close() : open();
    },
    active() {
      return !!host;
    },
    root() {
      return shadowWrap;
    },
    scroll(y) {
      const wrap = shadowWrap;
      if (wrap) wrap.scrollTop = y;
      return wrap ? wrap.scrollHeight : 0;
    },
  };
})();
