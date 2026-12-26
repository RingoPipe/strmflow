import { useState } from 'react';
import { Film, ShieldCheck, Trash2 } from 'lucide-react';
import type { ActivityTone } from './mediaActivityHelpers';

interface MediaActivityPosterThumbProps {
  url?: string | null;
  title: string;
  tone: ActivityTone;
}

export function MediaActivityPosterThumb({ url, title, tone }: MediaActivityPosterThumbProps) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const src = url?.trim() || undefined;
  const failed = src !== undefined && failedSrc === src;

  if (src && !failed) {
    return (
      <img
        src={src}
        alt={title}
        loading="lazy"
        decoding="async"
        onError={() => setFailedSrc(src)}
        className="h-10 w-8 rounded-[6px] object-cover border border-border-subtle shrink-0 bg-surface-subtle"
      />
    );
  }

  return (
    <div
      aria-hidden="true"
      className="h-10 w-8 rounded-[6px] border border-border-subtle bg-surface-subtle text-ink-muted flex items-center justify-center shrink-0"
    >
      {tone === 'add' ? (
        <Film className="h-3.5 w-3.5" aria-hidden="true" />
      ) : tone === 'warn' ? (
        <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
      ) : (
        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
      )}
    </div>
  );
}
