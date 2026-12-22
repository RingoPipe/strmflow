use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    ColonColon,
    Hash,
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

        // Skip raw string literals: r"...", r#"..."#, br"...", br#"..."#
        let raw_start = if b == b'r' {
            Some(i + 1)
        } else if b == b'b' && i + 1 < len && bytes[i + 1] == b'r' {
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

        // Skip normal and byte string literals
        if b == b'"' || (b == b'b' && i + 1 < len && bytes[i + 1] == b'"') {
            i += if b == b'b' { 2 } else { 1 };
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

        // Skip char literals while leaving lifetimes untouched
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
            } else if i + 2 < len && bytes[i + 2] == b'\'' {
                i += 3;
                tokens.push(Token::Other);
                continue;
            } else {
                i += 1;
                tokens.push(Token::Other);
                continue;
            }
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

fn is_cfg_test_attribute(tokens: &[Token], hash_idx: usize) -> Option<usize> {
    if tokens.get(hash_idx) != Some(&Token::Hash)
        || tokens.get(hash_idx + 1) != Some(&Token::LBracket)
    {
        return None;
    }
    let mut depth = 1usize;
    let mut j = hash_idx + 2;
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
    let attr_slice = &tokens[hash_idx + 2..j - 1];
    // Match `#[cfg(test)]` (not `#[cfg(not(test))]`)
    let is_cfg_test = attr_slice.len() == 4
        && attr_slice[0] == Token::Ident("cfg".to_string())
        && attr_slice[1] == Token::LParen
        && attr_slice[2] == Token::Ident("test".to_string())
        && attr_slice[3] == Token::RParen;
    if is_cfg_test {
        Some(j)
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

    while i < tokens.len() {
        if let Some(after_attr) = is_cfg_test_attribute(&tokens, i) {
            i = skip_annotated_item(&tokens, after_attr);
            continue;
        }

        if tokens[i] == Token::Ident("crate".to_string())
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
        if file_name == "tests.rs" || file_name.ends_with("_tests.rs") {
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

fn find_mutual_cycles(graph: &BTreeMap<String, BTreeSet<String>>) -> Vec<(String, String)> {
    let mut cycles = Vec::new();
    for (a, a_deps) in graph {
        for b in a_deps {
            if a < b && graph.get(b).is_some_and(|b_deps| b_deps.contains(a)) {
                cycles.push((a.clone(), b.clone()));
            }
        }
    }
    cycles
}

#[test]
fn test_no_mutual_top_level_module_cycles() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let graph = build_module_graph(&src_dir);
    let mutual_cycles = find_mutual_cycles(&graph);

    assert!(
        mutual_cycles.is_empty(),
        "found mutual dependency cycles between top-level non-test modules: {:?}",
        mutual_cycles
    );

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
    for target in ["strm", "path_confinement"] {
        assert!(
            !graph["path_utils"].contains(target),
            "module 'path_utils' must not depend on '{}' (deps: {:?})",
            target,
            graph["path_utils"]
        );
    }
    for forbidden in [
        "api",
        "db",
        "engine",
        "filemanager",
        "integrations",
        "logging",
        "strm",
        "workflow",
    ] {
        assert!(
            !graph["path_confinement"].contains(forbidden),
            "leaf module 'path_confinement' must not depend on '{}' (deps: {:?})",
            forbidden,
            graph["path_confinement"]
        );
    }
}

#[test]
fn test_cycle_detector_catches_synthetic_mutual_cycle_and_ignores_tests_and_comments() {
    let known: BTreeSet<String> = ["alpha", "beta", "gamma"]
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
    "#;
    let beta_src = r#"
        use crate::{alpha::run, self};
    "#;
    let gamma_src = r#"
        pub fn run() {
            let _ = crate::alpha::value();
        }
    "#;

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

    assert!(
        !graph["alpha"].contains("gamma"),
        "comments, string literals, and #[cfg(test)] blocks must be ignored"
    );
    assert_eq!(
        find_mutual_cycles(&graph),
        vec![("alpha".to_string(), "beta".to_string())]
    );
}
