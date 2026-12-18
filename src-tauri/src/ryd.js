// Shows the dislike count on watch pages, using Return YouTube Dislike
// (https://returnyoutubedislike.com). The API needs the video id itself.
(() => {
  const API = "https://returnyoutubedislikeapi.com/votes?videoId=";
  const counts = new Map(); // videoId -> dislikes, or null if unavailable
  const pending = new Set();
  let lastError = 0;

  const compact = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 });

  const currentId = () =>
    location.pathname === "/watch" ? new URLSearchParams(location.search).get("v") : null;

  async function load(id) {
    if (counts.has(id) || pending.has(id)) return;
    pending.add(id);
    try {
      const res = await fetch(API + encodeURIComponent(id));
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const data = await res.json();
      if (typeof data.dislikes !== "number") throw new Error("unexpected response");
      counts.set(id, data.dislikes);
    } catch (e) {
      console.warn("Return YouTube Dislike: could not load count", e);
      counts.set(id, null);
      if (Date.now() - lastError > 60000) {
        lastError = Date.now();
        toast("Return YouTube Dislike is unavailable right now; dislike counts are hidden.", "error");
      }
    } finally {
      pending.delete(id);
    }
  }

  function render(id) {
    const count = counts.get(id);
    if (count == null) return;
    const button = document.querySelector(
      "ytd-watch-metadata dislike-button-view-model button, ytm-slim-video-action-bar-renderer dislike-button-view-model button, segmented-like-dislike-button-view-model dislike-button-view-model button, dislike-button-view-model button"
    );
    if (!button) return;
    let label = button.querySelector(".ryd-count");
    if (!label) {
      label = document.createElement("span");
      label.className = "ryd-count";
      const mobile = window.innerWidth < 768;
      label.style.cssText = mobile
        ? "margin-left:4px;font-size:12px;font-weight:500;pointer-events:none"
        : "margin-left:6px;font-size:14px;font-weight:500;pointer-events:none";
      button.style.width = "auto";
      button.style.padding = mobile ? "0 10px 0 8px" : "0 14px 0 10px";
      button.append(label);
    }
    const text = compact.format(count);
    if (label.textContent !== text) label.textContent = text;
  }

  setInterval(() => {
    const id = currentId();
    if (!id) return;
    if (!counts.has(id)) load(id);
    else render(id);
  }, 500);
})();
