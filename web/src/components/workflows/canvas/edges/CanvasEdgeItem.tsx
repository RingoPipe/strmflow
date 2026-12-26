import type React from 'react';
import type { WorkflowEdge } from '../../../../types/workflows';
import { getEdgeAriaLabel, getEdgeSelectedAnnouncement, getEdgeVisualStyle } from './edgeGeometry';

interface CanvasEdgeItemProps {
  edge: WorkflowEdge;
  srcLabel: string;
  dstLabel: string;
  pathData: string;
  isSelected: boolean;
  isFocused: boolean;
  hitStrokeWidth: number;
  edgeRefs: React.MutableRefObject<Record<string, SVGGElement | null>>;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onFocusEdge: (id: string | null) => void;
  onBlurEdge?: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  announce: (msg: string) => void;
}

export function CanvasEdgeItem({
  edge,
  srcLabel,
  dstLabel,
  pathData,
  isSelected,
  isFocused,
  hitStrokeWidth,
  edgeRefs,
  onSelectNode,
  onSelectEdge,
  onFocusEdge,
  onBlurEdge,
  onDeleteEdge,
  announce,
}: CanvasEdgeItemProps) {
  const highlighted = isSelected || isFocused;
  const { stroke, marker, strokeDasharray } = getEdgeVisualStyle(edge.source_port, highlighted);
  const ariaLabel = getEdgeAriaLabel(srcLabel, dstLabel, edge.source_port);
  const selectedAnnouncement = getEdgeSelectedAnnouncement(srcLabel, dstLabel, edge.source_port);

  const selectThisEdge = () => {
    onSelectNode(null);
    onSelectEdge(edge.id);
    announce(selectedAnnouncement);
  };

  const handleClick = (ev: React.MouseEvent<SVGPathElement>) => {
    ev.stopPropagation();
    selectThisEdge();
  };

  const handleKeyDown = (ev: React.KeyboardEvent<SVGGElement>) => {
    if (ev.key === 'Enter' || ev.key === ' ') {
      ev.preventDefault();
      ev.stopPropagation();
      selectThisEdge();
    } else if (ev.key === 'Delete' || ev.key === 'Backspace') {
      ev.preventDefault();
      ev.stopPropagation();
      onDeleteEdge(edge.id);
    }
  };

  return (
    <g
      ref={(el) => {
        if (el) {
          edgeRefs.current[edge.id] = el;
        } else {
          delete edgeRefs.current[edge.id];
        }
      }}
      tabIndex={0}
      role="button"
      aria-pressed={isSelected}
      aria-label={ariaLabel}
      onFocus={() => onFocusEdge(edge.id)}
      onBlur={() => {
        if (onBlurEdge) {
          onBlurEdge(edge.id);
        } else {
          onFocusEdge(null);
        }
      }}
      onKeyDown={handleKeyDown}
      className="pointer-events-auto cursor-pointer"
    >
      {highlighted && (
        <path
          d={pathData}
          fill="none"
          stroke="var(--focus-ring-color)"
          strokeWidth={4.5}
          strokeLinecap="round"
          className="pointer-events-none"
        />
      )}
      <path
        d={pathData}
        fill="none"
        stroke="transparent"
        strokeWidth={hitStrokeWidth}
        onClick={handleClick}
      />
      <path
        d={pathData}
        fill="none"
        stroke={stroke}
        strokeWidth={highlighted ? 2.6 : 2}
        strokeDasharray={strokeDasharray}
        markerEnd={marker}
        onClick={handleClick}
      />
    </g>
  );
}
