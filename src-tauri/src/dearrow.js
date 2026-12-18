// Replaces clickbait titles and thumbnails with the crowdsourced ones from DeArrow
// (https://dearrow.ajay.app). Only a 4-character hash prefix of each video id is sent.
(() => {
  const API = "https://sponsor.ajay.app/api/branding/";
  const THUMB_API = "https://dearrow-thumb.ajay.app/api/v1/getThumbnail";
  const CONTAINERS = [
    "ytd-rich-item-renderer",
    "ytd-video-renderer",
    "ytd-compact-video-renderer",
    "ytd-grid-video-renderer",
    "ytd-playlist-video-renderer",
    "ytd-playlist-panel-video-renderer",
    "yt-lockup-view-model",
    "ytm-rich-item-renderer",
    "ytm-video-with-context-renderer",
    "ytm-compact-video-renderer",
    "ytm-playlist-video-renderer",
    "ytm-media-item",
    "ytm-lockup-view-model",
    "ytm-video-card-renderer",
  ].join(",");
  const TITLE_SELECTORS = [
    "#video-title",
    ".yt-lockup-metadata-view-model__title",
    ".media-item-headline .yt-core-attributed-string",
    "h3.media-item-headline",
    "h4.compact-media-item-headline .yt-core-attributed-string",
    "h4.compact-media-item-headline",
  ].join(", ");

  const branding = new Map(); // videoId -> { title, thumb } | null
  const pending = new Set();
  let lastError = 0;

  const sha256 = async (text) => {
    const buf = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
    return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
  };

  const usable = (x) => x && (x.locked || x.votes >= 0);

  function parse(id, data) {
    const result = { title: null, thumb: null };
    const title = data?.titles?.find((t) => !t.original && usable(t));
    if (title) result.title = title.title.replace(/^>/, "").replace(/ >/g, " ").trim();
    const thumb = data?.thumbnails?.find((t) => !t.original && usable(t));
    if (thumb && thumb.timestamp != null) {
      result.thumb = `${THUMB_API}?videoID=${id}&time=${thumb.timestamp}`;
    }
    return result.title || result.thumb ? result : null;
  }

  async function fetchBranding(id) {
    if (branding.has(id) || pending.has(id)) return;
    pending.add(id);
    try {
      const prefix = (await sha256(id)).slice(0, 4);
      const res = await fetch(`${API}${prefix}`);
      if (res.ok) {
        const all = await res.json();
        for (const [vid, data] of Object.entries(all)) branding.set(vid, parse(vid, data));
      } else if (res.status !== 404) {
        throw new Error(`HTTP ${res.status}`);
      }
      if (!branding.has(id)) branding.set(id, null);
    } catch (e) {
      console.warn("DeArrow: could not load branding", e);
      branding.set(id, null);
      // Once per minute at most, so a whole page of failures shows one toast.
      if (Date.now() - lastError > 60000) {
        lastError = Date.now();
        toast("DeArrow is unavailable right now; original titles and thumbnails are shown.", "error");
      }
    } finally {
      pending.delete(id);
      schedule();
    }
  }

  const idFromHref = (href) => href?.match(/[?&]v=([\w-]{11})/)?.[1] ?? null;

  function setTitle(el, title) {
    const target = el.querySelector("span") ?? el;
    if (target.textContent !== title) target.textContent = title;
    if (el.getAttribute("title") !== null && el.getAttribute("title") !== title) {
      el.setAttribute("title", title);
    }
  }

  function setThumb(container, id, url) {
    for (const img of container.querySelectorAll("img")) {
      if (img.src.includes(`/vi/${id}/`) || img.src.includes(`/vi_webp/${id}/`)) {
        img.src = url;
      }
    }
  }

  function apply(container, id) {
    const info = branding.get(id);
    if (!info) return;
    if (info.title) {
      for (const el of container.querySelectorAll(TITLE_SELECTORS)) setTitle(el, info.title);
    }
    if (info.thumb) setThumb(container, id, info.thumb);
  }

  function scan() {
    // Video tiles: find each tile's video id from its watch link.
    for (const link of document.querySelectorAll('a[href*="/watch?v="]')) {
      const id = idFromHref(link.getAttribute("href"));
      const container = link.closest(CONTAINERS);
      if (!id || !container) continue;
      if (!branding.has(id)) fetchBranding(id);
      else apply(container, id);
    }
    // Title above the video on the watch page.
    if (location.pathname === "/watch") {
      const id = new URLSearchParams(location.search).get("v");
      if (id) {
        if (!branding.has(id)) fetchBranding(id);
        else if (branding.get(id)?.title) {
          const h1 = document.querySelector(
            "h1.ytd-watch-metadata yt-formatted-string, ytd-watch-metadata h1, h2.slim-video-information-title .yt-core-attributed-string, h2.slim-video-information-title"
          );
          if (h1) setTitle(h1, branding.get(id).title);
        }
      }
    }
  }

  let timer = 0;
  function schedule() {
    if (timer) return;
    timer = setTimeout(() => {
      timer = 0;
      scan();
    }, 250);
  }

  const start = () => {
    new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
    schedule();
  };
  if (document.documentElement) start();
  else document.addEventListener("DOMContentLoaded", start);
})();
