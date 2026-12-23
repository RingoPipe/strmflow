import type { FmSyncSelectedResp } from '../../../../types/filemanager';
import type { SyncCloudFormFields, SyncCloudState } from '../useSyncCloudModal';

export type SyncCloudSetField = <K extends keyof SyncCloudFormFields>(
  field: K,
  value: SyncCloudFormFields[K]
) => void;

export interface SyncCloudAdvancedSectionProps {
  state: SyncCloudState;
  setField: SyncCloudSetField;
  toggleAdvanced: () => void;
}

export interface SyncCloudAdvancedFieldsProps {
  state: SyncCloudState;
  setField: SyncCloudSetField;
}

export interface SyncCloudLinkFieldsProps {
  state: SyncCloudState;
  setField: SyncCloudSetField;
}

export interface SyncCloudResultPanelProps {
  result: FmSyncSelectedResp;
}
