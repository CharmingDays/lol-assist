import type { ChartPoint, CsChart, GoldLeadChart, StatGraph } from "./types";

const CYAN = "#36c5d9";
const GOLD = "#d9b25f";
const GRID = "#1c2734";
const MUTED = "#93a1b3";
const RED = "#f0776c";
const FILL = "rgba(54, 197, 217, 0.28)";

export function goldLeadChart(chart: GoldLeadChart): string {
  const width = 420;
  const height = 228;
  const pad = { l: 42, r: 16, t: 16, b: 36 };
  const innerW = width - pad.l - pad.r;
  const innerH = height - pad.t - pad.b;
  const maxX = Math.max(30, ...chart.points.map((p) => p.minute));
  const maxY = chart.yMax || 2000;
  const x = (minute: number) => pad.l + (minute / maxX) * innerW;
  const y = (value: number) => pad.t + innerH - (value / maxY) * innerH;
  const path = linePath(chart.points, x, y);
  const area = areaPath(chart.points, x, y, pad.t + innerH);
  const ticks = maxY === 2000 ? [0, 1000, 2000] : [0, 0.5, 1].map((t) => Math.round(maxY * t));
  const xTicks = [0, 10, 20, 30];
  const deaths = chart.deaths
    .map((death) => `<circle cx="${x(death.minute)}" cy="${y(death.value)}" r="4.5" fill="${RED}" />`)
    .join("");

  return `
    <svg viewBox="0 0 ${width} ${height}" class="chart-svg" role="img" aria-label="Gold lead over opponent">
      ${ticks
        .map((tick) => {
          const yy = y(tick);
          return `<line x1="${pad.l}" y1="${yy}" x2="${width - pad.r}" y2="${yy}" stroke="${GRID}" />
            <text x="${pad.l - 8}" y="${yy + 4}" text-anchor="end" fill="${MUTED}" font-size="11">${tick.toLocaleString()}</text>`;
        })
        .join("")}
      ${xTicks
        .map((tick) => `<text x="${x(tick)}" y="${height - 12}" text-anchor="middle" fill="${MUTED}" font-size="11">${tick === 30 ? "30 min" : tick}</text>`)
        .join("")}
      <path d="${area}" fill="${FILL}" />
      <path d="${path}" fill="none" stroke="${CYAN}" stroke-width="2.4" />
      ${deaths}
    </svg>
  `;
}

export function sparkline(series: number[], challengerMid: number): string {
  const width = 220;
  const height = 54;
  const pad = 4;
  const values = series.length ? series : [0];
  const min = Math.min(...values, challengerMid);
  const max = Math.max(...values, challengerMid);
  const span = Math.max(max - min, 0.01);
  const x = (i: number) => pad + (i / Math.max(values.length - 1, 1)) * (width - pad * 2);
  const y = (value: number) => height - pad - ((value - min) / span) * (height - pad * 2);
  const d = values.map((value, i) => `${i === 0 ? "M" : "L"}${x(i)},${y(value)}`).join(" ");
  const midY = y(challengerMid);
  const lastX = x(values.length - 1);
  const lastY = y(values[values.length - 1]);
  return `
    <svg viewBox="0 0 ${width} ${height}" class="spark" aria-hidden="true">
      <line x1="${pad}" y1="${midY}" x2="${width - pad}" y2="${midY}" stroke="${GOLD}" stroke-dasharray="3 4" />
      <path d="${d}" fill="none" stroke="${CYAN}" stroke-width="2" />
      <circle cx="${lastX}" cy="${lastY}" r="3" fill="${CYAN}" />
    </svg>
  `;
}

export function csChart(chart: CsChart): string {
  const width = 360;
  const height = 210;
  const pad = { l: 36, r: 18, t: 22, b: 32 };
  const innerW = width - pad.l - pad.r;
  const innerH = height - pad.t - pad.b;
  const maxX = 30;
  const maxY = chart.yMax || 280;
  const x = (minute: number) => pad.l + (minute / maxX) * innerW;
  const y = (value: number) => pad.t + innerH - (value / maxY) * innerH;
  const ticks = [0, 100, 200];
  return `
    <svg viewBox="0 0 ${width} ${height}" class="chart-svg" role="img" aria-label="CS through the game">
      ${ticks
        .map((tick) => {
          const yy = y(tick);
          return `<line x1="${pad.l}" y1="${yy}" x2="${width - pad.r}" y2="${yy}" stroke="${GRID}" />
            <text x="${pad.l - 8}" y="${yy + 4}" text-anchor="end" fill="${MUTED}" font-size="11">${tick}</text>`;
        })
        .join("")}
      ${[0, 10, 20, 30]
        .map((tick) => `<text x="${x(tick)}" y="${height - 10}" text-anchor="middle" fill="${MUTED}" font-size="11">${tick === 30 ? "30 min" : tick}</text>`)
        .join("")}
      ${chart.challenger.length ? `<path d="${linePath(chart.challenger, x, y)}" fill="none" stroke="${GOLD}" stroke-width="2.3" />` : ""}
      <path d="${linePath(chart.you, x, y)}" fill="none" stroke="${CYAN}" stroke-width="2.3" />
      ${chart.challenger.length ? `<text x="${x(30) - 6}" y="${y(chart.challengerEnd) - 8}" text-anchor="end" fill="${GOLD}" font-size="11">Challenger ${Math.round(chart.challengerEnd)}</text>` : `<text x="${x(30) - 6}" y="${pad.t + 12}" text-anchor="end" fill="${GOLD}" font-size="11">Challenger unavailable</text>`}
      <text x="${x(30) - 6}" y="${y(chart.youEnd) + 16}" text-anchor="end" fill="${CYAN}" font-size="11">You ${Math.round(chart.youEnd)}</text>
    </svg>
  `;
}

export function statCompareChart(graph: StatGraph, label: string): string {
  const max = Math.max(graph.max || 0, 0.01);
  const rows = graph.bars
    .map((bar) => {
      const width =
        bar.available && bar.value !== null
          ? Math.max(4, Math.min(100, (Math.max(bar.value, 0) / max) * 100))
          : 0;
      const value = bar.available ? bar.display : "—";
      const fill = bar.available
        ? `<span class="stat-bar-fill ${escapeXml(bar.key)}" style="width:${width}%"></span>`
        : "";
      return `
        <div class="stat-bar-row ${bar.available ? "" : "missing"}">
          <span class="stat-bar-label">${escapeXml(bar.label)}</span>
          <span class="stat-bar-track ${bar.available ? "" : "empty"}">${fill}</span>
          <span class="stat-bar-value ${escapeXml(bar.key)}">${escapeXml(value)}</span>
        </div>`;
    })
    .join("");
  return `<div class="stat-chart" role="img" aria-label="${escapeXml(label)} comparison">${rows}</div>`;
}

function escapeXml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function linePath(points: ChartPoint[], x: (n: number) => number, y: (n: number) => number): string {
  return points.map((point, i) => `${i === 0 ? "M" : "L"}${x(point.minute)},${y(point.value)}`).join(" ");
}

function areaPath(
  points: ChartPoint[],
  x: (n: number) => number,
  y: (n: number) => number,
  baseline: number,
): string {
  if (!points.length) return "";
  const line = linePath(points, x, y);
  const last = points[points.length - 1];
  const first = points[0];
  return `${line} L${x(last.minute)},${baseline} L${x(first.minute)},${baseline} Z`;
}
