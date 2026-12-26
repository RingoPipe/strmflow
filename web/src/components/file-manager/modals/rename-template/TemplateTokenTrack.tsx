import { useState, type MutableRefObject } from 'react';
import { FileCode2, GripVertical } from 'lucide-react';
import type { FmRenameTemplateToken } from '../../../../types/filemanager';
import {
  FIELD_META_MAP,
  parseDraggedTokenIndex,
  visualizeSpaces,
} from './renameTemplateBuilderHelpers';

export function TemplateTokenTrack({
  tokens,
  selectedIdx,
  chipRefs,
  onSelectIdx,
  onMoveToken,
}: {
  tokens: FmRenameTemplateToken[];
  selectedIdx: number | null;
  chipRefs: MutableRefObject<Array<HTMLButtonElement | null>>;
  onSelectIdx: (idx: number | null) => void;
  onMoveToken: (from: number, to: number) => void;
}) {
  const [dragIdx, setDragIdx] = useState<number | null>(null);

  return (
    <div className="flex flex-wrap items-center gap-1.5 min-h-[36px]">
      <span className="inline-flex items-center gap-1 text-xs font-medium text-ink-muted pr-1.5 select-none">
        <FileCode2 className="h-3.5 w-3.5 text-ink-success" aria-hidden="true" />
        文件名
      </span>

      {tokens.map((tok, idx) => {
        const isSelected = selectedIdx === idx;
        const fieldMeta = tok.kind === 'field' ? FIELD_META_MAP.get(tok.value) : null;
        const isOptional = tok.kind === 'field' && Boolean(tok.optional);

        const chipAriaLabel =
          tok.kind === 'text' ? `固定分隔符：${tok.value === ' ' ? '空格' : tok.value}` : undefined;

        return (
          <button
            key={`${tok.kind}-${tok.value}-${idx}`}
            ref={(el) => {
              chipRefs.current[idx] = el;
            }}
            type="button"
            draggable
            onDragStart={(e) => {
              e.dataTransfer?.setData('text/plain', String(idx));
              setDragIdx(idx);
            }}
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.preventDefault();
              const fromIdx = parseDraggedTokenIndex(
                e.dataTransfer?.getData('text/plain'),
                dragIdx
              );
              if (fromIdx !== null && fromIdx >= 0 && fromIdx < tokens.length && fromIdx !== idx) {
                onMoveToken(fromIdx, idx);
              }
              setDragIdx(null);
            }}
            onDragEnd={() => setDragIdx(null)}
            onClick={() => onSelectIdx(isSelected ? null : idx)}
            aria-pressed={isSelected}
            aria-label={chipAriaLabel}
            className={`relative group inline-flex items-center justify-center gap-1 rounded-md px-2 py-1 text-xs font-medium transition-all cursor-grab active:cursor-grabbing max-lg:min-h-[44px] max-lg:min-w-[44px] ${
              tok.kind === 'text'
                ? 'border border-border-default bg-surface-subtle font-mono text-ink-secondary'
                : isOptional
                  ? 'border border-dashed border-border-strong bg-surface-subtle text-ink-secondary'
                  : 'border border-border-strong bg-surface-subtle text-ink-primary'
            } ${
              isSelected
                ? 'ring-2 ring-emerald-500/50 ring-offset-1 ring-offset-surface-subtle'
                : 'hover:border-border-strong'
            }`}
          >
            <GripVertical
              className="h-3 w-3 opacity-40 group-hover:opacity-80 shrink-0"
              aria-hidden="true"
            />
            {tok.kind === 'text' ? (
              <span>{visualizeSpaces(tok.value || ' ')}</span>
            ) : (
              <span className="inline-flex items-center gap-1">
                <span className="sr-only">变量积木：</span>
                {tok.prefix && (
                  <>
                    <span className="font-mono text-[11px] opacity-65">
                      {visualizeSpaces(tok.prefix)}
                    </span>{' '}
                  </>
                )}
                <span>{fieldMeta?.label ?? tok.value}</span>
                {tok.suffix && (
                  <>
                    {' '}
                    <span className="font-mono text-[11px] opacity-65">
                      {visualizeSpaces(tok.suffix)}
                    </span>
                  </>
                )}
                <span className="sr-only">{isOptional ? '（可选）' : '（必填）'}</span>
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
