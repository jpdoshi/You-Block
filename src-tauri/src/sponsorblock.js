// Skips sponsor segments using the SponsorBlock API (https://sponsor.ajay.app).
// Only a 4-character hash prefix of the video id is sent, as the API intends.
(() => {
  const CATEGORIES = ["sponsor", "selfpromo", "interaction", "intro", "outro", "preview"];
  const LABELS = {
    sponsor: "a sponsor",
    selfpromo: "self-promotion",
    interaction: "an interaction reminder",
    intro: "the intro",
    outro: "the outro",
    preview: "a preview",
  };
  const API ="https://sponsor.ajay.app/api/skipSegments/";

  let videoId = null;
  let segments = [];

  const currentId = () => {
    if (location.pathname === "/watch") return new URLSearchParams(location.search).get("v");
    return location.pathname.match(/^\/(?:shorts|live|embed)\/([\w-]{11})/)?.[1] ?? null;
  };

  const sha256 = async (text) => {
    const buf = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
    return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
  };

  async function load(id) {
    segments = [];
    try {
      const prefix = (await sha256(id)).slice(0, 4);
      const url = `${API}${prefix}?categories=${encodeURIComponent(JSON.stringify(CATEGORIES))}&actionTypes=${encodeURIComponent('["skip"]')}`;
      const res = await fetch(url);
      if (res.status === 404) return; // no segments for any video with this prefix
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const entry = (await res.json()).find((v) => v.videoID === id);
      if (id === videoId && entry) {
        segments = entry.segments
          .map((s) => ({ range: s.segment, category: s.category }))
          .filter(({ range: [a, b] }) => b > a);
      }
    } catch (e) {
      console.warn("SponsorBlock: could not load segments", e);
      if (id === videoId) toast("SponsorBlock is unavailable right now; sponsors won't be skipped.", "error");
    }
  }

  setInterval(() => {
    const id = currentId();
    if (id !== videoId) {
      videoId = id;
      segments = [];
      if (id) load(id);
    }
    if (!segments.length) return;
    const video =
      document.querySelector(".html5-video-player:not(.ad-showing) video") ??
      (!document.querySelector(".ad-showing") ? document.querySelector("video.html5-main-video") : null);
    if (!video) return;
    const t = video.currentTime;
    const seg = segments.find(({ range: [start, end] }) => t >= start && t < end - 0.3);
    if (seg) {
      video.currentTime = seg.range[1];
      toast(`SponsorBlock skipped ${LABELS[seg.category] ?? seg.category}.`, "info");
    }
  }, 200);
})();
