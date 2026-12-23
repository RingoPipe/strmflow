use super::TelegramStudioSample;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};

pub(super) fn build_realtime_strm_samples() -> Vec<TelegramStudioSample> {
    vec![
        TelegramStudioSample {
            scenario: "single",
            label: "单目录",
            sync_stats: Some(SyncExecutionStats {
                task_name: "Aniup".into(),
                mode: "RealtimeWebhook".into(),
                duration_ms: 12,
                strm_created: 2,
                meta_downloaded: 1,
                ..Default::default()
            }),
            sync_events: vec![
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path:
                        "/葬送的芙莉莲 (2023)/Season 4/[NC-Raws] 葬送的芙莉莲 - S04E05 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv"
                            .into(),
                    local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path:
                        "/葬送的芙莉莲 (2023)/Season 4/[NC-Raws] 葬送的芙莉莲 - S04E06 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv"
                            .into(),
                    local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E06.strm".into(),
                    file_size: 128,
                },
            ],
            emby_card: None,
            generic_title: String::new(),
            generic_content: String::new(),
        },
        TelegramStudioSample {
            scenario: "multi",
            label: "多目录",
            sync_stats: Some(SyncExecutionStats {
                task_name: "Aniup".into(),
                mode: "RealtimeWebhook".into(),
                duration_ms: 48,
                strm_created: 3,
                strm_deleted: 1,
                ..Default::default()
            }),
            sync_events: vec![
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                    local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/启示录酒店 (2025)/Season 1/S01E01.strm".into(),
                    local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/S01E01.strm".into(),
                    file_size: 128,
                },
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: "/启示录酒店 (2025)/Season 1/S01E02.strm".into(),
                    local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/S01E02.strm".into(),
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
            ],
            emby_card: None,
            generic_title: String::new(),
            generic_content: String::new(),
        },
    ]
}
