import type { KillDeathMap } from "./types";

export function killDeathMapHtml(map: KillDeathMap): string {
  const markers = map.markers
    .map((marker) => {
      const kind = marker.kind === "kill" ? "kill" : "death";
      const label = marker.kind === "kill" ? "Kill" : "Death";
      return `<span class="map-marker ${kind}" style="left:${marker.mapX.toFixed(2)}%;top:${marker.mapY.toFixed(2)}%" title="${label} ${escapeAttr(marker.time)}"></span>`;
    })
    .join("");
  const note =
    map.unplotted > 0
      ? `<p class="map-note">${map.unplotted} ${map.unplotted === 1 ? "event has" : "events have"} no position in the timeline.</p>`
      : map.markers.length === 0
        ? `<p class="map-note">No kill or death positions were in this game's timeline.</p>`
        : "";
  return `
    <div class="kill-death-map">
      <div class="minimap" role="img" aria-label="Summoner's Rift kills and deaths">
        <img class="minimap-img" src="/maps/map11.png" alt="" />
        ${markers}
      </div>
      <div class="map-legend">
        <span><i class="dot good"></i> Kill</span>
        <span><i class="dot bad"></i> Death</span>
      </div>
      ${note}
    </div>
  `;
}

function escapeAttr(value: string) {
  return value.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;");
}
