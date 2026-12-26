import {
  File,
  FileCode2,
  FileText,
  Film,
  Folder,
  Image as ImageIcon,
  Subtitles,
} from 'lucide-react';

export function EntryIcon({ kind, isDir }: { kind: string; isDir: boolean }) {
  if (isDir || kind === 'dir') {
    return <Folder className="h-4 w-4 text-amber-500 shrink-0" aria-hidden="true" />;
  }
  switch (kind) {
    case 'video':
      return <Film className="h-4 w-4 text-ink-secondary shrink-0" aria-hidden="true" />;
    case 'strm':
      return <FileCode2 className="h-4 w-4 text-emerald-500 shrink-0" aria-hidden="true" />;
    case 'subtitle':
      return <Subtitles className="h-4 w-4 text-ink-muted shrink-0" aria-hidden="true" />;
    case 'image':
      return <ImageIcon className="h-4 w-4 text-ink-muted shrink-0" aria-hidden="true" />;
    case 'text':
      return <FileText className="h-4 w-4 text-ink-muted shrink-0" aria-hidden="true" />;
    default:
      return <File className="h-4 w-4 text-ink-muted shrink-0" aria-hidden="true" />;
  }
}
