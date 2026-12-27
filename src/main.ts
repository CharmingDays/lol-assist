import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { csChart, goldLeadChart, sparkline } from "./charts";
import type { Dashboard, Screen, TrendsView, VersusView } from "./types";
import "./styles.css";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) {
  throw new Error("App root missing");
}

let dashboard: Dashboard | null = null;
let screen: Screen = "last";
let settingsOpen = false;
let trendRange = 20;
let versusChampion = "Ahri";
let versusRole = "Mid lane";
let versusSample = "Last 9 games";
let pendingUpdate: Update | null = null;
let updateStatus = "Updates come from GitHub Releases for CharmingDays/lol-assist.";
let updateBusy = false;
let lastPhase = "";
let reloadBusy = false;
const iconCache = new Map<string, string>();

async function boot() {
  renderShell("Loading your games from the League client…");
  try {
    await reloadDashboard();
    void checkForUpdates(false);
    window.setInterval(() => {
      void watchClient();
    }, 4000);
  } catch (error) {
    renderShell(`Could not load coaching data. ${String(error)}`);
  }
}

async function reloadDashboard() {
  dashboard = await invoke<Dashboard>("load_dashboard");
  trendRange = dashboard.trends.range || trendRange;
  versusChampion = dashboard.versus.champion || versusChampion;
  versusRole = dashboard.versus.role || versusRole;
  versusSample = dashboard.versus.sample || versusSample;
  await hydrateIcons(dashboard);
  render();
}

async function watchClient() {
  if (reloadBusy) return;
  try {
    const phase = await invoke<string>("client_phase");
    const becameAvailable = lastPhase === "ClientNotRunning" && phase !== "ClientNotRunning";
    const gameEnded = isLivePhase(lastPhase) && !isLivePhase(phase);
    lastPhase = phase;
    if (becameAvailable || gameEnded || (!dashboard && phase !== "ClientNotRunning")) {
      reloadBusy = true;
      await reloadDashboard();
    }
  } catch {
    lastPhase = "ClientNotRunning";
  } finally {
    reloadBusy = false;
  }
}

function isLivePhase(phase: string) {
  return phase === "GameStart" || phase === "InProgress" || phase === "Reconnect";
}

function renderShell(message: string) {
  app!.innerHTML = `
    <div class="window">
      ${titlebar("League client")}
      <div class="boot">${message}</div>
    </div>
  `;
  bindWindowControls();
}

function render() {
  if (!dashboard) return;
  app!.innerHTML = `
    <div class="window">
      ${titlebar(dashboard.status.sourceLabel)}
      <div class="shell">
        ${sidebar(dashboard)}
        <main class="content">
          ${updateBanner()}
          ${screenHtml(dashboard)}
        </main>
      </div>
      ${settingsOpen ? settingsPanel(dashboard) : ""}
    </div>
  `;
  bindWindowControls();
  bindUi();
}

function titlebar(label: string) {
  return `
    <header class="titlebar" data-tauri-drag-region>
      <div class="title-left" data-tauri-drag-region>
        <span class="app-name">LoL Coaching</span>
      </div>
      <div class="title-right">
        <span class="source-label">${escapeHtml(label)}</span>
        <button class="win-btn" data-win="min" aria-label="Minimize">${iconMin()}</button>
        <button class="win-btn" data-win="max" aria-label="Maximize">${iconMax()}</button>
        <button class="win-btn close" data-win="close" aria-label="Close">${iconClose()}</button>
      </div>
    </header>
  `;
}

function sidebar(data: Dashboard) {
  return `
    <aside class="sidebar">
      <nav>
        ${navItem("last", "Last game", iconDoc())}
        ${navItem("trends", "Trends", iconTrend())}
        ${navItem("versus", "Versus Challenger", iconSwords())}
      </nav>
      <div class="sidebar-foot">
        <div class="player">
          <div class="riot-id">${escapeHtml(data.player.riotId)}</div>
          <div class="region">${escapeHtml(data.player.region)}</div>
        </div>
        <button class="icon-btn" id="settings-btn" aria-label="Settings">${iconGear()}</button>
      </div>
    </aside>
  `;
}

function navItem(id: Screen, label: string, icon: string) {
  return `<button class="nav-item ${screen === id ? "active" : ""}" data-screen="${id}">${icon}<span>${label}</span></button>`;
}

function screenHtml(data: Dashboard) {
  if (data.status.source !== "lcu") return unavailableHtml(data);
  if (screen === "trends") return trendsHtml(data.trends);
  if (screen === "versus") return versusHtml(data.versus);
  return lastGameHtml(data);
}

function unavailableHtml(data: Dashboard) {
  return `
    <section class="panel unavailable">
      <h1>${escapeHtml(data.status.sourceLabel)}</h1>
      <p class="lede">${escapeHtml(data.status.detail)}</p>
      <p class="muted">This window checks the League client again automatically. Example games are not shown as your match history.</p>
    </section>
  `;
}

function lastGameHtml(data: Dashboard) {
  const game = data.lastGame;
  return `
    <section class="hero">
      <img class="champ-portrait" src="${champSrc(game.champion)}" alt="${escapeHtml(game.champion)}" onerror="this.style.visibility='hidden'" />
      <div class="hero-copy">
        <div class="result ${game.won ? "win" : "loss"}">${escapeHtml(game.result)}</div>
        <div class="matchup">${escapeHtml(game.champion)}, ${escapeHtml(game.role)}, against ${escapeHtml(game.opponent)}</div>
        <div class="meta">${escapeHtml(game.queue)}, ${escapeHtml(game.duration)}, ${escapeHtml(game.endedAgo)}</div>
      </div>
      <div class="hero-kda">
        <div class="kda">${escapeHtml(game.kda)}</div>
        <div class="kda-label">kills, deaths, assists</div>
        <div class="items">${game.items.map((id) => `<img src="${itemSrc(id)}" alt="" onerror="this.style.visibility='hidden'" />`).join("")}</div>
      </div>
      <div class="splash" style="background-image:url('${splashSrc(game.champion)}')"></div>
    </section>
    <section class="stat-row">
      ${game.stats
        .map(
          (stat) => `
        <article class="stat-card">
          <div class="stat-label">${escapeHtml(stat.label)}</div>
          <div class="stat-value">${escapeHtml(stat.value)} <span>${escapeHtml(stat.detail)}</span></div>
          <div class="stat-compare ${stat.tone}">${escapeHtml(stat.comparison)}</div>
        </article>`,
        )
        .join("")}
    </section>
    <section class="split">
      <article class="panel review">
        <h2>${escapeHtml(game.summaryTitle)}</h2>
        <p class="lede">${escapeHtml(game.summaryBody)}</p>
        ${game.takeaways
          .map(
            (row) => `
          <div class="takeaway">
            <div class="takeaway-label ${row.kind}">${escapeHtml(row.label)}</div>
            <div>
              <div class="takeaway-title">${escapeHtml(row.title)}</div>
              <p>${escapeHtml(row.body)}</p>
            </div>
          </div>`,
          )
          .join("")}
      </article>
      <div class="side-stack">
        <article class="panel">
          <h3>Gold lead over ${escapeHtml(game.opponent)}</h3>
          ${goldLeadChart(game.goldLead)}
        </article>
        <article class="panel">
          <h3>Key moments</h3>
          <ul class="moments">
            ${game.keyMoments
              .map(
                (moment) => `
              <li>
                <span class="moment-time">${escapeHtml(moment.time)}</span>
                <span class="dot ${moment.tone}"></span>
                <span>${escapeHtml(moment.text)}</span>
              </li>`,
              )
              .join("")}
          </ul>
        </article>
      </div>
    </section>
  `;
}

function trendsHtml(view: TrendsView) {
  return `
    <div class="page-head">
      <div>
        <h1>${escapeHtml(view.title)}</h1>
        <p>${escapeHtml(view.subtitle)}</p>
      </div>
      <div class="range-toggle">
        ${[10, 20, 50].map((range) => `<button data-range="${range}" class="${view.range === range ? "active" : ""}">Last ${range}</button>`).join("")}
      </div>
    </div>
    <section class="trend-cards">
      ${view.cards
        .map(
          (card) => `
        <article class="stat-card trend-card">
          <div class="stat-label">${escapeHtml(card.label)}</div>
          <div class="stat-value">${escapeHtml(card.value)} <span class="${card.tone}">${escapeHtml(card.delta)}</span></div>
          ${sparkline(card.series, card.challengerMid)}
          <div class="challenger-mid">${escapeHtml(card.challengerLabel)}</div>
        </article>`,
        )
        .join("")}
    </section>
    <section class="split trends-split">
      <article class="panel">
        <h3>Recent games</h3>
        <table class="games">
          <thead>
            <tr>
              <th>Champion</th><th>Result</th><th>KDA</th><th>CS/min</th><th>Vision/min</th><th>Gold/min</th><th>Length</th><th>Played</th>
            </tr>
          </thead>
          <tbody>
            ${view.games
              .map(
                (game) => `
              <tr>
                <td class="champ-cell"><img src="${champSrc(game.champion)}" alt="" onerror="this.style.visibility='hidden'" />${escapeHtml(game.champion)}</td>
                <td class="${game.won ? "win" : "loss"}">${escapeHtml(game.result)}</td>
                <td>${escapeHtml(game.kda)}</td>
                <td>${escapeHtml(game.csPerMin)}</td>
                <td>${escapeHtml(game.visionPerMin)}</td>
                <td>${escapeHtml(game.goldPerMin)}</td>
                <td>${escapeHtml(game.length)}</td>
                <td>${escapeHtml(game.played)}</td>
              </tr>`,
              )
              .join("")}
          </tbody>
        </table>
      </article>
      <article class="panel">
        <h3>What is changing</h3>
        ${view.changes
          .map(
            (note) => `
          <div class="change">
            <div class="change-title ${note.tone}">${escapeHtml(note.title)}</div>
            <p>${escapeHtml(note.body)}</p>
          </div>`,
          )
          .join("")}
      </article>
    </section>
  `;
}

function versusHtml(view: VersusView) {
  return `
    <div class="page-head">
      <div>
        <h1>${escapeHtml(view.title)}</h1>
        <p>${escapeHtml(view.subtitle)}</p>
      </div>
      <div class="filters">
        ${select("champion", view.champions, view.champion)}
        ${select("role", view.roles, view.role)}
        ${select("sample", view.samples, view.sample)}
      </div>
    </div>
    <section class="split versus-split">
      <article class="panel compare">
        <h2>${escapeHtml(view.summary)}</h2>
        <div class="compare-head">
          <span>Average per game</span>
          <span class="you">You</span>
          <span class="bar-head"><span>Behind</span><span>Ahead</span></span>
          <span class="challenger">Challenger</span>
          <span>Difference</span>
        </div>
        ${view.groups
          .map(
            (group) => `
          <div class="group-title">${escapeHtml(group.title)}</div>
          ${group.rows
            .map(
              (row) => `
            <div class="compare-row">
              <span>${escapeHtml(row.label)}</span>
              <span class="you">${escapeHtml(row.you)}</span>
              <span class="bar-wrap">
                <span class="bar-half left">${row.ahead ? "" : `<span class="bar behind" style="width:${Math.round(row.bar * 100)}%"></span>`}</span>
                <span class="bar-half right">${row.ahead ? `<span class="bar ahead" style="width:${Math.round(row.bar * 100)}%"></span>` : ""}</span>
              </span>
              <span class="challenger">${escapeHtml(row.challenger)}</span>
              <span class="${row.ahead ? "good" : "bad"}">${escapeHtml(row.difference)}</span>
            </div>`,
            )
            .join("")}`,
          )
          .join("")}
      </article>
      <div class="side-stack">
        <article class="panel">
          <h3>CS through the game</h3>
          ${csChart(view.csChart)}
        </article>
        <article class="panel">
          <h3>Where to start</h3>
          ${view.startNotes
            .map(
              (note) => `
            <div class="change">
              <div class="change-title ${note.tone}">${escapeHtml(note.title)}</div>
              <p>${escapeHtml(note.body)}</p>
            </div>`,
            )
            .join("")}
        </article>
      </div>
    </section>
  `;
}

function select(name: string, options: string[], value: string) {
  return `<label class="select"><select data-filter="${name}">${options
    .map((option) => `<option ${option === value ? "selected" : ""}>${escapeHtml(option)}</option>`)
    .join("")}</select></label>`;
}

function settingsPanel(data: Dashboard) {
  return `
    <div class="modal-backdrop" id="settings-close">
      <div class="modal" role="dialog" aria-label="Settings">
        <h2>Settings</h2>
        <p><strong>Riot ID</strong><br />${escapeHtml(data.player.riotId)}</p>
        <p><strong>Region</strong><br />${escapeHtml(data.player.region)}</p>
        <p><strong>Data source</strong><br />${escapeHtml(data.status.sourceLabel)}</p>
        <p class="muted">${escapeHtml(data.status.detail)}</p>
        <p class="muted">Config file: ${escapeHtml(data.status.configPath ?? "not found, using defaults")}</p>
        <p class="muted">Your games come from the League client on this PC. Challenger matches come from MongoDB. The app never needs a Riot API key, and it does not show the client password.</p>
        <p><strong>Updates</strong><br />${escapeHtml(updateStatus)}</p>
        <div class="settings-actions">
          <button class="primary" id="check-updates" ${updateBusy ? "disabled" : ""}>Check for updates</button>
          ${pendingUpdate ? `<button class="primary" id="install-update" ${updateBusy ? "disabled" : ""}>Install ${escapeHtml(pendingUpdate.version)}</button>` : ""}
          <button class="primary" id="settings-ok">Close</button>
        </div>
      </div>
    </div>
  `;
}

function bindWindowControls() {
  const win = getCurrentWindow();
  document.querySelectorAll<HTMLButtonElement>("[data-win]").forEach((button) => {
    button.onclick = async () => {
      const action = button.dataset.win;
      if (action === "min") await win.minimize();
      if (action === "max") await win.toggleMaximize();
      if (action === "close") await win.close();
    };
  });
}

function bindUi() {
  document.querySelectorAll<HTMLButtonElement>("[data-screen]").forEach((button) => {
    button.onclick = () => {
      screen = button.dataset.screen as Screen;
      render();
    };
  });
  document.querySelector("#settings-btn")?.addEventListener("click", () => {
    settingsOpen = true;
    render();
  });
  document.querySelector("#settings-ok")?.addEventListener("click", () => {
    settingsOpen = false;
    render();
  });
  document.querySelector("#check-updates")?.addEventListener("click", () => {
    void checkForUpdates(true);
  });
  document.querySelector("#install-update")?.addEventListener("click", () => {
    void installPendingUpdate();
  });
  document.querySelector("#banner-install")?.addEventListener("click", () => {
    void installPendingUpdate();
  });
  document.querySelector("#settings-close")?.addEventListener("click", (event) => {
    if (event.target === event.currentTarget) {
      settingsOpen = false;
      render();
    }
  });
  document.querySelectorAll<HTMLButtonElement>("[data-range]").forEach((button) => {
    button.onclick = async () => {
      trendRange = Number(button.dataset.range);
      if (!dashboard) return;
      dashboard.trends = await invoke<TrendsView>("load_trends", { range: trendRange });
      render();
    };
  });
  document.querySelectorAll<HTMLSelectElement>("[data-filter]").forEach((selectEl) => {
    selectEl.onchange = async () => {
      const kind = selectEl.dataset.filter;
      if (kind === "champion") versusChampion = selectEl.value;
      if (kind === "role") versusRole = selectEl.value;
      if (kind === "sample") versusSample = selectEl.value;
      if (!dashboard) return;
      dashboard.versus = await invoke<VersusView>("load_versus", {
        champion: versusChampion,
        role: versusRole,
        sample: versusSample,
      });
      render();
    };
  });
}

function updateBanner() {
  if (!pendingUpdate) return "";
  return `<div class="update-banner">
    <span>Version ${escapeHtml(pendingUpdate.version)} is available from GitHub Releases.</span>
    <button class="primary" id="banner-install" ${updateBusy ? "disabled" : ""}>Download and install</button>
  </div>`;
}

async function updaterHeaders(): Promise<Record<string, string> | undefined> {
  const token = await invoke<string | null>("update_auth_token");
  if (!token) return undefined;
  return {
    Authorization: `Bearer ${token}`,
    Accept: "application/octet-stream",
  };
}

async function checkForUpdates(fromSettings: boolean) {
  updateBusy = true;
  if (fromSettings) {
    updateStatus = "Checking GitHub Releases…";
    render();
  }
  try {
    const headers = await updaterHeaders();
    pendingUpdate = await check(headers ? { headers } : undefined);
    if (pendingUpdate) {
      updateStatus = `Version ${pendingUpdate.version} is available.`;
    } else {
      updateStatus = "This install is up to date, or no GitHub release is published yet.";
    }
  } catch (error) {
    pendingUpdate = null;
    updateStatus = `Could not check GitHub Releases. ${String(error)}`;
  } finally {
    updateBusy = false;
    if (dashboard) render();
  }
}

async function installPendingUpdate() {
  if (!pendingUpdate) return;
  updateBusy = true;
  updateStatus = `Downloading ${pendingUpdate.version}…`;
  render();
  try {
    const headers = await updaterHeaders();
    await pendingUpdate.downloadAndInstall(undefined, headers ? { headers } : undefined);
    updateStatus = "Update installed. Restarting…";
    render();
    await relaunch();
  } catch (error) {
    updateStatus = `Update failed. ${String(error)}`;
    updateBusy = false;
    render();
  }
}

async function hydrateIcons(data: Dashboard) {
  if (data.status.source !== "lcu") return;
  const champions = new Set<string>([data.lastGame.champion, data.lastGame.opponent, ...data.trends.games.map((game) => game.champion), ...data.versus.champions]);
  const items = new Set<number>(data.lastGame.items);
  await Promise.all([
    ...[...champions].filter(Boolean).flatMap((champion) => [
      cacheIcon("champion", champion),
      cacheIcon("splash", champion),
    ]),
    ...[...items].map((id) => cacheIcon("item", String(id))),
  ]);
}

async function cacheIcon(kind: string, key: string) {
  const cacheKey = `${kind}:${key}`;
  if (iconCache.has(cacheKey)) return;
  try {
    const url = await invoke<string>("asset_data_url", { kind, key });
    iconCache.set(cacheKey, url);
  } catch {
    // Bundled example portraits remain as a fallback for the few local files.
  }
}

function champSrc(champion: string) {
  return iconCache.get(`champion:${champion}`) ?? `/champions/${champion}.png`;
}

function itemSrc(id: number) {
  return iconCache.get(`item:${id}`) ?? `/items/${id}.png`;
}

function splashSrc(champion: string) {
  return iconCache.get(`splash:${champion}`) ?? `/splash/${champion}.jpg`;
}

function escapeHtml(value: string) {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function iconDoc() {
  return `<svg viewBox="0 0 24 24" class="nav-icon"><rect x="6.5" y="4.5" width="11" height="15" rx="1.6" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M9 3.8h6v2.4H9z" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M9 11h6M9 14.5h4.5" fill="none" stroke="currentColor" stroke-width="1.7"/></svg>`;
}
function iconTrend() {
  return `<svg viewBox="0 0 24 24" class="nav-icon"><path d="M4 16l5-5 4 3 7-8" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M15 6h5v5" fill="none" stroke="currentColor" stroke-width="1.7"/></svg>`;
}
function iconSwords() {
  return `<svg viewBox="0 0 24 24" class="nav-icon"><path d="M8 4h8v2.8a4 4 0 0 1-8 0V4z" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M8 5.2H5.4A2.6 2.6 0 0 0 8 8.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M16 5.2h2.6A2.6 2.6 0 0 1 16 8.4" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12 10.8v3.2M9.2 20h5.6M10 16.8h4V20h-4z" fill="none" stroke="currentColor" stroke-width="1.7"/></svg>`;
}
function iconMin() {
  return `<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2 6h8" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>`;
}
function iconMax() {
  return `<svg viewBox="0 0 12 12" aria-hidden="true"><rect x="2.2" y="2.2" width="7.6" height="7.6" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>`;
}
function iconClose() {
  return `<svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.4 2.4l7.2 7.2M9.6 2.4L2.4 9.6" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>`;
}
function iconGear() {
  return `<svg viewBox="0 0 24 24" class="gear"><path d="M12 8.5A3.5 3.5 0 1 0 12 15.5 3.5 3.5 0 0 0 12 8.5z" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M19 12a7 7 0 0 0-.1-1.2l2-1.5-2-3.4-2.4 1a7 7 0 0 0-2-1.2L14 3h-4l-.5 2.7a7 7 0 0 0-2 1.2l-2.4-1-2 3.4 2 1.5A7 7 0 0 0 5 12c0 .4 0 .8.1 1.2l-2 1.5 2 3.4 2.4-1a7 7 0 0 0 2 1.2L10 21h4l.5-2.7a7 7 0 0 0 2-1.2l2.4 1 2-3.4-2-1.5c.1-.4.1-.8.1-1.2z" fill="none" stroke="currentColor" stroke-width="1.6"/></svg>`;
}

boot();
