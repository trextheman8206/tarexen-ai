//! TAREXEN Recall — a small, dependency-free BM25 search engine.
//!
//! Compiled to WebAssembly and embedded (base64) inside TAREXEN.html, so it runs on a phone
//! with no server. It indexes your chats, saved memories and Library documents, splits them
//! into overlapping chunks, and ranks chunks with BM25 (the ranking Lucene/Elasticsearch use).
//!
//! The JS side talks to it through a tiny C-style ABI: copy UTF-8 into memory from `alloc`,
//! call a `tx_*` function, then read the reply from `tx_out_ptr` / `tx_out_len`.
//! Fields are separated by U+001F and records by U+001E.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

pub mod workspace;

thread_local! {
    static WS: RefCell<workspace::Workspace> = RefCell::new(workspace::Workspace::default());
    static WS_OUT: RefCell<Vec<u8>> = RefCell::new(Vec::new());
}

/// Arguments arrive as [u32 little-endian length][UTF-8 bytes] repeated.
fn unpack_args(ptr: *const u8, len: usize) -> Vec<String> {
    if ptr.is_null() || len == 0 {
        return Vec::new();
    }
    let b = unsafe { std::slice::from_raw_parts(ptr, len) };
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let n = u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        i += 4;
        let end = (i + n).min(b.len());
        out.push(String::from_utf8_lossy(&b[i..end]).into_owned());
        i = end;
    }
    out
}

/// Run a workspace command; the JSON reply is in ws_out_ptr / ws_out_len.
#[no_mangle]
pub extern "C" fn ws_call(ptr: *const u8, len: usize) -> u32 {
    let args = unpack_args(ptr, len);
    let reply = WS.with(|w| w.borrow_mut().call(&args));
    WS_OUT.with(|o| {
        *o.borrow_mut() = reply.into_bytes();
        o.borrow().len() as u32
    })
}

/// Zip the whole project into the output buffer.
#[no_mangle]
pub extern "C" fn ws_zip_export() -> u32 {
    let bytes = WS.with(|w| workspace::zip_export(&w.borrow()));
    WS_OUT.with(|o| {
        *o.borrow_mut() = bytes;
        o.borrow().len() as u32
    })
}

/// Add the text files from a zip; JSON reply in the output buffer.
#[no_mangle]
pub extern "C" fn ws_zip_import(ptr: *const u8, len: usize) -> u32 {
    let data = if ptr.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(ptr, len) } };
    let reply = WS.with(|w| match workspace::zip_import(&mut w.borrow_mut(), data) {
        Ok((a, s)) => format!("{{\"ok\":true,\"added\":{},\"skipped\":{}}}", a, s),
        Err(e) => format!("{{\"ok\":false,\"error\":{}}}", workspace::js(&e)),
    });
    WS_OUT.with(|o| {
        *o.borrow_mut() = reply.into_bytes();
        o.borrow().len() as u32
    })
}

#[no_mangle]
pub extern "C" fn ws_out_ptr() -> *const u8 {
    WS_OUT.with(|o| o.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn ws_out_len() -> u32 {
    WS_OUT.with(|o| o.borrow().len() as u32)
}

const FIELD: char = '\u{1F}';
const RECORD: char = '\u{1E}';
const CHUNK_TOKENS: usize = 90;
const CHUNK_STEP: usize = 70;
const K1: f32 = 1.2;
const B: f32 = 0.75;

struct Doc {
    id: String,
    source: String,
    title: String,
    text: String,
}

struct Chunk {
    doc: u32,
    start: usize,
    end: usize,
    len: u32,
}

#[derive(Default)]
pub struct Engine {
    docs: Vec<Doc>,
    chunks: Vec<Chunk>,
    postings: HashMap<String, Vec<(u32, u16)>>,
    total_len: u64,
    out: Vec<u8>,
}

const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "has", "have", "he", "her",
    "his", "i", "if", "in", "into", "is", "it", "its", "me", "my", "of", "on", "or", "our", "she", "so",
    "that", "the", "their", "them", "then", "there", "these", "they", "this", "to", "was", "we", "were",
    "what", "when", "which", "who", "will", "with", "you", "your", "can", "do", "does", "did", "how",
    "about", "would", "could", "should", "just", "like", "also", "than", "been", "not", "no", "yes",
];

/// Light English stemmer, applied the same way to documents and queries.
fn stem(w: &str) -> String {
    if !w.is_ascii() || w.len() <= 3 {
        return w.to_string();
    }
    let n = w.len();
    if w.ends_with("ies") && n > 4 {
        return format!("{}y", &w[..n - 3]);
    }
    if w.ends_with("sses") {
        return w[..n - 2].to_string();
    }
    if w.ends_with("es") && n > 4 {
        let base = &w[..n - 2];
        if base.ends_with('x') || base.ends_with("ch") || base.ends_with("sh") || base.ends_with("ss") || base.ends_with('z') {
            return base.to_string();
        }
    }
    if w.ends_with("ing") && n > 5 {
        return w[..n - 3].to_string();
    }
    if w.ends_with("ed") && n > 4 {
        return w[..n - 2].to_string();
    }
    if w.ends_with("ly") && n > 4 {
        return w[..n - 2].to_string();
    }
    if w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        return w[..n - 1].to_string();
    }
    w.to_string()
}

fn normalize(word: &str) -> Option<String> {
    let lower = word.to_lowercase();
    let count = lower.chars().count();
    if count < 2 && !lower.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if count > 40 || STOP.contains(&lower.as_str()) {
        return None;
    }
    Some(stem(&lower))
}

/// Words with their byte span in `text`. snake_case and camelCase are also split into parts,
/// so `parseUserName` matches a search for "user name".
fn tokens(text: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let push = |s: usize, e: usize, out: &mut Vec<(String, usize, usize)>| {
        let word = &text[s..e];
        if let Some(t) = normalize(word) {
            out.push((t, s, e));
        }
        // camelCase parts
        let mut part_start = s;
        let bytes: Vec<(usize, char)> = word.char_indices().collect();
        if bytes.len() > 3 {
            for i in 1..bytes.len() {
                let (bi, c) = bytes[i];
                let prev = bytes[i - 1].1;
                if c.is_uppercase() && prev.is_lowercase() {
                    if let Some(t) = normalize(&text[part_start..s + bi]) {
                        out.push((t, part_start, s + bi));
                    }
                    part_start = s + bi;
                }
            }
            if part_start != s {
                if let Some(t) = normalize(&text[part_start..e]) {
                    out.push((t, part_start, e));
                }
            }
        }
    };
    for (i, c) in text.char_indices() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            push(s, i, &mut out);
        }
    }
    if let Some(s) = start {
        push(s, text.len(), &mut out);
    }
    out
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

impl Engine {
    pub fn clear(&mut self) {
        *self = Engine::default();
    }

    /// Index one document; returns how many chunks it was split into.
    pub fn add(&mut self, id: &str, source: &str, title: &str, text: &str) -> u32 {
        let doc_ix = self.docs.len() as u32;
        let toks = tokens(text);
        let title_terms: Vec<String> = tokens(title).into_iter().map(|t| t.0).collect();
        self.docs.push(Doc { id: id.into(), source: source.into(), title: title.into(), text: text.into() });
        if toks.is_empty() && title_terms.is_empty() {
            return 0;
        }
        let mut made = 0;
        let mut i = 0;
        loop {
            let j = (i + CHUNK_TOKENS).min(toks.len());
            let mut tf: HashMap<&str, u16> = HashMap::new();
            for t in &toks[i..j] {
                *tf.entry(t.0.as_str()).or_insert(0) += 1;
            }
            for t in &title_terms {
                *tf.entry(t.as_str()).or_insert(0) += 1;
            }
            // First/last chunk keep the text before/after the first/last indexed word
            // (little words like "how" aren't indexed but belong in the snippet).
            let (start, end) = if j > i {
                (if i == 0 { 0 } else { toks[i].1 }, if j == toks.len() { text.len() } else { toks[j - 1].2 })
            } else {
                (0, 0)
            };
            let len = (j - i + title_terms.len()) as u32;
            let chunk_ix = self.chunks.len() as u32;
            self.chunks.push(Chunk { doc: doc_ix, start, end, len });
            self.total_len += len as u64;
            for (term, n) in tf {
                self.postings.entry(term.to_string()).or_default().push((chunk_ix, n));
            }
            made += 1;
            if j >= toks.len() {
                break;
            }
            i += CHUNK_STEP;
        }
        made
    }

    /// Top-k chunks for `query`, at most 2 per document. `source` filters ("" = everything).
    pub fn search(&self, query: &str, k: usize, source: &str) -> Vec<(u32, f32, String)> {
        let n = self.chunks.len();
        if n == 0 {
            return Vec::new();
        }
        let avg = (self.total_len as f32 / n as f32).max(1.0);
        let q: Vec<String> = {
            let mut seen = HashSet::new();
            tokens(query).into_iter().map(|t| t.0).filter(|t| seen.insert(t.clone())).collect()
        };
        if q.is_empty() {
            return Vec::new();
        }
        let mut scores: HashMap<u32, (f32, u32)> = HashMap::new();
        let mut matched_terms: HashSet<String> = HashSet::new();
        for (qi, term) in q.iter().enumerate() {
            let mut terms: Vec<&String> = Vec::new();
            if let Some((t, _)) = self.postings.get_key_value(term) {
                terms.push(t);
            } else if qi == q.len() - 1 && term.chars().count() >= 3 {
                // Search-as-you-type: let the last word match as a prefix.
                terms = self.postings.keys().filter(|t| t.starts_with(term.as_str())).take(30).collect();
            }
            for t in terms {
                let list = &self.postings[t];
                let df = list.len() as f32;
                let idf = (1.0 + (n as f32 - df + 0.5) / (df + 0.5)).ln();
                matched_terms.insert(t.clone());
                for &(c, tf) in list {
                    let ch = &self.chunks[c as usize];
                    if !source.is_empty() && self.docs[ch.doc as usize].source != source {
                        continue;
                    }
                    let tf = tf as f32;
                    let s = idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * ch.len as f32 / avg));
                    let e = scores.entry(c).or_insert((0.0, 0));
                    e.0 += s;
                    e.1 += 1;
                }
            }
        }
        let mut ranked: Vec<(u32, f32)> = scores
            .into_iter()
            .map(|(c, (s, hits))| (c, s * (1.0 + 0.3 * (hits.saturating_sub(1)) as f32)))
            .collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut per_doc: HashMap<u32, u32> = HashMap::new();
        let mut out = Vec::new();
        for (c, s) in ranked {
            let d = self.chunks[c as usize].doc;
            let used = per_doc.entry(d).or_insert(0);
            if *used >= 2 {
                continue;
            }
            *used += 1;
            out.push((c, s, self.snippet(c, &matched_terms)));
            if out.len() >= k {
                break;
            }
        }
        out
    }

    /// ~320 characters of the chunk around the first word that matched.
    fn snippet(&self, c: u32, terms: &HashSet<String>) -> String {
        let ch = &self.chunks[c as usize];
        let text = &self.docs[ch.doc as usize].text;
        if ch.end <= ch.start {
            return String::new();
        }
        let body = &text[ch.start..ch.end];
        let hit = tokens(body).into_iter().find(|t| terms.contains(&t.0)).map(|t| t.1).unwrap_or(0);
        let mut from = floor_boundary(body, hit.saturating_sub(90));
        if from > 0 {
            // Start on a whole word.
            if let Some(sp) = body[from..hit.max(from)].find(char::is_whitespace) {
                from += sp + 1;
            }
        }
        let mut to = floor_boundary(body, (from + 320).min(body.len()));
        if to < body.len() {
            if let Some(sp) = body[from..to].rfind(char::is_whitespace) {
                if sp > 200 {
                    to = from + sp;
                }
            }
        }
        let mut s = String::new();
        if from > 0 {
            s.push('…');
        }
        s.push_str(body[from..to].trim());
        if to < body.len() {
            s.push('…');
        }
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn write_results(&mut self, hits: Vec<(u32, f32, String)>) -> u32 {
        let mut s = String::new();
        let count = hits.len() as u32;
        for (c, score, snip) in hits {
            let ch = &self.chunks[c as usize];
            let d = &self.docs[ch.doc as usize];
            s.push_str(&d.id);
            s.push(FIELD);
            s.push_str(&d.source);
            s.push(FIELD);
            s.push_str(&d.title);
            s.push(FIELD);
            s.push_str(&format!("{:.3}", score));
            s.push(FIELD);
            s.push_str(&snip);
            s.push(RECORD);
        }
        self.out = s.into_bytes();
        count
    }
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine::default());
}

fn read_str(ptr: *const u8, len: usize) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf8_lossy(bytes).into_owned()
}

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[no_mangle]
pub extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) };
    }
}

#[no_mangle]
pub extern "C" fn tx_clear() {
    ENGINE.with(|e| e.borrow_mut().clear());
}

/// Input: id FIELD source FIELD title FIELD text. Returns chunks created.
#[no_mangle]
pub extern "C" fn tx_add(ptr: *const u8, len: usize) -> u32 {
    let s = read_str(ptr, len);
    let mut parts = s.splitn(4, FIELD);
    let id = parts.next().unwrap_or("");
    let source = parts.next().unwrap_or("");
    let title = parts.next().unwrap_or("");
    let text = parts.next().unwrap_or("");
    ENGINE.with(|e| e.borrow_mut().add(id, source, title, text))
}

/// Input: source-filter FIELD query. Returns the number of hits; read them from tx_out_*.
#[no_mangle]
pub extern "C" fn tx_search(ptr: *const u8, len: usize, k: u32) -> u32 {
    let s = read_str(ptr, len);
    let (source, query) = match s.split_once(FIELD) {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (String::new(), s),
    };
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        let hits = e.search(&query, k.clamp(1, 50) as usize, &source);
        e.write_results(hits)
    })
}

/// Writes "docs FIELD chunks FIELD terms" to the output buffer.
#[no_mangle]
pub extern "C" fn tx_stats() -> u32 {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        let s = format!("{}{}{}{}{}", e.docs.len(), FIELD, e.chunks.len(), FIELD, e.postings.len());
        e.out = s.into_bytes();
        e.out.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn tx_out_ptr() -> *const u8 {
    ENGINE.with(|e| e.borrow().out.as_ptr())
}

#[no_mangle]
pub extern "C" fn tx_out_len() -> u32 {
    ENGINE.with(|e| e.borrow().out.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        let mut e = Engine::default();
        e.add("c1", "chat", "Pizza night", "We talked about making pizza dough with yeast and letting it rise overnight.");
        e.add("c2", "chat", "Rust help", "The borrow checker complained because parseUserName held a mutable reference.");
        e.add("lib1", "library", "Kaggle notes", "Kaggle gives about 30 GPU hours per week on T4 accelerators.");
        e
    }

    #[test]
    fn ranks_the_right_document_first() {
        let e = engine();
        let hits = e.search("how many gpu hours on kaggle", 5, "");
        assert!(!hits.is_empty());
        assert_eq!(e.docs[e.chunks[hits[0].0 as usize].doc as usize].id, "lib1");
    }

    #[test]
    fn stems_and_splits_camel_case() {
        let e = engine();
        let hits = e.search("user names", 5, "");
        assert_eq!(e.docs[e.chunks[hits[0].0 as usize].doc as usize].id, "c2");
        let hits = e.search("rising", 5, "");
        assert_eq!(e.docs[e.chunks[hits[0].0 as usize].doc as usize].id, "c1");
    }

    #[test]
    fn snippet_keeps_the_start_of_the_sentence() {
        let mut e = Engine::default();
        e.add("p", "chat", "Pizza", "You: How long should pizza dough rise?");
        let hits = e.search("dough", 1, "");
        assert!(hits[0].2.starts_with("You: How long"), "got {}", hits[0].2);
    }

    #[test]
    fn prefix_match_on_last_word() {
        let e = engine();
        let hits = e.search("acceler", 5, "");
        assert_eq!(e.docs[e.chunks[hits[0].0 as usize].doc as usize].id, "lib1");
    }

    #[test]
    fn source_filter_and_snippet() {
        let e = engine();
        assert!(e.search("pizza", 5, "library").is_empty());
        let hits = e.search("borrow checker", 5, "chat");
        assert!(hits[0].2.contains("borrow checker"));
    }

    #[test]
    fn long_docs_are_chunked_and_unicode_is_safe() {
        let mut e = Engine::default();
        let long: String = (0..500).map(|i| format!("word{} ", i)).collect::<String>() + "zebra café naïve 日本語";
        let made = e.add("big", "library", "Big", &long);
        assert!(made > 5);
        let hits = e.search("zebra", 3, "");
        assert_eq!(hits.len(), 1);
        assert!(hits[0].2.contains("zebra"));
        assert!(!e.search("café", 3, "").is_empty());
    }
}
