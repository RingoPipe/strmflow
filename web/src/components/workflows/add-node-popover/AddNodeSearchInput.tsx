import type { RefObject } from 'react';
import { Search } from 'lucide-react';

interface AddNodeSearchInputProps {
  inputRef: RefObject<HTMLInputElement>;
  query: string;
  onQueryChange: (value: string) => void;
}

export function AddNodeSearchInput({ inputRef, query, onQueryChange }: AddNodeSearchInputProps) {
  return (
    <div className="relative">
      <Search
        aria-hidden="true"
        className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-ink-muted"
      />
      <input
        ref={inputRef}
        type="text"
        aria-label="搜索节点"
        value={query}
        onChange={(e) => onQueryChange(e.target.value)}
        placeholder="搜索节点..."
        className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle py-1.5 pl-8 pr-11 text-base lg:text-xs text-ink-primary placeholder:text-ink-muted focus:border-ink-success focus:bg-surface-card"
      />
      <kbd className="pointer-events-none absolute right-2 top-1.5 rounded border border-border-default bg-surface-card px-1.5 py-0.5 text-[10px] font-medium text-ink-muted">
        Esc
      </kbd>
    </div>
  );
}
