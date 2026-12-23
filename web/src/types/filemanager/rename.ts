export interface FmRenameTemplateToken {
  kind: 'field' | 'text';
  value: string;
  prefix?: string;
  suffix?: string;
  optional?: boolean;
}

export interface FmBatchRenameRule {
  mode: 'template' | 'replace' | 'affix' | 'episode' | 'sequence';
  find?: string;
  replace?: string;
  use_regex?: boolean;
  case_sensitive?: boolean;
  include_ext?: boolean;
  prefix?: string;
  suffix?: string;
  trim_start?: number;
  trim_end?: number;
  title?: string;
  season?: number | null;
  ep_offset?: number;
  ep_pad?: number;
  keep_tags?: boolean;
  start_num?: number;
  step?: number;
  template?: string;
  template_tokens?: FmRenameTemplateToken[];
  field_overrides?: Record<string, string>;
}

export interface FmBatchRenameItemInput {
  id: string;
  name: string;
  is_dir: boolean;
  parent_id: string;
}

export interface FmBatchRenamePreviewRow {
  id: string;
  old_name: string;
  new_name: string;
  changed: boolean;
  conflict?: string | null;
}
