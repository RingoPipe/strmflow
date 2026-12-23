import type { TelegramVariableSpec } from './templateEngine';
import { createVariableSpec as spec } from './variableSpec';

export const CIRCUIT_BREAKER_VARIABLES: TelegramVariableSpec[] = [
  spec('告警标题', '{{title}}', '告警主标题', '删除保护熔断已触发', '告警信息'),
  spec(
    '告警全文',
    '{{content}}',
    '完整告警文本内容',
    '任务：完结动漫\n阈值：待删 312 / 上限 200',
    '告警信息'
  ),
  spec(
    '智能告警表格 (Rich)',
    '{{alert_table_html}}',
    '自动将键值行排版为移动端防挤压双列表 + 处理指引',
    '<table bordered striped compact>...</table>',
    '告警信息',
    true
  ),
  spec('关联任务', '{{task_name}}', '触发告警的任务名', '完结动漫', '结构化字段'),
  spec(
    '阈值详情',
    '{{threshold_summary}}',
    '待删条数与安全上限摘要',
    '待删 312 / 上限 200',
    '结构化字段'
  ),
  spec(
    '当前状态',
    '{{status_text}}',
    '系统处置状态说明',
    '已暂停自动清理，等待人工审批',
    '结构化字段'
  ),
  spec(
    '处理指引',
    '{{action_hint}}',
    '推荐人工操作步骤',
    '请前往 StrmFlow 控制台「安全审批」核对变更清单。',
    '结构化字段'
  ),
  spec(
    '本地时间戳',
    '{{timestamp_html}}',
    'Telegram <tg-time> 自适应时区时间',
    '2026-12-15 09:34:09',
    '通用字段',
    true
  ),
  spec('纯文本时间', '{{timestamp}}', 'YYYY-MM-DD HH:mm:ss', '2026-12-15 09:34:09', '通用字段'),
];
