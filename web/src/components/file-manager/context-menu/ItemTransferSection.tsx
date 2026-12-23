import { ArrowLeftRight, Copy, MoveRight } from 'lucide-react';
import type { FilePaneModalsSlice } from '../context/filePaneContext';
import type { PaneLocation } from '../fileManagerTypes';
import { ContextMenuItem } from './ContextMenuItem';
import { CONTEXT_MENU_ITEM_CLS, buildPeerTransferTarget } from './contextMenuHelpers';

interface ItemTransferSectionProps {
  readOnly: boolean;
  canTransferToPeer: boolean;
  peerLocation: PaneLocation | null | undefined;
  onClose: (restoreFocus: boolean) => void;
  onSetTransferAction: FilePaneModalsSlice['setTransferAction'];
  onTransferSelectedTo: FilePaneModalsSlice['handleTransferSelectedTo'];
}

export function ItemTransferSection({
  readOnly,
  canTransferToPeer,
  peerLocation,
  onClose,
  onSetTransferAction,
  onTransferSelectedTo,
}: ItemTransferSectionProps) {
  return (
    <>
      <ContextMenuItem
        onSelect={() => {
          onClose(false);
          onSetTransferAction('copy');
        }}
        className={CONTEXT_MENU_ITEM_CLS}
      >
        <Copy className="h-3.5 w-3.5" aria-hidden="true" /> 复制到...
      </ContextMenuItem>
      {!readOnly && (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            onSetTransferAction('move');
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <MoveRight className="h-3.5 w-3.5" aria-hidden="true" /> 移动到...
        </ContextMenuItem>
      )}

      {canTransferToPeer && peerLocation && (
        <>
          <ContextMenuItem
            onSelect={() => {
              onClose(true);
              void onTransferSelectedTo('copy', buildPeerTransferTarget(peerLocation));
            }}
            className={CONTEXT_MENU_ITEM_CLS}
          >
            <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />{' '}
            复制到对侧栏
          </ContextMenuItem>
          {!readOnly && (
            <ContextMenuItem
              onSelect={() => {
                onClose(true);
                void onTransferSelectedTo('move', buildPeerTransferTarget(peerLocation));
              }}
              className={CONTEXT_MENU_ITEM_CLS}
            >
              <MoveRight className="h-3.5 w-3.5 text-ink-secondary" aria-hidden="true" />{' '}
              移动到对侧栏
            </ContextMenuItem>
          )}
        </>
      )}
    </>
  );
}
