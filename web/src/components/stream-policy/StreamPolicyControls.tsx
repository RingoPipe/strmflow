import { useId } from 'react';
import { DisclosureButton } from '../ui/DisclosureButton';
import { DisclosureChevron } from '../ui/CollapsiblePanel';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import { inputCls } from '../ui/styles';
import { clampCustomStreamCap, parsePositiveStreamInput } from './streamPolicyHelpers';

const segmentWrapCls =
  'inline-flex items-center rounded-md border border-border-default bg-surface-subtle p-0.5';

const segmentBtnCls = (active: boolean) =>
  `px-2.5 py-1 rounded text-xs font-medium transition-colors ${
    active ? 'bg-surface-info text-ink-info' : 'text-ink-muted hover:text-ink-primary'
  }`;

interface StreamModeHeaderProps {
  autoLabel: string;
  manualLabel?: string;
  isManual: boolean;
  onSelectAuto: () => void;
  onSelectManual: () => void;
  showCapToggle?: boolean;
  capOpen: boolean;
  capControlsId?: string;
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
  capControlsId,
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
          controlsId={capControlsId}
          onClick={onToggleCap}
          className="inline-flex items-center gap-0.5 rounded text-xs text-ink-muted hover:text-ink-primary transition-colors"
        >
          <span>高级上限</span>
          <DisclosureChevron expanded={capOpen} sizeCls="h-3.5 w-3.5" />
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
  const hintId = useId();
  return (
    <div className="flex flex-wrap items-center gap-2">
      <input
        type="number"
        aria-label={ariaLabel}
        aria-describedby={hintId}
        aria-invalid={value > effCap || undefined}
        min={1}
        max={effCap}
        value={value}
        onChange={(e) => onChange(parsePositiveStreamInput(e.target.value))}
        className={`${inputCls} w-24 lg:h-8 font-mono text-xs`}
      />
      <span id={hintId} className="text-xs text-ink-muted">
        流
        {perAccountLoad && (
          <>
            {' '}
            · 均摊 <span className="font-mono text-ink-primary">{perAccountLoad}</span>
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
  const hintId = useId();
  return (
    <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-ink-secondary">
      <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
        <input
          type="checkbox"
          checked={hasCustomCap}
          onChange={(e) => onStreamCapChange(e.target.checked ? recCap : 0)}
          className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400 h-3.5 w-3.5"
        />
        <span>{checkboxLabel}</span>
      </label>
      {hasCustomCap && (
        <div className="flex items-center gap-1.5">
          <input
            type="number"
            aria-label={inputAriaLabel}
            aria-describedby={hintId}
            aria-invalid={streamCap > hardCap || undefined}
            min={1}
            max={hardCap}
            value={streamCap}
            onChange={(e) => onStreamCapChange(clampCustomStreamCap(e.target.value, hardCap))}
            className={`${inputCls} w-20 lg:h-7 font-mono text-xs`}
          />
          <span id={hintId} className="text-ink-muted">
            流（硬上限 {hardCap}）
          </span>
        </div>
      )}
    </div>
  );
}

export function StreamPolicyWarning({ text }: { text: string }) {
  if (!text) return null;
  return (
    <div role="status" aria-live="polite" aria-atomic="true" className="text-xs text-ink-warning">
      {text}
    </div>
  );
}
