"use client";

import { useId } from "react";
import type { Sample } from "@/lib/types";

function buildPath(
  values: number[],
  width: number,
  height: number,
  max: number,
  pad: number
): string {
  if (values.length === 0) return "";
  const step = values.length > 1 ? width / (values.length - 1) : width;
  const points = values.map((value, index) => {
    const x = index * step;
    const y = pad + (1 - value / max) * (height - pad * 2);
    return [x, y] as const;
  });

  // Catmull-Rom to cubic Bezier for a smooth line.
  let path = `M ${points[0][0].toFixed(2)} ${points[0][1].toFixed(2)}`;
  for (let i = 0; i < points.length - 1; i += 1) {
    const p0 = points[i - 1] ?? points[i];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[i + 2] ?? p2;
    const c1x = p1[0] + (p2[0] - p0[0]) / 6;
    const c1y = p1[1] + (p2[1] - p0[1]) / 6;
    const c2x = p2[0] - (p3[0] - p1[0]) / 6;
    const c2y = p2[1] - (p3[1] - p1[1]) / 6;
    path += ` C ${c1x.toFixed(2)} ${c1y.toFixed(2)}, ${c2x.toFixed(
      2
    )} ${c2y.toFixed(2)}, ${p2[0].toFixed(2)} ${p2[1].toFixed(2)}`;
  }
  return path;
}

export function Sparkline({
  samples,
  height = 190,
  grid = true,
}: {
  samples: Sample[];
  height?: number;
  grid?: boolean;
}) {
  const id = useId().replace(/[:]/g, "");
  const width = 640;
  const pad = 10;
  const down = samples.map((sample) => sample.down);
  const up = samples.map((sample) => sample.up);
  const max = Math.max(1, ...down, ...up) * 1.18;

  const downLine = buildPath(down, width, height, max, pad);
  const upLine = buildPath(up, width, height, max, pad);
  const downArea =
    downLine +
    ` L ${width} ${height} L 0 ${height} Z`;

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      preserveAspectRatio="none"
      className="h-[190px] w-full"
      role="img"
      aria-label="Throughput over the last minute"
    >
      <defs>
        <linearGradient id={`down-${id}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#8b5cf6" stopOpacity="0.35" />
          <stop offset="100%" stopColor="#8b5cf6" stopOpacity="0" />
        </linearGradient>
        <linearGradient id={`stroke-${id}`} x1="0" y1="0" x2="1" y2="0">
          <stop offset="0%" stopColor="#a78bfa" />
          <stop offset="100%" stopColor="#c4b5fd" />
        </linearGradient>
        <filter id={`glow-${id}`} x="-20%" y="-40%" width="140%" height="180%">
          <feGaussianBlur stdDeviation="4" result="blur" />
          <feMerge>
            <feMergeNode in="blur" />
            <feMergeNode in="SourceGraphic" />
          </feMerge>
        </filter>
      </defs>

      {grid &&
        [0.25, 0.5, 0.75].map((fraction) => (
          <line
            key={fraction}
            x1={0}
            x2={width}
            y1={pad + fraction * (height - pad * 2)}
            y2={pad + fraction * (height - pad * 2)}
            stroke="rgba(255,255,255,0.05)"
            strokeDasharray="3 6"
          />
        ))}

      <path d={downArea} fill={`url(#down-${id})`} />
      <path
        d={downLine}
        fill="none"
        stroke={`url(#stroke-${id})`}
        strokeWidth={2.2}
        strokeLinecap="round"
        filter={`url(#glow-${id})`}
      />
      <path
        d={upLine}
        fill="none"
        stroke="#22d3ee"
        strokeWidth={1.6}
        strokeOpacity={0.85}
        strokeLinecap="round"
      />
    </svg>
  );
}
