import type { SaProvisionAuthMode } from '../../../types';
import { FormRow } from '../../ui/FormControls';
import { POOL_MODAL_AUTH_MODES, WIZARD_AUTH_MODES } from './saAuthHelpers';
import type { SaAuthModeVariant } from './types';

interface AuthModeSelectorProps {
  variant: SaAuthModeVariant;
  authMode: SaProvisionAuthMode;
  onAuthModeChange: (mode: SaProvisionAuthMode) => void;
}

export function AuthModeSelector({ variant, authMode, onAuthModeChange }: AuthModeSelectorProps) {
  if (variant === 'pool_modal') {
    return (
      <FormRow label="授权模式" group>
        <div className="flex flex-wrap gap-2">
          {POOL_MODAL_AUTH_MODES.map((m) => (
            <button
              key={m.key}
              type="button"
              onClick={() => onAuthModeChange(m.key)}
              className={`rounded-md border px-2.5 py-1 text-xs font-medium ${
                authMode === m.key
                  ? 'border-ink-primary bg-surface-subtle text-ink-primary font-semibold'
                  : 'border-border-default bg-surface-card text-ink-secondary hover:border-border-strong'
              }`}
            >
              {m.label}
            </button>
          ))}
        </div>
      </FormRow>
    );
  }

  return (
    <div
      className="flex flex-wrap items-center gap-4"
      role="radiogroup"
      aria-label="共享盘授权方式"
    >
      {WIZARD_AUTH_MODES.map((m) => {
        const active = authMode === m.key;
        return (
          <label
            key={m.key}
            title={m.hint}
            className={`inline-flex items-center gap-2 rounded-md border px-3 py-1.5 text-xs cursor-pointer transition-colors ${
              active
                ? 'border-ink-primary bg-surface-subtle text-ink-primary font-medium'
                : 'border-border-default bg-surface-card text-ink-secondary hover:border-border-strong'
            }`}
          >
            <input
              type="radio"
              name="sa_auth_mode"
              checked={active}
              onChange={() => onAuthModeChange(m.key)}
              className="h-3.5 w-3.5 accent-emerald-600 dark:accent-emerald-400"
            />
            <span>{m.title}</span>
          </label>
        );
      })}
    </div>
  );
}
