//! UX improvements for Horizon Offline launcher.
//! Themes, i18n (En/Vi), plugin system, settings UI, log viewer.

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const UX_CONFIG_FILE: &str = "ux-config.json";
const THEMES_DIR: &str = "themes";
const PLUGINS_DIR: &str = "plugins";
const LOGS_DIR: &str = "logs";

/// Supported languages (En/Vi only per user requirement)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    English,
    Vietnamese,
}

impl Default for Language {
    fn default() -> Self {
        Self::English
    }
}

impl Language {
    pub fn code(&self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Vietnamese => "vi",
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Vietnamese => "Tiếng Việt",
        }
    }

    pub fn from_code(code: &str) -> Self {
        match code.to_lowercase().as_str() {
            "vi" | "vietnamese" => Self::Vietnamese,
            _ => Self::English,
        }
    }
}

/// Color theme for the terminal UI
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub colors: ThemeColors,
    pub styles: ThemeStyles,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeColors {
    pub primary: Rgb,
    pub secondary: Rgb,
    pub success: Rgb,
    pub error: Rgb,
    pub warning: Rgb,
    pub info: Rgb,
    pub background: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeStyles {
    pub use_bold: bool,
    pub use_italic: bool,
    pub use_underline: bool,
    pub box_drawing: BoxStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoxStyle {
    Single,
    Double,
    Rounded,
    Heavy,
    Ascii,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

impl Theme {
    pub fn default_dark() -> Self {
        Self {
            name: "Dark".into(),
            colors: ThemeColors {
                primary: Rgb::new(196, 181, 253),   // Violet
                secondary: Rgb::new(109, 40, 217),  // Deep purple
                success: Rgb::new(74, 222, 128),    // Green
                error: Rgb::new(248, 113, 113),     // Red
                warning: Rgb::new(250, 204, 21),    // Yellow
                info: Rgb::new(56, 189, 248),       // Cyan
                background: Rgb::new(15, 15, 20),   // Near black
                text: Rgb::new(241, 245, 249),      // White
                muted: Rgb::new(148, 163, 184),     // Gray
                accent: Rgb::new(250, 204, 21),     // Gold
            },
            styles: ThemeStyles {
                use_bold: true,
                use_italic: false,
                use_underline: false,
                box_drawing: BoxStyle::Rounded,
            },
        }
    }

    pub fn default_light() -> Self {
        Self {
            name: "Light".into(),
            colors: ThemeColors {
                primary: Rgb::new(109, 40, 217),
                secondary: Rgb::new(196, 181, 253),
                success: Rgb::new(22, 163, 74),
                error: Rgb::new(220, 38, 38),
                warning: Rgb::new(202, 138, 4),
                info: Rgb::new(3, 105, 161),
                background: Rgb::new(250, 250, 250),
                text: Rgb::new(17, 17, 17),
                muted: Rgb::new(107, 114, 128),
                accent: Rgb::new(180, 120, 0),
            },
            styles: ThemeStyles {
                use_bold: true,
                use_italic: false,
                use_underline: false,
                box_drawing: BoxStyle::Rounded,
            },
        }
    }

    pub fn high_contrast() -> Self {
        Self {
            name: "High Contrast".into(),
            colors: ThemeColors {
                primary: Rgb::new(255, 255, 0),    // Yellow
                secondary: Rgb::new(0, 255, 255),  // Cyan
                success: Rgb::new(0, 255, 0),      // Green
                error: Rgb::new(255, 0, 0),        // Red
                warning: Rgb::new(255, 165, 0),    // Orange
                info: Rgb::new(0, 255, 255),       // Cyan
                background: Rgb::new(0, 0, 0),     // Black
                text: Rgb::new(255, 255, 255),     // White
                muted: Rgb::new(128, 128, 128),    // Gray
                accent: Rgb::new(255, 255, 0),     // Yellow
            },
            styles: ThemeStyles {
                use_bold: true,
                use_italic: false,
                use_underline: true,
                box_drawing: BoxStyle::Heavy,
            },
        }
    }

    pub fn ansi_color(&self, color: Rgb) -> String {
        format!("\x1b[38;2;{};{};{}m", color.r, color.g, color.b)
    }

    pub fn ansi_bg_color(&self, color: Rgb) -> String {
        format!("\x1b[48;2;{};{};{}m", color.r, color.g, color.b)
    }

    pub fn reset(&self) -> String {
        "\x1b[0m".into()
    }

    pub fn bold(&self) -> String {
        if self.styles.use_bold { "\x1b[1m".into() } else { "".into() }
    }
}

/// Translation system (En/Vi)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Translations {
    pub lang: Language,
    pub strings: HashMap<String, String>,
}

impl Translations {
    pub fn load(lang: Language) -> Self {
        let mut strings = HashMap::new();
        
        // Base English strings
        let en_strings = Self::english_strings();
        strings.extend(en_strings);
        
        // Override with Vietnamese if needed
        if lang == Language::Vietnamese {
            let vi_strings = Self::vietnamese_strings();
            strings.extend(vi_strings);
        }
        
        Self { lang, strings }
    }
    
    pub fn t(&self, key: &str) -> String {
        self.strings.get(key).cloned().unwrap_or_else(|| key.into())
    }
    
    fn english_strings() -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("menu.play".into(), "PLAY".into());
        m.insert("menu.nickname".into(), "Nickname".into());
        m.insert("menu.minecraft_folder".into(), "Minecraft Folder".into());
        m.insert("menu.check_files".into(), "Check Files".into());
        m.insert("menu.game_folder".into(), "Game Folder".into());
        m.insert("menu.update_client".into(), "Update Client".into());
        m.insert("menu.import_settings".into(), "Import Settings".into());
        m.insert("menu.update_check".into(), "Check Updates".into());
        m.insert("menu.profiles".into(), "Profiles".into());
        m.insert("menu.servers".into(), "Servers".into());
        m.insert("menu.performance".into(), "Performance".into());
        m.insert("menu.exit".into(), "Exit".into());
        m.insert("profile.create".into(), "Create Profile".into());
        m.insert("profile.rename".into(), "Rename".into());
        m.insert("profile.delete".into(), "Delete".into());
        m.insert("profile.switch".into(), "Switch".into());
        m.insert("profile.backups".into(), "World Backups".into());
        m.insert("backup.create".into(), "Create Backup".into());
        m.insert("backup.restore".into(), "Restore".into());
        m.insert("backup.delete".into(), "Delete".into());
        m.insert("server.add".into(), "Add Server".into());
        m.insert("server.edit".into(), "Edit Server".into());
        m.insert("server.favorite".into(), "Toggle Favorite".into());
        m.insert("server.ping".into(), "Ping All".into());
        m.insert("server.delete".into(), "Delete Server".into());
        m.insert("server.connect".into(), "Copy Address".into());
        m.insert("perf.profile_perf".into(), "Profile: Performance".into());
        m.insert("perf.profile_balanced".into(), "Profile: Balanced".into());
        m.insert("perf.profile_quality".into(), "Profile: Quality".into());
        m.insert("perf.profile_custom".into(), "Profile: Custom".into());
        m.insert("perf.auto_ram".into(), "Auto RAM".into());
        m.insert("perf.fixed_heap".into(), "Fixed Heap".into());
        m.insert("perf.java_path".into(), "Java Path".into());
        m.insert("perf.custom_args".into(), "Custom Args".into());
        m.insert("perf.pack_optimize".into(), "Pack Optimization".into());
        m.insert("perf.run_optimize".into(), "Run Optimization".into());
        m.insert("rp.resource_packs".into(), "Resource Packs".into());
        m.insert("rp.shader_packs".into(), "Shader Packs".into());
        m.insert("rp.toggle".into(), "Toggle".into());
        m.insert("rp.priority_up".into(), "Priority Up".into());
        m.insert("rp.priority_down".into(), "Priority Down".into());
        m.insert("rp.add_manual".into(), "Add Manual".into());
        m.insert("rp.scan".into(), "Scan Folders".into());
        m.insert("rp.remove".into(), "Remove".into());
        m.insert("modloader.scan".into(), "Rescan".into());
        m.insert("common.back".into(), "Back".into());
        m.insert("common.cancel".into(), "Cancel".into());
        m.insert("common.confirm".into(), "Confirm").into());
        m.insert("common.yes".into(), "Yes").into());
        m.insert("common.no".into(), "No").into());
        m.insert("common.loading".into(), "Loading...").into());
        m.insert("common.error".into(), "Error").into());
        m.insert("common.success".into(), "Success").into());
        m.insert("common.warning".into(), "Warning").into());
        m.insert("common.info".into(), "Info").into());
        m
    }
    
    fn vietnamese_strings() -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("menu.play".into(), "CHƠI".into());
        m.insert("menu.nickname".into(), "Nick").into());
        m.insert("menu.minecraft_folder".into(), "Thư mục Minecraft".into());
        m.insert("menu.check_files".into(), "Kiểm tra file".into());
        m.insert("menu.game_folder".into(), "Thư mục game".into());
        m.insert("menu.update_client".into(), "Cập nhật Client".into());
        m.insert("menu.import_settings".into(), "Import cài đặt".into());
        m.insert("menu.update_check".into(), "Kiểm tra cập nhật".into());
        m.insert("menu.profiles".into(), "Profiles".into());
        m.insert("menu.servers".into(), "Servers".into());
        m.insert("menu.performance".into(), "Hiệu suất".into());
        m.insert("menu.exit".into(), "Thoát".into());
        m.insert("profile.create".into(), "Tạo Profile".into());
        m.insert("profile.rename".into(), "Đổi tên".into());
        m.insert("profile.delete".into(), "Xóa".into());
        m.insert("profile.switch".into(), "Chuyển đổi".into());
        m.insert("profile.backups".into(), "Backup World".into());
        m.insert("backup.create".into(), "Tạo Backup".into());
        m.insert("backup.restore".into(), "Khôi phục".into());
        m.insert("backup.delete".into(), "Xóa".into());
        m.insert("server.add".into(), "Thêm Server".into());
        m.insert("server.edit".into(), "Sửa Server".into());
        m.insert("server.favorite".into(), "Yêu thích".into());
        m.insert("server.ping".into(), "Ping All".into());
        m.insert("server.delete".into(), "Xóa Server".into());
        m.insert("server.connect".into(), "Copy Địa chỉ".into());
        m.insert("perf.profile_perf".into(), "Hồ sơ: Hiệu suất".into());
        m.insert("perf.profile_balanced".into(), "Hồ sơ: Cân bằng".into());
        m.insert("perf.profile_quality".into(), "Hồ sơ: Chất lượng".into());
        m.insert("perf.profile_custom".into(), "Hồ sơ: Tùy chỉnh".into());
        m.insert("perf.auto_ram".into(), "RAM Tự động".into());
        m.insert("perf.fixed_heap".into(), "Heap cố định".into());
        m.insert("perf.java_path".into(), "Đường dẫn Java".into());
        m.insert("perf.custom_args".into(), "Tham số tùy chỉnh".into());
        m.insert("perf.pack_optimize".into(), "Tối ưu Pack".into());
        m.insert("perf.run_optimize".into(), "Chạy tối ưu".into());
        m.insert("rp.resource_packs".into(), "Resource Packs".into());
        m.insert("rp.shader_packs".into(), "Shader Packs".into());
        m.insert("rp.toggle".into(), "Bật/Tắt".into());
        m.insert("rp.priority_up".into(), "Tăng ưu tiên".into());
        m.insert("rp.priority_down".into(), "Giảm ưu tiên".into());
        m.insert("rp.add_manual".into(), "Thêm thủ công".into());
        m.insert("rp.scan".into(), "Quét thư mục".into());
        m.insert("rp.remove".into(), "Xóa".into());
        m.insert("modloader.scan".into(), "Quét lại".into());
        m.insert("common.back".into(), "Quay lại".into());
        m.insert("common.cancel".into(), "Hủy".into());
        m.insert("common.confirm".into(), "Xác nhận").into());
        m.insert("common.yes".into(), "Có").into());
        m.insert("common.no".into(), "Không").into());
        m.insert("common.loading".into(), "Đang tải...").into());
        m.insert("common.error".into(), "Lỗi").into());
        m.insert("common.success".into(), "Thành công").into());
        m.insert("common.warning".into(), "Cảnh báo").into());
        m.insert("common.info".into(), "Thông tin").into());
        m
    }
}

/// UX Configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UxConfig {
    pub language: Language,
    pub theme: String,
    pub animations_enabled: bool,
    pub compact_mode: bool,
    pub show_timestamps: bool,
    pub log_level: LogLevel,
    pub auto_save_settings: bool,
    pub confirm_destructive_actions: bool,
    pub keybindings: KeyBindings,
}

impl Default for UxConfig {
    fn default() -> Self {
        Self {
            language: Language::English,
            theme: "Dark".into(),
            animations_enabled: true,
            compact_mode: false,
            show_timestamps: true,
            log_level: LogLevel::Info,
            auto_save_settings: true,
            confirm_destructive_actions: true,
            keybindings: KeyBindings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyBindings {
    pub up: String,
    pub down: String,
    pub select: String,
    pub back: String,
    pub quit: String,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            up: "k".into(),
            down: "j".into(),
            select: "Enter".into(),
            back: "Esc".into(),
            quit: "q".into(),
        }
    }
}

impl UxConfig {
    pub fn load(root: &Path) -> Self {
        let path = root.join(UX_CONFIG_FILE);
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(config) = serde_json::from_str::<UxConfig>(&content) {
                return config;
            }
        }
        Self::default()
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = root.join(UX_CONFIG_FILE);
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, content).map_err(|e| e.to_string())
    }
}

/// Plugin system
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub entry_point: String, // Path to main file (JS/WASM/Rust)
    pub enabled: bool,
    pub permissions: PluginPermissions,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PluginPermissions {
    pub file_read: bool,
    pub file_write: bool,
    pub network: bool,
    pub process_spawn: bool,
    pub ui_access: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub plugins: Vec<Plugin>,
}

impl PluginManifest {
    pub fn load(root: &Path) -> Self {
        let path = root.join(PLUGINS_DIR).join("manifest.json");
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(manifest) = serde_json::from_str::<PluginManifest>(&content) {
                return manifest;
            }
        }
        Self { plugins: vec![] }
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let plugins_dir = root.join(PLUGINS_DIR);
        fs::create_dir_all(&plugins_dir).map_err(|e| e.to_string())?;
        let path = plugins_dir.join("manifest.json");
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, content).map_err(|e| e.to_string())
    }
}

/// Log viewer entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: u64,
    pub level: LogLevel,
    pub module: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogViewer {
    pub entries: Vec<LogEntry>,
    pub filter_level: Option<LogLevel>,
    pub filter_module: Option<String>,
    pub max_entries: usize,
}

impl LogViewer {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            filter_level: None,
            filter_module: None,
            max_entries,
        }
    }

    pub fn add(&mut self, level: LogLevel, module: &str, message: &str) {
        let entry = LogEntry {
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            level,
            module: module.into(),
            message: message.into(),
        };
        self.entries.push(entry);
        if self.entries.len() > self.max_entries {
            self.entries.remove(0);
        }
    }

    pub fn get_filtered(&self) -> Vec<&LogEntry> {
        self.entries.iter()
            .filter(|e| self.filter_level.map_or(true, |l| e.level >= l))
            .filter(|e| self.filter_module.as_ref().map_or(true, |m| e.module.contains(m)))
            .collect()
    }
}

/// Settings UI helper
pub struct SettingsUI {
    pub sections: Vec<SettingsSection>,
}

#[derive(Debug, Clone)]
pub struct SettingsSection {
    pub title: String,
    pub items: Vec<SettingsItem>,
}

#[derive(Debug, Clone)]
pub enum SettingsItem {
    Bool { key: String, label: String, value: bool, description: String },
    String { key: String, label: String, value: String, description: String },
    Number { key: String, label: String, value: f64, min: f64, max: f64, step: f64, description: String },
    Enum { key: String, label: String, value: String, options: Vec<(String, String)>, description: String },
    Action { key: String, label: String, description: String },
}

impl SettingsUI {
    pub fn new() -> Self {
        Self { sections: Vec::new() }
    }

    pub fn add_section(&mut self, title: &str) -> &mut SettingsSection {
        self.sections.push(SettingsSection {
            title: title.into(),
            items: Vec::new(),
        });
        self.sections.last_mut().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_colors() {
        let theme = Theme::default_dark();
        assert_eq!(theme.colors.primary.r, 196);
        assert_eq!(theme.colors.success.g, 222);
    }

    #[test]
    fn language_switching() {
        let en = Translations::load(Language::English);
        let vi = Translations::load(Language::Vietnamese);
        
        assert_eq!(en.t("menu.play"), "PLAY");
        assert_eq!(vi.t("menu.play"), "CHƠI");
    }

    #[test]
    fn ux_config_default() {
        let config = UxConfig::default();
        assert_eq!(config.language, Language::English);
        assert!(config.animations_enabled);
    }

    #[test]
    fn log_viewer_filtering() {
        let mut viewer = LogViewer::new(100);
        viewer.add(LogLevel::Info, "test", "info message");
        viewer.add(LogLevel::Error, "test", "error message");
        viewer.add(LogLevel::Debug, "other", "debug message");
        
        viewer.filter_level = Some(LogLevel::Warning);
        let filtered = viewer.get_filtered();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].level, LogLevel::Error);
    }
}