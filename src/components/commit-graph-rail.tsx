import { memo } from "react";

import {
  GRAPH_LANE_COLORS,
  type CommitGraphRowLayout,
} from "@/lib/commit-graph";

export const GRAPH_ROW_HEIGHT = 28;
export const GRAPH_LANE_WIDTH = 14;
export const GRAPH_PAD_X = 10;

const MID_Y = GRAPH_ROW_HEIGHT / 2;
const HALF_CURVE = MID_Y / 2;

function laneX(col: number): number {
  return GRAPH_PAD_X + col * GRAPH_LANE_WIDTH;
}

function laneColor(colorIndex: number): string {
  return (
    GRAPH_LANE_COLORS[colorIndex % GRAPH_LANE_COLORS.length] ??
    "var(--cat-blue)"
  );
}

function edgePath(
  fromCol: number,
  toCol: number,
  y1: number,
  y2: number,
): string {
  const x1 = laneX(fromCol);
  const x2 = laneX(toCol);
  if (fromCol === toCol) {
    return `M ${x1} ${y1} L ${x2} ${y2}`;
  }
  const cy = y1 < y2 ? y1 + HALF_CURVE : y1 - HALF_CURVE;
  return `M ${x1} ${y1} C ${x1} ${cy}, ${x2} ${cy}, ${x2} ${y2}`;
}

export function graphCanvasWidth(laneCount: number): number {
  return Math.max(
    GRAPH_PAD_X * 2,
    GRAPH_PAD_X * 2 + (Math.max(1, laneCount) - 1) * GRAPH_LANE_WIDTH,
  );
}

export const CommitGraphRail = memo(function CommitGraphRail({
  row,
  laneCount,
  selected,
}: {
  row: CommitGraphRowLayout;
  laneCount: number;
  selected: boolean;
}) {
  const width = graphCanvasWidth(laneCount);
  const cx = laneX(row.col);
  const nodeColor = laneColor(row.colorIndex);

  return (
    <svg
      aria-hidden
      width={width}
      height={GRAPH_ROW_HEIGHT}
      viewBox={`0 0 ${width} ${GRAPH_ROW_HEIGHT}`}
      className="shrink-0 overflow-visible"
    >
      {/* Background rails passing straight through this row */}
      {row.passThroughLanes.map((lane) => {
        const x = laneX(lane.col);
        return (
          <line
            key={`pt-${lane.col}`}
            x1={x}
            y1={0}
            x2={x}
            y2={GRAPH_ROW_HEIGHT}
            stroke={laneColor(lane.colorIndex)}
            strokeWidth={1.5}
            strokeOpacity={0.62}
          />
        );
      })}

      {/* Incoming edges converging from top into this commit */}
      {row.incomingEdges.map((edge, idx) => (
        <path
          key={`in-${edge.fromCol}-${edge.toCol}-${idx}`}
          d={edgePath(edge.fromCol, edge.toCol, 0, MID_Y)}
          fill="none"
          stroke={laneColor(edge.colorIndex)}
          strokeWidth={1.6}
          strokeOpacity={0.85}
          strokeLinecap="round"
        />
      ))}

      {/* Outgoing edges departing from this commit to its parent(s) */}
      {row.outgoingEdges.map((edge, idx) => (
        <path
          key={`out-${edge.fromCol}-${edge.toCol}-${idx}`}
          d={edgePath(edge.fromCol, edge.toCol, MID_Y, GRAPH_ROW_HEIGHT)}
          fill="none"
          stroke={laneColor(edge.colorIndex)}
          strokeWidth={1.6}
          strokeOpacity={0.85}
          strokeLinecap="round"
        />
      ))}

      {/* Subtle halo on HEAD or selected commit */}
      {row.isHead || selected ? (
        <circle
          cx={cx}
          cy={MID_Y}
          r={row.isHead ? 6 : 5.4}
          fill="none"
          stroke={nodeColor}
          strokeWidth={1.25}
          strokeOpacity={row.isHead ? 0.48 : 0.35}
        />
      ) : null}

      {/* Commit node marker */}
      {row.isMerge ? (
        <circle
          cx={cx}
          cy={MID_Y}
          r={3.6}
          fill="var(--background)"
          stroke={nodeColor}
          strokeWidth={1.8}
        />
      ) : row.isRoot ? (
        <rect
          x={cx - 3.1}
          y={MID_Y - 3.1}
          width={6.2}
          height={6.2}
          rx={1.4}
          fill={nodeColor}
          stroke="var(--background)"
          strokeWidth={1.2}
        />
      ) : (
        <circle
          cx={cx}
          cy={MID_Y}
          r={row.isHead ? 3.8 : 3.2}
          fill={nodeColor}
          stroke="var(--background)"
          strokeWidth={1.2}
        />
      )}
    </svg>
  );
});
