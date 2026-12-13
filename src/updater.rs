use std::{io::Read, os::windows::process::CommandExt, process::Command, time::Duration};

/// Впиши свой репозиторий "user/repo", чтобы заработало автообновление.
pub const REPO: &str = "TASSChecker/TechNoLimit";

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent("TechNoLimitLauncher/1.0")
        .timeout(Duration::from_secs(180))
        .build()
}

fn parse(v: &str) -> Vec<u32> {
    v.trim_start_matches('v').split('.').filter_map(|x| x.parse().ok()).collect()
}

/// Возвращает (версия, ссылка на exe), если есть более новая версия.
pub fn check() -> Option<(String, String)> {
    if REPO.starts_with("OWNER") {
        return None;
    }
    let rel: serde_json::Value = agent()
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .call()
        .ok()?
        .into_json()
        .ok()?;
    let tag = rel["tag_name"].as_str()?.trim_start_matches('v').to_string();
    if parse(&tag) <= parse(env!("CARGO_PKG_VERSION")) {
        return None;
    }
    let url = rel["assets"].as_array()?.iter().find_map(|a| {
        let n = a["name"].as_str()?;
        if n.to_lowercase().ends_with(".exe") {
            a["browser_download_url"].as_str().map(String::from)
        } else {
            None
        }
    })?;
    Some((tag, url))
}

pub fn apply(url: &str) -> Result<(), String> {
    let me = std::env::current_exe().map_err(es)?;
    let tmp = std::env::temp_dir().join("TechNoLimitLauncher.new.exe");
    let mut buf = Vec::new();
    agent().get(url).call().map_err(es)?.into_reader().read_to_end(&mut buf).map_err(es)?;
    std::fs::write(&tmp, buf).map_err(es)?;
    let script = std::env::temp_dir().join("tnl_update.cmd");
    std::fs::write(
        &script,
        format!(
            "@echo off\r\ntimeout /t 2 /nobreak >nul\r\nmove /y \"{}\" \"{}\"\r\nstart \"\" \"{}\"\r\ndel \"%~f0\"\r\n",
            tmp.display(),
            me.display(),
            me.display()
        ),
    )
    .map_err(es)?;
    Command::new("cmd")
        .args(["/c", &script.to_string_lossy()])
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(es)?;
    Ok(())
}
