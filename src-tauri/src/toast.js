// Small toast notifications shown over the YouTube page.
// `toast("message", "info" | "error", ms)`; identical messages on screen are not repeated.
const toast = (() => {
  const COLORS = { info: "#2563eb", error: "#dc2626" };
  let host = null;

  const ensureHost = () => {
    if (host?.isConnected) return host;
    const bottom = window.innerWidth < 768 ? "64px" : "16px";
    host = document.createElement("div");
    host.style.cssText =
      `position:fixed;right:16px;bottom:${bottom};z-index:2147483647;display:flex;flex-direction:column;` +
      "align-items:flex-end;gap:8px;pointer-events:none;font:14px/1.4 system-ui,sans-serif";
    (document.body ?? document.documentElement).append(host);
    return host;
  };

  return (message, type = "info", ms = type === "error" ? 6000 : 3000) => {
    if (!document.documentElement) return;
    const root = ensureHost();
    if ([...root.children].some((el) => el.dataset.msg === message)) return;
    const el = document.createElement("div");
    el.dataset.msg = message;
    el.setAttribute("role", type === "error" ? "alert" : "status");
    el.textContent = message;
    el.style.cssText =
      `max-width:340px;padding:10px 14px;border-radius:8px;color:#fff;background:#1f1f1f;` +
      `border-left:4px solid ${COLORS[type] ?? COLORS.info};box-shadow:0 4px 14px rgba(0,0,0,.4);` +
      "opacity:0;transform:translateY(8px);transition:opacity .2s,transform .2s";
    root.append(el);
    requestAnimationFrame(() => {
      el.style.opacity = "1";
      el.style.transform = "none";
    });
    setTimeout(() => {
      el.style.opacity = "0";
      setTimeout(() => el.remove(), 250);
    }, ms);
  };
})();
