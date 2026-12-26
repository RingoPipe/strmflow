use super::extract::extract_filename_template;
use super::nodes::TemplateNode;
use super::parse::parse_template_nodes;

pub(in super::super) fn canonical_var_key(raw: &str) -> Option<&'static str> {
    let norm: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "title" | "entitle" | "originaltitle" | "originalname" | "name" => Some("title"),
        "year" => Some("year"),
        "seasonepisode" => Some("season_episode"),
        "season" | "seasonfmt" | "seasonyear" => Some("season"),
        "episode" | "episodefmt" => Some("episode"),
        "episodetitle" => Some("episode_title"),
        "videoformat" | "pix" | "resourcepix" | "resolution" => Some("video_format"),
        "resourcetype" | "edition" | "source" | "websource" => Some("resource_type"),
        "videocodec" | "videoencode" => Some("video_codec"),
        "audiocodec" | "audioencode" => Some("audio_codec"),
        "effect" | "resourceeffect" | "hdr" | "bitdepth" => Some("effect"),
        "releasegroup" | "resourceteam" | "group" | "team" => Some("release_group"),
        "language" | "lang" | "subtitle" => Some("language"),
        "customization" | "custom" => Some("customization"),
        "part" | "tmdbid" | "imdbid" | "fileext" | "framerate" | "fps" | "version"
        | "mediatype" => Some("ignored"),
        _ => None,
    }
}

fn nodes_mention_var(nodes: &[TemplateNode], expected: &str) -> bool {
    nodes.iter().any(|n| match n {
        TemplateNode::Var(raw) => canonical_var_key(raw) == Some(expected),
        TemplateNode::Conditional { branches, .. } => {
            branches.iter().any(|b| nodes_mention_var(b, expected))
        }
        TemplateNode::Literal(_) => false,
    })
}

pub(in super::super) fn template_mentions_var(template: &str, expected: &str) -> bool {
    let filename_tpl = extract_filename_template(template);
    if filename_tpl.is_empty() {
        return false;
    }
    nodes_mention_var(&parse_template_nodes(&filename_tpl), expected)
}
