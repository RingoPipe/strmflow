import React, { useMemo, useRef, useState } from 'react';
import { AlertTriangle, Download, Save, Trash2, Upload } from 'lucide-react';
import type { AppConfig, CloudLinkType, StrmDefaultsConfig, StrmMode } from '../types';
import { api } from '../api';
import { serializeNormalized, useConfigDraft } from '../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../hooks/useUnsavedChangesGuard';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import {
  FieldInput,
  FieldSelect,
  FieldTextarea,
  CopyButton,
  FormRow,
  Panel,
  SecretInput,
  Switch,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  useConfirm,
} from './UiPrimitives';
import { getErrorMessage } from '../utils/error';

type SettingsSection = 'auth' | 'network' | 'webhook' | 'defaults' | 'logging' | 'backup';

const DEFAULT_STRM_DEFS: StrmDefaultsConfig = {
  default_strm_output_root: './strm_output',
  default_strm_mode: 'cloud',
  default_cloud_link_type: 'cd2',
  default_cloud_base_url: 'http://127.0.0.1:19798',
  default_cloud_url_suffix: '',
  default_strm_exts: '.mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm',
  default_meta_exts: '.nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup',
  default_upload_whitelist: '.nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup',
  default_exclude_keywords: 'sample;预告;@eaDir',
  default_min_video_size_mb: 10,
};

export function SystemSettingsPanel({
  config,
  onSaveConfig,
  notify,
}: {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [sec, setSec] = useState<SettingsSection>('auth');
  const confirmDialog = useConfirm();
  const [allowlistText, setAllowlistText] = useState<string>(() =>
    (config.server.outbound_allowlist || []).join('\n')
  );
  const { draft, setDraft, isDirty, reset, runSave } = useConfigDraft(config, {
    select: (cfg) => ({
      ...cfg,
      strm_defaults: { ...DEFAULT_STRM_DEFS, ...(cfg.strm_defaults || {}) },
    }),
    onSync: (synced) => {
      setAllowlistText((synced.server.outbound_allowlist || []).join('\n'));
    },
  });
  const [saving, setSaving] = useState(false);
  const fileRef = useRef<HTMLInputElement | null>(null);

  useUnsavedChangesGuard(isDirty, { label: '系统设置' });

  const sectionDirty = useMemo<Record<SettingsSection, boolean>>(() => {
    const baseDefs = { ...DEFAULT_STRM_DEFS, ...(config.strm_defaults || {}) };
    const draftDefs = draft.strm_defaults || DEFAULT_STRM_DEFS;
    return {
      auth:
        serializeNormalized({
          auth: draft.auth,
          restrict_to_domain: draft.server.restrict_to_domain ?? false,
          ssl_enabled: draft.server.ssl_enabled ?? false,
          ssl_cert_path: draft.server.ssl_cert_path || '',
          ssl_key_path: draft.server.ssl_key_path || '',
        }) !==
        serializeNormalized({
          auth: config.auth,
          restrict_to_domain: config.server.restrict_to_domain ?? false,
          ssl_enabled: config.server.ssl_enabled ?? false,
          ssl_cert_path: config.server.ssl_cert_path || '',
          ssl_key_path: config.server.ssl_key_path || '',
        }),
      network:
        serializeNormalized({
          google: draft.google,
          block_private_outbound: Boolean(draft.server.block_private_outbound),
          outbound_allowlist: draft.server.outbound_allowlist || [],
        }) !==
        serializeNormalized({
          google: config.google,
          block_private_outbound: Boolean(config.server.block_private_outbound),
          outbound_allowlist: config.server.outbound_allowlist || [],
        }),
      webhook:
        serializeNormalized({
          public_url: draft.server.public_url,
          gd_webhook_path: draft.server.gd_webhook_path,
          gd_webhook_secret: draft.server.gd_webhook_secret,
          debounce_seconds: draft.server.debounce_seconds,
          rclone_wait_seconds: draft.server.rclone_wait_seconds ?? 5,
          fallback_poll_minutes: draft.server.fallback_poll_minutes,
        }) !==
        serializeNormalized({
          public_url: config.server.public_url,
          gd_webhook_path: config.server.gd_webhook_path,
          gd_webhook_secret: config.server.gd_webhook_secret,
          debounce_seconds: config.server.debounce_seconds,
          rclone_wait_seconds: config.server.rclone_wait_seconds ?? 5,
          fallback_poll_minutes: config.server.fallback_poll_minutes,
        }),
      defaults: serializeNormalized(draftDefs) !== serializeNormalized(baseDefs),
      logging: serializeNormalized(draft.logging) !== serializeNormalized(config.logging),
      backup: false,
    };
  }, [config, draft]);

  const defs = draft.strm_defaults || DEFAULT_STRM_DEFS;
  const setDefs = (patch: Partial<StrmDefaultsConfig>) =>
    setDraft({ ...draft, strm_defaults: { ...defs, ...patch } });

  const handleSave = async () => {
    setSaving(true);
    try {
      await runSave(() => onSaveConfig(draft));
      notify('success', '系统设置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const gdCallback = `${
    (draft.server.public_url || 'https://example.com').replace(/\/+$/, '')
  }/${(draft.server.gd_webhook_path || '/gd-webhook').replace(/^\/+/, '')}`;

  const sections: { key: SettingsSection; label: string }[] = [
    { key: 'auth', label: '常规与访问鉴权' },
    { key: 'network', label: '网络代理与限流' },
    { key: 'webhook', label: 'Google Push 监听' },
    { key: 'defaults', label: '默认同步规则' },
    { key: 'logging', label: '日志文件策略' },
    { key: 'backup', label: '配置备份与恢复' },
  ];

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-1 lg:grid-cols-[210px_1fr] gap-5 items-start">
        {/* 二级左侧分类菜单 */}
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2 space-y-1 shadow-sm">
          {sections.map((s) => (
            <button
              key={s.key}
              type="button"
              onClick={() => setSec(s.key)}
              className={`w-full flex items-center justify-between text-left rounded-md px-3 py-2.5 lg:py-2 min-h-[44px] lg:min-h-0 text-[13px] font-medium transition-colors ${
                sec === s.key
                  ? 'bg-blue-50 dark:bg-blue-950/60 text-blue-600 dark:text-blue-400 font-semibold'
                  : 'text-slate-600 dark:text-zinc-400 hover:bg-slate-50 dark:hover:bg-zinc-800'
              }`}
            >
              <span>{s.label}</span>
              {sectionDirty[s.key] && (
                <span
                  aria-hidden="true"
                  title="该分组有未保存的修改"
                  className="h-2 w-2 rounded-full bg-amber-500 ring-2 ring-amber-200/70 dark:ring-amber-500/30 shrink-0"
                />
              )}
            </button>
          ))}
        </div>

        {/* 右侧配置表单 */}
        <Panel
          title={sections.find((s) => s.key === sec)?.label}
          right={
            sec !== 'backup' ? (
              <button
                type="button"
                disabled={saving || !isDirty}
                onClick={handleSave}
                className={btnPrimaryCls}
              >
                <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存当前设置'}
              </button>
            ) : undefined
          }
        >
          {sec === 'auth' && (
            <div className="max-w-2xl space-y-1">
              <FormRow label="登录密码鉴权">
                <div className="pt-1">
                  <Switch
                    checked={draft.auth.enabled}
                    onChange={(v) =>
                      setDraft({ ...draft, auth: { ...draft.auth, enabled: v } })
                    }
                  />
                </div>
              </FormRow>
              <FormRow label="管理员账号">
                <FieldInput
                  value={draft.auth.username}
                  onChange={(e) =>
                    setDraft({ ...draft, auth: { ...draft.auth, username: e.target.value } })
                  }
                  className={inputCls}
                />
              </FormRow>
              <FormRow label="管理员密码">
                <SecretInput
                  value={draft.auth.password}
                  onChange={(v) =>
                    setDraft({ ...draft, auth: { ...draft.auth, password: v } })
                  }
                  placeholder="留空保持不变"
                />
              </FormRow>
              <FormRow label="API Bearer Token">
                <div className="flex gap-1.5">
                  <div className="flex-1">
                    <SecretInput
                      value={draft.auth.api_token}
                      onChange={(v) =>
                        setDraft({ ...draft, auth: { ...draft.auth, api_token: v } })
                      }
                      placeholder="留空保持不变"
                    />
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      setDraft({
                        ...draft,
                        auth: { ...draft.auth, api_token: crypto.randomUUID() },
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    重新生成
                  </button>
                </div>
              </FormRow>
              <FormRow label="限制域名访问" tip="仅允许通过下方配置的公网域名访问面板">
                <div className="pt-1">
                  <Switch
                    checked={draft.server.restrict_to_domain ?? false}
                    onChange={(v) =>
                      setDraft({
                        ...draft,
                        server: { ...draft.server, restrict_to_domain: v },
                      })
                    }
                  />
                </div>
              </FormRow>
              <FormRow label="启用内置 SSL">
                <div className="pt-1">
                  <Switch
                    checked={draft.server.ssl_enabled ?? false}
                    onChange={(v) =>
                      setDraft({ ...draft, server: { ...draft.server, ssl_enabled: v } })
                    }
                  />
                </div>
              </FormRow>
              {draft.server.ssl_enabled && (
                <>
                  <FormRow label="SSL 证书路径">
                    <FieldInput
                      value={draft.server.ssl_cert_path || ''}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          server: { ...draft.server, ssl_cert_path: e.target.value },
                        })
                      }
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                  <FormRow label="SSL 私钥路径">
                    <FieldInput
                      value={draft.server.ssl_key_path || ''}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          server: { ...draft.server, ssl_key_path: e.target.value },
                        })
                      }
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                </>
              )}
            </div>
          )}

          {sec === 'network' && (
            <div className="max-w-2xl space-y-1">
              <FormRow
                label="代理服务器"
                tip="支持 http:// 与 socks5h://，仅用于 Google API 与勾选代理的 Telegram；已保存的代理密码不会回显，未修改地址时将自动保留，清空则移除代理"
              >
                <FieldInput
                  value={draft.google.proxy_url}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      google: { ...draft.google, proxy_url: e.target.value },
                    })
                  }
                  placeholder="http://127.0.0.1:7890"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="Google API 速率 (QPS)">
                <FieldInput
                  type="number"
                  step="0.5"
                  min={0.5}
                  max={10}
                  value={draft.google.qps_limit}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      google: { ...draft.google, qps_limit: Number(e.target.value) || 4 },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="分页请求延迟 (ms)">
                <FieldInput
                  type="number"
                  min={0}
                  value={draft.google.list_delay_ms ?? 250}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      google: { ...draft.google, list_delay_ms: Number(e.target.value) || 0 },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="个人云端硬盘名称">
                <FieldInput
                  value={draft.google.personal_drive_alias}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      google: { ...draft.google, personal_drive_alias: e.target.value },
                    })
                  }
                  className={inputCls}
                />
              </FormRow>
              <FormRow
                label="严格出站防 SSRF"
                tip="云元数据/链路本地/非 HTTP(S) 始终拦截；开启后将额外拦截内网、Docker、CGNAT 及回环地址（需配合下方白名单放行）"
              >
                <div className="pt-1">
                  <Switch
                    checked={Boolean(draft.server.block_private_outbound)}
                    onChange={(v) =>
                      setDraft({
                        ...draft,
                        server: { ...draft.server, block_private_outbound: v },
                      })
                    }
                    label="开启严格模式（默认关闭以兼容自托管内网/Docker/回环）"
                  />
                </div>
              </FormRow>
              {draft.server.block_private_outbound && (
                <FormRow
                  label="出站内网白名单"
                  tip="严格模式下允许访问的内网 IP、CIDR 或主机名（每行一条或逗号分隔，也支持环境变量 STRMFLOW_OUTBOUND_ALLOWLIST）"
                >
                  <FieldTextarea
                    rows={3}
                    value={allowlistText}
                    onChange={(e) => {
                      const raw = e.target.value;
                      setAllowlistText(raw);
                      setDraft({
                        ...draft,
                        server: {
                          ...draft.server,
                          outbound_allowlist: raw
                            .split(/[\n,;]+/)
                            .map((s) => s.trim())
                            .filter(Boolean),
                        },
                      });
                    }}
                    placeholder={'127.0.0.1\n172.16.0.0/12\n192.168.1.0/24\nemby'}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormRow>
              )}
            </div>
          )}

          {sec === 'webhook' && (
            <div className="max-w-2xl space-y-1">
              <FormRow label="公网 HTTPS 域名" tip="向 Google 注册实时 Watch 通道必填">
                <FieldInput
                  value={draft.server.public_url}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: { ...draft.server, public_url: e.target.value },
                    })
                  }
                  placeholder="https://strm.example.com"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="接收路径">
                <FieldInput
                  value={draft.server.gd_webhook_path}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: { ...draft.server, gd_webhook_path: e.target.value },
                    })
                  }
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="校验密钥">
                <SecretInput
                  value={draft.server.gd_webhook_secret}
                  onChange={(v) =>
                    setDraft({
                      ...draft,
                      server: { ...draft.server, gd_webhook_secret: v },
                    })
                  }
                  placeholder="留空保持不变"
                />
              </FormRow>
              <FormRow label="完整回调 URL">
                <div className="flex gap-1.5">
                  <FieldInput
                    readOnly
                    value={gdCallback}
                    className={`${inputCls} font-mono text-xs bg-slate-50 dark:bg-zinc-950 flex-1`}
                  />
                  <CopyButton text={gdCallback} />
                </div>
              </FormRow>
              <FormRow label="聚批防抖窗口 (秒)">
                <FieldInput
                  type="number"
                  min={1}
                  value={draft.server.debounce_seconds}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: {
                        ...draft.server,
                        debounce_seconds: Number(e.target.value) || 5,
                      },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="Rclone 刷新后等待 (秒)">
                <FieldInput
                  type="number"
                  min={0}
                  value={draft.server.rclone_wait_seconds ?? 5}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: {
                        ...draft.server,
                        rclone_wait_seconds: Number(e.target.value) || 0,
                      },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="定时轮询间隔 (分钟)">
                <FieldInput
                  type="number"
                  min={1}
                  value={draft.server.fallback_poll_minutes}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: {
                        ...draft.server,
                        fallback_poll_minutes: Number(e.target.value) || 15,
                      },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
            </div>
          )}

          {sec === 'defaults' && (
            <div className="max-w-2xl space-y-1">
              <FormRow label="默认输出根目录" tip="新建同步任务时自动填入的输出根目录">
                <FieldInput
                  value={defs.default_strm_output_root}
                  onChange={(e) => setDefs({ default_strm_output_root: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="默认 STRM 模式">
                <FieldSelect
                  value={defs.default_strm_mode}
                  onChange={(e) => setDefs({ default_strm_mode: e.target.value as StrmMode })}
                  className={selectCls}
                >
                  <option value="cloud">远程直链 URL</option>
                  <option value="local">本地挂载路径</option>
                </FieldSelect>
              </FormRow>
              <FormRow label="默认直链协议">
                <FieldSelect
                  value={defs.default_cloud_link_type}
                  onChange={(e) =>
                    setDefs({ default_cloud_link_type: e.target.value as CloudLinkType })
                  }
                  className={selectCls}
                >
                  <option value="cd2">CloudDrive2</option>
                  <option value="alist">Alist / OpenList</option>
                  <option value="fastemby_redia">FastEmby / Redia</option>
                  <option value="custom">自定义</option>
                </FieldSelect>
              </FormRow>
              <FormRow label="默认直链 Base URL">
                <FieldInput
                  value={defs.default_cloud_base_url}
                  onChange={(e) => setDefs({ default_cloud_base_url: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="默认视频扩展名">
                <FieldInput
                  value={defs.default_strm_exts}
                  onChange={(e) => setDefs({ default_strm_exts: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="默认元数据扩展名">
                <FieldInput
                  value={defs.default_meta_exts}
                  onChange={(e) => setDefs({ default_meta_exts: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="默认排除关键词">
                <FieldInput
                  value={defs.default_exclude_keywords}
                  onChange={(e) => setDefs({ default_exclude_keywords: e.target.value })}
                  className={inputCls}
                />
              </FormRow>
              <FormRow label="默认最小体积 (MB)">
                <FieldInput
                  type="number"
                  value={defs.default_min_video_size_mb}
                  onChange={(e) =>
                    setDefs({ default_min_video_size_mb: Number(e.target.value) || 0 })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
            </div>
          )}

          {sec === 'logging' && (
            <div className="max-w-2xl space-y-1">
              <FormRow label="日志级别">
                <FieldSelect
                  value={draft.logging.log_level}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      logging: { ...draft.logging, log_level: e.target.value },
                    })
                  }
                  className={`${selectCls} w-48`}
                >
                  <option value="quiet">quiet (仅告警与错误)</option>
                  <option value="info">info (标准)</option>
                  <option value="debug">debug (调试)</option>
                </FieldSelect>
              </FormRow>
              <FormRow label="写入磁盘日志">
                <div className="pt-1">
                  <Switch
                    checked={draft.logging.log_save_enabled}
                    onChange={(v) =>
                      setDraft({
                        ...draft,
                        logging: { ...draft.logging, log_save_enabled: v },
                      })
                    }
                  />
                </div>
              </FormRow>
              <FormRow label="日志存储目录">
                <FieldInput
                  value={draft.logging.log_dir}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      logging: { ...draft.logging, log_dir: e.target.value },
                    })
                  }
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="单文件上限 (MB)">
                <FieldInput
                  type="number"
                  value={draft.logging.log_max_size_mb}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      logging: {
                        ...draft.logging,
                        log_max_size_mb: Number(e.target.value) || 10,
                      },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="过期日志清理">
                <div className="pt-1">
                  <Switch
                    checked={draft.logging.cleanup_enabled}
                    onChange={(v) =>
                      setDraft({
                        ...draft,
                        logging: { ...draft.logging, cleanup_enabled: v },
                      })
                    }
                  />
                </div>
              </FormRow>
              <FormRow label="保留天数">
                <FieldInput
                  type="number"
                  value={draft.logging.retention_days}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      logging: {
                        ...draft.logging,
                        retention_days: Number(e.target.value) || 7,
                      },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="清理 Cron">
                <FieldInput
                  value={draft.logging.cleanup_cron}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      logging: { ...draft.logging, cleanup_cron: e.target.value },
                    })
                  }
                  className={`${inputCls} font-mono text-xs w-40`}
                />
              </FormRow>
              <FormRow label="磁盘清理" group>
                <button
                  type="button"
                  onClick={async () => {
                    if (
                      !(await confirmDialog({
                        title: '清理历史日志',
                        message: '确认删除日志目录下的全部历史日志文件？',
                        confirmLabel: '确认删除',
                      }))
                    ) {
                      return;
                    }
                    const res = await api.clearFileLogs();
                    notify('info', `已删除 ${res.removed_files} 个日志文件`);
                  }}
                  className={btnDangerCls}
                >
                  <Trash2 className="h-3.5 w-3.5" /> 立即清理日志文件
                </button>
              </FormRow>
            </div>
          )}

          {sec === 'backup' && (
            <div className="max-w-xl space-y-3">
              <div className="flex items-start gap-2.5 rounded-md border border-amber-200 dark:border-amber-900/70 bg-amber-50/70 dark:bg-amber-950/30 px-3.5 py-2.5 text-xs text-amber-800 dark:text-amber-300 leading-relaxed">
                <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400" />
                <div>
                  <div className="font-medium mb-0.5">安全提示：导出配置不包含敏感密钥</div>
                  <div>
                    出于安全考虑，导出的 JSON 配置文件会自动移除所有密码、API Key、Bot
                    Token、Webhook 密钥及敏感请求头。在当前实例导入恢复时，留空的密钥字段会自动保留现有配置；若恢复到全新实例，请在导入后手动重新填写相关凭证。
                  </div>
                </div>
              </div>
              <input
                ref={fileRef}
                type="file"
                accept=".json"
                className="hidden"
                onChange={(e: React.ChangeEvent<HTMLInputElement>) => {
                  const f = e.target.files?.[0];
                  if (!f) return;
                  const r = new FileReader();
                  r.onload = async () => {
                    try {
                      const parsed = JSON.parse(String(r.result)) as AppConfig;
                      await runSave(() => onSaveConfig(parsed));
                      notify('success', '配置已恢复');
                    } catch (err: unknown) {
                      notify('error', getErrorMessage(err));
                    }
                  };
                  r.readAsText(f);
                  e.target.value = '';
                }}
              />
              <FormRow label="导出配置" group>
                <button
                  type="button"
                  onClick={() => {
                    const blob = new Blob([JSON.stringify(draft, null, 2)], {
                      type: 'application/json',
                    });
                    const url = URL.createObjectURL(blob);
                    const a = document.createElement('a');
                    a.href = url;
                    a.download = `strmflow-config-${new Date().toISOString().slice(0, 10)}.json`;
                    a.click();
                    URL.revokeObjectURL(url);
                  }}
                  className={btnSecondaryCls}
                >
                  <Download className="h-3.5 w-3.5" /> 导出 JSON 配置文件
                </button>
              </FormRow>
              <FormRow label="导入恢复" group>
                <button
                  type="button"
                  onClick={() => fileRef.current?.click()}
                  className={btnSecondaryCls}
                >
                  <Upload className="h-3.5 w-3.5" /> 选择 JSON 文件恢复
                </button>
              </FormRow>
            </div>
          )}
        </Panel>
      </div>

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={reset}
        onSave={handleSave}
        saveLabel="保存当前设置"
      />
    </div>
  );
}
