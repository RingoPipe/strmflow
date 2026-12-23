const EDGE_MARKERS = [
  { id: 'wf-arrow-slate', fill: 'var(--edge-default)' },
  { id: 'wf-arrow-blue', fill: 'var(--focus-ring-color)' },
  { id: 'wf-arrow-green', fill: 'var(--edge-true)' },
  { id: 'wf-arrow-amber', fill: 'var(--edge-false)' },
] as const;

export function CanvasEdgeMarkers() {
  return (
    <defs>
      {EDGE_MARKERS.map((marker) => (
        <marker
          key={marker.id}
          id={marker.id}
          markerWidth="8"
          markerHeight="8"
          refX="7"
          refY="4"
          orient="auto"
        >
          <path d="M0,1 L7,4 L0,7 Z" fill={marker.fill} />
        </marker>
      ))}
    </defs>
  );
}
