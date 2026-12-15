// Fallback in case the filter lists' scriptlets lag behind YouTube.
const AD_KEYS = ["adPlacements", "adSlots", "playerAds", "adBreakHeartbeatParams"];
const prune = (data) => {
  for (const obj of [data, data?.playerResponse]) {
    if (obj && typeof obj === "object") for (const key of AD_KEYS) delete obj[key];
  }
  return data;
};

const parse = JSON.parse;
JSON.parse = function (...args) {
  return prune(parse.apply(this, args));
};
const json = Response.prototype.json;
Response.prototype.json = function () {
  return json.call(this).then(prune);
};

let initial;
Object.defineProperty(window, "ytInitialPlayerResponse", {
  configurable: true,
  get: () => initial,
  set: (value) => (initial = prune(value)),
});

// Skip any video ad that still gets through.
setInterval(() => {
  const player = document.querySelector(".html5-video-player.ad-showing");
  if (!player) return;
  const video = player.querySelector("video");
  if (video && Number.isFinite(video.duration)) video.currentTime = video.duration;
  player.querySelector(".ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern")?.click();
}, 300);
