import { CheckCircle2, FileCode2 } from 'lucide-react';
import type { FmPreviewResp } from '../../../../types/filemanager';
import { textareaCls } from '../../../ui/styles';
import { formatBytes } from '../../../../utils/format';
import { getStrmBannerToneClass, getTextPreviewRows } from './previewEditHelpers';

export interface PreviewTextEditorProps {
  itemName: string;
  data: FmPreviewResp;
  content: string;
  readOnly: boolean;
  onContentChange: (nextContent: string) => void;
}

export function PreviewTextEditor({
  itemName,
  data,
  content,
  readOnly,
  onContentChange,
}: PreviewTextEditorProps) {
  return (
    <div className="space-y-3">
      {data.ext === '.strm' && (
        <div
          className={`flex items-center justify-between gap-2 rounded-md border px-3 py-2 text-xs ${getStrmBannerToneClass(data.strm_target_exists)}`}
        >
          <div className="flex items-center gap-2 min-w-0">
            {data.strm_target_exists === true ? (
              <CheckCircle2 className="h-4 w-4 shrink-0" aria-hidden="true" />
            ) : (
              <FileCode2 className="h-4 w-4 shrink-0" aria-hidden="true" />
            )}
            <span className="truncate">{data.strm_target_note || 'STRM 媒体索引文件'}</span>
          </div>
          <span className="font-mono text-[11px] shrink-0">{formatBytes(data.size)}</span>
        </div>
      )}
      <textarea
        aria-label={`文件内容：${itemName}`}
        value={content}
        readOnly={!data.editable || readOnly}
        onChange={(e) => onContentChange(e.target.value)}
        rows={getTextPreviewRows(data.ext)}
        spellCheck={false}
        className={`${textareaCls} font-mono text-xs leading-relaxed`}
      />
      {readOnly && data.editable && (
        <div className="text-[11px] text-ink-warning">
          当前网盘账号处于只读保护状态，仅支持查看。
        </div>
      )}
    </div>
  );
}
