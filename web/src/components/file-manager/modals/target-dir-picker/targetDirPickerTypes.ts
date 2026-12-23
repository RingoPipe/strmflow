import type {
  FmListResp,
  FmMoveMigrationOpts,
  FmStorageMedium,
} from '../../../../types/filemanager';

export type TargetDirPickerAction = 'copy' | 'move';

export interface TargetDirSelection {
  medium: string;
  drive_id: string;
  path: string;
  folder_id: string;
  migration?: FmMoveMigrationOpts;
}

export interface TargetDirPickerModalProps {
  open?: boolean;
  action: TargetDirPickerAction;
  itemCount: number;
  srcMedium?: string;
  srcDriveId?: string;
  itemIds?: string[];
  media: FmStorageMedium[];
  initialMediumId?: string;
  onClose: () => void;
  onConfirm: (target: TargetDirSelection) => Promise<void>;
}

export function resolveInitialMediumId(media: FmStorageMedium[], initialMediumId?: string): string {
  const writableMedia = media.filter((m) => !m.read_only);
  return (
    writableMedia.find((m) => m.id === initialMediumId)?.id ||
    writableMedia[0]?.id ||
    media[0]?.id ||
    ''
  );
}

export function isListingForMedium(
  activeMedium: FmStorageMedium | undefined,
  listing: FmListResp | null
): boolean {
  return Boolean(
    activeMedium &&
    listing &&
    listing.medium === activeMedium.medium &&
    (listing.drive_id || '') === (activeMedium.drive_id || '')
  );
}
