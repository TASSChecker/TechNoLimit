use crate::settings::Settings;
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command, time::Duration};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Profile {
    pub fps: u32,
    pub priority: &'static str,
}

impl Profile {
    pub fn get(id: &str) -> Profile {
        match id {
            "fps" => Profile { fps: 0, priority: "High" },
            "eco" => Profile { fps: 60, priority: "Normal" },
            _ => Profile { fps: 120, priority: "AboveNormal" },
        }
    }
}

fn resolve_exe(s: &Settings) -> Option<PathBuf> {
    let base = PathBuf::from(&s.game_path);
    if !s.launch_exe.trim().is_empty() {
        let p = base.join(s.launch_exe.trim());
        if p.exists() {
            return Some(p);
        }
    }
    ["samp.exe", "crmp.exe", "gta_sa.exe"]
        .iter()
        .map(|n| base.join(n))
        .find(|p| p.exists())
}

pub fn start(s: &Settings, port: u16, profile: &Profile) -> Result<(), String> {
    let exe = resolve_exe(s).ok_or("Не найден исполняемый файл игры.")?;
    let args: Vec<String> = s
        .launch_args
        .split_whitespace()
        .map(|t| {
            t.replace("{host}", &s.server_host)
                .replace("{port}", &port.to_string())
                .replace("{nick}", &s.nickname)
        })
        .collect();

    Command::new(&exe)
        .args(args)
        .current_dir(&s.game_path)
        .spawn()
        .map_err(|e| {
            if e.raw_os_error() == Some(740) {
                "Игре нужны права администратора: запустите лаунчер от имени администратора.".to_string()
            } else {
                e.to_string()
            }
        })?;

    if profile.priority != "Normal" {
        let pr = profile.priority;
        std::thread::spawn(move || {
            // Игру может запускать промежуточный exe, поэтому ждём gta_sa.exe.
            for _ in 0..40 {
                std::thread::sleep(Duration::from_secs(1));
                let script = format!(
                    "$p=Get-Process gta_sa -ErrorAction SilentlyContinue; \
                     if($p){{ $p | ForEach-Object {{ $_.PriorityClass='{pr}' }}; exit 0 }} else {{ exit 1 }}"
                );
                let mut c = Command::new("powershell");
                c.args(["-NoProfile", "-Command", &script]).creation_flags(CREATE_NO_WINDOW);
                if c.status().map(|s| s.success()).unwrap_or(false) {
                    break;
                }
            }
        });
    }
    Ok(())
}
