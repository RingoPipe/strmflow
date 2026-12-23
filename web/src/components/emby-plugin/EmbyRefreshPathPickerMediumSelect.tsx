import type { FmStorageMedium } from '../../types/filemanager';
import { FieldSelect, FormField } from '../ui/FormControls';
import { selectCls } from '../ui/styles';
import { formatMediumOptionLabel } from './embyRefreshPathPickerHelpers';

interface EmbyRefreshPathPickerMediumSelectProps {
  media: FmStorageMedium[];
  selectedMediumId: string;
  onMediumChange: (nextId: string) => void;
}

export function EmbyRefreshPathPickerMediumSelect({
  media,
  selectedMediumId,
  onMediumChange,
}: EmbyRefreshPathPickerMediumSelectProps) {
  return (
    <FormField label="浏览位置">
      <FieldSelect
        value={selectedMediumId}
        onChange={(e) => onMediumChange(e.target.value)}
        className={selectCls}
      >
        {media.map((m) => (
          <option key={m.id} value={m.id}>
            {formatMediumOptionLabel(m)}
          </option>
        ))}
      </FieldSelect>
    </FormField>
  );
}
