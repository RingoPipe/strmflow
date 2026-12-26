import { ArrowUpCircle, CheckCircle2, ExternalLink } from 'lucide-react';
import type { UpdateStatusSnapshot } from '../../../types/config';
import { ReleaseNotesMarkdown } from '../ReleaseNotesMarkdown';
import { isSafeHttpUrl } from '../systemSettingsHelpers';

interface SystemUpdateReleasePanelProps {
  latest: NonNullable<UpdateStatusSnapshot['latest']>;
}

export function SystemUpdateReleasePanel({ latest }: SystemUpdateReleasePanelProps) {
  const safeReleaseUrl = isSafeHttpUrl(latest.release_url) ? latest.release_url.trim() : null;

  return (
    <div className="pt-3 border-t border-border-subtle space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-1.5 font-medium text-ink-primary">
          {latest.has_update ? (
            <ArrowUpCircle aria-hidden="true" className="h-3.5 w-3.5 text-ink-primary" />
          ) : (
            <CheckCircle2 aria-hidden="true" className="h-3.5 w-3.5 text-ink-success" />
          )}
          <span>
            {latest.has_update
              ? `发现新版本：${latest.latest_version}（${latest.channel}）`
              : `已是最新：${latest.latest_version}（${latest.channel}）`}
          </span>
        </div>
        {safeReleaseUrl && (
          <a
            href={safeReleaseUrl}
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1 text-ink-secondary hover:text-ink-primary hover:underline"
          >
            查看发布页 <ExternalLink aria-hidden="true" className="h-3 w-3" />
          </a>
        )}
      </div>
      {latest.release_notes && <ReleaseNotesMarkdown markdown={latest.release_notes} />}
    </div>
  );
}
