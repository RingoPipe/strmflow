use crate::models::{PathRule, RegexMappingRule};
use regex::Regex;
use std::borrow::Cow;

use super::normalize::{apply_normalized_prefix_rule, normalize_prefix};

pub(in crate::integrations) struct CompiledRegexRule {
    regex: Regex,
    replacement: String,
}

pub(in crate::integrations) struct CompiledPrefixRule {
    from_prefix: String,
    to_prefix: String,
}

pub(in crate::integrations) struct CompiledPathMappings {
    regex_rules: Vec<CompiledRegexRule>,
    prefix_rules: Vec<CompiledPrefixRule>,
}

pub(in crate::integrations) fn compile_regex_rules(
    rules: &[RegexMappingRule],
) -> Vec<CompiledRegexRule> {
    let mut compiled = Vec::with_capacity(rules.len());
    for r in rules {
        let pat = r.regex.trim();
        if pat.is_empty() {
            continue;
        }
        if let Ok(regex) = Regex::new(pat) {
            compiled.push(CompiledRegexRule {
                regex,
                replacement: r.replacement.clone(),
            });
        }
    }
    compiled
}

pub(in crate::integrations) fn compile_prefix_rules(rules: &[PathRule]) -> Vec<CompiledPrefixRule> {
    let mut compiled = Vec::with_capacity(rules.len());
    for r in rules {
        let from_prefix = normalize_prefix(&r.from_prefix);
        if from_prefix.is_empty() {
            continue;
        }
        let to_prefix = normalize_prefix(&r.to_prefix);
        compiled.push(CompiledPrefixRule {
            from_prefix,
            to_prefix,
        });
    }
    compiled
}

fn apply_compiled_regex_rules_in_place(
    cur: &mut String,
    matched: &mut bool,
    rules: &[CompiledRegexRule],
) {
    for rule in rules {
        if let Cow::Owned(replaced) = rule.regex.replace_all(cur, rule.replacement.as_str()) {
            *cur = replaced;
            *matched = true;
        }
    }
}

impl CompiledPathMappings {
    pub(in crate::integrations) fn compile(
        regex_rules: &[RegexMappingRule],
        prefix_rules: &[PathRule],
    ) -> Self {
        Self {
            regex_rules: compile_regex_rules(regex_rules),
            prefix_rules: compile_prefix_rules(prefix_rules),
        }
    }

    pub(in crate::integrations) fn apply(
        &self,
        input: &str,
        shared_regex: &[CompiledRegexRule],
    ) -> (String, bool) {
        let mut cur = input.replace('\\', "/");
        let mut matched = false;

        apply_compiled_regex_rules_in_place(&mut cur, &mut matched, shared_regex);

        if !self.regex_rules.is_empty() {
            if cur.contains('\\') {
                cur = cur.replace('\\', "/");
            }
            apply_compiled_regex_rules_in_place(&mut cur, &mut matched, &self.regex_rules);
        }

        // Normalize backslashes emitted by regex replacements before prefix matching.
        if cur.contains('\\') {
            cur = cur.replace('\\', "/");
        }
        for rule in &self.prefix_rules {
            if let Some(mapped) =
                apply_normalized_prefix_rule(&cur, &rule.from_prefix, &rule.to_prefix)
            {
                if mapped != cur {
                    matched = true;
                }
                return (mapped, matched);
            }
        }

        (cur, matched)
    }
}

pub(in crate::integrations) fn apply_prefix_rules(input: &str, rules: &[PathRule]) -> String {
    let norm = input.replace('\\', "/");
    for r in rules {
        let from = normalize_prefix(&r.from_prefix);
        if from.is_empty() {
            continue;
        }
        let to = normalize_prefix(&r.to_prefix);
        if let Some(mapped) = apply_normalized_prefix_rule(&norm, &from, &to) {
            return mapped;
        }
    }
    norm
}

/// Reverse-maps an Emby-side path back to a local path using the longest matching `to_prefix`.
pub(crate) fn reverse_apply_prefix_rules_with_score(
    input: &str,
    rules: &[PathRule],
) -> Option<(usize, String)> {
    let norm = input.replace('\\', "/");
    let mut best: Option<(usize, String)> = None;
    for r in rules {
        let to = normalize_prefix(&r.to_prefix);
        let from = normalize_prefix(&r.from_prefix);
        if to.is_empty() || from.is_empty() {
            continue;
        }
        if let Some(mapped) = apply_normalized_prefix_rule(&norm, &to, &from) {
            let score = to.len();
            if best
                .as_ref()
                .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((score, mapped));
            }
        }
    }
    best
}

pub(in crate::integrations) fn apply_regex_rules(
    input: &str,
    rules: &[RegexMappingRule],
) -> (String, bool) {
    let mut cur = input.replace('\\', "/");
    let mut matched = false;
    for r in rules {
        let pat = r.regex.trim();
        if pat.is_empty() {
            continue;
        }
        if let Ok(re) = Regex::new(pat) {
            if let Cow::Owned(replaced) = re.replace_all(&cur, r.replacement.as_str()) {
                cur = replaced;
                matched = true;
            }
        }
    }
    (cur, matched)
}

pub(in crate::integrations) fn apply_combined_mappings(
    input: &str,
    shared_regex: &[RegexMappingRule],
    own_regex: &[RegexMappingRule],
    prefix_rules: &[PathRule],
) -> (String, bool) {
    let (s1, m1) = apply_regex_rules(input, shared_regex);
    let (s2, m2) = apply_regex_rules(&s1, own_regex);
    let s3 = apply_prefix_rules(&s2, prefix_rules);
    let m3 = s3 != s2;
    (s3, m1 || m2 || m3)
}
