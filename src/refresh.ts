import type { Dashboard } from "./types";

const HOME_READY_SOURCES = new Set([
  "riot",
  "loading",
  "lcu",
  "riot-unavailable",
  "lcu-empty",
]);

export function homeReady(data: Dashboard | null): boolean {
  return !!data && HOME_READY_SOURCES.has(data.status.source);
}

export function shouldAutoRefresh(options: {
  dashboard: Dashboard | null;
  phase: string;
  lastPhase: string;
  clientCheckFailed: boolean;
  recovered: boolean;
}): boolean {
  const becameAvailable =
    options.lastPhase === "ClientNotRunning" && options.phase !== "ClientNotRunning";
  const gameEnded = isLivePhase(options.lastPhase) && !isLivePhase(options.phase);
  if (becameAvailable || gameEnded || options.recovered) {
    return true;
  }
  // Retry only while the League client itself is not ready. A Riot history
  // error stays on screen instead of forcing a reload every four seconds.
  return (
    options.dashboard?.status.source === "lcu-unavailable" &&
    options.phase !== "ClientNotRunning"
  );
}

export function isLivePhase(phase: string): boolean {
  return phase === "GameStart" || phase === "InProgress" || phase === "Reconnect";
}
