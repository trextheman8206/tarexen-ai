//! TAREXEN Code workspace: an in-memory project folder the AI and the user edit together.
//!
//! Everything a coding agent needs, done exactly and fast in Rust: line-numbered reads,
//! exact-match edits (refusing ambiguous ones), glob, regex grep, unified diffs against a
//! checkpoint, undo, and zip import/export (also used to save the project in the browser).
//! Replies are small JSON strings so every AI gets compact, predictable tool results.

use regex_lite::RegexBuilder;
use std::collections::BTreeMap;

pub struct Workspace {
    files: BTreeMap<String, String>,
    checkpoints: Vec<(String, BTreeMap<String, String>)>,
    baseline: BTreeMap<String, String>,
}

impl Default for Workspace {
    fn default() -> Self {
        Workspace { files: BTreeMap::new(), checkpoints: Vec::new(), baseline: BTreeMap::new() }
    }
}

const MAX_LINE: usize = 2000;
const MAX_CHECKPOINTS: usize = 30;

// ---------------------------------------------------------------- JSON helpers
pub fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
fn err(msg: &str) -> String {
    format!("{{\"ok\":false,\"error\":{}}}", js(msg))
}

/// Paths are always relative, forward-slashed, without "." or ".." parts.
pub fn clean_path(p: &str) -> Result<String, String> {
    let p = p.trim().replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => return Err("Paths can't use '..' — stay inside the project.".into()),
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        return Err("Give a file path, e.g. src/main.js".into());
    }
    Ok(parts.join("/"))
}

fn numbered(lines: &[&str], start: usize) -> String {
    let mut o = String::new();
    for (i, l) in lines.iter().enumerate() {
        let shown: String = if l.chars().count() > MAX_LINE { l.chars().take(MAX_LINE).collect::<String>() + "…" } else { l.to_string() };
        o.push_str(&format!("{:>6}\t{}\n", start + i, shown));
    }
    o
}

// ---------------------------------------------------------------- glob
fn expand_braces(p: &str) -> Vec<String> {
    if let (Some(a), Some(b)) = (p.find('{'), p.find('}')) {
        if a < b {
            let (pre, rest) = (&p[..a], &p[a + 1..]);
            let close = b - a - 1;
            let (opts, post) = (&rest[..close], &rest[close + 1..]);
            return opts.split(',').flat_map(|o| expand_braces(&format!("{}{}{}", pre, o, post))).collect();
        }
    }
    vec![p.to_string()]
}

fn seg_match(pat: &[char], s: &[char]) -> bool {
    if pat.is_empty() {
        return s.is_empty();
    }
    match pat[0] {
        '*' => (0..=s.len()).any(|i| seg_match(&pat[1..], &s[i..])),
        '?' => !s.is_empty() && seg_match(&pat[1..], &s[1..]),
        '[' => {
            if let Some(end) = pat.iter().position(|&c| c == ']') {
                if s.is_empty() {
                    return false;
                }
                let set = &pat[1..end];
                let (neg, set) = if set.first() == Some(&'!') || set.first() == Some(&'^') { (true, &set[1..]) } else { (false, set) };
                let mut hit = false;
                let mut i = 0;
                while i < set.len() {
                    if i + 2 < set.len() && set[i + 1] == '-' {
                        if s[0] >= set[i] && s[0] <= set[i + 2] {
                            hit = true;
                        }
                        i += 3;
                    } else {
                        if s[0] == set[i] {
                            hit = true;
                        }
                        i += 1;
                    }
                }
                hit != neg && seg_match(&pat[end + 1..], &s[1..])
            } else {
                !s.is_empty() && s[0] == '[' && seg_match(&pat[1..], &s[1..])
            }
        }
        c => !s.is_empty() && s[0] == c && seg_match(&pat[1..], &s[1..]),
    }
}

fn path_match(pat: &[&str], path: &[&str]) -> bool {
    if pat.is_empty() {
        return path.is_empty();
    }
    if pat[0] == "**" {
        return (0..=path.len()).any(|i| path_match(&pat[1..], &path[i..]));
    }
    if path.is_empty() {
        return false;
    }
    let p: Vec<char> = pat[0].chars().collect();
    let s: Vec<char> = path[0].chars().collect();
    seg_match(&p, &s) && path_match(&pat[1..], &path[1..])
}

pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim().trim_start_matches("./");
    // A pattern with no slash matches the file name anywhere, like most tools.
    let pattern = if !pattern.contains('/') { format!("**/{}", pattern) } else { pattern.to_string() };
    let segs: Vec<&str> = path.split('/').collect();
    expand_braces(&pattern).iter().any(|p| {
        let ps: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
        path_match(&ps, &segs)
    })
}

// ---------------------------------------------------------------- diff
fn line_diff(a: &str, b: &str, path: &str) -> String {
    let x: Vec<&str> = a.lines().collect();
    let y: Vec<&str> = b.lines().collect();
    if x.len() * y.len() > 9_000_000 {
        return format!("--- a/{p}\n+++ b/{p}\n(file is too large to diff line by line: {} → {} lines)\n", x.len(), y.len(), p = path);
    }
    let (n, m) = (x.len(), y.len());
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * (m + 1) + j] = if x[i] == y[j] { dp[(i + 1) * (m + 1) + j + 1] + 1 } else { dp[(i + 1) * (m + 1) + j].max(dp[i * (m + 1) + j + 1]) };
        }
    }
    // ops: (kind, a_line, b_line, text)  kind: ' ', '-', '+'
    let mut ops: Vec<(char, usize, usize, &str)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && x[i] == y[j] {
            ops.push((' ', i, j, x[i]));
            i += 1;
            j += 1;
        } else if i < n && (j == m || dp[(i + 1) * (m + 1) + j] >= dp[i * (m + 1) + j + 1]) {
            ops.push(('-', i, j, x[i]));
            i += 1;
        } else {
            ops.push(('+', i, j, y[j]));
            j += 1;
        }
    }
    let changed: Vec<usize> = ops.iter().enumerate().filter(|(_, o)| o.0 != ' ').map(|(k, _)| k).collect();
    if changed.is_empty() {
        return String::new();
    }
    let mut out = format!("--- a/{p}\n+++ b/{p}\n", p = path);
    let ctx = 3;
    let mut k = 0;
    while k < changed.len() {
        let start = changed[k].saturating_sub(ctx);
        let mut end = (changed[k] + ctx + 1).min(ops.len());
        while k + 1 < changed.len() && changed[k + 1] <= end + ctx {
            k += 1;
            end = (changed[k] + ctx + 1).min(ops.len());
        }
        let hunk = &ops[start..end];
        let a0 = hunk.iter().find(|o| o.0 != '+').map(|o| o.1 + 1).unwrap_or(hunk[0].1 + 1);
        let b0 = hunk.iter().find(|o| o.0 != '-').map(|o| o.2 + 1).unwrap_or(hunk[0].2 + 1);
        let ac = hunk.iter().filter(|o| o.0 != '+').count();
        let bc = hunk.iter().filter(|o| o.0 != '-').count();
        out.push_str(&format!("@@ -{},{} +{},{} @@\n", a0, ac, b0, bc));
        for o in hunk {
            out.push(o.0);
            out.push_str(o.3);
            out.push('\n');
        }
        k += 1;
    }
    out
}

// ---------------------------------------------------------------- the workspace
impl Workspace {
    pub fn call(&mut self, a: &[String]) -> String {
        let arg = |i: usize| a.get(i).map(|s| s.as_str()).unwrap_or("");
        let num = |i: usize, d: usize| a.get(i).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(d);
        match arg(0) {
            "write" => self.write(arg(1), arg(2)),
            "read" => self.read(arg(1), num(2, 1), num(3, 2000)),
            "raw" => match clean_path(arg(1)) {
                Ok(p) => match self.files.get(&p) {
                    Some(t) => format!("{{\"ok\":true,\"path\":{},\"content\":{}}}", js(&p), js(t)),
                    None => err(&format!("No file called {}", p)),
                },
                Err(e) => err(&e),
            },
            "edit" => self.edit(arg(1), &[(arg(2).to_string(), arg(3).to_string(), arg(4) == "1")]),
            "multiedit" => {
                let mut edits = Vec::new();
                let mut i = 2;
                while i + 2 < a.len() + 1 && i + 1 < a.len() {
                    edits.push((a[i].clone(), a[i + 1].clone(), a.get(i + 2).map(|s| s == "1").unwrap_or(false)));
                    i += 3;
                }
                self.edit(arg(1), &edits)
            }
            "delete" => match clean_path(arg(1)) {
                Ok(p) => {
                    let prefix = format!("{}/", p);
                    let gone: Vec<String> = self.files.keys().filter(|k| **k == p || k.starts_with(&prefix)).cloned().collect();
                    if gone.is_empty() {
                        return err(&format!("Nothing at {}", p));
                    }
                    for g in &gone {
                        self.files.remove(g);
                    }
                    format!("{{\"ok\":true,\"deleted\":{}}}", gone.len())
                }
                Err(e) => err(&e),
            },
            "move" => match (clean_path(arg(1)), clean_path(arg(2))) {
                (Ok(f), Ok(t)) => match self.files.remove(&f) {
                    Some(c) => {
                        self.files.insert(t.clone(), c);
                        format!("{{\"ok\":true,\"from\":{},\"to\":{}}}", js(&f), js(&t))
                    }
                    None => err(&format!("No file called {}", f)),
                },
                (Err(e), _) | (_, Err(e)) => err(&e),
            },
            "ls" => self.ls(arg(1)),
            "glob" => {
                let files: Vec<String> = self.files.keys().filter(|p| glob_match(arg(1), p)).map(|p| js(p)).collect();
                format!("{{\"ok\":true,\"count\":{},\"files\":[{}]}}", files.len(), files.join(","))
            }
            "grep" => self.grep(arg(1), arg(2), arg(3), arg(4) == "1", num(5, 0), num(6, 200)),
            "diff" => {
                let only = if arg(1).is_empty() { None } else { clean_path(arg(1)).ok() };
                let mut out = String::new();
                let mut paths: Vec<&String> = self.files.keys().chain(self.baseline.keys()).collect();
                paths.sort();
                paths.dedup();
                for p in paths {
                    if only.as_ref().map(|o| o != p).unwrap_or(false) {
                        continue;
                    }
                    let a = self.baseline.get(p).map(|s| s.as_str()).unwrap_or("");
                    let b = self.files.get(p).map(|s| s.as_str()).unwrap_or("");
                    if a != b {
                        out.push_str(&line_diff(a, b, p));
                    }
                }
                format!("{{\"ok\":true,\"diff\":{}}}", js(&out))
            }
            "changed" => {
                let mut list = Vec::new();
                for (p, c) in &self.files {
                    match self.baseline.get(p) {
                        None => list.push(format!("{{\"path\":{},\"status\":\"added\"}}", js(p))),
                        Some(b) if b != c => list.push(format!("{{\"path\":{},\"status\":\"modified\"}}", js(p))),
                        _ => {}
                    }
                }
                for p in self.baseline.keys() {
                    if !self.files.contains_key(p) {
                        list.push(format!("{{\"path\":{},\"status\":\"deleted\"}}", js(p)));
                    }
                }
                format!("{{\"ok\":true,\"changes\":[{}]}}", list.join(","))
            }
            "baseline" => {
                self.baseline = self.files.clone();
                "{\"ok\":true}".into()
            }
            "checkpoint" => {
                self.checkpoints.push((arg(1).to_string(), self.files.clone()));
                if self.checkpoints.len() > MAX_CHECKPOINTS {
                    self.checkpoints.remove(0);
                }
                format!("{{\"ok\":true,\"id\":{}}}", self.checkpoints.len() - 1)
            }
            "restore" => {
                let id = num(1, usize::MAX);
                match self.checkpoints.get(id) {
                    Some((_, f)) => {
                        self.files = f.clone();
                        self.checkpoints.truncate(id + 1);
                        format!("{{\"ok\":true,\"files\":{}}}", self.files.len())
                    }
                    None => err("No such checkpoint"),
                }
            }
            "checkpoints" => {
                let l: Vec<String> = self.checkpoints.iter().enumerate().map(|(i, (lbl, f))| format!("{{\"id\":{},\"label\":{},\"files\":{}}}", i, js(lbl), f.len())).collect();
                format!("{{\"ok\":true,\"checkpoints\":[{}]}}", l.join(","))
            }
            "stats" => {
                let bytes: usize = self.files.values().map(|v| v.len()).sum();
                let lines: usize = self.files.values().map(|v| v.lines().count()).sum();
                format!("{{\"ok\":true,\"files\":{},\"bytes\":{},\"lines\":{}}}", self.files.len(), bytes, lines)
            }
            "clear" => {
                *self = Workspace::default();
                "{\"ok\":true}".into()
            }
            other => err(&format!("Unknown workspace command: {}", other)),
        }
    }

    fn write(&mut self, path: &str, content: &str) -> String {
        let p = match clean_path(path) {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        if self.files.keys().any(|k| k.starts_with(&format!("{}/", p))) {
            return err(&format!("{} is a folder", p));
        }
        let created = !self.files.contains_key(&p);
        let lines = content.lines().count();
        let bytes = content.len();
        self.files.insert(p.clone(), content.to_string());
        format!("{{\"ok\":true,\"path\":{},\"created\":{},\"lines\":{},\"bytes\":{}}}", js(&p), created, lines, bytes)
    }

    fn read(&self, path: &str, offset: usize, limit: usize) -> String {
        let p = match clean_path(path) {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        let text = match self.files.get(&p) {
            Some(t) => t,
            None => {
                let near: Vec<String> = self.files.keys().filter(|k| k.ends_with(p.rsplit('/').next().unwrap_or(""))).take(3).map(|k| js(k)).collect();
                return format!("{{\"ok\":false,\"error\":{},\"did_you_mean\":[{}]}}", js(&format!("No file called {}", p)), near.join(","));
            }
        };
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        let from = offset.max(1);
        if total == 0 {
            return format!("{{\"ok\":true,\"path\":{},\"total_lines\":0,\"content\":\"(empty file)\"}}", js(&p));
        }
        if from > total {
            return err(&format!("{} has only {} lines", p, total));
        }
        let to = (from - 1 + limit.max(1)).min(total);
        let body = numbered(&lines[from - 1..to], from);
        let more = if to < total { format!(",\"more\":\"lines {}-{} not shown; read with offset {}\"", to + 1, total, to + 1) } else { String::new() };
        format!("{{\"ok\":true,\"path\":{},\"total_lines\":{},\"from\":{},\"to\":{},\"content\":{}{}}}", js(&p), total, from, to, js(&body), more)
    }

    /// All-or-nothing: every edit must match exactly once (unless replace_all), or nothing changes.
    fn edit(&mut self, path: &str, edits: &[(String, String, bool)]) -> String {
        let p = match clean_path(path) {
            Ok(p) => p,
            Err(e) => return err(&e),
        };
        let mut text = match self.files.get(&p) {
            Some(t) => t.clone(),
            None => return err(&format!("No file called {} — use Write to create it", p)),
        };
        if edits.is_empty() {
            return err("No edits given");
        }
        let mut total = 0;
        let mut first_at: Option<usize> = None;
        for (n, (old, new, all)) in edits.iter().enumerate() {
            let tag = if edits.len() > 1 { format!("Edit {}: ", n + 1) } else { String::new() };
            if old.is_empty() {
                return err(&format!("{}old_string is empty", tag));
            }
            if old == new {
                return err(&format!("{}old_string and new_string are the same", tag));
            }
            let count = text.matches(old.as_str()).count();
            if count == 0 {
                let hint = old.lines().find(|l| !l.trim().is_empty()).and_then(|l| {
                    let needle = l.trim();
                    text.lines().position(|t| t.contains(needle)).map(|i| format!(" (its first line appears at line {} — check spaces and line breaks)", i + 1))
                });
                return err(&format!("{}old_string was not found in {}{}", tag, p, hint.unwrap_or_default()));
            }
            if count > 1 && !all {
                return err(&format!("{}old_string appears {} times in {} — add surrounding lines to make it unique, or set replace_all", tag, count, p));
            }
            if first_at.is_none() {
                first_at = text.find(old.as_str());
            }
            text = if *all { text.replace(old.as_str(), new) } else { text.replacen(old.as_str(), new, 1) };
            total += if *all { count } else { 1 };
        }
        self.files.insert(p.clone(), text.clone());
        let at_line = first_at.map(|b| text[..b.min(text.len())].lines().count().max(1)).unwrap_or(1);
        let lines: Vec<&str> = text.lines().collect();
        let s = at_line.saturating_sub(3).max(1);
        let e = (at_line + 6).min(lines.len());
        let snippet = if lines.is_empty() { String::new() } else { numbered(&lines[s - 1..e.max(s)], s) };
        format!("{{\"ok\":true,\"path\":{},\"replacements\":{},\"total_lines\":{},\"snippet\":{}}}", js(&p), total, lines.len(), js(&snippet))
    }

    fn ls(&self, dir: &str) -> String {
        let d = dir.trim().trim_matches('/').replace('\\', "/");
        let prefix = if d.is_empty() || d == "." { String::new() } else { format!("{}/", d) };
        let mut dirs: BTreeMap<String, usize> = BTreeMap::new();
        let mut files = Vec::new();
        for (p, c) in &self.files {
            if !p.starts_with(&prefix) {
                continue;
            }
            let rest = &p[prefix.len()..];
            match rest.split_once('/') {
                Some((sub, _)) => *dirs.entry(sub.to_string()).or_insert(0) += 1,
                None => files.push(format!("{{\"name\":{},\"lines\":{},\"bytes\":{}}}", js(rest), c.lines().count(), c.len())),
            }
        }
        let ds: Vec<String> = dirs.iter().map(|(k, v)| format!("{{\"dir\":{},\"files\":{}}}", js(&format!("{}/", k)), v)).collect();
        format!("{{\"ok\":true,\"path\":{},\"dirs\":[{}],\"files\":[{}]}}", js(if prefix.is_empty() { "." } else { &d }), ds.join(","), files.join(","))
    }

    fn grep(&self, pattern: &str, glob: &str, mode: &str, ci: bool, context: usize, max: usize) -> String {
        let re = match RegexBuilder::new(pattern).case_insensitive(ci).build() {
            Ok(r) => r,
            Err(e) => return err(&format!("Bad regex: {}", e)),
        };
        let mode = if mode.is_empty() { "content" } else { mode };
        let mut out = Vec::new();
        let mut file_hits = Vec::new();
        let mut total = 0usize;
        for (p, text) in &self.files {
            if !glob.is_empty() && !glob_match(glob, p) {
                continue;
            }
            let lines: Vec<&str> = text.lines().collect();
            let hits: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| re.is_match(l)).map(|(i, _)| i).collect();
            if hits.is_empty() {
                continue;
            }
            total += hits.len();
            match mode {
                "files" => file_hits.push(js(p)),
                "count" => file_hits.push(format!("{{\"path\":{},\"count\":{}}}", js(p), hits.len())),
                _ => {
                    let mut shown = std::collections::BTreeSet::new();
                    for &h in &hits {
                        for k in h.saturating_sub(context)..=(h + context).min(lines.len() - 1) {
                            shown.insert(k);
                        }
                    }
                    for k in shown {
                        if out.len() >= max {
                            break;
                        }
                        let sep = if hits.contains(&k) { ":" } else { "-" };
                        let l: String = lines[k].chars().take(300).collect();
                        out.push(format!("{}{}{}{}{}", p, sep, k + 1, sep, l));
                    }
                }
            }
        }
        match mode {
            "files" | "count" => format!("{{\"ok\":true,\"matches\":{},\"files\":[{}]}}", total, file_hits.join(",")),
            _ => {
                let truncated = if out.len() >= max { ",\"truncated\":true" } else { "" };
                format!("{{\"ok\":true,\"matches\":{},\"lines\":{}{}}}", total, js(&out.join("\n")), truncated)
            }
        }
    }

    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }
    pub fn insert_raw(&mut self, path: String, content: String) {
        self.files.insert(path, content);
    }
}

// ---------------------------------------------------------------- zip
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

pub fn zip_export(ws: &Workspace) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut count = 0u16;
    for (path, text) in ws.files() {
        let data = text.as_bytes();
        let comp = miniz_oxide::deflate::compress_to_vec(data, 6);
        let (method, body): (u16, &[u8]) = if comp.len() < data.len() { (8, &comp) } else { (0, data) };
        let crc = crc32(data);
        let name = path.as_bytes();
        let offset = out.len() as u32;
        let mut h = Vec::new();
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&20u16.to_le_bytes());
        h.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        h.extend_from_slice(&method.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes()); // time/date
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&(body.len() as u32).to_le_bytes());
        h.extend_from_slice(&(data.len() as u32).to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&h[4..30]);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
        count += 1;
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Adds every text file in the zip; returns (added, skipped).
pub fn zip_import(ws: &mut Workspace, data: &[u8]) -> Result<(usize, usize), String> {
    let rd16 = |o: usize| -> usize { data.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0) };
    let rd32 = |o: usize| -> usize { data.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).unwrap_or(0) };
    // Find the end-of-central-directory record.
    let eocd = (0..data.len().saturating_sub(21)).rev().find(|&i| rd32(i) == 0x0605_4b50).ok_or("Not a zip file")?;
    let entries = rd16(eocd + 10);
    let mut p = rd32(eocd + 16);
    let (mut added, mut skipped) = (0, 0);
    // If the zip has one top folder (e.g. project-main/), drop it.
    let mut names = Vec::new();
    for _ in 0..entries {
        if rd32(p) != 0x0201_4b50 {
            return Err("Damaged zip directory".into());
        }
        let method = rd16(p + 10);
        let csize = rd32(p + 20);
        let usize_ = rd32(p + 24);
        let nlen = rd16(p + 28);
        let xlen = rd16(p + 30);
        let clen = rd16(p + 32);
        let local = rd32(p + 42);
        let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nlen).unwrap_or(&[])).into_owned();
        p += 46 + nlen + xlen + clen;
        if name.ends_with('/') {
            continue;
        }
        let lstart = local + 30 + rd16(local + 26) + rd16(local + 28);
        let raw = data.get(lstart..lstart + csize).ok_or("Damaged zip entry")?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, usize_.max(1) + 64).map_err(|_| format!("Couldn't unpack {}", name))?,
            _ => {
                skipped += 1;
                continue;
            }
        };
        match String::from_utf8(bytes) {
            Ok(t) if !t.contains('\0') => names.push((name, t)),
            _ => skipped += 1,
        }
    }
    let top = names.first().and_then(|(n, _)| n.split_once('/').map(|(t, _)| format!("{}/", t)));
    let strip = top.filter(|t| names.iter().all(|(n, _)| n.starts_with(t.as_str())));
    for (n, t) in names {
        let n = match &strip {
            Some(s) => n[s.len()..].to_string(),
            None => n,
        };
        if let Ok(clean) = clean_path(&n) {
            ws.insert_raw(clean, t);
            added += 1;
        } else {
            skipped += 1;
        }
    }
    Ok((added, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn write_read_edit_flow() {
        let mut w = Workspace::default();
        assert!(w.call(&s(&["write", "src/app.js", "let a = 1;\nlet b = 2;\nlet a2 = 1;\n"])).contains("\"created\":true"));
        let r = w.call(&s(&["read", "src/app.js"]));
        assert!(r.contains("     2\\tlet b = 2;"), "{}", r);
        // ambiguous edit is refused
        assert!(w.call(&s(&["edit", "src/app.js", "= 1;", "= 9;", "0"])).contains("appears 2 times"));
        assert!(w.call(&s(&["edit", "src/app.js", "let b = 2;", "let b = 3;", "0"])).contains("\"ok\":true"));
        assert!(w.call(&s(&["edit", "src/app.js", "= 1;", "= 9;", "1"])).contains("\"replacements\":2"));
        assert!(w.call(&s(&["edit", "src/app.js", "nope", "x", "0"])).contains("not found"));
        assert!(w.call(&s(&["write", "../evil", "x"])).contains("'..'"));
    }

    #[test]
    fn multiedit_is_all_or_nothing() {
        let mut w = Workspace::default();
        w.call(&s(&["write", "a.txt", "one two three"]));
        let r = w.call(&s(&["multiedit", "a.txt", "one", "1", "0", "missing", "x", "0"]));
        assert!(r.contains("Edit 2"));
        assert!(w.call(&s(&["raw", "a.txt"])).contains("one two three"));
    }

    #[test]
    fn glob_and_grep() {
        let mut w = Workspace::default();
        w.call(&s(&["write", "src/a.js", "function hello() {}\n// TODO fix\n"]));
        w.call(&s(&["write", "src/lib/b.ts", "export const Hello = 1;\n"]));
        w.call(&s(&["write", "README.md", "hello world"]));
        assert!(w.call(&s(&["glob", "**/*.{js,ts}"])).contains("\"count\":2"));
        assert!(w.call(&s(&["glob", "*.md"])).contains("README.md"));
        assert!(w.call(&s(&["glob", "src/*.js"])).contains("\"count\":1"));
        let g = w.call(&s(&["grep", "hello", "", "content", "1", "0", "50"]));
        assert!(g.contains("\"matches\":3"), "{}", g);
        let g = w.call(&s(&["grep", "TODO", "*.js", "files", "0", "0", "50"]));
        assert!(g.contains("src/a.js"));
    }

    #[test]
    fn diff_checkpoint_restore() {
        let mut w = Workspace::default();
        w.call(&s(&["write", "x.py", "a\nb\nc\n"]));
        w.call(&s(&["baseline"]));
        w.call(&s(&["checkpoint", "before"]));
        w.call(&s(&["edit", "x.py", "b", "B", "0"]));
        let d = w.call(&s(&["diff"]));
        assert!(d.contains("-b\\n+B"), "{}", d);
        assert!(w.call(&s(&["changed"])).contains("modified"));
        w.call(&s(&["restore", "0"]));
        assert!(w.call(&s(&["raw", "x.py"])).contains("a\\nb\\nc"));
    }

    #[test]
    fn zip_round_trip() {
        let mut w = Workspace::default();
        w.call(&s(&["write", "index.html", &"<p>hi</p>\n".repeat(50)]));
        w.call(&s(&["write", "js/app.js", "console.log('é ✓');"]));
        let z = zip_export(&w);
        let mut w2 = Workspace::default();
        let (added, skipped) = zip_import(&mut w2, &z).unwrap();
        assert_eq!((added, skipped), (2, 0));
        assert_eq!(w2.files().get("js/app.js").unwrap(), "console.log('é ✓');");
        assert_eq!(w2.files().get("index.html").unwrap().len(), 500);
    }
}
