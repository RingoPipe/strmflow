import { FieldInput, FormRow, Switch } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';

interface SaImportOptionsSectionProps {
  namePrefix: string;
  qpsLimit: string;
  readOnlyLock: boolean;
  onNamePrefixChange: (value: string) => void;
  onQpsLimitChange: (value: string) => void;
  onReadOnlyLockChange: (value: boolean) => void;
}

export function SaImportOptionsSection({
  namePrefix,
  qpsLimit,
  readOnlyLock,
  onNamePrefixChange,
  onQpsLimitChange,
  onReadOnlyLockChange,
}: SaImportOptionsSectionProps) {
  return (
    <>
      <FormRow label="账号备注前缀">
        <FieldInput
          value={namePrefix}
          onChange={(e) => onNamePrefixChange(e.target.value)}
          placeholder="留空自动使用邮箱前缀 + Project ID"
          className={inputCls}
        />
      </FormRow>

      <FormRow label="单号 QPS 上限" tip="每号独立限流，留空继承全局 QPS">
        <FieldInput
          type="number"
          step="0.5"
          min="0.5"
          max="50"
          value={qpsLimit}
          onChange={(e) => onQpsLimitChange(e.target.value)}
          placeholder="留空继承全局默认（建议 4~8）"
          className={inputCls}
        />
      </FormRow>

      <FormRow label="只读保护锁">
        <div className="pt-1">
          <Switch
            checked={readOnlyLock}
            onChange={onReadOnlyLockChange}
            label={
              readOnlyLock
                ? '开启只读锁（签发 drive.readonly 令牌）'
                : '允许读写（签发 drive 令牌）'
            }
          />
        </div>
      </FormRow>
    </>
  );
}
