import { invoke } from "@tauri-apps/api/core";

type Settings = { adblock: boolean; hide_shorts: boolean; sponsorblock: boolean; dearrow: boolean; return_dislike: boolean; custom_filters: string };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const form = $<HTMLFormElement>("settings");
const adblock = $<HTMLInputElement>("adblock");
const hideShorts = $<HTMLInputElement>("hide_shorts");
const sponsorblock = $<HTMLInputElement>("sponsorblock");
const dearrow = $<HTMLInputElement>("dearrow");
const returnDislike = $<HTMLInputElement>("return_dislike");
const filters = $<HTMLTextAreaElement>("custom_filters");
const toasts = $("toasts");

function toast(message: string, type: "info" | "error" | "warning" = "info") {
  const el = document.createElement("div");
  el.className = `toast ${type}`;
  el.setAttribute("role", type === "info" ? "status" : "alert");
  el.textContent = message;
  toasts.append(el);
  setTimeout(() => el.remove(), type === "info" ? 3500 : 7000);
}

async function apply(refresh: boolean) {
  const settings: Settings = {
    adblock: adblock.checked,
    hide_shorts: hideShorts.checked,
    sponsorblock: sponsorblock.checked,
    dearrow: dearrow.checked,
    return_dislike: returnDislike.checked,
    custom_filters: filters.value,
  };
  const buttons = form.querySelectorAll("button");
  buttons.forEach((b) => (b.disabled = true));
  if (refresh) toast("Updating filter lists…");
  try {
    const warnings = await invoke<string[]>("apply_settings", { settings, refresh });
    warnings.forEach((w) => toast(w, "warning"));
    toast(refresh ? "Filter lists updated. YouTube was reloaded." : "Settings saved. YouTube was reloaded.");
  } catch (e) {
    toast(`Could not apply settings: ${e}`, "error");
  } finally {
    buttons.forEach((b) => (b.disabled = false));
  }
}

form.addEventListener("submit", (e) => {
  e.preventDefault();
  apply(false);
});
$("update").addEventListener("click", () => apply(true));

invoke<Settings>("get_settings").then((settings) => {
  adblock.checked = settings.adblock;
  hideShorts.checked = settings.hide_shorts;
  sponsorblock.checked = settings.sponsorblock;
  dearrow.checked = settings.dearrow;
  returnDislike.checked = settings.return_dislike;
  filters.value = settings.custom_filters;
});
