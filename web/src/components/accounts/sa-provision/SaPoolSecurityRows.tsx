import type { AccountPool } from '../../../types/accounts';
import { FormRow, Switch } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface SaPoolSecurityRowsProps {
  ctrl: SaAutoProvisionController;
  pools: AccountPool[];
}

export function SaPoolSecurityRows({ ctrl, pools }: SaPoolSecurityRowsProps) {
  return (
    <>
      <FormRow label="前缀与归属号池" group>
        <div className="grid grid-cols-1 md:grid-cols-3 gap-2">
          <input
            aria-label="SA ID 前缀"
            value={ctrl.saPrefix}
            onChange={(e) => ctrl.setSaPrefix(e.target.value)}
            placeholder="SA ID 前缀，如 sf-sa"
            className={`${inputCls} font-mono text-xs`}
          />
          <select
            aria-label="归属号池"
            value={ctrl.targetPoolId}
            onChange={(e) => ctrl.setTargetPoolId(e.target.value)}
            className={selectCls}
          >
            <option value="">自动新建号池</option>
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                并入已有号池：{p.name} ({p.account_ids.length} 成员)
              </option>
            ))}
          </select>
          {!ctrl.targetPoolId && (
            <input
              aria-label="新号池名称"
              value={ctrl.newPoolName}
              onChange={(e) => ctrl.setNewPoolName(e.target.value)}
              placeholder="新号池名称（留空自动命名）"
              className={inputCls}
            />
          )}
        </div>
      </FormRow>

      <FormRow
        label="本地只读安全锁"
        tip="开启后本地拒绝写入与删除"
        extra="需去重或回传元数据时可随时关闭。"
      >
        <div className="pt-1">
          <Switch
            checked={ctrl.readOnlyLock}
            onChange={ctrl.setReadOnlyLock}
            label="新签发的 SA 默认启用本地只读安全锁"
          />
        </div>
      </FormRow>
    </>
  );
}
