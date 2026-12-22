import { useEffect, useMemo, useRef, useState } from 'react';
import type { FmRenameTemplateToken } from '../../../types/filemanager';
import { TemplateFieldOverrides } from './rename-template/TemplateFieldOverrides';
import { TemplateInsertToolbar } from './rename-template/TemplateInsertToolbar';
import { TemplatePresetBar } from './rename-template/TemplatePresetBar';
import { TemplateTokenEditor } from './rename-template/TemplateTokenEditor';
import { TemplateTokenTrack } from './rename-template/TemplateTokenTrack';
import {
  getActiveOverridableFields,
  hasAnyFieldOverride,
  hasEpisodeOrIndexField,
  insertTokenBeforeExt,
  moveTokenAt,
  removeTokenAt,
  updateTokenAt,
} from './rename-template/renameTemplateBuilderHelpers';

export function RenameTemplateBuilder({
  tokens,
  fieldOverrides,
  epOffset,
  epPad,
  onChangeTokens,
  onChangeOverrides,
  onChangeEpOffset,
  onChangeEpPad,
}: {
  tokens: FmRenameTemplateToken[];
  fieldOverrides: Record<string, string>;
  epOffset: number;
  epPad: number;
  onChangeTokens: (next: FmRenameTemplateToken[]) => void;
  onChangeOverrides: (next: Record<string, string>) => void;
  onChangeEpOffset: (next: number) => void;
  onChangeEpPad: (next: number) => void;
}) {
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const menuTriggerRef = useRef<HTMLButtonElement | null>(null);
  const chipRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const pendingFocusRef = useRef<{ type: 'chip'; index: number } | { type: 'trigger' } | null>(
    null
  );

  useEffect(() => {
    const pending = pendingFocusRef.current;
    if (!pending) return;
    pendingFocusRef.current = null;
    if (pending.type === 'chip') {
      chipRefs.current[pending.index]?.focus();
    } else {
      menuTriggerRef.current?.focus();
    }
  }, [tokens]);

  const activeFields = useMemo(() => getActiveOverridableFields(tokens), [tokens]);
  const hasEpisodeOrIndex = useMemo(() => hasEpisodeOrIndexField(tokens), [tokens]);
  const hasAnyOverride = useMemo(() => hasAnyFieldOverride(fieldOverrides), [fieldOverrides]);

  const safeSelectedIdx =
    selectedIdx !== null && selectedIdx >= 0 && selectedIdx < tokens.length ? selectedIdx : null;
  const selectedToken = safeSelectedIdx !== null ? tokens[safeSelectedIdx] : null;

  const insertToken = (tok: FmRenameTemplateToken) => {
    const { next, insertAt } = insertTokenBeforeExt(tokens, tok);
    onChangeTokens(next);
    setSelectedIdx(insertAt);
  };

  const updateToken = (idx: number, patch: Partial<FmRenameTemplateToken>) => {
    onChangeTokens(updateTokenAt(tokens, idx, patch));
  };

  const removeToken = (idx: number) => {
    const { next, nextFocusIndex } = removeTokenAt(tokens, idx);
    pendingFocusRef.current =
      nextFocusIndex !== null ? { type: 'chip', index: nextFocusIndex } : { type: 'trigger' };
    onChangeTokens(next);
    setSelectedIdx(null);
  };

  const moveToken = (from: number, to: number) => {
    const next = moveTokenAt(tokens, from, to);
    if (!next) return;
    pendingFocusRef.current = { type: 'chip', index: to };
    onChangeTokens(next);
    setSelectedIdx(to);
  };

  return (
    <div className="space-y-3 rounded-lg bg-surface-subtle/60 border border-border-subtle p-3.5">
      <TemplatePresetBar
        onApplyPreset={(presetTokens) => {
          onChangeTokens(presetTokens);
          setSelectedIdx(null);
        }}
      />

      <div className="rounded-lg border border-border-default bg-surface-subtle p-2.5 space-y-2.5">
        <TemplateTokenTrack
          tokens={tokens}
          selectedIdx={safeSelectedIdx}
          chipRefs={chipRefs}
          onSelectIdx={setSelectedIdx}
          onMoveToken={moveToken}
        />

        <TemplateInsertToolbar menuTriggerRef={menuTriggerRef} onInsertToken={insertToken} />

        {selectedToken && safeSelectedIdx !== null && (
          <TemplateTokenEditor
            token={selectedToken}
            index={safeSelectedIdx}
            tokenCount={tokens.length}
            onUpdate={updateToken}
            onMove={moveToken}
            onRemove={removeToken}
          />
        )}
      </div>

      <TemplateFieldOverrides
        activeFields={activeFields}
        fieldOverrides={fieldOverrides}
        hasAnyOverride={hasAnyOverride}
        hasEpisodeOrIndex={hasEpisodeOrIndex}
        epOffset={epOffset}
        epPad={epPad}
        onChangeOverrides={onChangeOverrides}
        onChangeEpOffset={onChangeEpOffset}
        onChangeEpPad={onChangeEpPad}
      />
    </div>
  );
}
