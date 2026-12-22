import { splitMiddlePath } from '../../../utils/pathTruncate';
import { PathDisplay } from '../PathDisplay';

export function FormattedPath({ path, className = '' }: { path: string; className?: string }) {
  const normalized = path || '/';
  const idx = Math.max(normalized.lastIndexOf('/'), normalized.lastIndexOf('\\'));
  if (idx <= 0 || idx === normalized.length - 1) {
    return <PathDisplay value={normalized} className={className} />;
  }
  const sep = normalized[idx];
  const parentParts = normalized.slice(0, idx).split(sep);
  const leaf = normalized.slice(idx + 1);
  const leafSplit = splitMiddlePath(leaf);
  return (
    <PathDisplay value={normalized} className={className}>
      <span className="inline-flex min-w-0 max-w-full overflow-hidden items-baseline">
        <span className="min-w-0 truncate" data-path-head="">
          {parentParts.map((part, i) => (
            <span key={`${part}-${i}`}>
              {i > 0 && <span className="text-ink-subtle/60">{sep}</span>}
              <span className="text-ink-muted">{part}</span>
            </span>
          ))}
        </span>
        <span className="shrink-0 text-ink-subtle/60">{sep}</span>
        {leafSplit.tail ? (
          <span className="inline-flex min-w-0 max-w-[65%] overflow-hidden items-baseline text-ink-primary">
            <span className="min-w-0 overflow-hidden text-ellipsis whitespace-pre">
              {leafSplit.head}
            </span>
            <span
              className="shrink-0 max-w-[65%] overflow-hidden text-ellipsis whitespace-pre"
              data-path-tail=""
            >
              {leafSplit.tail}
            </span>
          </span>
        ) : (
          <span
            className="shrink-0 max-w-[65%] overflow-hidden text-ellipsis whitespace-pre text-ink-primary"
            data-path-tail=""
          >
            {leaf}
          </span>
        )}
      </span>
    </PathDisplay>
  );
}
