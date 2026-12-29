import { translations, translatePage } from "./i18n.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const language = await invoke("language");
const t = translations[language];
translatePage(t, language);

const $ = (id) => document.getElementById(id);
const number = (value, digits) =>
  value.toLocaleString(language, { minimumFractionDigits: digits, maximumFractionDigits: digits });
const energy = (kwh) =>
  kwh < 1 ? `${number(kwh * 1000, 0)}\u00a0Wh` : `${number(kwh, 2)}\u00a0kWh`;
const percent = (ratio) => t.percent(Math.round(ratio * 100));
const day = (iso) =>
  new Date(iso).toLocaleDateString(language, { weekday: "long", day: "numeric", month: "long" });
const time = (iso) => new Date(iso).toLocaleTimeString(language, { timeStyle: "short" });
const days = (n) => t.days(n, number(n, 1));

function until(iso) {
  const minutes = Math.max(0, Math.round((new Date(iso) - Date.now()) / 60000));
  return t.duration(Math.floor(minutes / 60), minutes % 60);
}

function errorText(error) {
  const text = t.errors[error?.code];
  return typeof text === "function" ? text(error) : (text ?? String(error));
}

let state = { ready: false };
let showSettings = false;

function paceText(m) {
  switch (m.pace) {
    case "exhausted":
      return t.exhausted;
    case "ahead":
      return [
        t.ahead(days(m.days_ahead), m.days_ahead),
        m.runs_out_at ? t.runsOut(day(m.runs_out_at)) : t.aheadDetail,
      ];
    case "behind":
      return t.behind(days(-m.days_ahead));
    default:
      return t.onTrack;
  }
}

function renderMonth(m) {
  const [title, detail] = paceText(m);
  $("month").dataset.pace = m.pace;
  $("pace").textContent = title;
  $("pace-detail").textContent = detail;

  const meter = $("meter");
  meter.style.setProperty("--days", Math.round(m.cycle_days));
  meter.style.setProperty("--used", Math.min(m.used_ratio, 1));
  meter.style.setProperty("--today", m.elapsed_ratio);
  meter.setAttribute("aria-label", t.meter(t.percent(m.used_percent), percent(m.elapsed_ratio)));
  $("today-label").style.setProperty("--x", `${m.elapsed_ratio * 100}%`);

  $("used").textContent = t.usedOf(
    number(m.used, 2),
    number(m.included, 2),
    t.percent(m.used_percent),
  );
  $("remaining").textContent = energy(m.remaining);
  $("budget-row").hidden = m.pace === "exhausted";
  $("budget").textContent = t.perDay(energy(m.daily_budget));
  $("projection-row").hidden = m.projected === null;
  if (m.projected !== null) $("projection").textContent = energy(m.projected);
  $("reset").textContent = day(m.resets_at);
}

function renderFree(free) {
  $("free-on").hidden = !free;
  $("free-off").hidden = !!free;
  if (!free) return;
  $("free-remaining").textContent = energy(free.kwh_remaining);
  $("free-total").textContent = t.leftOf(energy(free.kwh_included));
  const left = free.kwh_included > 0 ? Math.min(free.kwh_remaining / free.kwh_included, 1) : 0;
  $("free-bar").style.setProperty("--left", left);
  $("free-bar").setAttribute("aria-label", t.freeMeter(percent(left)));
  $("free-reset").textContent = t.freeResets(time(free.reset_at), until(free.reset_at));
  $("free-models").hidden = !free.model_labels.length;
  $("free-models").textContent = t.freeModels(free.model_labels.join(", "));
}

function renderUpdate({ status, version }) {
  const installing = status === "installing";
  $("update").hidden = status === "none";
  $("update-title").textContent = installing ? t.installing(version) : t.updateAvailable(version);
  $("install").hidden = installing;
}

function render() {
  if (state.update) renderUpdate(state.update);
  $("home").hidden = showSettings;
  $("settings").hidden = !showSettings;
  $("delete").hidden = !state.has_key;
  $("key").placeholder = state.has_key ? t.keyReplace : "sk-…";

  const { snapshot, error } = state;
  const month = snapshot?.month;
  $("key-current").hidden = !snapshot;
  $("key-name").textContent = snapshot?.key_name || t.unnamed;
  $("plan").textContent = snapshot?.plan
    ? `Neuralwatt ${snapshot.plan[0].toUpperCase()}${snapshot.plan.slice(1)}`
    : "Neuralwatt";
  $("error").hidden = !error;
  $("error").textContent = error ? errorText(error) : "";
  $("no-key").hidden = !state.ready || state.has_key || !!error;
  $("month").hidden = !month;
  $("no-plan").hidden = !snapshot || !!month;
  $("free").hidden = !snapshot;
  $("updated").hidden = !snapshot;
  if (!snapshot) return;

  if (month) renderMonth(month);
  else {
    const credits = snapshot.credits_usd;
    $("credits").textContent =
      credits == null ? t.noPlanDetail : `${t.noPlanDetail} ${t.credits(number(credits, 2))}`;
  }
  renderFree(snapshot.free);
  $("updated").textContent = t.updated(time(snapshot.fetched_at));
}

function openSettings(open) {
  showSettings = open;
  $("key").value = "";
  keyStatus("");
  updateStatus("");
  render();
  if (open) $("key").focus();
}

function setStatus(id, text, bad = false) {
  $(id).hidden = !text;
  $(id).textContent = text;
  $(id).classList.toggle("bad", bad);
}
const keyStatus = (text, bad) => setStatus("key-status", text, bad);
const updateStatus = (text, bad) => setStatus("update-status", text, bad);

async function busy(button, task, report = keyStatus) {
  button.disabled = true;
  try {
    await task();
  } catch (error) {
    report(errorText(error), true);
  } finally {
    button.disabled = false;
  }
}

$("to-settings").onclick = $("add-key").onclick = () => openSettings(true);
$("back").onclick = () => openSettings(false);
$("refresh").onclick = () => busy($("refresh"), () => invoke("refresh_now"));
$("portal").onclick = () => invoke("open_portal");
$("quit").onclick = () => invoke("quit");

$("key-form").onsubmit = (event) => {
  event.preventDefault();
  busy($("save"), async () => {
    keyStatus(t.verifying);
    await invoke("save_key", { key: $("key").value });
    openSettings(false);
  });
};

$("delete").onclick = () =>
  busy($("delete"), async () => {
    await invoke("delete_key");
    keyStatus(t.deleted);
  });

$("check-update").onclick = () =>
  busy(
    $("check-update"),
    async () => {
      updateStatus(t.checking);
      updateStatus((await invoke("check_update")) ? "" : t.upToDate);
    },
    updateStatus,
  );

$("install").onclick = () => {
  const report = (text) => setStatus("update-error", text);
  report("");
  busy($("install"), () => invoke("install_update"), report);
};

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (showSettings) openSettings(false);
  else invoke("hide");
});

new ResizeObserver(() => {
  const height = Math.ceil($("card").getBoundingClientRect().height);
  if (height > 2) invoke("fit", { height });
}).observe($("card"));

// Keeps the countdown moving between two updates.
setInterval(render, 60_000);

await listen("state", ({ payload }) => {
  state = payload;
  render();
});
await listen("open-settings", () => openSettings(true));
$("version").textContent = t.version(await invoke("version"));
state = await invoke("get_state");
render();
