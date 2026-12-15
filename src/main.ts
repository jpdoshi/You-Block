import { invoke } from "@tauri-apps/api/core";

type Settings = { adblock: boolean; hide_shorts: boolean; sponsorblock: boolean; dearrow: boolean; custom_filters: string };

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const form = $<HTMLFormElement>("settings");
const adblock = $<HTMLInputElement>("adblock");
const hideShorts = $<HTMLInputElement>("hide_shorts");
const sponsorblock = $<HTMLInputElement>("sponsorblock");
const dearrow = $<HTMLInputElement>("dearrow");
const filters = $<HTMLTextAreaElement>("custom_filters");
const status = $("status");

async function apply(refresh: boolean) {
  const settings: Settings = {
    adblock: adblock.checked,
    hide_shorts: hideShorts.checked,
    sponsorblock: sponsorblock.checked,
    dearrow: dearrow.checked,
    custom_filters: filters.value,
  };
  const buttons = form.querySelectorAll("button");
  buttons.forEach((b) => (b.disabled = true));
  status.textContent = refresh ? "Updating lists…" : "Saving…";
  try {
    await invoke("apply_settings", { settings, refresh });
    status.textContent = "Done. YouTube was reloaded.";
  } catch (e) {
    status.textContent = `Failed: ${e}`;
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
  filters.value = settings.custom_filters;
});
