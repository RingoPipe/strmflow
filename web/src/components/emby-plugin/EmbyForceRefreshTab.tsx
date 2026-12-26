import { useState } from 'react';
import { RefreshCw } from 'lucide-react';
import type { EmbyServerConfig } from '../../types/config';
import { FormRow } from '../ui/FormControls';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { Panel } from '../ui/Layout';
import { btnPrimaryCls } from '../ui/styles';
import { EmbyForceRefreshLogOutput } from './EmbyForceRefreshLogOutput';
import { EmbyForceRefreshOptionsSection } from './EmbyForceRefreshOptionsSection';
import { EmbyForceRefreshTargetSection } from './EmbyForceRefreshTargetSection';
import {
  isSelectedServerDisabled,
  type EmbyForceRefreshActions,
  type EmbyForceRefreshForm,
} from './embyForceRefreshHelpers';
import { EmbyRefreshPathPickerModal } from './EmbyRefreshPathPickerModal';

export type { EmbyForceRefreshActions, EmbyForceRefreshForm };

interface EmbyForceRefreshTabProps {
  servers: EmbyServerConfig[];
  form: EmbyForceRefreshForm;
  forcing: boolean;
  forceLogs: string[];
  actions: EmbyForceRefreshActions;
}

export function EmbyForceRefreshTab({
  servers,
  form,
  forcing,
  forceLogs,
  actions,
}: EmbyForceRefreshTabProps) {
  const [pickerOpen, setPickerOpen] = useState(false);
  const selectedServerDisabled = isSelectedServerDisabled(servers, form.forceServerId);

  return (
    <Panel title="指定路径强制刷新">
      <div className="relative max-w-2xl space-y-1">
        <EmbyForceRefreshTargetSection
          servers={servers}
          forceServerId={form.forceServerId}
          selectedServerDisabled={selectedServerDisabled}
          forcePath={form.forcePath}
          forcePathError={form.forcePathError}
          inspectResult={form.inspectResult}
          inspectLoading={form.inspectLoading}
          inspectError={form.inspectError}
          onChangeServerId={actions.onChangeServerId}
          onChangePath={actions.onChangePath}
          onOpenPicker={() => setPickerOpen(true)}
        />
        <EmbyForceRefreshOptionsSection
          refreshMode={form.refreshMode}
          cloudMetaSync={form.cloudMetaSync}
          inspectResult={form.inspectResult}
          replaceAllMeta={form.replaceAllMeta}
          replaceAllImages={form.replaceAllImages}
          syncExternalSubtitles={form.syncExternalSubtitles}
          extractMissingMediaInfo={form.extractMissingMediaInfo}
          onChangeRefreshMode={actions.onChangeRefreshMode}
          onChangeCloudMetaSync={actions.onChangeCloudMetaSync}
          onChangeReplaceAllMeta={actions.onChangeReplaceAllMeta}
          onChangeReplaceAllImages={actions.onChangeReplaceAllImages}
          onChangeSyncExternalSubtitles={actions.onChangeSyncExternalSubtitles}
          onChangeExtractMissingMediaInfo={actions.onChangeExtractMissingMediaInfo}
        />
        <FormRow label="操作" group>
          <button
            type="button"
            disabled={forcing || selectedServerDisabled}
            aria-busy={forcing || undefined}
            onClick={actions.onForceRefresh}
            className={btnPrimaryCls}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${forcing ? 'animate-spin' : ''}`}
              aria-hidden="true"
            />
            立即刷新
          </button>
        </FormRow>
        <EmbyForceRefreshLogOutput forceLogs={forceLogs} />
      </div>

      <LazyModalPresence data={pickerOpen ? true : null}>
        {(_data, open) => (
          <EmbyRefreshPathPickerModal
            open={open}
            onClose={() => setPickerOpen(false)}
            onSelectPath={(path) => actions.onChangePath(path)}
          />
        )}
      </LazyModalPresence>
    </Panel>
  );
}
