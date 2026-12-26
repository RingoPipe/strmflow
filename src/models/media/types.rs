use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaActivityRecord {
    #[serde(default)]
    pub id: i64,
    pub created_at: String,
    pub task_id: String,
    pub task_name: String,
    /// `"added"` | `"updated"` | `"deleted"` | `"folder_deleted"` | `"spared"`
    pub action: String,
    pub media_title: String,
    pub episode_label: String,
    pub file_name: String,
    pub rel_path: String,
    pub file_size: i64,
    pub meta_gc_count: usize,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub emby_web_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibraryBrief {
    pub name: String,
    pub item_id: String,
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibrarySummary {
    pub server_id: String,
    pub server_name: String,
    pub public_host: String,
    pub emby_server_uid: String,
    pub movie_count: i64,
    pub series_count: i64,
    pub episode_count: i64,
    pub libraries: Vec<EmbyLibraryBrief>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyPosterItem {
    pub server_id: String,
    pub server_name: String,
    pub emby_server_uid: String,
    pub item_id: String,
    pub name: String,
    pub item_type: String,
    pub year: Option<i64>,
    pub rating: Option<f64>,
    pub child_count: Option<i64>,
    pub library_id: String,
    pub library_name: String,
    pub date_created: String,
    pub has_primary_image: bool,
    pub poster_url: Option<String>,
    pub emby_web_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardMediaResp {
    pub emby_connected: bool,
    pub emby_summaries: Vec<EmbyLibrarySummary>,
    pub latest_items: Vec<EmbyPosterItem>,
    pub recent_added: Vec<MediaActivityRecord>,
    pub recent_deleted: Vec<MediaActivityRecord>,
    pub today_added_count: usize,
    pub today_deleted_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedMediaSpecs {
    pub resolution: String,
    pub source: String,
    pub video_codec: String,
    pub hdr_range: String,
    pub bit_depth: String,
    pub audio_codec: String,
    pub release_group: String,
    pub language: String,
}

impl ParsedMediaSpecs {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.resolution.is_empty()
            && self.source.is_empty()
            && self.video_codec.is_empty()
            && self.hdr_range.is_empty()
            && self.bit_depth.is_empty()
            && self.audio_codec.is_empty()
            && self.release_group.is_empty()
            && self.language.is_empty()
    }

    #[must_use]
    pub fn video_tokens(&self) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        if !self.resolution.is_empty() {
            tokens.push(self.resolution.clone());
        }
        if !self.video_codec.is_empty() {
            tokens.push(self.video_codec.clone());
        }
        if !self.hdr_range.is_empty() {
            tokens.push(self.hdr_range.clone());
        } else if !self.bit_depth.is_empty() {
            tokens.push(self.bit_depth.clone());
        }
        tokens
    }

    #[must_use]
    pub fn spec_tokens(&self) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        if !self.resolution.is_empty() {
            tokens.push(self.resolution.clone());
        }
        if !self.source.is_empty() {
            tokens.push(self.source.clone());
        }
        if !self.video_codec.is_empty() {
            tokens.push(self.video_codec.clone());
        }
        if !self.hdr_range.is_empty() {
            tokens.push(self.hdr_range.clone());
        } else if !self.bit_depth.is_empty() {
            tokens.push(self.bit_depth.clone());
        }
        if !self.audio_codec.is_empty() {
            tokens.push(self.audio_codec.clone());
        }
        tokens
    }

    /// Combined quality label pairing source and resolution (e.g. `WEB-DL 1080p`, `REMUX 2160p`).
    #[must_use]
    pub fn quality_label(&self) -> String {
        match (self.source.is_empty(), self.resolution.is_empty()) {
            (false, false) => format!("{} {}", self.source, self.resolution),
            (false, true) => self.source.clone(),
            (true, false) => self.resolution.clone(),
            (true, true) => String::new(),
        }
    }

    #[must_use]
    pub fn video_summary_line(&self) -> String {
        self.video_tokens().join(" ")
    }

    #[must_use]
    pub fn summary_line(&self) -> String {
        self.spec_tokens().join(" ")
    }

    pub fn merge_fallback(&mut self, other: Self) {
        if self.resolution.is_empty() {
            self.resolution = other.resolution;
        }
        if self.source.is_empty() {
            self.source = other.source;
        }
        if self.video_codec.is_empty() {
            self.video_codec = other.video_codec;
        }
        if self.hdr_range.is_empty() {
            self.hdr_range = other.hdr_range;
        }
        if self.bit_depth.is_empty() {
            self.bit_depth = other.bit_depth;
        }
        if self.audio_codec.is_empty() {
            self.audio_codec = other.audio_codec;
        }
        if self.release_group.is_empty() {
            self.release_group = other.release_group;
        }
        if self.language.is_empty() {
            self.language = other.language;
        }
    }
}
