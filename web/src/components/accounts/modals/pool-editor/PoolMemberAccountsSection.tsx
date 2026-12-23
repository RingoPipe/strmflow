import type { GoogleAccount } from '../../../../types/accounts';
import { FormRow } from '../../../ui/FormControls';
import { isServiceAccount } from '../../accountFilters';

export interface PoolMemberAccountsSectionProps {
  accounts: GoogleAccount[];
  selectedAccountIds: string[];
  onToggleMember: (aid: string) => void;
}

export function PoolMemberAccountsSection({
  accounts,
  selectedAccountIds,
  onToggleMember,
}: PoolMemberAccountsSectionProps) {
  return (
    <FormRow
      label={`成员账号 (${selectedAccountIds.length})`}
      tip="所选账号需已加入目标共享盘"
      group
    >
      <div className="rounded-lg border border-border-default max-h-56 overflow-y-auto divide-y divide-border-subtle">
        {accounts.length === 0 ? (
          <div className="py-6 text-center text-xs text-ink-muted">
            暂无可选账号，请先添加 OAuth 或批量导入 SA
          </div>
        ) : (
          accounts.map((a) => {
            const checked = selectedAccountIds.includes(a.id);
            const isSa = isServiceAccount(a);
            return (
              <label
                key={a.id}
                className="flex items-center justify-between gap-2 px-3 py-2 text-xs hover:bg-surface-subtle/50 cursor-pointer"
              >
                <span className="flex items-center gap-2 min-w-0">
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={() => onToggleMember(a.id)}
                    className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
                  />
                  <span className="font-medium text-slate-800 dark:text-zinc-200 truncate">
                    {a.name}
                  </span>
                  <span className="font-mono text-[11px] text-ink-muted truncate">{a.email}</span>
                </span>
                <span className="flex items-center gap-1.5 shrink-0">
                  <span className="rounded bg-surface-subtle px-1.5 py-0.5 text-[10px]">
                    {isSa ? 'SA' : 'OAuth'}
                  </span>
                  <span className="text-[10px] text-ink-muted">
                    {a.read_only_lock ? '只读' : '读写'}
                  </span>
                </span>
              </label>
            );
          })
        )}
      </div>
    </FormRow>
  );
}
