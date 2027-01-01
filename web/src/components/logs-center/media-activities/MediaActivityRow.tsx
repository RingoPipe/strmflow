import { useEffect, useState } from 'react';
import { ExternalLink, Film, ShieldCheck, Trash2 } from 'lucide-react';
import type { MediaActivityRecord } from '../../../types/dashboard';
import { formatCompactTime } from '../../../utils/format';
import { PathDisplay } from '../../ui/PathDisplay';
import { MetaTag, StatusDotLabel } from '../../ui/PrecisionPrimitives';
import { getMediaActivityActionMeta } from './mediaActivityMeta';

interface MediaActivityRowProps {
  record: MediaActivityRecord;
}

function sanitizeHttpUrl(raw?: string | null): string | undefined {
  const trimmed = (raw ?? '').trim();
  if (!trimmed) return undefined;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return trimmed;
    }
  } catch {
    // Reject malformed URLs
  }
  return undefined;
}

function sanitizePosterUrl(raw?: string | null): string | undefined {
  const trimmed = (raw ?? '').trim();
  if (!trimmed) return undefined;
  if (trimmed.startsWith('/') && !trimmed.startsWith('//')) {
    return trimmed;
  }
  return sanitizeHttpUrl(trimmed);
}

export function MediaActivityRow({ record }: MediaActivityRowProps) {
  const posterSrc = sanitizePosterUrl(record.poster_url);
  const safeEmbyUrl = sanitizeHttpUrl(record.emby_web_url);
  const [posterFailed, setPosterFailed] = useState(false);

  useEffect(() => {
    setPosterFailed(false);
  }, [posterSrc]);

  const formattedTime = formatCompactTime(record.created_at);
  const { tone, actionText, iconKind } = getMediaActivityActionMeta(record.action);
  const displayTitle = record.media_title || record.file_name;

  return (
    <div className="flex items-center gap-3 sm:gap-4 px-3.5 sm:px-5 py-3 sm:py-3.5 hover:bg-surface-subtle/55 transition-colors duration-100">
      {posterSrc && !posterFailed ? (
        <img
          src={posterSrc}
          alt={displayTitle}
          loading="lazy"
          onError={() => setPosterFailed(true)}
          className="h-14 w-10 rounded-md object-cover border border-border-default shrink-0"
        />
      ) : (
        <div className="h-14 w-10 rounded-md border border-border-default bg-surface-subtle text-ink-muted flex items-center justify-center shrink-0">
          {iconKind === 'add' ? (
            <Film className="h-4 w-4" aria-hidden="true" />
          ) : iconKind === 'spared' ? (
            <ShieldCheck className="h-4 w-4" aria-hidden="true" />
          ) : (
            <Trash2 className="h-4 w-4" aria-hidden="true" />
          )}
        </div>
      )}

      <div className="min-w-0 flex-1 space-y-1">
        <div className="flex flex-wrap items-center gap-2">
          {safeEmbyUrl ? (
            <a
              href={safeEmbyUrl}
              target="_blank"
              rel="noreferrer"
              className="font-semibold text-sm text-ink-primary hover:underline inline-flex items-center gap-1"
            >
              <span>{displayTitle}</span>
              <ExternalLink className="h-3 w-3 opacity-60" aria-hidden="true" />
            </a>
          ) : (
            <span className="font-semibold text-sm text-ink-primary">{displayTitle}</span>
          )}
          {record.episode_label && <MetaTag>{record.episode_label}</MetaTag>}
          <StatusDotLabel tone={tone} label={actionText} />
          {record.meta_gc_count > 0 && (
            <MetaTag>同步回收 {record.meta_gc_count} 个孤儿元数据</MetaTag>
          )}
        </div>
        <div className="min-w-0">
          <PathDisplay
            value={record.rel_path || record.file_name}
            className="text-xs text-ink-muted"
          />
        </div>
      </div>

      <div className="text-right shrink-0 space-y-0.5">
        <div className="text-xs font-medium text-ink-secondary">{record.task_name}</div>
        <div className="font-mono text-[11.5px] text-ink-muted tabular-nums">
          {formattedTime.main} · {formattedTime.rel}
        </div>
      </div>
    </div>
  );
}
