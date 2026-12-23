export interface FmOpResult {
  succeeded: number;
  failed: number;
  messages: string[];
  errors: string[];
}

export interface FmPreviewResp {
  name: string;
  path: string;
  preview_kind: 'text' | 'image' | 'binary' | string;
  ext: string;
  size: number;
  editable: boolean;
  content: string;
  strm_target_exists?: boolean | null;
  strm_target_note?: string | null;
}
