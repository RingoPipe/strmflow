use super::emby_path::resolve_manual_emby_refresh_path;
use crate::models::{
    CloudLinkType, DriveRecord, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy,
    StrmMode, SyncTask, TaskFolderMapping,
};

fn sample_drive(id: &str, name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: id.into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

fn base_task(id: &str, drive_id: &str, cloud_path: &str, mount: &str, strm: &str) -> SyncTask {
    SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: cloud_path.into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount.into(),
        strm_output_dir: strm.into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv;.mp4;.ts".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg;.ass;.srt".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo;.ass".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: "idle".into(),
    }
}

#[test]
fn test_resolve_mount_dir_and_video_and_subtitle_paths() {
    let drives = vec![sample_drive("drv_done", "完结动漫")];
    let tasks = vec![base_task(
        "t_done",
        "drv_done",
        "/完结动漫",
        "/mnt/media/完结动漫",
        "/mnt2/strm/完结动漫",
    )];

    let dir_res = resolve_manual_emby_refresh_path(
        "/mnt/media/完结动漫/2025/启示录酒店 (2025)/",
        &tasks,
        &drives,
    );
    assert_eq!(
        dir_res.effective_path,
        "/mnt2/strm/完结动漫/2025/启示录酒店 (2025)"
    );
    assert_eq!(dir_res.rewritten_from, Some("挂载路径"));

    let vid_res = resolve_manual_emby_refresh_path(
        "\"/mnt/media/完结动漫/2025/启示录酒店 (2025)/S01E01.MKV\"",
        &tasks,
        &drives,
    );
    assert_eq!(
        vid_res.effective_path,
        "/mnt2/strm/完结动漫/2025/启示录酒店 (2025)/S01E01.strm"
    );
    assert_eq!(vid_res.rewritten_from, Some("挂载路径"));

    let sub_res = resolve_manual_emby_refresh_path(
        "/mnt/media/完结动漫/2025/启示录酒店 (2025)/S01E01.zh.ass",
        &tasks,
        &drives,
    );
    assert_eq!(
        sub_res.effective_path,
        "/mnt2/strm/完结动漫/2025/启示录酒店 (2025)/S01E01.zh.ass"
    );
    assert_eq!(sub_res.rewritten_from, Some("挂载路径"));
}

#[test]
fn test_resolve_cloud_path_and_cloud_url_and_multi_folder_mapping() {
    let drives = vec![sample_drive("drv_gd", "gdshare0301")];
    let mut cloud_task = base_task(
        "t_cloud",
        "drv_gd",
        "/EMBY/EMBY/Anime",
        "/Y/Anime",
        "/E/Anime",
    );
    cloud_task.strm_mode = StrmMode::Cloud;
    cloud_task.cloud_link_type = CloudLinkType::Alist;
    cloud_task.cloud_base_url = "https://cdn.example.com".into();
    cloud_task.cloud_url_suffix = "/d".into();
    cloud_task.strm_strip_prefix = "/gdshare0301".into();

    let mut multi_task = base_task("t_multi", "drv_gd", "/", "/mnt/media", "/mnt2/strm");
    multi_task.folder_mappings = vec![TaskFolderMapping {
        cloud_path: "/EMBY/EMBY/Anime/Special".into(),
        cloud_folder_id: String::new(),
        strm_sub_dir: "Special".into(),
        local_mount_path: "/Y/Anime/Special".into(),
    }];

    let tasks = vec![cloud_task, multi_task];

    let cloud_res = resolve_manual_emby_refresh_path(
        "/gdshare0301/EMBY/EMBY/Anime/葬送的芙莉莲/",
        &tasks,
        &drives,
    );
    assert_eq!(cloud_res.effective_path, "/E/Anime/葬送的芙莉莲");
    assert_eq!(cloud_res.rewritten_from, Some("云端路径"));

    let longest_mount =
        resolve_manual_emby_refresh_path("/Y/Anime/Special/OVA/ep1.mp4", &tasks, &drives);
    assert_eq!(
        longest_mount.effective_path,
        "/mnt2/strm/Special/OVA/ep1.strm"
    );
    assert_eq!(longest_mount.rewritten_from, Some("挂载路径"));

    let url_res = resolve_manual_emby_refresh_path(
        "https://cdn.example.com/d/EMBY/EMBY/Anime/%E8%91%AC%E9%80%81%E7%9A%84%E8%8A%99%E8%8E%89%E8%8E%B2/ep01.mkv?sign=abc",
        &tasks,
        &drives,
    );
    assert_eq!(url_res.effective_path, "/E/Anime/葬送的芙莉莲/ep01.strm");
    assert_eq!(url_res.rewritten_from, Some("云端直链"));
}

#[test]
fn test_preserve_existing_strm_and_unrelated_emby_paths() {
    let drives = vec![sample_drive("drv_root", "MyDrive")];
    let tasks = vec![base_task("t_root", "drv_root", "/", "/mnt/gd", "/mnt/strm")];

    let strm_res = resolve_manual_emby_refresh_path("/mnt/strm/Show (2025)/", &tasks, &drives);
    assert_eq!(strm_res.effective_path, "/mnt/strm/Show (2025)");
    assert_eq!(strm_res.rewritten_from, None);

    let emby_res =
        resolve_manual_emby_refresh_path("/media/emby/Movies/Inception/", &tasks, &drives);
    assert_eq!(emby_res.effective_path, "/media/emby/Movies/Inception");
    assert_eq!(emby_res.rewritten_from, None);
}

#[test]
fn test_resolve_manual_emby_refresh_path_round_trips_all_cloud_link_types() {
    use crate::strm::build_strm_content;

    let drives = vec![sample_drive("drv_gd", "gdshare0301")];
    let full_cloud = "/gdshare0301/EMBY/Anime/工作细胞 #01?特别篇/S01E01 [2160p].mkv";
    let rel = "工作细胞 #01?特别篇/S01E01 [2160p].mkv";
    let expected_strm = "/E/Anime/工作细胞 #01?特别篇/S01E01 [2160p].strm";

    let configs = [
        (
            CloudLinkType::Cd2,
            "http://192.168.1.10:19798",
            "",
            "/gdshare0301",
        ),
        (
            CloudLinkType::Cd2,
            "http://192.168.1.10:19798",
            "/custom-cd2/static/",
            "/gdshare0301",
        ),
        (
            CloudLinkType::Alist,
            "https://alist.example.com",
            "",
            "/gdshare0301",
        ),
        (
            CloudLinkType::Alist,
            "https://alist.example.com",
            "/p/raw/",
            "",
        ),
        (
            CloudLinkType::FastembyRedia,
            "http://10.0.0.5:9025",
            "/api/v1/drive/gd_helper",
            "/gdshare0301",
        ),
        (
            CloudLinkType::Custom,
            "https://cdn.example.com",
            "/media/stream",
            "/gdshare0301",
        ),
    ];

    for (link_type, base_url, suffix, strip_prefix) in configs {
        let mut task = base_task("t_cloud", "drv_gd", "/EMBY/Anime", "/Y/Anime", "/E/Anime");
        task.strm_mode = StrmMode::Cloud;
        task.cloud_link_type = link_type;
        task.cloud_base_url = base_url.into();
        task.cloud_url_suffix = suffix.into();
        task.strm_strip_prefix = strip_prefix.into();

        let generated_url = build_strm_content(&task, full_cloud, rel);
        let res = resolve_manual_emby_refresh_path(&generated_url, &[task.clone()], &drives);
        assert_eq!(
            res.effective_path, expected_strm,
            "failed round-trip for {:?} suffix={}",
            link_type, suffix
        );
        assert_eq!(res.rewritten_from, Some("云端直链"));

        // Query and fragment parameters appended to pasted URLs remain compatible.
        let with_query = format!("{}?sign=tok123#t=10", generated_url);
        let res_q = resolve_manual_emby_refresh_path(&with_query, &[task], &drives);
        assert_eq!(res_q.effective_path, expected_strm);
        assert_eq!(res_q.rewritten_from, Some("云端直链"));
    }
}
