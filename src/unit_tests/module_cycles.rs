use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    ColonColon,
    Hash,
    Bang,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    Semi,
    Other,
}

fn tokenize_rust_without_comments_or_strings(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = Vec::new();

    while i < len {
        let b = bytes[i];

        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Skip line comments
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Skip nested block comments
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        // Skip raw string literals: r"...", r#"..."#, br"...", br#"..."#, cr"...", cr#"..."#
        let raw_start = if b == b'r' {
            Some(i + 1)
        } else if (b == b'b' || b == b'c') && i + 1 < len && bytes[i + 1] == b'r' {
            Some(i + 2)
        } else {
            None
        };
        if let Some(mut j) = raw_start {
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < len && bytes[j] == b'"' {
                j += 1;
                while j < len {
                    if bytes[j] == b'"' {
                        let mut k = j + 1;
                        let mut matched = 0usize;
                        while matched < hashes && k < len && bytes[k] == b'#' {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            j = k;
                            break;
                        }
                    }
                    j += 1;
                }
                i = j;
                tokens.push(Token::Other);
                continue;
            }
        }

        // Skip normal, byte, and C-string literals
        if b == b'"' || ((b == b'b' || b == b'c') && i + 1 < len && bytes[i + 1] == b'"') {
            i += if b == b'"' { 1 } else { 2 };
            while i < len {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            tokens.push(Token::Other);
            continue;
        }

        // Skip char literals (including multi-byte UTF-8) while leaving lifetimes untouched
        if b == b'\'' {
            if i + 2 < len && bytes[i + 1] == b'\\' {
                i += 2;
                while i < len && bytes[i] != b'\'' {
                    i += 1;
                }
                if i < len {
                    i += 1;
                }
                tokens.push(Token::Other);
                continue;
            }
            if let Some(ch) = src[i + 1..].chars().next() {
                let close_idx = i + 1 + ch.len_utf8();
                if close_idx < len && bytes[close_idx] == b'\'' {
                    i = close_idx + 1;
                    tokens.push(Token::Other);
                    continue;
                }
            }
            i += 1;
            tokens.push(Token::Other);
            continue;
        }

        // Identifiers
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(Token::Ident(src[start..i].to_string()));
            continue;
        }

        if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
            tokens.push(Token::ColonColon);
            i += 2;
            continue;
        }

        let tok = match b {
            b'#' => Token::Hash,
            b'!' => Token::Bang,
            b'[' => Token::LBracket,
            b']' => Token::RBracket,
            b'{' => Token::LBrace,
            b'}' => Token::RBrace,
            b'(' => Token::LParen,
            b')' => Token::RParen,
            b',' => Token::Comma,
            b';' => Token::Semi,
            _ => Token::Other,
        };
        tokens.push(tok);
        i += 1;
    }

    tokens
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CfgVal {
    False,
    True,
    Unknown,
}

fn split_top_level_comma(tokens: &[Token]) -> Vec<&[Token]> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        match tok {
            Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
            Token::RParen | Token::RBracket | Token::RBrace => depth = depth.saturating_sub(1),
            Token::Comma if depth == 0 => {
                if start < idx {
                    parts.push(&tokens[start..idx]);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start < tokens.len() {
        parts.push(&tokens[start..]);
    }
    parts
}

/// Evaluates a `#[cfg(...)]` predicate assuming `test = false` and all other predicates are
/// unknown. Returns `CfgVal::False` iff the item is guaranteed to be excluded in non-test builds.
fn eval_cfg_without_test(tokens: &[Token]) -> CfgVal {
    if tokens.is_empty() {
        return CfgVal::Unknown;
    }
    if tokens.len() == 1 {
        return if matches!(&tokens[0], Token::Ident(name) if name == "test") {
            CfgVal::False
        } else {
            CfgVal::Unknown
        };
    }
    if let (Some(Token::Ident(op)), Some(Token::LParen), Some(Token::RParen)) =
        (tokens.first(), tokens.get(1), tokens.last())
    {
        let inner = &tokens[2..tokens.len() - 1];
        match op.as_str() {
            "not" => match eval_cfg_without_test(inner) {
                CfgVal::False => CfgVal::True,
                CfgVal::True => CfgVal::False,
                CfgVal::Unknown => CfgVal::Unknown,
            },
            "all" => {
                let parts = split_top_level_comma(inner);
                if parts.is_empty() {
                    return CfgVal::True;
                }
                let mut all_true = true;
                for part in parts {
                    match eval_cfg_without_test(part) {
                        CfgVal::False => return CfgVal::False,
                        CfgVal::True => {}
                        CfgVal::Unknown => all_true = false,
                    }
                }
                if all_true {
                    CfgVal::True
                } else {
                    CfgVal::Unknown
                }
            }
            "any" => {
                let parts = split_top_level_comma(inner);
                if parts.is_empty() {
                    return CfgVal::False;
                }
                let mut all_false = true;
                for part in parts {
                    match eval_cfg_without_test(part) {
                        CfgVal::True => return CfgVal::True,
                        CfgVal::False => {}
                        CfgVal::Unknown => all_false = false,
                    }
                }
                if all_false {
                    CfgVal::False
                } else {
                    CfgVal::Unknown
                }
            }
            _ => CfgVal::Unknown,
        }
    } else {
        CfgVal::Unknown
    }
}

fn is_cfg_test_attribute_inner(tokens: &[Token], hash_idx: usize) -> Option<(usize, bool)> {
    if tokens.get(hash_idx) != Some(&Token::Hash) {
        return None;
    }
    let (is_inner, open_bracket) = if tokens.get(hash_idx + 1) == Some(&Token::LBracket) {
        (false, hash_idx + 1)
    } else if tokens.get(hash_idx + 1) == Some(&Token::Bang)
        && tokens.get(hash_idx + 2) == Some(&Token::LBracket)
    {
        (true, hash_idx + 2)
    } else {
        return None;
    };
    let mut depth = 1usize;
    let mut j = open_bracket + 1;
    while j < tokens.len() && depth > 0 {
        match tokens[j] {
            Token::LBracket => depth += 1,
            Token::RBracket => depth -= 1,
            _ => {}
        }
        j += 1;
    }
    if depth != 0 {
        return None;
    }
    let attr_slice = &tokens[open_bracket + 1..j - 1];
    // Match `#[cfg(test)]` / `#![cfg(test)]` and composite test-only predicates such as
    // `#[cfg(all(test, unix))]`, while keeping `#[cfg(not(test))]` and `#[cfg(any(test, unix))]`
    // treated as production.
    let is_cfg_test = attr_slice.len() >= 4
        && matches!(attr_slice.first(), Some(Token::Ident(name)) if name == "cfg")
        && attr_slice.get(1) == Some(&Token::LParen)
        && attr_slice.last() == Some(&Token::RParen)
        && eval_cfg_without_test(&attr_slice[2..attr_slice.len() - 1]) == CfgVal::False;
    if is_cfg_test {
        Some((j, is_inner))
    } else {
        None
    }
}

fn skip_annotated_item(tokens: &[Token], mut idx: usize) -> usize {
    // Skip any stacked attributes following `#[cfg(test)]`
    while idx + 1 < tokens.len() && tokens[idx] == Token::Hash && tokens[idx + 1] == Token::LBracket
    {
        let mut depth = 1usize;
        idx += 2;
        while idx < tokens.len() && depth > 0 {
            match tokens[idx] {
                Token::LBracket => depth += 1,
                Token::RBracket => depth -= 1,
                _ => {}
            }
            idx += 1;
        }
    }

    while idx < tokens.len() {
        match tokens[idx] {
            Token::Semi => return idx + 1,
            Token::LBrace => {
                let mut depth = 1usize;
                idx += 1;
                while idx < tokens.len() && depth > 0 {
                    match tokens[idx] {
                        Token::LBrace => depth += 1,
                        Token::RBrace => depth -= 1,
                        _ => {}
                    }
                    idx += 1;
                }
                return idx;
            }
            _ => idx += 1,
        }
    }
    idx
}

fn extract_crate_deps_from_source(src: &str, known_modules: &BTreeSet<String>) -> BTreeSet<String> {
    let tokens = tokenize_rust_without_comments_or_strings(src);
    let mut deps = BTreeSet::new();
    let mut i = 0;
    let mut brace_depth = 0usize;

    while i < tokens.len() {
        if let Some((after_attr, is_inner)) = is_cfg_test_attribute_inner(&tokens, i) {
            if is_inner {
                if brace_depth == 0 {
                    // File-level `#![cfg(test)]` excludes the entire file from production builds.
                    return deps;
                }
                // Module/block-level `#![cfg(test)]` excludes the remainder of the current block.
                let mut depth = 1usize;
                let mut j = after_attr;
                while j < tokens.len() && depth > 0 {
                    match tokens[j] {
                        Token::LBrace => depth += 1,
                        Token::RBrace => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                brace_depth = brace_depth.saturating_sub(1);
                i = j;
                continue;
            }
            i = skip_annotated_item(&tokens, after_attr);
            continue;
        }

        match tokens[i] {
            Token::LBrace => brace_depth += 1,
            Token::RBrace => brace_depth = brace_depth.saturating_sub(1),
            _ => {}
        }

        if matches!(&tokens[i], Token::Ident(name) if name == "crate" || name == "strmflow")
            && tokens.get(i + 1) == Some(&Token::ColonColon)
        {
            match tokens.get(i + 2) {
                Some(Token::Ident(name)) => {
                    if known_modules.contains(name) {
                        deps.insert(name.clone());
                    }
                    i += 3;
                    continue;
                }
                Some(Token::LBrace) => {
                    let mut depth = 1usize;
                    let mut expect_root_ident = true;
                    let mut j = i + 3;
                    while j < tokens.len() && depth > 0 {
                        match &tokens[j] {
                            Token::LBrace => {
                                depth += 1;
                                expect_root_ident = false;
                            }
                            Token::RBrace => {
                                depth -= 1;
                            }
                            Token::Comma if depth == 1 => {
                                expect_root_ident = true;
                            }
                            Token::Ident(name) if depth == 1 && expect_root_ident => {
                                if known_modules.contains(name) {
                                    deps.insert(name.clone());
                                }
                                expect_root_ident = false;
                            }
                            _ if depth == 1 => {
                                expect_root_ident = false;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
                _ => {}
            }
        }
        i += 1;
    }

    deps
}

fn discover_top_level_modules(src_dir: &Path) -> BTreeSet<String> {
    let mut modules = BTreeSet::new();
    let entries = fs::read_dir(src_dir).expect("read src/ directory");
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name != "unit_tests" && name != "tests" {
                modules.insert(name.to_string());
            }
        } else if let Some(stem) = name.strip_suffix(".rs") {
            if !matches!(stem, "lib" | "main" | "tests") && !stem.ends_with("_tests") {
                modules.insert(stem.to_string());
            }
        }
    }
    modules
}

fn is_test_source_file(rel_path: &Path) -> bool {
    for comp in rel_path.components() {
        if let Some(s) = comp.as_os_str().to_str() {
            if s == "unit_tests" || s == "tests" {
                return true;
            }
        }
    }
    if let Some(file_name) = rel_path.file_name().and_then(|n| n.to_str()) {
        if file_name == "tests.rs"
            || file_name == "test_support.rs"
            || file_name == "test_helpers.rs"
            || file_name == "test_harness.rs"
            || file_name == "testing.rs"
            || file_name.ends_with("_tests.rs")
            || (file_name.starts_with("tests_") && file_name.ends_with(".rs"))
        {
            return true;
        }
    }
    false
}

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = fs::read_dir(dir).expect("read directory");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn build_module_graph(src_dir: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let known_modules = discover_top_level_modules(src_dir);
    let mut graph: BTreeMap<String, BTreeSet<String>> = known_modules
        .iter()
        .map(|m| (m.clone(), BTreeSet::new()))
        .collect();

    let mut files = Vec::new();
    collect_rs_files(src_dir, &mut files);
    files.sort();

    for file in files {
        let rel = file
            .strip_prefix(src_dir)
            .expect("relative path under src/");
        if is_test_source_file(rel) {
            continue;
        }
        let Some(first) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
            continue;
        };
        let source_mod = first.strip_suffix(".rs").unwrap_or(first);
        if !known_modules.contains(source_mod) {
            continue;
        }
        let content = fs::read_to_string(&file).expect("read rust source file");
        let deps = extract_crate_deps_from_source(&content, &known_modules);
        let entry = graph.entry(source_mod.to_string()).or_default();
        for dep in deps {
            if dep != source_mod {
                entry.insert(dep);
            }
        }
    }

    graph
}

fn find_dependency_cycles(graph: &BTreeMap<String, BTreeSet<String>>) -> Vec<Vec<String>> {
    struct TarjanState<'a> {
        graph: &'a BTreeMap<String, BTreeSet<String>>,
        index: usize,
        indices: BTreeMap<&'a str, usize>,
        lowlink: BTreeMap<&'a str, usize>,
        on_stack: BTreeSet<&'a str>,
        stack: Vec<&'a str>,
        cycles: Vec<Vec<String>>,
    }

    impl<'a> TarjanState<'a> {
        fn strongconnect(&mut self, v: &'a str) {
            self.indices.insert(v, self.index);
            self.lowlink.insert(v, self.index);
            self.index += 1;
            self.stack.push(v);
            self.on_stack.insert(v);

            if let Some(neighbors) = self.graph.get(v) {
                for w in neighbors {
                    let w_str = w.as_str();
                    if !self.indices.contains_key(w_str) {
                        self.strongconnect(w_str);
                        let low_w = self.lowlink[w_str];
                        let low_v = self.lowlink[v];
                        self.lowlink.insert(v, low_v.min(low_w));
                    } else if self.on_stack.contains(w_str) {
                        let idx_w = self.indices[w_str];
                        let low_v = self.lowlink[v];
                        self.lowlink.insert(v, low_v.min(idx_w));
                    }
                }
            }

            if self.lowlink[v] == self.indices[v] {
                let mut component = Vec::new();
                while let Some(w) = self.stack.pop() {
                    self.on_stack.remove(w);
                    component.push(w.to_string());
                    if w == v {
                        break;
                    }
                }
                let is_self_loop =
                    component.len() == 1 && self.graph.get(v).is_some_and(|deps| deps.contains(v));
                if component.len() > 1 || is_self_loop {
                    component.sort();
                    self.cycles.push(component);
                }
            }
        }
    }

    let mut nodes: BTreeSet<&str> = BTreeSet::new();
    for (k, deps) in graph {
        nodes.insert(k.as_str());
        for d in deps {
            nodes.insert(d.as_str());
        }
    }

    let mut state = TarjanState {
        graph,
        index: 0,
        indices: BTreeMap::new(),
        lowlink: BTreeMap::new(),
        on_stack: BTreeSet::new(),
        stack: Vec::new(),
        cycles: Vec::new(),
    };

    for node in nodes {
        if !state.indices.contains_key(node) {
            state.strongconnect(node);
        }
    }

    state.cycles.sort();
    state.cycles
}

#[test]
fn test_no_top_level_module_cycles() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let graph = build_module_graph(&src_dir);
    let cycles = find_dependency_cycles(&graph);

    assert!(
        cycles.is_empty(),
        "found dependency cycles between top-level non-test modules: {:?}",
        cycles
    );

    // Verify all current top-level backend modules are discovered and tracked.
    for expected_mod in [
        "api",
        "app",
        "cli",
        "cloud_source",
        "cron_expr",
        "db",
        "drive_role",
        "engine",
        "filemanager",
        "gdrive",
        "integrations",
        "job_control",
        "logging",
        "media_catalog",
        "metadata",
        "metadata_transfer",
        "metrics",
        "models",
        "outbound",
        "path_confinement",
        "path_utils",
        "sa_provision",
        "strm",
        "updater",
        "workflow",
    ] {
        assert!(
            graph.contains_key(expected_mod),
            "expected top-level module '{}' to be discovered in module graph",
            expected_mod
        );
    }

    // Verify binary entry module `app` tracks its `strmflow::` dependencies and is never imported by lib modules.
    for required_dep in ["api", "cli", "db", "engine", "logging"] {
        assert!(
            graph["app"].contains(required_dep),
            "binary entry module 'app' should track dependency on '{}' (deps: {:?})",
            required_dep,
            graph["app"]
        );
    }
    for (src_mod, deps) in &graph {
        if src_mod != "app" {
            assert!(
                !deps.contains("app"),
                "library module '{}' must not depend on binary module 'app' (deps: {:?})",
                src_mod,
                deps
            );
        }
    }

    // Verify all previously cyclic edges remain broken
    for src_mod in ["db", "engine", "integrations", "strm"] {
        assert!(
            !graph[src_mod].contains("filemanager"),
            "module '{}' must not depend on 'filemanager' (deps: {:?})",
            src_mod,
            graph[src_mod]
        );
    }
    for target in ["gdrive", "updater", "engine"] {
        assert!(
            !graph["metrics"].contains(target),
            "module 'metrics' must not depend on '{}' (deps: {:?})",
            target,
            graph["metrics"]
        );
    }
    for target in [
        "api",
        "app",
        "db",
        "engine",
        "filemanager",
        "path_confinement",
        "strm",
        "workflow",
    ] {
        assert!(
            !graph["path_utils"].contains(target),
            "module 'path_utils' must not depend on '{}' (deps: {:?})",
            target,
            graph["path_utils"]
        );
    }
    let expected_path_confinement_deps: BTreeSet<String> = ["models", "path_utils"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(
        graph["path_confinement"], expected_path_confinement_deps,
        "module 'path_confinement' should only depend on 'models' and 'path_utils' (deps: {:?})",
        graph["path_confinement"]
    );

    // Verify pure leaf modules have zero internal crate dependencies.
    for leaf in [
        "cron_expr",
        "drive_role",
        "job_control",
        "metrics",
        "models",
        "outbound",
    ] {
        assert!(
            graph[leaf].is_empty(),
            "leaf module '{}' must not depend on any internal crate module (deps: {:?})",
            leaf,
            graph[leaf]
        );
    }

    // Verify cli stays decoupled from server/engine/storage layers (only logging).
    let expected_cli_deps: BTreeSet<String> = ["logging".to_string()].into_iter().collect();
    assert_eq!(
        graph["cli"], expected_cli_deps,
        "module 'cli' should only depend on 'logging' (deps: {:?})",
        graph["cli"]
    );

    // Verify engine stays decoupled from workflow (wired via lib.rs event sink) and api.
    for forbidden in ["workflow", "api"] {
        assert!(
            !graph["engine"].contains(forbidden),
            "module 'engine' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["engine"]
        );
    }

    // Verify low-level persistence and transport/format layers do not depend on upper layers.
    for forbidden in [
        "api",
        "engine",
        "filemanager",
        "gdrive",
        "integrations",
        "workflow",
    ] {
        assert!(
            !graph["db"].contains(forbidden),
            "module 'db' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["db"]
        );
    }
    for layer in ["gdrive", "integrations", "strm"] {
        for forbidden in ["api", "engine", "filemanager", "workflow"] {
            assert!(
                !graph[layer].contains(forbidden),
                "module '{}' must not depend on '{}' (deps: {:?})",
                layer,
                forbidden,
                graph[layer]
            );
        }
    }

    // Verify logging and updater stay decoupled from server/engine/storage/workflow layers.
    for layer in ["logging", "updater"] {
        for forbidden in [
            "api",
            "db",
            "engine",
            "filemanager",
            "gdrive",
            "integrations",
            "workflow",
        ] {
            assert!(
                !graph[layer].contains(forbidden),
                "module '{}' must not depend on '{}' (deps: {:?})",
                layer,
                forbidden,
                graph[layer]
            );
        }
    }

    // Verify newer subsystems respect layered boundaries.
    for forbidden in [
        "api",
        "app",
        "db",
        "engine",
        "filemanager",
        "media_catalog",
        "metadata",
        "metadata_transfer",
        "workflow",
    ] {
        assert!(
            !graph["cloud_source"].contains(forbidden),
            "module 'cloud_source' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["cloud_source"]
        );
    }
    for forbidden in [
        "api",
        "app",
        "db",
        "engine",
        "filemanager",
        "gdrive",
        "integrations",
        "media_catalog",
        "workflow",
    ] {
        assert!(
            !graph["metadata"].contains(forbidden),
            "module 'metadata' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["metadata"]
        );
    }
    for forbidden in [
        "api",
        "app",
        "engine",
        "filemanager",
        "media_catalog",
        "workflow",
    ] {
        assert!(
            !graph["metadata_transfer"].contains(forbidden),
            "module 'metadata_transfer' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["metadata_transfer"]
        );
    }
    for forbidden in ["api", "app", "workflow"] {
        assert!(
            !graph["media_catalog"].contains(forbidden),
            "module 'media_catalog' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["media_catalog"]
        );
    }
}

#[test]
fn test_cycle_detector_catches_synthetic_mutual_cycle_and_ignores_tests_and_comments() {
    let known: BTreeSet<String> = ["alpha", "beta", "gamma", "delta"]
        .into_iter()
        .map(String::from)
        .collect();

    let alpha_src = r#"
        use crate::beta::helper;
        // crate::gamma::in_comment();
        const EXAMPLE: &str = "crate::gamma::in_string()";

        #[cfg(test)]
        mod tests {
            use crate::gamma::only_in_tests;
        }

        #[cfg(all(test, unix))]
        mod unix_tests {
            use crate::gamma::only_in_unix_tests;
        }

        #[cfg(all(windows, test))]
        fn windows_test_helper() {
            let _ = crate::gamma::only_in_windows_tests();
        }

        #[cfg(not(test))]
        fn prod_only() {
            let _ = crate::delta::prod_call();
        }
    "#;
    let beta_src = r#"
        use crate::{alpha::run, self};
    "#;
    let gamma_src = r#"
        pub fn run() {
            let _ = crate::alpha::value();
        }
    "#;
    let delta_src = "";

    let mut graph = BTreeMap::new();
    graph.insert(
        "alpha".to_string(),
        extract_crate_deps_from_source(alpha_src, &known),
    );
    graph.insert(
        "beta".to_string(),
        extract_crate_deps_from_source(beta_src, &known),
    );
    graph.insert(
        "gamma".to_string(),
        extract_crate_deps_from_source(gamma_src, &known),
    );
    graph.insert(
        "delta".to_string(),
        extract_crate_deps_from_source(delta_src, &known),
    );

    assert!(
        !graph["alpha"].contains("gamma"),
        "comments, string literals, and #[cfg(test)] / #[cfg(all(test, ...))] blocks must be ignored"
    );
    assert!(
        graph["alpha"].contains("delta"),
        "#[cfg(not(test))] blocks must still be treated as production code"
    );
    assert_eq!(
        find_dependency_cycles(&graph),
        vec![vec!["alpha".to_string(), "beta".to_string()]]
    );
}

#[test]
fn test_cycle_detector_catches_synthetic_three_node_cycle() {
    let known: BTreeSet<String> = ["alpha", "beta", "gamma", "leaf"]
        .into_iter()
        .map(String::from)
        .collect();

    let alpha_src = "use crate::beta::step_b; use crate::leaf::util;";
    let beta_src = "use crate::gamma::step_c;";
    let gamma_src = "use crate::alpha::step_a;";
    let leaf_src = "";

    let mut graph = BTreeMap::new();
    graph.insert(
        "alpha".to_string(),
        extract_crate_deps_from_source(alpha_src, &known),
    );
    graph.insert(
        "beta".to_string(),
        extract_crate_deps_from_source(beta_src, &known),
    );
    graph.insert(
        "gamma".to_string(),
        extract_crate_deps_from_source(gamma_src, &known),
    );
    graph.insert(
        "leaf".to_string(),
        extract_crate_deps_from_source(leaf_src, &known),
    );

    assert_eq!(
        find_dependency_cycles(&graph),
        vec![vec![
            "alpha".to_string(),
            "beta".to_string(),
            "gamma".to_string()
        ]]
    );
}

#[test]
fn test_is_test_source_file_excludes_test_helpers_and_keeps_production() {
    for test_file in [
        "api/test_support.rs",
        "db/test_helpers.rs",
        "engine/task_apply/test_harness.rs",
        "gdrive/testing.rs",
        "workflow/nodes/tests_drive.rs",
        "workflow/nodes/tests_integrations.rs",
        "filemanager/security/tests.rs",
        "unit_tests/module_cycles.rs",
        "engine/foo_tests.rs",
    ] {
        assert!(
            is_test_source_file(Path::new(test_file)),
            "expected '{}' to be excluded as a test-only source file",
            test_file
        );
    }

    for prod_file in [
        "api/mod.rs",
        "db/mod.rs",
        "workflow/nodes/mod.rs",
        "path_confinement/policy.rs",
    ] {
        assert!(
            !is_test_source_file(Path::new(prod_file)),
            "expected '{}' to be scanned as a production source file",
            prod_file
        );
    }
}

#[test]
fn test_eval_cfg_without_test_and_tokenizer_edge_cases() {
    let known: BTreeSet<String> = ["alpha", "beta", "gamma", "delta", "epsilon"]
        .into_iter()
        .map(String::from)
        .collect();

    // Verify nested block comments, raw strings, escaped strings, char literals, lifetimes,
    // grouped crate imports, and composite #[cfg(...)] predicates.
    let src = r####"
        /* outer comment /* nested comment */ crate::alpha::ignored_in_block_comment(); */
        const RAW_ONE: &str = r#"crate::alpha::ignored_in_raw_string()"#;
        const RAW_BYTES: &[u8] = br"crate::alpha::ignored_in_raw_bytes()";
        const ESCAPED: &str = "\"crate::alpha::ignored_in_escaped_string()\"";
        const QUOTE_CHAR: char = '"';
        const ESC_CHAR: char = '\'';

        fn with_lifetime<'a>(x: &'a str) -> &'a str {
            let _ = crate::beta::used_after_lifetime();
            x
        }

        use crate::{gamma::first, delta::{nested_a, nested_b}, self};

        #[cfg(any(test, unix))]
        fn kept_as_production() {
            let _ = crate::epsilon::kept_for_unix();
        }

        #[cfg(any(test))]
        fn excluded_any_test() {
            let _ = crate::alpha::excluded_any();
        }

        #[cfg(all(test, not(windows)))]
        fn excluded_all_test() {
            let _ = crate::alpha::excluded_all();
        }

        #[cfg(not(not(test)))]
        fn excluded_double_negation() {
            let _ = crate::alpha::excluded_double_not();
        }
    "####;

    let deps = extract_crate_deps_from_source(src, &known);
    let expected: BTreeSet<String> = ["beta", "gamma", "delta", "epsilon"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(deps, expected);

    // Direct cfg evaluator boundary checks for empty all()/any().
    assert_eq!(
        eval_cfg_without_test(&tokenize_rust_without_comments_or_strings("all()")),
        CfgVal::True
    );
    assert_eq!(
        eval_cfg_without_test(&tokenize_rust_without_comments_or_strings("any()")),
        CfgVal::False
    );
    assert_eq!(
        eval_cfg_without_test(&tokenize_rust_without_comments_or_strings(
            "any(test, unix)"
        )),
        CfgVal::Unknown
    );
}

#[test]
fn test_cycle_detector_catches_self_loop_and_accepts_dag() {
    let mut self_loop_graph = BTreeMap::new();
    self_loop_graph.insert(
        "solo".to_string(),
        ["solo".to_string()].into_iter().collect(),
    );
    assert_eq!(
        find_dependency_cycles(&self_loop_graph),
        vec![vec!["solo".to_string()]]
    );

    let mut dag = BTreeMap::new();
    dag.insert(
        "top".to_string(),
        ["mid_a".to_string(), "mid_b".to_string()]
            .into_iter()
            .collect(),
    );
    dag.insert(
        "mid_a".to_string(),
        ["leaf".to_string()].into_iter().collect(),
    );
    dag.insert(
        "mid_b".to_string(),
        ["leaf".to_string()].into_iter().collect(),
    );
    dag.insert("leaf".to_string(), BTreeSet::new());
    assert!(find_dependency_cycles(&dag).is_empty());

    // Multiple disjoint cycles are both reported in deterministic sorted order.
    let mut multi = BTreeMap::new();
    multi.insert("a".to_string(), ["b".to_string()].into_iter().collect());
    multi.insert("b".to_string(), ["a".to_string()].into_iter().collect());
    multi.insert("c".to_string(), ["d".to_string()].into_iter().collect());
    multi.insert("d".to_string(), ["c".to_string()].into_iter().collect());
    assert_eq!(
        find_dependency_cycles(&multi),
        vec![
            vec!["a".to_string(), "b".to_string()],
            vec!["c".to_string(), "d".to_string()],
        ]
    );
}

#[test]
fn test_tokenizer_handles_utf8_char_literals_raw_c_strings_and_inner_cfg_test() {
    let known: BTreeSet<String> = ["alpha", "beta", "gamma"]
        .into_iter()
        .map(String::from)
        .collect();

    let src = r####"
        const CJK_CHAR: char = '中';
        const RAW_CSTR: &std::ffi::CStr = cr#"crate::alpha::ignored_in_raw_cstr()"#;

        mod inline_test_mod {
            #![cfg(test)]
            use crate::alpha::ignored_inside_inner_cfg_test;
        }

        pub fn prod() {
            let _ = crate::beta::kept();
        }
    "####;
    let deps = extract_crate_deps_from_source(src, &known);
    let expected: BTreeSet<String> = ["beta".to_string()].into_iter().collect();
    assert_eq!(deps, expected);

    // File-level `#![cfg(test)]` excludes all subsequent crate references.
    let file_level_test = r#"
        #![cfg(all(test, unix))]
        use crate::gamma::ignored_whole_file;
    "#;
    assert!(extract_crate_deps_from_source(file_level_test, &known).is_empty());
}

#[test]
fn test_extractor_handles_multiline_nested_groups_aliases_c_strings_and_bin_crate_imports() {
    let known: BTreeSet<String> = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"]
        .into_iter()
        .map(String::from)
        .collect();

    let src = r#"
        const CSTR: &std::ffi::CStr = c"crate::zeta::ignored_in_cstr()";

        use crate::{
            self as root,
            alpha::{
                deep::{
                    leaf_a,
                    leaf_b,
                },
                sibling,
            },
            beta as beta_alias,
        };

        use strmflow::{
            gamma::service,
            delta::{nested_x, nested_y},
        };

        #[cfg(test)]
        use crate::{
            zeta::test_only_a,
            zeta::test_only_b,
        };

        pub fn call_multiline() {
            let _ = strmflow
                ::
                epsilon
                ::
                run();
        }
    "#;

    let deps = extract_crate_deps_from_source(src, &known);
    let expected: BTreeSet<String> = ["alpha", "beta", "gamma", "delta", "epsilon"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(deps, expected);
}
