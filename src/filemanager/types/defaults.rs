pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_all_str() -> String {
    "all".to_string()
}

pub(super) fn default_search_limit() -> usize {
    200
}

pub(super) fn default_archive_format() -> String {
    "zip".to_string()
}

pub(super) fn default_ep_pad() -> usize {
    2
}

pub(super) fn default_seq_start() -> usize {
    1
}

pub(super) fn default_seq_step() -> usize {
    1
}

pub(super) fn default_seq_template() -> String {
    "{title} {num}{ext}".to_string()
}
