use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::Duration,
};

const MARKER: &str = ".technolimit-dxvk";
const BACKUP: &str = "d3d9.dll.tnl_backup";
const CONF_HEADER: &str = "# technolimit-managed";

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent("TechNoLimitLauncher/1.0")
        .timeout(Duration::from_secs(180))
        .build()
}

pub fn is_installed(game: &str) -> bool {
    Path::new(game).join(MARKER).exists()
}

/// Ставит DXVK (DX9 -> Vulkan). Игра 32-битная, берём x32/d3d9.dll.
pub fn ensure_installed(game: &str, fps: u32, report: &dyn Fn(String)) -> Result<(), String> {
    if !is_installed(game) {
        report("Загрузка DXVK…".into());
        let a = agent();
        let rel: serde_json::Value = a
            .get("https://api.github.com/repos/doitsujin/dxvk/releases/latest")
            .call()
            .map_err(es)?
            .into_json()
            .map_err(es)?;
        let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
        let url = rel["assets"]
            .as_array()
            .and_then(|arr| {
                arr.iter().find_map(|x| {
                    let n = x["name"].as_str()?;
                    if n.starts_with("dxvk-") && n.ends_with(".tar.gz") && !n.contains("native") {
                        x["browser_download_url"].as_str().map(String::from)
                    } else {
                        None
                    }
                })
            })
            .ok_or("В релизе DXVK не найден архив.")?;

        let mut buf = Vec::new();
        a.get(&url)
            .call()
            .map_err(es)?
            .into_reader()
            .read_to_end(&mut buf)
            .map_err(es)?;

        report("Установка DXVK…".into());
        let dll = Path::new(game).join("d3d9.dll");
        if dll.exists() {
            fs::copy(&dll, Path::new(game).join(BACKUP)).map_err(es)?;
        }
        let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(&buf[..]));
        let mut done = false;
        for entry in ar.entries().map_err(es)? {
            let mut e = entry.map_err(es)?;
            let p = e.path().map_err(es)?.to_string_lossy().replace('\\', "/");
            if p.ends_with("x32/d3d9.dll") {
                let mut out = fs::File::create(&dll).map_err(es)?;
                io::copy(&mut e, &mut out).map_err(es)?;
                done = true;
                break;
            }
        }
        if !done {
            return Err("В архиве DXVK нет x32/d3d9.dll.".into());
        }
        fs::write(Path::new(game).join(MARKER), tag).map_err(es)?;
    }
    write_conf(game, fps);
    Ok(())
}

pub fn uninstall(game: &str) {
    if !is_installed(game) {
        return;
    }
    let g = Path::new(game);
    let _ = fs::remove_file(g.join("d3d9.dll"));
    let bak = g.join(BACKUP);
    if bak.exists() {
        let _ = fs::rename(bak, g.join("d3d9.dll"));
    }
    let conf = g.join("dxvk.conf");
    if fs::read_to_string(&conf).map(|t| t.starts_with(CONF_HEADER)).unwrap_or(false) {
        let _ = fs::remove_file(conf);
    }
    let _ = fs::remove_file(g.join(MARKER));
}

fn write_conf(game: &str, fps: u32) {
    let conf = Path::new(game).join("dxvk.conf");
    // чужой конфиг не трогаем
    if let Ok(t) = fs::read_to_string(&conf) {
        if !t.starts_with(CONF_HEADER) {
            return;
        }
    }
    let _ = fs::write(conf, format!("{CONF_HEADER}\r\nd3d9.maxFrameRate = {fps}\r\n"));
}
