import { FormRow, Switch } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface GcpTargetProjectRowProps {
  ctrl: SaAutoProvisionController;
}

export function GcpTargetProjectRow({ ctrl }: GcpTargetProjectRowProps) {
  return (
    <FormRow label="目标 GCP 项目" required error={ctrl.fieldErrors.projectId} group>
      <div className="space-y-2">
        <div className="flex items-center gap-4">
          <Switch
            checked={ctrl.createNewProject}
            onChange={ctrl.setCreateNewProject}
            label="自动新建一个独立的 GCP 项目（单项目已有 ≥30 SA 时推荐开启）"
          />
        </div>
        {ctrl.createNewProject ? (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
            <input
              aria-label="新项目显示名"
              value={ctrl.newProjectName}
              onChange={(e) => ctrl.setNewProjectName(e.target.value)}
              placeholder="新项目显示名，如 StrmFlow Pool 2"
              className={inputCls}
            />
            <input
              aria-label="自定义 Project ID"
              value={ctrl.projectId}
              onChange={(e) => ctrl.setProjectId(e.target.value)}
              placeholder="自定义 Project ID（留空自动生成全局唯一 ID）"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
        ) : (
          <div className="flex flex-wrap gap-2">
            {ctrl.projects.length > 0 ? (
              <select
                aria-label="选择 GCP 项目"
                aria-invalid={ctrl.fieldErrors.projectId ? true : undefined}
                value={ctrl.projectId}
                onChange={(e) => ctrl.handleProjectSelect(e.target.value)}
                className={`${selectCls} flex-1 font-mono text-xs`}
              >
                <option value="">-- 请选择 GCP 项目 --</option>
                {ctrl.projects.map((p) => (
                  <option key={p.project_id} value={p.project_id}>
                    {p.project_id} · {p.name}
                    {p.existing_sa_count != null ? ` (已有 ${p.existing_sa_count} SA)` : ''}
                  </option>
                ))}
              </select>
            ) : (
              <input
                aria-label="GCP Project ID"
                aria-invalid={ctrl.fieldErrors.projectId ? true : undefined}
                value={ctrl.projectId}
                onChange={(e) => ctrl.setProjectId(e.target.value)}
                placeholder="点击上方「读取 GCP 项目」自动拉取，或直接手填 Project ID"
                className={`${inputCls} flex-1 font-mono text-xs`}
              />
            )}
            {ctrl.selectedProject && ctrl.selectedProject.drive_api_enabled != null && (
              <span
                className={`inline-flex items-center rounded-md border px-2.5 text-xs ${
                  ctrl.selectedProject.drive_api_enabled
                    ? 'border-border-success bg-surface-success text-ink-success'
                    : 'border-border-warning bg-surface-warning text-ink-warning'
                }`}
              >
                Drive API {ctrl.selectedProject.drive_api_enabled ? '已启用' : '将自动启用'}
              </span>
            )}
          </div>
        )}
      </div>
    </FormRow>
  );
}
