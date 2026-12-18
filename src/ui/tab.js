(() => {
  if (window.top !== window) return;
  const post = (m) => { try { webkit.messageHandlers.atlasTab.postMessage(JSON.stringify(m)); } catch (e) {} };
  let lastIcon = '';
  const sendIcon = () => {
    const links = [...document.querySelectorAll('link[rel~="icon"], link[rel="shortcut icon"], link[rel="apple-touch-icon"]')];
    let best = null, bestScore = -1;
    for (const l of links) {
      const sizes = (l.getAttribute('sizes') || '').split('x').map(Number);
      const size = sizes[0] || (l.rel.includes('apple') ? 180 : 16);
      const svg = (l.type || '').includes('svg') || l.href.endsWith('.svg');
      const score = svg ? 1000 : (size >= 32 && size <= 64 ? 500 + size : size);
      if (score > bestScore) { best = l; bestScore = score; }
    }
    const url = best ? best.href : (location.protocol.startsWith('http') ? location.origin + '/favicon.ico' : '');
    if (url && url !== lastIcon) { lastIcon = url; post({ t: 'favicon', url }); }
  };
  sendIcon();
  new MutationObserver(sendIcon).observe(document.head || document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ['href'] });
  let playing = false;
  const media = () => {
    const p = [...document.querySelectorAll('video, audio')].some((m) => !m.paused && !m.ended && !m.muted && m.volume > 0 && m.readyState > 2);
    if (p !== playing) { playing = p; post({ t: 'audio', playing: p }); }
  };
  for (const e of ['play', 'playing', 'pause', 'ended', 'volumechange', 'emptied']) document.addEventListener(e, media, true);
  let hover = '';
  document.addEventListener('mouseover', (e) => {
    const a = e.target.closest && e.target.closest('a[href]');
    const url = a ? a.href : '';
    if (url !== hover) { hover = url; post({ t: 'hover', url }); }
  }, true);
  document.addEventListener('mouseleave', () => { if (hover) { hover = ''; post({ t: 'hover', url: '' }); } });
})();
