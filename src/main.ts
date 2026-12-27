import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { csChart, goldLeadChart, sparkline, statCompareChart } from "./charts";
import { killDeathMapHtml } from "./minimap";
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
let updatePhase: UpdatePhase = "idle";
let updateStatus = "Updates come from GitHub Releases for CharmingDays/lol-assist.";
let updateError = "";
let updateBusy = false;
let dismissedVersion = "";
let downloadReceived = 0;
let downloadTotal: number | null = null;
let lastPhase = "";
let clientCheckFailed = false;
let reloadBusy = false;
const iconCache = new Map<string, string>();

type UpdatePhase =
  | "idle"
  | "checking"
  | "available"
  | "downloading"
  | "installing"
  | "ready"
  | "current"
  | "failed";

async function boot() {
  const preview = updatePreviewName();
  if (preview) {
    dashboard = previewDashboard();
    applyUpdatePreview(preview);
    render();
    return;
  }
  const lastPreview = import.meta.env.DEV
    ? new URLSearchParams(window.location.search).get("lastGamePreview")
    : "";
  if (lastPreview) {
    dashboard = await lastGamePreviewDashboard(lastPreview);
    render();
    return;
  }
  dashboard = placeholderDashboard();
  render();
  try {
    await listen<Dashboard>("dashboard-updated", (event) => {
      void applyDashboard(event.payload);
    });
    await reloadDashboard();
    void checkForUpdates(false);
    window.setInterval(() => {
      void watchClient();
    }, 4000);
  } catch (error) {
    if (!dashboard) dashboard = placeholderDashboard();
    dashboard.status.detail = `Could not load coaching data. ${String(error)}`;
    render();
  }
}

async function applyDashboard(next: Dashboard) {
  dashboard = next;
  versusChampion = dashboard.versus.champion || versusChampion;
  versusRole = dashboard.versus.role || versusRole;
  versusSample = dashboard.versus.sample || versusSample;
  if (trendRange && trendRange !== dashboard.trends.range && dashboard.status.playerMatches > 0) {
    dashboard.trends = await invoke<TrendsView>("load_trends", { range: trendRange });
  } else if (dashboard.trends.range) {
    trendRange = dashboard.trends.range || trendRange;
  }
  await hydrateIcons(dashboard);
  render();
}

async function reloadDashboard(refresh = false) {
  const next = await invoke<Dashboard>(refresh ? "refresh_dashboard" : "load_dashboard");
  await applyDashboard(next);
}

async function watchClient() {
  if (reloadBusy) return;
  const unavailable = !dashboard || !homeReady(dashboard);
  try {
    const phase = await invoke<string>("client_phase");
    const becameAvailable = lastPhase === "ClientNotRunning" && phase !== "ClientNotRunning";
    const gameEnded = isLivePhase(lastPhase) && !isLivePhase(phase);
    const recovered = clientCheckFailed && phase !== "ClientNotRunning";
    clientCheckFailed = false;
    lastPhase = phase;
    if (
      becameAvailable ||
      gameEnded ||
      recovered ||
      (unavailable && phase !== "ClientNotRunning")
    ) {
      reloadBusy = true;
      await reloadDashboard(true);
    }
  } catch {
    clientCheckFailed = true;
    lastPhase = "ClientNotRunning";
    if (unavailable) {
      reloadBusy = true;
      try {
        await reloadDashboard(true);
      } catch {
        // The home page stays up until the next automatic check.
      }
    }
  } finally {
    reloadBusy = false;
  }
}

function homeReady(data: Dashboard) {
  return data.status.source === "riot" || data.status.source === "loading" || data.status.source === "lcu";
}

function isLivePhase(phase: string) {
  return phase === "GameStart" || phase === "InProgress" || phase === "Reconnect";
}

function render() {
  if (!dashboard) return;
  app!.innerHTML = `
    <div class="window">
      ${titlebar(dashboard.status.sourceLabel)}
      <div class="shell">
        ${sidebar(dashboard)}
        <main class="content">
          ${updateSurface()}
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
        <span class="app-name">LoL Assist</span>
      </div>
      <div class="title-right">
        ${updateChip()}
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
  if (data.status.source === "loading" || data.status.loading) {
    if (screen === "trends") {
      return data.trends.games.length ? trendsHtml(data.trends) : placeholderTrendsHtml();
    }
    if (screen === "versus") {
      return data.versus.groups.length ? versusHtml(data.versus) : placeholderVersusHtml();
    }
    return data.lastGame.kda ? lastGameHtml(data) : placeholderLastGameHtml(data);
  }
  if (!homeReady(data)) return unavailableHtml(data);
  if (screen === "trends") return trendsHtml(data.trends);
  if (screen === "versus") return versusHtml(data.versus);
  return lastGameHtml(data);
}

function placeholderLastGameHtml(data: Dashboard) {
  return `
    <section class="hero placeholder-block">
      <div class="placeholder-portrait"></div>
      <div class="hero-copy">
        <div class="placeholder-line wide"></div>
        <div class="placeholder-line"></div>
        <div class="placeholder-line short"></div>
      </div>
      <div class="hero-kda">
        <div class="placeholder-line"></div>
        <div class="kda-label">kills, deaths, assists</div>
      </div>
    </section>
    <p class="muted loading-note">${escapeHtml(data.status.detail || "Loading recent games…")}</p>
    <section class="stat-row">
      ${["KDA ratio", "CS", "Gold", "Vision score", "Kill participation"]
        .map(
          (label) => `
        <article class="stat-card placeholder-block">
          <div class="stat-label">${label}</div>
          <div class="placeholder-line"></div>
          <div class="placeholder-line short"></div>
        </article>`,
        )
        .join("")}
    </section>
    <section class="split">
      <article class="panel review placeholder-block">
        <div class="placeholder-line wide"></div>
        <div class="placeholder-line"></div>
        <div class="placeholder-line"></div>
      </article>
      <div class="side-stack">
        <article class="panel placeholder-block">
          <h3>Gold lead</h3>
          <div class="placeholder-chart"></div>
        </article>
        <article class="panel placeholder-block">
          <h3>Kills and deaths</h3>
          <div class="placeholder-chart"></div>
        </article>
      </div>
    </section>
  `;
}

function placeholderTrendsHtml() {
  return `
    <div class="page-head">
      <div>
        <h1>Your last ${trendRange} games</h1>
        <p>Loading recent games…</p>
      </div>
      <div class="range-toggle">
        ${[10, 20, 50].map((range) => `<button data-range="${range}" class="${trendRange === range ? "active" : ""}">Last ${range}</button>`).join("")}
      </div>
    </div>
    <section class="trend-cards">
      ${["CS per minute", "Deaths per game", "Vision score per minute", "Gold per minute"]
        .map(
          (label) => `
        <article class="stat-card trend-card placeholder-block">
          <div class="stat-label">${label}</div>
          <div class="placeholder-line"></div>
          <div class="placeholder-chart short"></div>
        </article>`,
        )
        .join("")}
    </section>
  `;
}

function placeholderVersusHtml() {
  return `
    <div class="page-head">
      <div>
        <h1>Versus Challenger</h1>
        <p>Loading recent games…</p>
      </div>
    </div>
    <section class="panel placeholder-block">
      <div class="placeholder-line wide"></div>
      <div class="placeholder-line"></div>
      <div class="placeholder-chart"></div>
    </section>
  `;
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
          ${stat.graph ? statCompareChart(stat.graph, stat.label) : ""}
        </article>`,
        )
        .join("")}
    </section>
    ${game.comparisonNote ? `<p class="compare-note">${escapeHtml(game.comparisonNote)}</p>` : ""}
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
          <h3>Kills and deaths</h3>
          ${killDeathMapHtml(game.killDeathMap ?? { markers: [], unplotted: 0 })}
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
        <p class="muted">The League client identifies the signed-in summoner. Recent games come from the Riot Games API and are reused from MongoDB after the first fetch. Put RIOT_API in the same local .env file as the MongoDB connection string. The app does not show the client password or the API key.</p>
        <div class="settings-update">
          <div class="update-kicker">Updates</div>
          ${settingsUpdateBody()}
        </div>
        <div class="settings-actions">
          <button class="ghost" id="check-updates" ${updateBusy ? "disabled" : ""}>Check for updates</button>
          ${pendingUpdate && updatePhase !== "ready" ? `<button class="update-install" id="install-update" ${updateBusy ? "disabled" : ""}>Install ${escapeHtml(pendingUpdate.version)}</button>` : ""}
          ${updatePhase === "ready" ? `<button class="update-install" id="restart-update">Restart now</button>` : ""}
          <button class="primary" id="settings-ok">Close</button>
        </div>
      </div>
    </div>
  `;
}

function bindWindowControls() {
  let win: ReturnType<typeof getCurrentWindow>;
  try {
    win = getCurrentWindow();
  } catch {
    return;
  }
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
  document.querySelector("#notice-install")?.addEventListener("click", () => {
    void installPendingUpdate();
  });
  document.querySelector("#notice-later")?.addEventListener("click", () => {
    if (pendingUpdate) dismissedVersion = pendingUpdate.version;
    if (updatePhase === "available") updatePhase = "idle";
    render();
  });
  document.querySelector("#update-dismiss")?.addEventListener("click", () => {
    if (updatePhase === "current" || updatePhase === "failed") {
      updatePhase = pendingUpdate ? "available" : "idle";
      updateError = "";
      render();
    }
  });
  document.querySelector("#update-retry")?.addEventListener("click", () => {
    if (pendingUpdate && updateError.startsWith("Install")) void installPendingUpdate();
    else void checkForUpdates(true);
  });
  document.querySelectorAll<HTMLButtonElement>("#restart-update").forEach((button) => {
    button.onclick = () => {
      void relaunch();
    };
  });
  document.querySelector("#update-chip")?.addEventListener("click", () => {
    dismissedVersion = "";
    if (pendingUpdate) updatePhase = "available";
    render();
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
      await hydrateIcons(dashboard);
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

function updatePreviewName() {
  if (!import.meta.env.DEV) return "";
  return new URLSearchParams(window.location.search).get("updatePreview") ?? "";
}

async function lastGamePreviewDashboard(kind: string): Promise<Dashboard> {
  const file = kind === "missing" ? "/last-game-preview-missing.json" : "/last-game-preview.json";
  const lastGame = await fetch(file).then((response) => response.json());
  const base = previewDashboard();
  return {
    ...base,
    player: { riotId: "Kowaii#NA1", region: "North America" },
    status: {
      ...base.status,
      source: "riot",
      sourceLabel: "Local player",
      loading: false,
      detail: "Preview of the Last game comparison graphs.",
    },
    lastGame,
  };
}

function placeholderDashboard(): Dashboard {
  const preview = previewDashboard();
  return {
    ...preview,
    status: {
      ...preview.status,
      source: "loading",
      sourceLabel: "Local player",
      loading: true,
      detail: "Loading recent games from the Riot Games API.",
    },
  };
}

function previewDashboard(): Dashboard {
  return {
    player: { riotId: "Summoner#NA1", region: "North America" },
    status: {
      source: "lcu-unavailable",
      sourceLabel: "League client not running",
      mongodbConfigured: false,
      mongodbConnected: false,
      challengerMatches: 0,
      playerMatches: 0,
      configPath: null,
      detail:
        "League client is not running. Open League of Legends on this PC and sign in. LoL Assist reads your finished games from the local client.",
      loading: false,
    },
    lastGame: {
      champion: "",
      role: "",
      opponent: "",
      result: "",
      won: false,
      queue: "",
      duration: "",
      endedAgo: "",
      kda: "",
      items: [],
      stats: [],
      comparisonNote: null,
      summaryTitle: "",
      summaryBody: "",
      takeaways: [],
      goldLead: { points: [], deaths: [], yMax: 1 },
      killDeathMap: { markers: [], unplotted: 0 },
    },
    trends: {
      title: "",
      subtitle: "",
      range: 20,
      cards: [],
      games: [],
      changes: [],
    },
    versus: {
      title: "",
      subtitle: "",
      champion: "Ahri",
      role: "Mid lane",
      sample: "Last 9 games",
      champions: [],
      roles: [],
      samples: [],
      summary: "",
      groups: [],
      csChart: { you: [], challenger: [], youEnd: 0, challengerEnd: 0, yMax: 1 },
      startNotes: [],
    },
  };
}

function applyUpdatePreview(name: string) {
  pendingUpdate = {
    version: "0.2.0",
    currentVersion: "0.1.0",
  } as Update;
  downloadReceived = 18_400_000;
  downloadTotal = 29_600_000;
  updateError = "";
  dismissedVersion = "";
  if (name === "checking") {
    pendingUpdate = null;
    updatePhase = "checking";
    updateStatus = "Checking GitHub Releases…";
    return;
  }
  if (name === "downloading") {
    updatePhase = "downloading";
    updateStatus = "Downloading version 0.2.0…";
    return;
  }
  if (name === "installing") {
    updatePhase = "installing";
    updateStatus = "Installing the signed update…";
    return;
  }
  if (name === "ready") {
    updatePhase = "ready";
    updateStatus = "Version 0.2.0 is installed. Restart to finish.";
    return;
  }
  if (name === "current") {
    pendingUpdate = null;
    updatePhase = "current";
    updateStatus = "This install is up to date.";
    return;
  }
  if (name === "failed-check") {
    pendingUpdate = null;
    updatePhase = "failed";
    updateError = "Check failed. GitHub Releases could not be reached.";
    updateStatus = updateError;
    return;
  }
  if (name === "failed-install") {
    updatePhase = "failed";
    updateError = "Install failed. The signed update could not be installed.";
    updateStatus = updateError;
    return;
  }
  updatePhase = "available";
  updateStatus = "Version 0.2.0 is available.";
}

function updateChip() {
  if (!pendingUpdate || dismissedVersion !== pendingUpdate.version) return "";
  if (updatePhase === "downloading" || updatePhase === "installing" || updatePhase === "ready") return "";
  return `<button class="update-chip" id="update-chip">Update ${escapeHtml(pendingUpdate.version)}</button>`;
}

function updateSurface() {
  if (updatePhase === "checking") {
    return progressCard("Checking for updates", "Looking up the latest signed release on GitHub.", null);
  }
  if (updatePhase === "downloading") {
    const percent = downloadPercent();
    const detail =
      percent === null
        ? `${formatBytes(downloadReceived)} downloaded`
        : `${percent}% · ${formatBytes(downloadReceived)}${downloadTotal ? ` of ${formatBytes(downloadTotal)}` : ""}`;
    return progressCard(`Downloading ${pendingUpdate?.version ?? "update"}`, detail, percent);
  }
  if (updatePhase === "installing") {
    return progressCard("Installing update", "The download finished. The signed installer is being applied.", 100);
  }
  if (updatePhase === "ready") {
    return `
      <section class="update-card ready" role="status">
        <div class="update-mark ready-mark">✓</div>
        <div class="update-copy">
          <div class="update-kicker">Ready to restart</div>
          <h2>Version ${escapeHtml(pendingUpdate?.version ?? "")} is installed</h2>
          <p>Restart LoL Assist to open the new version. Your games stay on this PC.</p>
        </div>
        <div class="update-actions">
          <button class="update-install" id="restart-update">Restart now</button>
        </div>
      </section>
    `;
  }
  if (updatePhase === "current") {
    return `
      <section class="update-card current" role="status">
        <div class="update-mark current-mark">✓</div>
        <div class="update-copy">
          <div class="update-kicker">Up to date</div>
          <h2>This install is current</h2>
          <p>${escapeHtml(updateStatus)}</p>
        </div>
        <div class="update-actions">
          <button class="ghost" id="update-dismiss">Dismiss</button>
        </div>
      </section>
    `;
  }
  if (updatePhase === "failed") {
    return `
      <section class="update-card failed" role="alert">
        <div class="update-mark failed-mark">!</div>
        <div class="update-copy">
          <div class="update-kicker">${updateError.startsWith("Install") ? "Install failed" : "Update check failed"}</div>
          <h2>${updateError.startsWith("Install") ? "The update did not install" : "Could not check for updates"}</h2>
          <p>${escapeHtml(updateError || updateStatus)}</p>
        </div>
        <div class="update-actions">
          <button class="update-install" id="update-retry">Try again</button>
          <button class="ghost" id="update-dismiss">Dismiss</button>
        </div>
      </section>
    `;
  }
  if (pendingUpdate && dismissedVersion !== pendingUpdate.version) {
    return `
      <section class="update-card available" role="status">
        <div class="update-mark">↑</div>
        <div class="update-copy">
          <div class="update-kicker">Update available</div>
          <h2>Version ${escapeHtml(pendingUpdate.version)} is ready</h2>
          <p>Signed release from GitHub Releases for CharmingDays/lol-assist.${pendingUpdate.currentVersion ? ` You are on ${escapeHtml(pendingUpdate.currentVersion)}.` : ""}</p>
        </div>
        <div class="update-actions">
          <button class="update-install" id="notice-install" ${updateBusy ? "disabled" : ""}>Install update</button>
          <button class="ghost" id="notice-later">Later</button>
        </div>
      </section>
    `;
  }
  return "";
}

function progressCard(title: string, detail: string, percent: number | null) {
  const width = percent === null ? 36 : Math.max(4, Math.min(100, percent));
  return `
    <section class="update-card progress" role="status" aria-live="polite">
      <div class="update-mark spin-mark"></div>
      <div class="update-copy">
        <div class="update-kicker">Update in progress</div>
        <h2>${escapeHtml(title)}</h2>
        <p>${escapeHtml(detail)}</p>
        <div class="update-track ${percent === null ? "indeterminate" : ""}">
          <span style="width:${width}%"></span>
        </div>
      </div>
    </section>
  `;
}

function settingsUpdateBody() {
  if (updatePhase === "checking") return `<p class="update-settings-title">Checking GitHub Releases…</p>`;
  if (updatePhase === "downloading") {
    const percent = downloadPercent();
    return `<p class="update-settings-title">Downloading ${escapeHtml(pendingUpdate?.version ?? "")}</p>
      <p class="muted">${percent === null ? `${formatBytes(downloadReceived)} downloaded` : `${percent}% downloaded`}</p>
      <div class="update-track ${percent === null ? "indeterminate" : ""}"><span style="width:${percent ?? 36}%"></span></div>`;
  }
  if (updatePhase === "installing") return `<p class="update-settings-title">Installing the signed update…</p>`;
  if (updatePhase === "ready") return `<p class="update-settings-title">Ready to restart</p><p class="muted">Version ${escapeHtml(pendingUpdate?.version ?? "")} is installed.</p>`;
  if (updatePhase === "current") return `<p class="update-settings-title">Up to date</p><p class="muted">${escapeHtml(updateStatus)}</p>`;
  if (updatePhase === "failed") return `<p class="update-settings-title">${updateError.startsWith("Install") ? "Install failed" : "Check failed"}</p><p class="muted">${escapeHtml(updateError || updateStatus)}</p>`;
  if (pendingUpdate) return `<p class="update-settings-title">Version ${escapeHtml(pendingUpdate.version)} is available</p><p class="muted">Signed release from GitHub Releases.</p>`;
  return `<p class="muted">${escapeHtml(updateStatus)}</p>`;
}

function downloadPercent() {
  if (!downloadTotal || downloadTotal <= 0) return null;
  return Math.max(0, Math.min(100, Math.round((downloadReceived / downloadTotal) * 100)));
}

function formatBytes(value: number) {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  return `${(value / (1024 * 1024)).toFixed(1)} MB`;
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
  if (updatePreviewName()) return;
  updateBusy = true;
  updatePhase = "checking";
  updateError = "";
  updateStatus = "Checking GitHub Releases…";
  if (dashboard) render();
  try {
    const headers = await updaterHeaders();
    pendingUpdate = await check(headers ? { headers } : undefined);
    if (pendingUpdate) {
      dismissedVersion = "";
      updatePhase = "available";
      updateStatus = `Version ${pendingUpdate.version} is available.`;
    } else {
      updatePhase = fromSettings ? "current" : "idle";
      updateStatus = "This install is up to date, or no newer GitHub release is published.";
    }
  } catch (error) {
    pendingUpdate = null;
    updatePhase = "failed";
    updateError = `Check failed. ${String(error)}`;
    updateStatus = updateError;
  } finally {
    updateBusy = false;
    if (dashboard) render();
  }
}

async function installPendingUpdate() {
  if (!pendingUpdate || updatePreviewName()) return;
  updateBusy = true;
  updatePhase = "downloading";
  downloadReceived = 0;
  downloadTotal = null;
  updateError = "";
  updateStatus = `Downloading ${pendingUpdate.version}…`;
  render();
  try {
    const headers = await updaterHeaders();
    await pendingUpdate.downloadAndInstall((event) => {
      if (event.event === "Started") {
        downloadTotal = event.data.contentLength ?? null;
        downloadReceived = 0;
        updatePhase = "downloading";
      } else if (event.event === "Progress") {
        downloadReceived += event.data.chunkLength;
        updatePhase = "downloading";
      } else if (event.event === "Finished") {
        updatePhase = "installing";
        updateStatus = "Installing the signed update…";
      }
      render();
    }, headers ? { headers } : undefined);
    updatePhase = "ready";
    updateBusy = false;
    updateStatus = `Version ${pendingUpdate.version} is installed. Restart to finish.`;
    render();
  } catch (error) {
    updatePhase = "failed";
    updateError = `Install failed. ${String(error)}`;
    updateStatus = updateError;
    updateBusy = false;
    render();
  }
}

async function hydrateIcons(data: Dashboard) {
  if (!homeReady(data) && data.status.source !== "loading") return;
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
