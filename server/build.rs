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
}
