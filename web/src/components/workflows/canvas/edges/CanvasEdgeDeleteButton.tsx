import { X } from 'lucide-react';
import { EDGE_DELETE_HIT_SIZE, type SelectedEdgeMeta } from './edgeGeometry';

interface CanvasEdgeDeleteButtonProps {
  selectedEdge: SelectedEdgeMeta;
  onDeleteEdge: (id: string) => void;
}

export function CanvasEdgeDeleteButton({
  selectedEdge,
  onDeleteEdge,
}: CanvasEdgeDeleteButtonProps) {
  return (
    <button
      type="button"
      title="删除连线"
      aria-label={`删除连线：${selectedEdge.src.label} 到 ${selectedEdge.dst.label}`}
      style={{
        left: selectedEdge.mx,
        top: selectedEdge.my,
        minWidth: EDGE_DELETE_HIT_SIZE,
        minHeight: EDGE_DELETE_HIT_SIZE,
      }}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation();
        onDeleteEdge(selectedEdge.edge.id);
      }}
      className="group absolute z-10 -translate-x-1/2 -translate-y-1/2 inline-flex items-center justify-center rounded-full focus-visible:outline-focus-ring-danger"
    >
      <span
        aria-hidden="true"
        className="flex h-6 w-6 items-center justify-center rounded-full bg-rose-500 group-hover:bg-rose-600 text-white shadow-sm transition-colors"
      >
        <X className="h-3.5 w-3.5" />
      </span>
    </button>
  );
}
