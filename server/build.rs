// UI3k §3.2：编译期注入版本信息（无新依赖；非 git 环境 / 命令失败一律 "unknown"，不得使 build 失败）。
fn main() {
    // 让 build.rs 因这两个 env 变化而重跑（CI 拉新提交后不重跑则拿旧 SHA）
    println!("cargo:rerun-if-env-changed=YUWO_GIT_SHA_OVERRIDE");
    println!("cargo:rerun-if-env-changed=YUWO_BUILD_DATE_OVERRIDE");
    println!("cargo:rerun-if-changed=build.rs");

    let sha = std::env::var("YUWO_GIT_SHA_OVERRIDE").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| {
        std::process::Command::new("git")
            .args(["rev-parse", "--short", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into())
    });
    let date = std::env::var("YUWO_BUILD_DATE_OVERRIDE").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| {
        std::process::Command::new("date")
            .args(["-u", "+%Y-%m-%d"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into())
    });
    println!("cargo:rustc-env=YUWO_GIT_SHA={sha}");
    println!("cargo:rustc-env=YUWO_BUILD_DATE={date}");

    // UI-3m §2.7：embed-web 时内嵌 ../web/dist（crate 根相对）——编译期确认其存在，缺失即编译失败并提示先构建前端。
    if std::env::var_os("CARGO_FEATURE_EMBED_WEB").is_some() {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from).unwrap_or_default();
        let dist = manifest_dir.parent().map(|p| p.join("web").join("dist")).unwrap_or_default();
        if !dist.join("index.html").exists() {
            eprintln!("error: --features embed-web 需要 {dist:?}/index.html（先 cd web && pnpm build）");
            std::process::exit(1);
        }
        println!("cargo:rerun-if-changed={}", dist.display());
    }
}
