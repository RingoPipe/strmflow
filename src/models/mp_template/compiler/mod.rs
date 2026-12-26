mod emit;
mod patterns;

use super::ast::{extract_filename_template, parse_template_nodes};
use super::cache::{
    template_regex_cache, CacheLookup, TemplateRegexCache, MAX_COMPILED_REGEX_BYTES,
    MAX_TEMPLATE_LEN,
};
use emit::emit_nodes;
use parking_lot::Mutex;
use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::Arc;

fn compile_filename_template_uncached(filename_tpl: &str) -> Option<Arc<Regex>> {
    let nodes = parse_template_nodes(filename_tpl);
    if nodes.is_empty() {
        return None;
    }
    let mut group_counts = HashMap::new();
    let mut pattern = String::from("^");
    let mut last_char = None;
    emit_nodes(
        &nodes,
        &mut group_counts,
        &mut pattern,
        &mut last_char,
        false,
    );
    pattern.push('$');

    RegexBuilder::new(&pattern)
        .size_limit(MAX_COMPILED_REGEX_BYTES)
        .build()
        .ok()
        .map(Arc::new)
}

pub(super) fn compile_filename_template_with_cache(
    cache: &Mutex<TemplateRegexCache>,
    raw: &str,
) -> Option<Arc<Regex>> {
    let filename_tpl = extract_filename_template(raw);
    if filename_tpl.is_empty() || filename_tpl.len() > MAX_TEMPLATE_LEN {
        return None;
    }
    let lookup = cache.lock().get(&filename_tpl);
    if let CacheLookup::Hit(cached) = lookup {
        return cached;
    }
    // Compile outside the cache lock so concurrent workers do not block each other.
    let compiled = compile_filename_template_uncached(&filename_tpl);
    cache.lock().insert(filename_tpl, compiled)
}

pub(super) fn compile_filename_template(raw: &str) -> Option<Arc<Regex>> {
    compile_filename_template_with_cache(template_regex_cache(), raw)
}
