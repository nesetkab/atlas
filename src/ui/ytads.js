(() => {
  if (window.top !== window || !/(^|\.)youtube\.com$/.test(location.hostname)) return;
  const style = document.createElement('style');
  style.textContent = '.ytp-ad-overlay-container, .ytp-ad-overlay-slot, #player-ads, ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-promoted-sparkles-web-renderer, ytd-banner-promo-renderer, ytd-statement-banner-renderer, ytd-companion-slot-renderer, .ytd-merch-shelf-renderer { display: none !important; }';
  (document.head || document.documentElement).append(style);
  let watched = null;
  const skip = () => {
    const player = watched;
    if (!player || !player.classList.contains('ad-showing')) return;
    const button = player.querySelector('.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button-container button');
    if (button) button.click();
    const video = player.querySelector('video');
    if (video && isFinite(video.duration) && video.duration > 0 && video.currentTime < video.duration - 0.1) video.currentTime = video.duration;
  };
  const observer = new MutationObserver(skip);
  const find = () => {
    const player = document.querySelector('#movie_player, .html5-video-player');
    if (player && player !== watched) {
      observer.disconnect();
      watched = player;
      observer.observe(player, { attributes: true, attributeFilter: ['class'] });
      player.addEventListener('loadedmetadata', skip, true);
      player.addEventListener('timeupdate', skip, true);
    }
    skip();
  };
  setInterval(find, 1000);
  document.addEventListener('DOMContentLoaded', find);
})();
