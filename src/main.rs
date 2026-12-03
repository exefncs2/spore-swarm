//! Spore Swarm Local — 100% 離線多節點本機檔案與內容極速搜尋引擎
//!
//! 1. 遞迴掃描本機指定目錄（預設 `/home/felix/.gemini/antigravity/scratch` 與 `/home/felix/Documents`）
//! 2. 支援任意副檔名（.rs / .py / .md / .txt / .json / .toml / .yaml / .sh / .log / 任意檔案）與檔名組合
//! 3. 將檔案路徑、檔名與內文切塊分片灌入 3 顆 SporeFlow 容器（mprotect 唯讀池 + 0x00 歸零）
//! 4. 僅綁定 127.0.0.1:18090 提供極簡本地 JSON API 給原生 GTK4 桌面小視窗呼叫，零外網請求

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const VECTOR_DIM: usize = 128;
const MICRO_BATCH: usize = 6;
const RESULT_BYTES: usize = 56;
const DEFAULT_API_ADDR: &str = "127.0.0.1:18090";

#[derive(Clone)]
struct NodeSpec {
    id: usize,
    name: &'static str,
    http_addr: &'static str,
    bin_addr: &'static str,
}

#[derive(Clone)]
struct FileEntry {
    node_id: usize,
    local_id: usize,
    file_name: String,
    ext: String,
    full_path: String,
    parent_dir: String,
    size_bytes: u64,
    snippet: String,
    searchable_lower: String,
}

struct PersistentNodeConn {
    spec: NodeSpec,
    stream: Option<TcpStream>,
}

impl PersistentNodeConn {
    fn new(spec: NodeSpec) -> Self {
        Self { spec, stream: None }
    }

    fn ensure_connected(&mut self, timeout: Duration) -> Result<&mut TcpStream, String> {
        if self.stream.is_none() {
            let addr: SocketAddr = self.spec.bin_addr.parse().map_err(|e| format!("{e}"))?;
            let s = TcpStream::connect_timeout(&addr, timeout)
                .map_err(|e| format!("離線 ({e})"))?;
            let _ = s.set_nodelay(true);
            let _ = s.set_read_timeout(Some(timeout));
            let _ = s.set_write_timeout(Some(timeout));
            self.stream = Some(s);
        }
        Ok(self.stream.as_mut().unwrap())
    }

    fn query_persistent(
        &mut self,
        payload_3072: &[u8; MICRO_BATCH * VECTOR_DIM * 4],
        timeout: Duration,
    ) -> NodeReply {
        let t0 = Instant::now();
        for attempt in 0..2 {
            let s = match self.ensure_connected(timeout) {
                Ok(s) => s,
                Err(e) => {
                    return NodeReply {
                        node_id: self.spec.id,
                        node_name: self.spec.name,
                        ok: false,
                        compute_us: 0.0,
                        zero_us: 0.0,
                        hit_ids: [0; 6],
                        hit_scores: [-1.0; 6],
                        err_msg: e,
                    };
                }
            };
            let mut out = [0u8; RESULT_BYTES];
            let io_res = s
                .write_all(payload_3072)
                .and_then(|_| s.flush())
                .and_then(|_| s.read_exact(&mut out));
            match io_res {
                Ok(()) => {
                    let mut hit_ids = [0u32; 6];
                    let mut hit_scores = [0.0f32; 6];
                    for i in 0..6 {
                        hit_ids[i] = u32::from_le_bytes([
                            out[i * 4],
                            out[i * 4 + 1],
                            out[i * 4 + 2],
                            out[i * 4 + 3],
                        ]);
                        hit_scores[i] = f32::from_le_bytes([
                            out[24 + i * 4],
                            out[24 + i * 4 + 1],
                            out[24 + i * 4 + 2],
                            out[24 + i * 4 + 3],
                        ]);
                    }
                    let compute_us = f32::from_le_bytes([out[48], out[49], out[50], out[51]]);
                    let zero_us = f32::from_le_bytes([out[52], out[53], out[54], out[55]]);
                    return NodeReply {
                        node_id: self.spec.id,
                        node_name: self.spec.name,
                        ok: true,
                        compute_us,
                        zero_us,
                        hit_ids,
                        hit_scores,
                        err_msg: String::new(),
                    };
                }
                Err(e) => {
                    self.stream = None;
                    if attempt == 1 {
                        return NodeReply {
                            node_id: self.spec.id,
                            node_name: self.spec.name,
                            ok: false,
                            compute_us: 0.0,
                            zero_us: 0.0,
                            hit_ids: [0; 6],
                            hit_scores: [-1.0; 6],
                            err_msg: format!("中斷 ({e})"),
                        };
                    }
                }
            }
        }
        unreachable!()
    }
}

#[derive(Clone)]
struct NodeReply {
    node_id: usize,
    node_name: &'static str,
    ok: bool,
    compute_us: f32,
    zero_us: f32,
    hit_ids: [u32; 6],
    hit_scores: [f32; 6],
    err_msg: String,
}

struct SwarmState {
    conns: Vec<Arc<Mutex<PersistentNodeConn>>>,
    entries: Vec<FileEntry>,
    shard_lookup: Vec<Vec<usize>>,
}

#[inline(always)]
fn fnv1a_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn text_to_vector(text: &str) -> [f32; VECTOR_DIM] {
    let mut vec = [0.0f32; VECTOR_DIM];
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    if bytes.len() < 3 {
        let h = fnv1a_hash(bytes);
        vec[(h as usize) % VECTOR_DIM] = 1.0;
        return vec;
    }
    for win in bytes.windows(3) {
        let h = fnv1a_hash(win);
        let idx = (h as usize) % VECTOR_DIM;
        let sign = if (h >> 63) == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign;
    }
    let norm_sq: f32 = vec.iter().map(|v| v * v).sum();
    if norm_sq > 1e-12 {
        let inv = 1.0 / norm_sq.sqrt();
        for v in &mut vec {
            *v *= inv;
        }
    } else {
        vec[0] = 1.0;
    }
    vec
}

fn push_pool_to_node(node: &NodeSpec, vectors: &[[f32; VECTOR_DIM]]) -> Result<f64, String> {
    let t0 = Instant::now();
    let mut payload = Vec::with_capacity(vectors.len() * VECTOR_DIM * 4);
    for v in vectors {
        for &f in v {
            payload.extend_from_slice(&f.to_le_bytes());
        }
    }
    let addr: SocketAddr = node.http_addr.parse().map_err(|e| format!("{e}"))?;
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| format!("{e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let header = format!(
        "POST /v1/pool HTTP/1.1\r\nHost: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        node.http_addr,
        payload.len()
    );
    stream
        .write_all(header.as_bytes())
        .and_then(|_| stream.write_all(&payload))
        .and_then(|_| stream.flush())
        .map_err(|e| format!("{e}"))?;
    let mut resp = Vec::new();
    let _ = stream.read_to_end(&mut resp);
    if !String::from_utf8_lossy(&resp).contains("200 OK") {
        return Err("HTTP 非 200".into());
    }
    Ok(t0.elapsed().as_secs_f64() * 1000.0)
}

fn is_ignored_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | "target"
            | "node_modules"
            | ".venv"
            | "__pycache__"
            | "build"
            | ".dart_tool"
            | ".gradle"
            | ".cache"
            | "dist"
    )
}

fn read_text_preview(path: &Path) -> String {
    let Ok(mut f) = fs::File::open(path) else {
        return String::new();
    };
    let mut buf = [0u8; 2048];
    let Ok(n) = f.read(&mut buf) else {
        return String::new();
    };
    let slice = &buf[..n];
    // 若含大量 NUL Byte 視為二進位檔，僅索引檔名與路徑
    if slice.contains(&0) {
        return "(二進位檔案，支援以檔名與副檔名檢索)".to_string();
    }
    let s = String::from_utf8_lossy(slice);
    let cleaned: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
        .take(260)
        .collect();
    cleaned.trim().to_string()
}

fn scan_dir_recursive(dir: &Path, out: &mut Vec<PathBuf>, max_files: usize) {
    if out.len() >= max_files {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() >= max_files {
            break;
        }
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if !is_ignored_dir(name) {
                        scan_dir_recursive(&path, out, max_files);
                    }
                }
            } else if meta.is_file() {
                out.push(path);
            }
        }
    }
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(val) = u8::from_str_radix(
                &String::from_utf8_lossy(&bytes[i + 1..i + 3]),
                16,
            ) {
                out.push(val);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// 檢查副檔名與檔名組合條件（支援逗號分隔，如 `.rs,.md` 或 `config`）
fn matches_ext_filter(entry: &FileEntry, ext_filter: &str) -> bool {
    let trimmed = ext_filter.trim().to_lowercase();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "*.*" {
        return true;
    }
    for token in trimmed.split(|c| c == ',' || c == ' ' || c == ';') {
        let t = token.trim().trim_start_matches('*');
        if t.is_empty() {
            continue;
        }
        let t_no_dot = t.trim_start_matches('.');
        if entry.ext == t_no_dot || entry.file_name.to_lowercase().contains(t) {
            return true;
        }
    }
    false
}

fn handle_http_request(mut stream: TcpStream, state: Arc<SwarmState>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");

    if !path.starts_with("/api/search") {
        let body = format!(r#"{{"ok":true,"indexed_files":{}}}"#, state.entries.len());
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(resp.as_bytes());
        return;
    }

    let qs = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut query = String::new();
    let mut ext_filter = String::new();
    let mut page: usize = 1;
    let mut per_page: usize = 10;

    for pair in qs.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "q" => query = url_decode(v),
                "ext" => ext_filter = url_decode(v),
                "page" => page = v.parse().unwrap_or(1).max(1),
                "per_page" => per_page = v.parse().unwrap_or(10).clamp(1, 50),
                _ => {}
            }
        }
    }

    let q_trim = query.trim().to_string();
    let q_lower = q_trim.to_lowercase();
    let qvec = text_to_vector(&q_trim);

    // 1. 並行廣播 3 節點 SporeFlow 長連線（取得語意向量分數 + 驗證 0x00 歸零）
    let mut payload = [0u8; MICRO_BATCH * VECTOR_DIM * 4];
    for b in 0..MICRO_BATCH {
        for d in 0..VECTOR_DIM {
            let off = (b * VECTOR_DIM + d) * 4;
            payload[off..off + 4].copy_from_slice(&qvec[d].to_le_bytes());
        }
    }
    let t0 = Instant::now();
    let mut handles = Vec::with_capacity(state.conns.len());
    for conn in &state.conns {
        let conn = Arc::clone(conn);
        let p = payload;
        handles.push(thread::spawn(move || {
            let mut g = conn.lock().unwrap();
            g.query_persistent(&p, Duration::from_millis(300))
        }));
    }
    let mut replies = Vec::new();
    for h in handles {
        if let Ok(r) = h.join() {
            replies.push(r);
        }
    }
    let swarm_us = t0.elapsed().as_secs_f64() * 1e6;
    for b in &mut payload {
        unsafe {
            std::ptr::write_volatile(b, 0x00);
        }
    }

    // 2. 結合 3 節點向量命中 + 檔名/副檔名/內文精準比對
    let mut scored: Vec<(f32, usize)> = Vec::new();
    let mut seen = vec![false; state.entries.len()];

    // 先收 3 節點向量高分命中
    if !q_trim.is_empty() {
        for r in &replies {
            if !r.ok {
                continue;
            }
            for i in 0..6 {
                let lid = r.hit_ids[i] as usize;
                let sc = r.hit_scores[i];
                if sc < 0.35 {
                    continue;
                }
                if let Some(&idx) = state.shard_lookup.get(r.node_id).and_then(|v| v.get(lid)) {
                    if !seen[idx] && matches_ext_filter(&state.entries[idx], &ext_filter) {
                        seen[idx] = true;
                        scored.push((sc, idx));
                    }
                }
            }
        }
    }

    // 再補齊所有符合「檔名 / 副檔名 / 內文」精準關鍵字的檔案（支援空關鍵字純篩副檔名！）
    for (idx, ent) in state.entries.iter().enumerate() {
        if !matches_ext_filter(ent, &ext_filter) {
            continue;
        }
        if q_lower.is_empty() {
            if !seen[idx] {
                seen[idx] = true;
                scored.push((0.5, idx));
            }
            continue;
        }
        let name_hit = ent.file_name.to_lowercase().contains(&q_lower);
        let content_hit = ent.searchable_lower.contains(&q_lower);
        if name_hit || content_hit {
            let bonus = if name_hit { 1.0 } else { 0.85 };
            if !seen[idx] {
                seen[idx] = true;
                scored.push((bonus, idx));
            } else if let Some(slot) = scored.iter_mut().find(|(_, i)| *i == idx) {
                if bonus > slot.0 {
                    slot.0 = bonus;
                }
            }
        }
    }

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let total = scored.len();
    let total_pages = if total == 0 {
        1
    } else {
        (total + per_page - 1) / per_page
    };
    let page = page.min(total_pages);
    let start = (page - 1) * per_page;
    let end = (start + per_page).min(total);
    let slice = if start < total { &scored[start..end] } else { &[] };

    let mut nodes_json = String::from("[");
    for (i, r) in replies.iter().enumerate() {
        if i > 0 {
            nodes_json.push(',');
        }
        nodes_json.push_str(&format!(
            r#"{{"name":"{}","ok":{},"compute_us":{:.1},"zero_us":{:.1},"err":"{}"}}"#,
            r.node_name,
            r.ok,
            r.compute_us,
            r.zero_us,
            escape_json(&r.err_msg)
        ));
    }
    nodes_json.push(']');

    let mut items_json = String::from("[");
    for (i, &(score, idx)) in slice.iter().enumerate() {
        if i > 0 {
            items_json.push(',');
        }
        let e = &state.entries[idx];
        items_json.push_str(&format!(
            r#"{{"name":"{}","ext":"{}","path":"{}","dir":"{}","size":{},"snippet":"{}","node":"spore-node-{}","local_id":{},"score":{:.3}}}"#,
            escape_json(&e.file_name),
            escape_json(&e.ext),
            escape_json(&e.full_path),
            escape_json(&e.parent_dir),
            e.size_bytes,
            escape_json(&e.snippet),
            e.node_id + 1,
            e.local_id,
            score
        ));
    }
    items_json.push(']');

    let body = format!(
        r#"{{"total":{},"indexed":{},"page":{},"total_pages":{},"swarm_us":{:.1},"nodes":{},"items":{}}}"#,
        total,
        state.entries.len(),
        page,
        total_pages,
        swarm_us,
        nodes_json,
        items_json
    );
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let scan_roots: Vec<PathBuf> = if args.len() > 1 {
        args[1..]
            .iter()
            .filter(|a| !a.starts_with("--"))
            .map(PathBuf::from)
            .collect()
    } else {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        vec![
            home.join("Documents"),
            home.join("Desktop"),
            home.join(".gemini").join("antigravity").join("scratch"),
        ]
    };

    let nodes = vec![
        NodeSpec {
            id: 0,
            name: "spore-node-1",
            http_addr: "127.0.0.1:18081",
            bin_addr: "127.0.0.1:19091",
        },
        NodeSpec {
            id: 1,
            name: "spore-node-2",
            http_addr: "127.0.0.1:18082",
            bin_addr: "127.0.0.1:19092",
        },
        NodeSpec {
            id: 2,
            name: "spore-node-3",
            http_addr: "127.0.0.1:18083",
            bin_addr: "127.0.0.1:19093",
        },
    ];

    let mut files = Vec::new();
    for root in &scan_roots {
        if root.exists() {
            scan_dir_recursive(root, &mut files, 12_000);
        }
    }

    let mut entries = Vec::with_capacity(files.len());
    let mut shard_vecs: Vec<Vec<[f32; VECTOR_DIM]>> = vec![Vec::new(); nodes.len()];
    let mut shard_lookup: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];

    for (idx, path) in files.into_iter().enumerate() {
        let node_id = idx % nodes.len();
        let local_id = shard_vecs[node_id].len();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let full_path = path.to_string_lossy().to_string();
        let parent_dir = path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let snippet = read_text_preview(&path);
        let combined = format!("{file_name} {ext} {snippet}");
        let vec = text_to_vector(&combined);

        shard_vecs[node_id].push(vec);
        shard_lookup[node_id].push(entries.len());
        entries.push(FileEntry {
            node_id,
            local_id,
            file_name,
            ext,
            full_path,
            parent_dir,
            size_bytes,
            snippet,
            searchable_lower: combined.to_lowercase(),
        });
    }

    println!("🍄 Spore Swarm Local — 已索引本機 {} 個檔案", entries.len());
    for (i, node) in nodes.iter().enumerate() {
        match push_pool_to_node(node, &shard_vecs[i]) {
            Ok(ms) => println!(
                "  ✅ {} 灌入 {} 筆 ({:.1} ms)",
                node.name,
                shard_vecs[i].len(),
                ms
            ),
            Err(e) => println!("  ⚠️  {} 略過 ({})", node.name, e),
        }
    }

    let conns: Vec<Arc<Mutex<PersistentNodeConn>>> = nodes
        .into_iter()
        .map(|spec| Arc::new(Mutex::new(PersistentNodeConn::new(spec))))
        .collect();

    let state = Arc::new(SwarmState {
        conns,
        entries,
        shard_lookup,
    });

    let listener = TcpListener::bind(DEFAULT_API_ADDR).expect("無法綁定 127.0.0.1:18090");
    println!("🔒 100% 離線本機搜尋引擎已就緒: http://{}", DEFAULT_API_ADDR);
    for stream in listener.incoming().flatten() {
        let st = Arc::clone(&state);
        thread::spawn(move || handle_http_request(stream, st));
    }
}
