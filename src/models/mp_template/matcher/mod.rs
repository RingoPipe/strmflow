mod anchor;
mod normalize;
mod parse;
mod template_match;

#[allow(unused_imports)]
pub(super) use anchor::try_anchor_guided_template;
pub use parse::{parse_media_specs_with_templates, MpTemplateParseResult};
#[allow(unused_imports)]
pub(super) use template_match::try_apply_template;
