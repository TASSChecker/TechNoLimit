use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub game_path: String,
    pub nickname: String,
    pub server_host: String,
    pub server_port: String,
    /// Рендер игры: "dx9" | "vulkan" (через DXVK)
    pub renderer: String,
    /// Профиль: "fps" | "balanced" | "eco"
    pub profile: String,
    /// Рендер самого лаунчера: "auto" | "vulkan" | "dx12"
    pub ui_api: String,
    /// Режим фреймгена: "fast" | "high"
    pub fg_quality: String,
    /// Необязательно: имя exe относительно папки игры
    pub launch_exe: String,
    /// Шаблон аргументов. Плейсхолдеры: {host} {port} {nick}
    pub launch_args: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_path: String::new(),
            nickname: String::new(),
            server_host: String::new(),
            server_port: "7777".into(),
            renderer: "dx9".into(),
            profile: "balanced".into(),
            ui_api: "auto".into(),
            fg_quality: "high".into(),
            launch_exe: String::new(),
            launch_args: "-c -h {host} -p {port} -n {nick}".into(),
        }
    }
}

/// Папка данных лаунчера: %AppData%\TechNoLimitLauncher
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("TechNoLimitLauncher")
}

fn file_path() -> PathBuf {
    data_dir().join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(file_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = file_path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, t);
        }
    }
}

pub fn validate_game_path(path: &str) -> (bool, &'static str) {
    let p = std::path::Path::new(path);
    if path.trim().is_empty() || !p.is_dir() {
        return (false, "Укажите папку, где лежит GreenTech.");
    }
    if !p.join("gta_sa.exe").exists() {
        return (false, "В папке не найден gta_sa.exe. Выберите корневую папку сборки.");
    }
    (true, "Папка найдена")
}
