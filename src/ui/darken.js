(() => {
  const CSS = 'html{filter:invert(1) hue-rotate(180deg) contrast(.86)!important;background:#ececec!important}img,video,picture,canvas,iframe,embed,object,[style*="background-image"]{filter:invert(1) hue-rotate(180deg)!important}';
  let state = { sites: [], all: false, exclude: [] };
  const host = () => location.host.replace(/^www\./, '');
  const systemDark = () => matchMedia('(prefers-color-scheme: dark)').matches;
  const luminance = (color) => {
    const m = /rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?/.exec(color || '');
    if (!m || (m[4] !== undefined && Number(m[4]) < 0.5)) return null;
    return (0.2126 * m[1] + 0.7152 * m[2] + 0.0722 * m[3]) / 255;
  };
  const bright = () => {
    const meta = document.querySelector('meta[name="color-scheme"]');
    if (meta && /dark/.test(meta.content)) return false;
    const body = document.body;
    const lum = (body && luminance(getComputedStyle(body).backgroundColor)) ?? luminance(getComputedStyle(document.documentElement).backgroundColor) ?? 1;
    return lum > 0.6;
  };
  const wanted = () => {
    const h = host();
    if (state.sites.includes(h)) return true;
    if (!state.all || state.exclude.includes(h) || !systemDark()) return false;
    const el = document.getElementById('atlas-darken');
    if (el) return true;
    return !!document.body && bright();
  };
  const apply = () => {
    const on = wanted();
    let el = document.getElementById('atlas-darken');
    if (on && !el) {
      el = document.createElement('style');
      el.id = 'atlas-darken';
      el.textContent = CSS;
      (document.head || document.documentElement).append(el);
    } else if (!on && el) {
      el.remove();
    }
  };
  window.__atlasDark = (next) => {
    state = Array.isArray(next) ? { sites: next, all: false, exclude: [] } : next;
    const el = document.getElementById('atlas-darken');
    if (el && !state.sites.includes(host()) && !(state.all && !state.exclude.includes(host()))) el.remove();
    apply();
  };
  document.addEventListener('DOMContentLoaded', apply);
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
    const el = document.getElementById('atlas-darken');
    if (el && !state.sites.includes(host())) el.remove();
    apply();
  });
})();
