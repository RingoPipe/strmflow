use super::super::super::{bad_request_err, internal_err, ApiResult, ApiState};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const DASHBOARD_LAYOUT_KV_KEY: &str = "dashboard_layout_v1";
const MAX_WIDGETS_PER_PROFILE: usize = 32;
const MAX_FIELD_LEN: usize = 64;
const MAX_LAYOUT_JSON_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::api::system) struct DashboardWidgetItem {
    pub uid: String,
    #[serde(rename = "type")]
    pub widget_type: String,
    pub size: String,
    pub variant: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::api::system) struct DashboardLayoutPayload {
    pub version: u8,
    pub desktop: Vec<DashboardWidgetItem>,
    pub mobile: Vec<DashboardWidgetItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::api::system) struct DashboardLayoutResp {
    pub layout: Option<DashboardLayoutPayload>,
}

fn validate_widget_list(
    profile: &str,
    items: Vec<DashboardWidgetItem>,
) -> Result<Vec<DashboardWidgetItem>, String> {
    if items.len() > MAX_WIDGETS_PER_PROFILE {
        return Err(format!(
            "{profile} 布局组件数量超过上限（最多 {MAX_WIDGETS_PER_PROFILE} 个）"
        ));
    }

    let mut normalized = Vec::with_capacity(items.len());
    let mut seen_uids = HashSet::with_capacity(items.len());
    let mut seen_types = HashSet::with_capacity(items.len());
    for item in items {
        let uid = item.uid.trim().to_string();
        let widget_type = item.widget_type.trim().to_string();
        let size = item.size.trim().to_string();
        let variant = item.variant.trim().to_string();

        if uid.is_empty()
            || widget_type.is_empty()
            || variant.is_empty()
            || uid.len() > MAX_FIELD_LEN
            || widget_type.len() > MAX_FIELD_LEN
            || variant.len() > MAX_FIELD_LEN
        {
            return Err(format!("{profile} 布局包含无效或超长的组件字段"));
        }

        if !matches!(size.as_str(), "S" | "M" | "L" | "full") {
            return Err(format!("{profile} 布局包含不支持的组件尺寸：{size}"));
        }

        if profile == "mobile" && size != "full" {
            return Err(format!("mobile 布局仅支持 full 尺寸，收到：{size}"));
        }

        if !seen_uids.insert(uid.clone()) {
            return Err(format!("{profile} 布局包含重复的组件标识：{uid}"));
        }

        if !seen_types.insert(widget_type.clone()) {
            return Err(format!("{profile} 布局包含重复的组件类型：{widget_type}"));
        }

        normalized.push(DashboardWidgetItem {
            uid,
            widget_type,
            size,
            variant,
        });
    }

    Ok(normalized)
}

fn normalize_layout_payload(
    payload: DashboardLayoutPayload,
) -> Result<DashboardLayoutPayload, String> {
    if payload.version != 1 {
        return Err(format!("不支持的仪表盘布局版本：{}", payload.version));
    }
    let desktop = validate_widget_list("desktop", payload.desktop)?;
    let mobile = validate_widget_list("mobile", payload.mobile)?;
    Ok(DashboardLayoutPayload {
        version: 1,
        desktop,
        mobile,
    })
}

pub(in crate::api::system) async fn get_dashboard_layout(
    State(st): State<ApiState>,
) -> ApiResult<DashboardLayoutResp> {
    let raw = st
        .coord
        .db
        .get_kv(DASHBOARD_LAYOUT_KV_KEY)
        .await
        .map_err(internal_err)?;

    let layout = match raw {
        Some(text) if !text.trim().is_empty() => {
            match serde_json::from_str::<DashboardLayoutPayload>(&text) {
                Ok(parsed) => match normalize_layout_payload(parsed) {
                    Ok(valid) => Some(valid),
                    Err(err) => {
                        tracing::warn!(error = %err, "Ignoring invalid stored dashboard layout");
                        None
                    }
                },
                Err(err) => {
                    tracing::warn!(error = %err, "Ignoring malformed stored dashboard layout JSON");
                    None
                }
            }
        }
        _ => None,
    };

    Ok(Json(DashboardLayoutResp { layout }))
}

pub(in crate::api::system) async fn put_dashboard_layout(
    State(st): State<ApiState>,
    Json(payload): Json<DashboardLayoutPayload>,
) -> ApiResult<DashboardLayoutResp> {
    let normalized = normalize_layout_payload(payload).map_err(bad_request_err)?;
    let serialized = serde_json::to_string(&normalized).map_err(internal_err)?;
    if serialized.len() > MAX_LAYOUT_JSON_BYTES {
        return Err(bad_request_err("仪表盘布局配置体积超出 32 KiB 限制"));
    }

    st.coord
        .db
        .set_kv(DASHBOARD_LAYOUT_KV_KEY, &serialized)
        .await
        .map_err(internal_err)?;

    Ok(Json(DashboardLayoutResp {
        layout: Some(normalized),
    }))
}
