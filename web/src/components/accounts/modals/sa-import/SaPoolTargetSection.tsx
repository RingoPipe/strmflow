import type { AccountPool } from '../../../../types/accounts';
import { FormRow } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import type { SaPoolMode } from './saImportHelpers';

interface SaPoolTargetSectionProps {
  pools: AccountPool[];
  poolMode: SaPoolMode;
  targetPoolId: string;
  newPoolName: string;
  onPoolModeChange: (mode: SaPoolMode) => void;
  onTargetPoolIdChange: (poolId: string) => void;
  onNewPoolNameChange: (name: string) => void;
}

export function SaPoolTargetSection({
  pools,
  poolMode,
  targetPoolId,
  newPoolName,
  onPoolModeChange,
  onTargetPoolIdChange,
  onNewPoolNameChange,
}: SaPoolTargetSectionProps) {
  return (
    <FormRow label="自动加入号池" group>
      <div className="space-y-2">
        <div className="flex flex-wrap gap-4 text-xs text-slate-700 dark:text-zinc-300 pt-1">
          <label className="inline-flex items-center gap-1.5 cursor-pointer">
            <input
              type="radio"
              name="saPoolMode"
              checked={poolMode === 'new'}
              onChange={() => onPoolModeChange('new')}
            />
            自动创建新号池
          </label>
          <label className="inline-flex items-center gap-1.5 cursor-pointer">
            <input
              type="radio"
              name="saPoolMode"
              checked={poolMode === 'existing'}
              disabled={pools.length === 0}
              onChange={() => onPoolModeChange('existing')}
            />
            追加到已有号池
          </label>
          <label className="inline-flex items-center gap-1.5 cursor-pointer">
            <input
              type="radio"
              name="saPoolMode"
              checked={poolMode === 'none'}
              onChange={() => onPoolModeChange('none')}
            />
            仅导入账号
          </label>
        </div>
        {poolMode === 'new' && (
          <input
            value={newPoolName}
            onChange={(e) => onNewPoolNameChange(e.target.value)}
            placeholder="新号池名称"
            aria-label="新号池名称"
            className={inputCls}
          />
        )}
        {poolMode === 'existing' && pools.length > 0 && (
          <select
            value={targetPoolId}
            onChange={(e) => onTargetPoolIdChange(e.target.value)}
            aria-label="选择目标号池"
            className={selectCls}
          >
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}（现有 {p.account_ids.length} 号）
              </option>
            ))}
          </select>
        )}
      </div>
    </FormRow>
  );
}
