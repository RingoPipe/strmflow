import { FileText, Image as ImageIcon } from 'lucide-react';
import type { FmEntry, FmPreviewResp } from '../../../../types/filemanager';
import { fileManagerApi } from '../../../../api/filemanager';
import { AlertBanner } from '../../../ui/AlertBanner';
import { SkeletonTextBlock } from '../../../ui/Status';
import { formatBytes } from '../../../../utils/format';
import { formatImageExtLabel, getPreviewSkeletonLines } from './previewEditHelpers';
import { PreviewTextEditor } from './PreviewTextEditor';

export interface PreviewEditBodyProps {
  medium: string;
  driveId: string;
  item: FmEntry;
  data: FmPreviewResp | null;
  content: string;
  loading: boolean;
  err: string;
  readOnly: boolean;
  onContentChange: (nextContent: string) => void;
}

export function PreviewEditBody({
  medium,
  driveId,
  item,
  data,
  content,
  loading,
  err,
  readOnly,
  onContentChange,
}: PreviewEditBodyProps) {
  if (loading) {
    return (
      <SkeletonTextBlock
        lines={getPreviewSkeletonLines(item.ext)}
        label="正在加载文件内容..."
        className="p-4 space-y-2.5 min-h-[220px]"
      />
    );
  }

  if (err) {
    return (
      <AlertBanner variant="danger" className="p-4">
        {err}
      </AlertBanner>
    );
  }

  if (data?.preview_kind === 'image') {
    return (
      <div className="flex flex-col items-center gap-3">
        <div className="w-full rounded-lg border border-border-default bg-surface-subtle/70 dark:bg-surface-canvas/60 p-3 flex items-center justify-center min-h-[260px]">
          <img
            src={fileManagerApi.fmRawUrl({ medium, drive_id: driveId, item_id: item.id })}
            alt={data.name}
            className="max-h-[60vh] max-w-full rounded object-contain shadow-sm"
          />
        </div>
        <div className="flex items-center gap-3 text-xs text-ink-muted">
          <ImageIcon className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{formatImageExtLabel(data.ext)}</span>
          <span>大小：{formatBytes(data.size)}</span>
        </div>
      </div>
    );
  }

  if (data?.preview_kind === 'text') {
    return (
      <PreviewTextEditor
        itemName={item.name}
        data={data}
        content={content}
        readOnly={readOnly}
        onContentChange={onContentChange}
      />
    );
  }

  return (
    <div className="rounded-lg border border-border-default bg-surface-subtle/50 p-6 text-center space-y-2">
      <FileText className="h-8 w-8 mx-auto text-ink-muted" aria-hidden="true" />
      <div className="text-sm font-medium text-ink-primary">{data?.name}</div>
      <div className="text-xs text-ink-muted">
        类型：{data?.ext || '未知'} · 大小：{formatBytes(data?.size || 0)}
      </div>
      <div className="text-xs text-ink-muted">该文件为二进制格式，暂不支持在线文本编辑。</div>
    </div>
  );
}
