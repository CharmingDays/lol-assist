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
        ${riftSvg()}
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

function riftSvg(): string {
  return `
    <svg viewBox="0 0 100 100" class="minimap-svg" aria-hidden="true">
      <rect width="100" height="100" fill="#163024"/>
      <path d="M10 90 L10 20 Q10 10 20 10 L80 10" fill="none" stroke="#2f6a45" stroke-width="8" stroke-linecap="round"/>
      <path d="M20 90 L80 90 Q90 90 90 80 L90 20" fill="none" stroke="#2f6a45" stroke-width="8" stroke-linecap="round"/>
      <path d="M16 84 L84 16" fill="none" stroke="#2f6a45" stroke-width="8" stroke-linecap="round"/>
      <path d="M8 62 C 24 56, 34 46, 42 40 C 54 30, 66 24, 90 16" fill="none" stroke="#1d6f86" stroke-width="7" opacity="0.95"/>
      <circle cx="12" cy="88" r="6.2" fill="#1d4f86"/>
      <circle cx="88" cy="12" r="6.2" fill="#86302a"/>
      <circle cx="12" cy="88" r="2.4" fill="#7eb6ea"/>
      <circle cx="88" cy="12" r="2.4" fill="#ea8b84"/>
      <circle cx="28" cy="72" r="1.5" fill="#c9d4b8"/>
      <circle cx="72" cy="28" r="1.5" fill="#c9d4b8"/>
      <circle cx="18" cy="48" r="1.4" fill="#c9d4b8"/>
      <circle cx="82" cy="52" r="1.4" fill="#c9d4b8"/>
      <circle cx="48" cy="82" r="1.4" fill="#c9d4b8"/>
      <circle cx="52" cy="18" r="1.4" fill="#c9d4b8"/>
    </svg>
  `;
}

function escapeAttr(value: string) {
  return value.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;");
}
