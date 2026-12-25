(() => {
  const CSS = 'html{filter:invert(1) hue-rotate(180deg) contrast(.86)!important;background:#ececec!important}img,video,picture,canvas,iframe,embed,object,[style*="background-image"]{filter:invert(1) hue-rotate(180deg)!important}';
  let sites = [];
  const host = () => location.host.replace(/^www\./, '');
  const apply = () => {
    const on = sites.includes(host());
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
  window.__atlasDark = (list) => {
    sites = list;
    apply();
  };
})();
