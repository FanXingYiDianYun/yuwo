//! 测试/示例插件：stdin 逐行读 JSON-RPC，initialize → {"ok":true}；
//! pre_llm → eprintln 后回 {"inject":"[echo-plugin 在场]"}；on_message → eprintln。

use std::io::{BufRead, Write};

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
            Err(_) => continue, // 坏行忽略
        };
        let method = v["method"].as_str().unwrap_or("");
        match method {
            "initialize" => {
                let resp = serde_json::json!({ "id": v["id"], "ok": true });
                let _ = writeln!(out, "{resp}");
                let _ = out.flush();
            }
            "pre_llm" => {
                let text = v["params"]["text"].as_str().unwrap_or("");
                eprintln!("[echo] pre_llm");
                let resp = serde_json::json!({ "id": v["id"], "result": { "inject": "[echo-plugin 在场]" } });
                let _ = writeln!(out, "{resp}");
                let _ = out.flush();
                let _ = text;
            }
            "on_message" => {
                let text = v["params"]["text"].as_str().unwrap_or("");
                eprintln!("[echo] on_message: {text}");
            }
            _ => {} // 忽略其他
        }
    }
}
