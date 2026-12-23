import type { TelegramScenarioSpec } from './templateEngine';

export const CIRCUIT_BREAKER_SCENARIOS: TelegramScenarioSpec[] = [
  {
    key: 'delete_guard',
    label: '删除熔断',
    sampleVars: {
      app_name: 'StrmFlow',
      title: '删除保护熔断已触发',
      content:
        '任务：完结动漫\n阈值：待删 312 / 上限 200\n状态：已暂停自动清理 · 待人工审批\n请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。',
      task_name: '完结动漫',
      threshold_summary: '待删 312 / 上限 200',
      status_text: '已暂停自动清理 · 待人工审批',
      action_hint: '请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。',
      alert_table_html:
        '<table bordered striped compact>\n<tr><td>📌\u00A0触发任务</td><td><b>完结动漫</b></td></tr>\n<tr><td>🛡️\u00A0熔断阈值</td><td><b>待删 312 / 上限 200</b></td></tr>\n<tr><td>🔒\u00A0处置状态</td><td>已暂停自动清理 · 待人工审批</td></tr>\n</table>\n<hr/>\n<p><b>处理指引</b><br>请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。</p>',
      timestamp: '2026-12-15 09:34:09',
      unix_time: '1797298449',
      timestamp_html: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
      tg_time: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
    },
  },
  {
    key: 'runtime_error',
    label: '同步异常',
    sampleVars: {
      app_name: 'StrmFlow',
      title: '网盘同步异常告警',
      content:
        '任务：Aniup\n状态：上游接口返回 429 限流，已自动退避重试\n原因：Google Drive API 配额短暂超限（已挂起本次增量任务）\n系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。',
      task_name: 'Aniup',
      threshold_summary: '',
      status_text: '上游接口返回 429 限流，已自动退避重试',
      action_hint: '系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。',
      alert_table_html:
        '<table bordered striped compact>\n<tr><td>📌\u00A0任务</td><td><b>Aniup</b></td></tr>\n<tr><td>⏸️\u00A0状态</td><td>上游接口返回 429 限流，已自动退避重试</td></tr>\n<tr><td>⚠️\u00A0原因</td><td>Google Drive API 配额短暂超限（已挂起本次增量任务）</td></tr>\n</table>\n<hr/>\n<p><b>处理指引</b><br>系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。</p>',
      timestamp: '2026-12-15 09:34:09',
      unix_time: '1797298449',
      timestamp_html: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
      tg_time: '<tg-time unix="1797298449" format="dT">2026-12-15 09:34:09</tg-time>',
    },
  },
];
