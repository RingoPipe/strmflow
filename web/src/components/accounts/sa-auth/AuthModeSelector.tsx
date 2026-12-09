import type { SaProvisionAuthMode } from '../../../types';
import { FormRow } from '../../UiPrimitives';
import { POOL_MODAL_AUTH_MODES, WIZARD_AUTH_MODES } from './saAuthHelpers';
import type { SaAuthModeVariant } from './types';

export interface AuthModeSelectorProps {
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
                  ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                  : 'border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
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
                ? 'border-blue-500 bg-white dark:bg-zinc-900 text-blue-600 dark:text-blue-400 font-medium'
                : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:border-slate-300 dark:hover:border-zinc-700'
            }`}
          >
            <input
              type="radio"
              name="sa_auth_mode"
              checked={active}
              onChange={() => onAuthModeChange(m.key)}
              className="h-3.5 w-3.5 text-blue-600 border-slate-300 dark:border-zinc-600 focus:ring-blue-500"
            />
            <span>{m.title}</span>
          </label>
        );
      })}
    </div>
  );
}
