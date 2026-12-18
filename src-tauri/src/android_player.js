(() => {
  if (window.__youBlockAndroidHooked) return;
  window.__youBlockAndroidHooked = true;

  const bridge = () => window.__youBlockAndroid;

  // PiP mode video isolation CSS.
  const pipStyle = document.createElement("style");
  pipStyle.textContent =
    "html.youblock-pip,html.youblock-pip body{overflow:hidden!important;background:#000!important}" +
    "html.youblock-pip #player-container-id,html.youblock-pip ytm-player,html.youblock-pip .html5-video-player{" +
    "position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;" +
    "max-width:none!important;max-height:none!important;z-index:2147483647!important;background:#000!important}" +
    "html.youblock-pip video{width:100%!important;height:100%!important;object-fit:contain!important}";
  const attachPipStyle = () =>
    document.documentElement
      ? document.documentElement.append(pipStyle)
      : setTimeout(attachPipStyle, 16);
  attachPipStyle();

  window.__youBlockSetPip = (enabled) => {
    document.documentElement?.classList.toggle("youblock-pip", Boolean(enabled));
  };

  // Report active video playback state synchronously to Android for PiP / background audio.
  let lastPlaying = null;
  const syncPlayback = () => {
    const anyPlaying = [...document.querySelectorAll("video")].some(
      (v) => !v.paused && !v.ended && v.readyState > 0
    );
    if (anyPlaying !== lastPlaying) {
      lastPlaying = anyPlaying;
      try {
        bridge()?.onPlaybackChanged(anyPlaying);
      } catch (_) {}
    }
  };

  for (const ev of ["play", "playing", "pause", "ended", "emptied"]) {
    document.addEventListener(ev, syncPlayback, true);
  }
  setInterval(syncPlayback, 1000);

  // Forward vertical scroll deltas (including inner containers on m.youtube.com) to Android toolbar.
  const lastTops = new WeakMap();
  let lastWinY = window.scrollY || 0;
  let rafId = 0;
  let pendingDy = 0;
  let pendingTop = 0;

  const flushScroll = () => {
    rafId = 0;
    if (pendingDy === 0 && pendingTop > 8) return;
    try {
      bridge()?.onWebScroll(pendingDy, pendingTop);
    } catch (_) {}
    pendingDy = 0;
  };

  document.addEventListener(
    "scroll",
    (e) => {
      const target = e.target;
      let top = 0;
      let dy = 0;
      if (target === document || target === document.documentElement || target === document.body) {
        return;
      } else if (target instanceof Element) {
        // Ignore horizontal carousels or small widgets without vertical scrollbars.
        if (target.scrollHeight <= target.clientHeight + 40) return;
        top = target.scrollTop;
        const prev = lastTops.get(target) ?? top;
        dy = top - prev;
        lastTops.set(target, top);
      } else {
        return;
      }
      if (Math.abs(dy) < 2 && top > 8) return;
      pendingDy += dy;
      pendingTop = top;
      if (!rafId) rafId = requestAnimationFrame(flushScroll);
    },
    true
  );
})();
