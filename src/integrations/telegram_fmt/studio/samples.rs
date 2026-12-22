use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use chrono::Local;

pub struct TelegramStudioSample {
    pub scenario: &'static str,
    pub label: &'static str,
    pub sync_stats: Option<SyncExecutionStats>,
    pub sync_events: Vec<DownstreamChangeEvent>,
    pub emby_card: Option<EmbyMediaNotifyCard>,
    pub generic_title: String,
    pub generic_content: String,
}

pub fn build_telegram_studio_samples(event: &str) -> Vec<TelegramStudioSample> {
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    match event {
        "realtime_strm" => build_realtime_strm_samples(),
        "sync_task" => build_sync_task_samples(),
        "emby_event" => build_emby_event_samples(&now_str),
        _ => build_alert_samples(),
    }
}

fn build_realtime_strm_samples() -> Vec<TelegramStudioSample> {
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

fn build_sync_task_samples() -> Vec<TelegramStudioSample> {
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

fn build_emby_event_samples(now_str: &str) -> Vec<TelegramStudioSample> {
    vec![
        TelegramStudioSample {
            scenario: "episode",
            label: "剧集",
            sync_stats: None,
            sync_events: Vec::new(),
            emby_card: Some(EmbyMediaNotifyCard {
                media_kind: "episode".into(),
                title: "葬送的芙莉莲".into(),
                episode_label: "S01 E09-E12".into(),
                year: Some(2023),
                rating: Some(8.9),
                library_name: "动漫番剧".into(),
                tmdb_id: "209867".into(),
                imdb_id: "tt22248376".into(),
                overview: "打倒魔王之后，寿命漫长的精灵魔法使芙莉莲踏上追寻人类情感与记忆的旅途。".into(),
                item_path: "/media/Anime/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].strm".into(),
                public_link: "https://emby.example.com".into(),
                timestamp: now_str.to_string(),
                item_id: "102488".into(),
                series_id: "102400".into(),
                season_number: Some(1),
                episode_numbers: vec![9, 10, 11, 12],
                resolution: "1080p".into(),
                media_source: "WEB-DL".into(),
                video_codec: "HEVC".into(),
                bit_depth: "10bit".into(),
                audio_codec: "AAC".into(),
                release_group: "NC-Raws".into(),
                language: "简繁日内封".into(),
                ..Default::default()
            }),
            generic_title: String::new(),
            generic_content: String::new(),
        },
        TelegramStudioSample {
            scenario: "movie",
            label: "电影",
            sync_stats: None,
            sync_events: Vec::new(),
            emby_card: Some(EmbyMediaNotifyCard {
                media_kind: "movie".into(),
                title: "铃芽之旅".into(),
                episode_label: String::new(),
                year: Some(2022),
                rating: Some(8.1),
                library_name: "4K 动画电影".into(),
                tmdb_id: "916224".into(),
                imdb_id: "tt16428256".into(),
                overview: "住在九州静谧小镇的少女铃芽，与寻找神秘之门的青年草太相遇，踏上关闭灾厄之门的日本环岛之旅。".into(),
                item_path: "/media/Movies/铃芽之旅 (2022)/Suzume.2022.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.Atmos-WiKi.strm".into(),
                public_link: "https://emby.example.com".into(),
                timestamp: now_str.to_string(),
                item_id: "204899".into(),
                resolution: "2160p".into(),
                media_source: "REMUX".into(),
                video_codec: "HEVC".into(),
                hdr_range: "DoVi".into(),
                audio_codec: "TrueHD Atmos".into(),
                release_group: "WiKi".into(),
                ..Default::default()
            }),
            generic_title: String::new(),
            generic_content: String::new(),
        },
    ]
}

fn build_alert_samples() -> Vec<TelegramStudioSample> {
    vec![
        TelegramStudioSample {
            scenario: "delete_guard",
            label: "删除熔断",
            sync_stats: None,
            sync_events: Vec::new(),
            emby_card: None,
            generic_title: "删除保护熔断已触发".into(),
            generic_content: "任务：完结动漫\n阈值：待删 312 / 上限 200\n状态：已暂停自动清理 · 待人工审批\n请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。".into(),
        },
        TelegramStudioSample {
            scenario: "runtime_error",
            label: "同步异常",
            sync_stats: None,
            sync_events: Vec::new(),
            emby_card: None,
            generic_title: "网盘同步异常告警".into(),
            generic_content: "任务：Aniup\n状态：上游接口返回 429 限流，已自动退避重试\n原因：Google Drive API 配额短暂超限（已挂起本次增量任务）\n系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。".into(),
        },
    ]
}
