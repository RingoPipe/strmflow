import { ChevronDown, ChevronRight } from 'lucide-react';
import { DisclosureButton, ToggleButton, ToggleButtonGroup, inputCls } from '../UiPrimitives';
import { clampCustomStreamCap, parsePositiveStreamInput } from './streamPolicyHelpers';

const segmentWrapCls =
  'inline-flex items-center rounded-md border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 p-0.5';

const segmentBtnCls = (active: boolean) =>
  `px-2.5 py-1 rounded text-xs font-medium transition-colors ${
    active
      ? 'bg-blue-50 dark:bg-blue-950/70 text-blue-600 dark:text-blue-400'
      : 'text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-200'
  }`;

interface StreamModeHeaderProps {
  autoLabel: string;
  manualLabel?: string;
  isManual: boolean;
  onSelectAuto: () => void;
  onSelectManual: () => void;
  showCapToggle?: boolean;
  capOpen: boolean;
  onToggleCap: () => void;
}

export function StreamModeHeader({
  autoLabel,
  manualLabel = '手动指定',
  isManual,
  onSelectAuto,
  onSelectManual,
  showCapToggle = true,
  capOpen,
  onToggleCap,
}: StreamModeHeaderProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <ToggleButtonGroup ariaLabel="并发策略模式" className={segmentWrapCls}>
        <ToggleButton
          pressed={!isManual}
          onClick={onSelectAuto}
          className={segmentBtnCls(!isManual)}
        >
          {autoLabel}
        </ToggleButton>
        <ToggleButton
          pressed={isManual}
          onClick={onSelectManual}
          className={segmentBtnCls(isManual)}
        >
          {manualLabel}
        </ToggleButton>
      </ToggleButtonGroup>
      {showCapToggle && (
        <DisclosureButton
          expanded={capOpen}
          onClick={onToggleCap}
          className="inline-flex items-center gap-0.5 rounded text-xs text-ink-muted hover:text-slate-800 dark:hover:text-zinc-200 transition-colors"
        >
          <span>高级上限</span>
          {capOpen ? (
            <ChevronDown className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          )}
        </DisclosureButton>
      )}
    </div>
  );
}

interface ManualStreamInputProps {
  ariaLabel: string;
  value: number;
  effCap: number;
  perAccountLoad?: string;
  onChange: (next: number) => void;
}

export function ManualStreamInput({
  ariaLabel,
  value,
  effCap,
  perAccountLoad,
  onChange,
}: ManualStreamInputProps) {
  return (
    <div className="flex flex-wrap items-center gap-2">
      <input
        type="number"
        aria-label={ariaLabel}
        min={1}
        max={effCap}
        value={value}
        onChange={(e) => onChange(parsePositiveStreamInput(e.target.value))}
        className={`${inputCls} w-24 lg:h-8 font-mono text-xs`}
      />
      <span className="text-xs text-ink-muted">
        流
        {perAccountLoad && (
          <>
            {' '}
            · 均摊{' '}
            <span className="font-mono text-slate-700 dark:text-zinc-200">{perAccountLoad}</span>
          </>
        )}{' '}
        · 上限 {effCap} 流
      </span>
    </div>
  );
}

interface CustomStreamCapSectionProps {
  checkboxLabel: string;
  inputAriaLabel: string;
  hasCustomCap: boolean;
  streamCap: number;
  recCap: number;
  hardCap: number;
  onStreamCapChange: (next: number) => void;
}

export function CustomStreamCapSection({
  checkboxLabel,
  inputAriaLabel,
  hasCustomCap,
  streamCap,
  recCap,
  hardCap,
  onStreamCapChange,
}: CustomStreamCapSectionProps) {
  return (
    <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-slate-600 dark:text-zinc-300">
      <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
        <input
          type="checkbox"
          checked={hasCustomCap}
          onChange={(e) => onStreamCapChange(e.target.checked ? recCap : 0)}
          className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
        />
        <span>{checkboxLabel}</span>
      </label>
      {hasCustomCap && (
        <div className="flex items-center gap-1.5">
          <input
            type="number"
            aria-label={inputAriaLabel}
            min={1}
            max={hardCap}
            value={streamCap}
            onChange={(e) => onStreamCapChange(clampCustomStreamCap(e.target.value, hardCap))}
            className={`${inputCls} w-20 lg:h-7 font-mono text-xs`}
          />
          <span className="text-ink-muted">流（硬上限 {hardCap}）</span>
        </div>
      )}
    </div>
  );
}

export function StreamPolicyWarning({ text }: { text: string }) {
  if (!text) return null;
  return <div className="text-xs text-amber-600 dark:text-amber-400">{text}</div>;
}
