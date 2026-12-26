import { FieldTextarea, FormRow, Switch } from '../../../ui/FormControls';
import { btnPrimaryCls, textareaCls } from '../../../ui/styles';

interface RcloneImportTabPanelProps {
  rcloneConf: string;
  onRcloneConfChange: (value: string) => void;
  rcloneReadonly: boolean;
  onRcloneReadonlyChange: (value: boolean) => void;
  rcloneAutoDrives: boolean;
  onRcloneAutoDrivesChange: (value: boolean) => void;
  fieldErrors?: Partial<Record<'rcloneConf', string>>;
  isBusy: boolean;
  onSubmit: () => void;
}

export function RcloneImportTabPanel({
  rcloneConf,
  onRcloneConfChange,
  rcloneReadonly,
  onRcloneReadonlyChange,
  rcloneAutoDrives,
  onRcloneAutoDrivesChange,
  fieldErrors = {},
  isBusy,
  onSubmit,
}: RcloneImportTabPanelProps) {
  return (
    <form
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit();
      }}
      className="space-y-3"
    >
      <FormRow
        label="配置内容"
        required
        error={fieldErrors.rcloneConf}
        tip="粘贴 rclone.conf 自动提取配置"
        extra="支持粘贴完整 rclone.conf，自动提取密钥、Token 与共享盘。"
      >
        <FieldTextarea
          rows={6}
          value={rcloneConf}
          onChange={(e) => onRcloneConfChange(e.target.value)}
          placeholder={`[gd]\ntype = drive\nclient_id = ...\nclient_secret = ...\ntoken = {"refresh_token":"..."}\nteam_drive = 0A...`}
          className={`${textareaCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="导入选项" group>
        <div className="flex flex-wrap gap-6 pt-1">
          <Switch
            checked={rcloneReadonly}
            onChange={onRcloneReadonlyChange}
            label="启用只读安全锁"
          />
          <Switch
            checked={rcloneAutoDrives}
            onChange={onRcloneAutoDrivesChange}
            label="自动添加配置的 team_drive"
          />
        </div>
      </FormRow>
      <div className="flex justify-end pt-2">
        <button
          type="submit"
          disabled={isBusy}
          aria-busy={isBusy || undefined}
          className={btnPrimaryCls}
        >
          解析并导入
        </button>
      </div>
    </form>
  );
}
