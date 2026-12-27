import assert from "node:assert/strict";
import test from "node:test";
import { homeReady, shouldAutoRefresh } from "./refresh.ts";

function dashboard(source) {
  return {
    player: { riotId: "grow everyday#NA1", region: "North America" },
    status: { source, loading: source === "loading" },
  };
}

test("riot history errors stay on the home page", () => {
  assert.equal(homeReady(dashboard("riot-unavailable")), true);
  assert.equal(homeReady(dashboard("lcu-empty")), true);
  assert.equal(homeReady(dashboard("riot")), true);
  assert.equal(homeReady(dashboard("lcu-unavailable")), false);
});

test("the four-second watch does not reload after a Riot history error", () => {
  assert.equal(
    shouldAutoRefresh({
      dashboard: dashboard("riot-unavailable"),
      phase: "None",
      lastPhase: "None",
      clientCheckFailed: false,
      recovered: false,
    }),
    false,
  );
});

test("the watch still reloads when the League client becomes available or a game ends", () => {
  assert.equal(
    shouldAutoRefresh({
      dashboard: dashboard("lcu-unavailable"),
      phase: "None",
      lastPhase: "ClientNotRunning",
      clientCheckFailed: false,
      recovered: false,
    }),
    true,
  );
  assert.equal(
    shouldAutoRefresh({
      dashboard: dashboard("riot"),
      phase: "None",
      lastPhase: "InProgress",
      clientCheckFailed: false,
      recovered: false,
    }),
    true,
  );
});
