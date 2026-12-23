pub(in super::super) fn collapse_excess_blank_lines(input: &str) -> String {
    let mut out_lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    let mut in_pre = false;
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("<pre") {
            in_pre = true;
        }
        if in_pre {
            out_lines.push(line.trim_end());
            blank_run = 0;
            if lower.contains("</pre>") {
                in_pre = false;
            }
            continue;
        }
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out_lines.is_empty() {
                out_lines.push("");
            }
        } else {
            blank_run = 0;
            out_lines.push(line.trim_end());
        }
    }
    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }
    out_lines.join("\n")
}
