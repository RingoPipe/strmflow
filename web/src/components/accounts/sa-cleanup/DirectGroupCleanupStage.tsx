import type { GoogleAccount } from '../../../types/accounts';
import { compactTargetCls, inputCls, selectCls } from '../../ui/styles';
import type { FreeGroupItem } from './types';

interface DirectGroupCleanupStageProps {
  oauthAccounts: GoogleAccount[];
  groupEmail: string;
  orgGroupAdminId: string;
  freeGroups: FreeGroupItem[];
  freeGroupsError: string | null;
  isFreeGroupEmailInput: boolean;
  onGroupEmailChange: (nextEmail: string) => void;
  onOrgGroupAdminChange: (nextId: string) => void;
  onResetReport: () => void;
}

export function DirectGroupCleanupStage({
  oauthAccounts,
  groupEmail,
  orgGroupAdminId,
  freeGroups,
  freeGroupsError,
  isFreeGroupEmailInput,
  onGroupEmailChange,
  onOrgGroupAdminChange,
  onResetReport,
}: DirectGroupCleanupStageProps) {
  return (
    <div className="space-y-2">
      <input
        aria-label="目标群组邮箱"
        value={groupEmail}
        onChange={(e) => {
          onGroupEmailChange(e.target.value);
          onResetReport();
        }}
        placeholder="目标群组邮箱（域名群或 xxx@googlegroups.com）"
        className={`${inputCls} lg:h-8 text-xs font-mono`}
      />
      {freeGroupsError && (
        <div role="alert" className="text-[11px] text-amber-700 dark:text-amber-300">
          免费群组列表加载失败：{freeGroupsError}（仍可手动填写群组邮箱）
        </div>
      )}
      {freeGroups.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {freeGroups.map((g) => (
            <button
              key={g.email}
              type="button"
              onClick={() => {
                onGroupEmailChange(g.email);
                onResetReport();
              }}
              className={`${compactTargetCls} justify-center rounded border border-border-default bg-surface-subtle px-2 py-0.5 text-[10.5px] text-ink-secondary hover:border-border-strong hover:text-ink-primary`}
            >
              {g.email}
            </button>
          ))}
        </div>
      )}
      {groupEmail && !isFreeGroupEmailInput && (
        <select
          aria-label="域名群组管理员"
          value={orgGroupAdminId}
          onChange={(e) => {
            onOrgGroupAdminChange(e.target.value);
            onResetReport();
          }}
          className={`${selectCls} lg:h-8 text-xs`}
        >
          <option value="">-- 选择域名群组管理员 --</option>
          {oauthAccounts.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name} ({a.email})
            </option>
          ))}
        </select>
      )}
    </div>
  );
}
