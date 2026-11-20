//! 慢响应测试插件：initialize 立即应答；pre_llm 故意 sleep 10s 不应答（验证 3s 超时跳过）。

use std::io::{BufRead, Write};
use std::time::Duration;

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let v: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        match v["method"].as_str().unwrap_or("") {
            "initialize" => {
                let resp = serde_json::json!({ "id": v["id"], "ok": true });
                let _ = writeln!(out, "{resp}");
                let _ = out.flush();
            }
            "pre_llm" => {
                // 故意慢：10s 后才应答（调用方 3s 超时应先跳过）
                std::thread::sleep(Duration::from_secs(10));
                let resp = serde_json::json!({ "id": v["id"], "result": { "inject": "太慢了" } });
                let _ = writeln!(out, "{resp}");
                let _ = out.flush();
            }
            _ => {}
        }
    }
}
