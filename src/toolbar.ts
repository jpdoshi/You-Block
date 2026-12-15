import { invoke } from "@tauri-apps/api/core";

type NavInfo = {
  url: string;
  can_back: boolean;
  can_forward: boolean;
  blocked_page: number;
  blocked_total: number;
};

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const back = $<HTMLButtonElement>("back");
const forward = $<HTMLButtonElement>("forward");
const url = $<HTMLInputElement>("url");
const blocked = $("blocked");
const shield = $("shield");

back.addEventListener("click", () => invoke("nav_back"));
forward.addEventListener("click", () => invoke("nav_forward"));
$("reload").addEventListener("click", () => invoke("nav_reload"));

const openSettings = () => invoke("open_settings").catch((err) => console.error(err));
$("settings").addEventListener("click", openSettings);
// Ctrl+, works while the toolbar has focus.
document.addEventListener("keydown", (e) => {
  if (e.ctrlKey && e.key === ",") openSettings();
});

$<HTMLFormElement>("go").addEventListener("submit", (e) => {
  e.preventDefault();
  const input = url.value.trim();
  if (!input) return;
  invoke("nav_go", { input }).catch((err) => console.error(err));
  url.blur();
});
url.addEventListener("focus", () => url.select());

async function refresh() {
  try {
    const info = await invoke<NavInfo>("nav_state");
    back.disabled = !info.can_back;
    forward.disabled = !info.can_forward;
    // Leave the field alone while the user is typing in it.
    if (document.activeElement !== url && url.value !== info.url) url.value = info.url;
    blocked.textContent = info.blocked_page.toLocaleString();
    shield.title = `${info.blocked_page.toLocaleString()} blocked on this page\n${info.blocked_total.toLocaleString()} blocked this session`;
  } catch (e) {
    console.error(e);
  }
}

refresh();
setInterval(refresh, 400);
