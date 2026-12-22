use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::ParsedMediaSpecs;

#[derive(Debug, Clone, Default)]
pub(crate) struct SpecsConsensus {
    specs: ParsedMediaSpecs,
    resolution_conflict: bool,
    source_conflict: bool,
    video_codec_conflict: bool,
    hdr_range_conflict: bool,
    bit_depth_conflict: bool,
    audio_codec_conflict: bool,
    release_group_conflict: bool,
    language_conflict: bool,
}

impl SpecsConsensus {
    fn fold_field(slot: &mut String, conflict: &mut bool, incoming: &str) {
        let val = incoming.trim();
        if val.is_empty() || *conflict {
            return;
        }
        if slot.is_empty() {
            *slot = val.to_string();
        } else if !slot.eq_ignore_ascii_case(val) {
            slot.clear();
            *conflict = true;
        }
    }

    pub(crate) fn fold(&mut self, incoming: &ParsedMediaSpecs) {
        Self::fold_field(
            &mut self.specs.resolution,
            &mut self.resolution_conflict,
            &incoming.resolution,
        );
        Self::fold_field(
            &mut self.specs.source,
            &mut self.source_conflict,
            &incoming.source,
        );
        Self::fold_field(
            &mut self.specs.video_codec,
            &mut self.video_codec_conflict,
            &incoming.video_codec,
        );
        Self::fold_field(
            &mut self.specs.hdr_range,
            &mut self.hdr_range_conflict,
            &incoming.hdr_range,
        );
        Self::fold_field(
            &mut self.specs.bit_depth,
            &mut self.bit_depth_conflict,
            &incoming.bit_depth,
        );
        Self::fold_field(
            &mut self.specs.audio_codec,
            &mut self.audio_codec_conflict,
            &incoming.audio_codec,
        );
        Self::fold_field(
            &mut self.specs.release_group,
            &mut self.release_group_conflict,
            &incoming.release_group,
        );
        Self::fold_field(
            &mut self.specs.language,
            &mut self.language_conflict,
            &incoming.language,
        );
    }

    pub(crate) fn resolved_specs(&self) -> ParsedMediaSpecs {
        let mut out = self.specs.clone();
        self.apply_conflicts_to(&mut out);
        out
    }

    pub(crate) fn apply_conflicts_to(&self, specs: &mut ParsedMediaSpecs) {
        if self.resolution_conflict {
            specs.resolution.clear();
            specs.source.clear();
            specs.video_codec.clear();
            specs.hdr_range.clear();
            specs.bit_depth.clear();
            specs.audio_codec.clear();
        } else {
            if self.source_conflict {
                specs.source.clear();
            }
            if self.video_codec_conflict {
                specs.video_codec.clear();
            }
            if self.hdr_range_conflict {
                specs.hdr_range.clear();
            }
            if self.bit_depth_conflict {
                specs.bit_depth.clear();
            }
            if self.audio_codec_conflict {
                specs.audio_codec.clear();
            }
        }
        if self.release_group_conflict {
            specs.release_group.clear();
        }
        if self.language_conflict {
            specs.language.clear();
        }
    }

    pub(crate) fn has_resolution_conflict(&self) -> bool {
        self.resolution_conflict
    }

    pub(crate) fn has_release_group_conflict(&self) -> bool {
        self.release_group_conflict
    }

    pub(crate) fn has_any_conflict(&self) -> bool {
        self.resolution_conflict
            || self.source_conflict
            || self.video_codec_conflict
            || self.hdr_range_conflict
            || self.bit_depth_conflict
            || self.audio_codec_conflict
            || self.release_group_conflict
            || self.language_conflict
    }
}

pub(crate) fn specs_from_card(card: &EmbyMediaNotifyCard) -> ParsedMediaSpecs {
    ParsedMediaSpecs {
        resolution: card.resolution.clone(),
        source: card.media_source.clone(),
        video_codec: card.video_codec.clone(),
        hdr_range: card.hdr_range.clone(),
        bit_depth: card.bit_depth.clone(),
        audio_codec: card.audio_codec.clone(),
        release_group: card.release_group.clone(),
        language: card.language.clone(),
    }
}

pub(crate) fn apply_specs_to_card(card: &mut EmbyMediaNotifyCard, specs: ParsedMediaSpecs) {
    card.resolution = specs.resolution;
    card.media_source = specs.source;
    card.video_codec = specs.video_codec;
    card.hdr_range = specs.hdr_range;
    card.bit_depth = specs.bit_depth;
    card.audio_codec = specs.audio_codec;
    card.release_group = specs.release_group;
    card.language = specs.language;
}
