import { MEDIA_SPEC_VARIABLES } from './mediaSpecVariables';
import type { TelegramVariableSpec } from './templateEngine';
import { createVariableSpec as spec } from './variableSpec';

export const SYNC_COMMON_VARIABLES: TelegramVariableSpec[] = [
  spec('任务名', '{{task_name}}', '同步任务名称', 'Aniup', '基础信息'),
  spec('事件图标', '{{icon}}', '实时为 ⚡，全量为 📦', '⚡', '基础信息'),
  spec('事件标题', '{{event_label}}', '实时同步 / 同步完成', '实时同步', '基础信息'),
  spec(
    '同步模式',
    '{{mode_cn}}',
    '中文触发模式（实时监听/增量同步/全量同步）',
    '实时监听',
    '基础信息'
  ),
  spec('耗时', '{{duration}}', '格式化执行耗时', '1.8s', '基础信息'),
  spec(
    '统计摘要',
    '{{stats_compact}}',
    '自动省略为 0 的紧凑变更统计',
    '+6 STRM / -2 STRM',
    '统计指标'
  ),
  spec('新增 STRM 数', '{{strm_created}}', '本次新增 STRM 数量', '6', '统计指标'),
  spec('删除 STRM 数', '{{strm_deleted}}', '本次删除 STRM 数量', '2', '统计指标'),
  spec('新增元数据数', '{{meta_downloaded}}', '本次下载字幕/图片/NFO 数量', '4', '统计指标'),
  spec('清理元数据数', '{{meta_deleted}}', '本次清理元数据数量', '0', '统计指标'),
  spec('涉及目录数', '{{folder_count}}', '发生变更的目录数量', '3', '统计指标'),
  spec(
    '多目录后缀',
    '{{folder_count_label}}',
    '目录数 ≥ 2 时为「N 目录」，否则为空',
    '3 目录',
    '统计指标'
  ),
  spec('变更总条数', '{{change_count}}', '变更明细总事件数', '8', '统计指标'),
  spec(
    '首个目录',
    '{{top_folder}}',
    '第一个变更目录名',
    '葬送的芙莉莲 (2023) / Season 4',
    '变更明细'
  ),
  spec('首个文件名', '{{first_item}}', '首条变更文件名', 'S04E05.strm', '变更明细'),
  spec(
    '智能 Diff 明细 (Rich)',
    '{{changes_diff_html}}',
    '单目录内联 Diff 块，多目录自动折叠进单个 <details>',
    '<pre><code class="language-diff">...</code></pre>',
    '变更明细',
    true
  ),
  spec(
    '纯 Diff 文本',
    '{{changes_diff}}',
    '纯文本 Diff，可自包 <pre><code class="language-diff">',
    '📁 葬送的芙莉莲 / Season 4\n+ S04E05.strm',
    '变更明细'
  ),
  spec(
    '表格明细 (Rich)',
    '{{details_rich_table_html}}',
    '按目录分组的变更表格 HTML',
    '<table bordered striped compact>...</table>',
    '变更明细',
    true
  ),
  spec(
    '普通 HTML 明细',
    '{{details_html}}',
    '适用于普通消息的分组明细 HTML',
    '<b>📁 葬送的芙莉莲</b>\n+ S04E05.strm',
    '变更明细',
    true
  ),
  spec(
    '本地时间戳',
    '{{timestamp_html}}',
    'Telegram <tg-time> 自动适配设备时区',
    '2026-12-15 09:46:08',
    '通用字段',
    true
  ),
  spec(
    '纯文本时间',
    '{{timestamp}}',
    'YYYY-MM-DD HH:mm:ss 格式时间',
    '2026-12-15 09:46:08',
    '通用字段'
  ),
  spec(
    'Unix 秒级时间',
    '{{unix_time}}',
    '可用于自定义 <tg-time unix="{{unix_time}}">',
    '1797299168',
    '通用字段'
  ),
  ...MEDIA_SPEC_VARIABLES,
];
