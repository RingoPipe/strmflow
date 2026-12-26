use crate::integrations::emby::client::EmbyClient;
use crate::integrations::emby::subtitles::{
    resolve_video_targets_for_emby_path, run_strm_assistant_subtitle_batch,
};
use crate::models::{EmbyServerConfig, MediaServerType};

pub(super) async fn run_manual_subtitle_sync(
    client: &EmbyClient<'_>,
    srv: &EmbyServerConfig,
    raw_target_path: &str,
    emby_path: &str,
    extract_missing_media_info: bool,
) -> String {
    if srv.server_type == MediaServerType::Jellyfin || client.is_jellyfin() {
        tracing::info!(
            server_id = %srv.id,
            server_name = %srv.name,
            "Skipping manual StrmAssistant SyncMediaInfo on Jellyfin server"
        );
        return format!(
            "Jellyfin [{}] 不支持 Emby 神医 SyncMediaInfo 接口，已跳过外挂字幕/媒体信息同步",
            srv.name
        );
    }
    let targets =
        resolve_video_targets_for_emby_path(client, srv, raw_target_path, emby_path).await;
    if targets.is_empty() {
        return format!(
            "Emby [{}] 神医外挂字幕同步：路径 '{}' 下未匹配到已入库视频条目",
            srv.name, emby_path
        );
    }
    let summary =
        run_strm_assistant_subtitle_batch(client, targets, extract_missing_media_info).await;
    if summary.unsupported_dialect {
        return format!(
            "Jellyfin [{}] 不支持 Emby 神医 SyncMediaInfo 接口，已跳过外挂字幕/媒体信息同步",
            srv.name
        );
    }
    if summary.unsupported_404 {
        return format!(
            "Emby [{}] 未检测到神医 SyncMediaInfo 接口 (404)，请确认 Emby 已安装神医助手",
            srv.name
        );
    }
    let mut detail = format!("外挂字幕更新 {} 条", summary.updated);
    if summary.extracted > 0 {
        detail.push_str(&format!("，补提缺失媒体信息 {} 条", summary.extracted));
    }
    if summary.skipped_no_media > 0 {
        detail.push_str(&format!(
            "，跳过尚无媒体信息 {} 条（防误触 ffprobe）",
            summary.skipped_no_media
        ));
    }
    if summary.errors > 0 {
        detail.push_str(&format!("，失败 {} 条", summary.errors));
    }
    format!("Emby [{}] 神医精准同步完成：{}", srv.name, detail)
}
