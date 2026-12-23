use super::TelegramStudioSample;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};

pub(super) fn build_sync_task_samples() -> Vec<TelegramStudioSample> {
    vec![
        TelegramStudioSample {
            scenario: "multi",
            label: "多目录",
            sync_stats: Some(SyncExecutionStats {
                task_name: "Aniup".into(),
                mode: "FullTreeSync".into(),
                duration_ms: 1840,
                strm_created: 6,
                strm_deleted: 2,
                meta_downloaded: 4,
                ..Default::default()
            }),
            sync_events: vec![
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E01.strm".into(),
                    local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E01.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E02.strm".into(),
                    local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E02.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E03.strm".into(),
                    local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E03.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/启示录酒店 (2025)/Season 1/启示录酒店 S01E01.strm".into(),
                    local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/启示录酒店 S01E01.strm"
                        .into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/启示录酒店 (2025)/Season 1/启示录酒店 S01E02.strm".into(),
                    local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/启示录酒店 S01E02.strm"
                        .into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                    local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/FX战士久留美 (2026)/Season 1/S01E01.strm".into(),
                    local_path: "/mnt/strm/Aniup/FX战士久留美 (2026)/Season 1/S01E01.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/FX战士久留美 (2026)/Season 1/S01E01.old.strm".into(),
                    local_path: "/mnt/strm/Aniup/FX战士久留美 (2026)/Season 1/S01E01.old.strm"
                        .into(),
                    file_size: 128,
                },
            ],
            emby_card: None,
            generic_title: String::new(),
            generic_content: String::new(),
        },
        TelegramStudioSample {
            scenario: "single",
            label: "单目录",
            sync_stats: Some(SyncExecutionStats {
                task_name: "Movies".into(),
                mode: "Incremental".into(),
                duration_ms: 420,
                strm_created: 2,
                strm_deleted: 1,
                ..Default::default()
            }),
            sync_events: vec![
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/铃芽之旅 (2022)/铃芽之旅 (2022) 4K.strm".into(),
                    local_path: "/mnt/strm/Movies/铃芽之旅 (2022)/铃芽之旅 (2022) 4K.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/铃芽之旅 (2022)/铃芽之旅 (2022) 1080p.strm".into(),
                    local_path: "/mnt/strm/Movies/铃芽之旅 (2022)/铃芽之旅 (2022) 1080p.strm"
                        .into(),
                    file_size: 128,
                },
            ],
            emby_card: None,
            generic_title: String::new(),
            generic_content: String::new(),
        },
    ]
}
