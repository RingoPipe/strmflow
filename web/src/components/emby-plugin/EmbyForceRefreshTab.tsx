import { RefreshCw } from 'lucide-react';
import type { EmbyServerConfig } from '../../types';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Panel,
  Switch,
  btnPrimaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';

interface EmbyForceRefreshTabProps {
  servers: EmbyServerConfig[];
  forceServerId: string;
  forcePath: string;
  replaceAllMeta: boolean;
  replaceAllImages: boolean;
  forcing: boolean;
  forceLogs: string[];
  onChangeServerId: (value: string) => void;
  onChangePath: (value: string) => void;
  onChangeReplaceAllMeta: (value: boolean) => void;
  onChangeReplaceAllImages: (value: boolean) => void;
  onForceRefresh: () => Promise<void>;
}

export function EmbyForceRefreshTab({
  servers,
  forceServerId,
  forcePath,
  replaceAllMeta,
  replaceAllImages,
  forcing,
  forceLogs,
  onChangeServerId,
  onChangePath,
  onChangeReplaceAllMeta,
  onChangeReplaceAllImages,
  onForceRefresh,
}: EmbyForceRefreshTabProps) {
  return (
    <Panel title="指定路径强制刷新">
      <div className="max-w-2xl space-y-1">
        <FormRow label="目标服务器">
          <FieldSelect
            value={forceServerId}
            onChange={(e) => onChangeServerId(e.target.value)}
            className={selectCls}
          >
            <option value="">全部已启用服务器</option>
            {servers.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name} ({s.host})
              </option>
            ))}
          </FieldSelect>
        </FormRow>
        <FormRow
          label="目录或文件路径"
          required
          tip="支持本地 STRM 或 Emby 容器路径"
          extra="填写本地 STRM 路径时自动套用路径映射。"
        >
          <FieldInput
            value={forcePath}
            onChange={(e) => onChangePath(e.target.value)}
            placeholder="/media/strm/动漫/葬送的芙莉莲"
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="刷新选项" group>
          <div className="flex flex-wrap gap-6 pt-1">
            <Switch
              checked={replaceAllMeta}
              onChange={onChangeReplaceAllMeta}
              label="覆盖现有元数据 (ReplaceAllMetadata)"
            />
            <Switch
              checked={replaceAllImages}
              onChange={onChangeReplaceAllImages}
              label="重刷海报图片 (ReplaceAllImages)"
            />
          </div>
        </FormRow>
        <FormRow label="操作" group>
          <button
            type="button"
            disabled={forcing}
            onClick={onForceRefresh}
            className={btnPrimaryCls}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${forcing ? 'animate-spin' : ''}`} />
            立即刷新
          </button>
        </FormRow>
        {forceLogs.length > 0 && (
          <div className="mt-2 rounded bg-zinc-950 p-2.5 font-mono text-xs text-emerald-400 space-y-1">
            {forceLogs.map((l, i) => (
              <div key={i}>{l}</div>
            ))}
          </div>
        )}
      </div>
    </Panel>
  );
}
