//! Two independent GitHub update channels. Only verified executable payloads are installed;
//! game data and settings are outside this module's write set.
//!
//! Features:
//! - Resume download with Range headers
//! - Configurable timeout, retry with exponential backoff
//! - Detailed progress: speed, ETA, MB downloaded/total
//! - Better error context and user-friendly messages

use crate::ui::Task;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    digest::{Context, SHA256},
    signature::{ED25519, UnparsedPublicKey},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const OUR_REPO: &str = "holodse-web/horizon-offline";
const OFFICIAL_REPO: &str = "horizon-rust/horizon";
const OFFICIAL_ASSET: &str = "horizon-launcher-windows-x64.zip";
const OFFICIAL_KEY: &str = "MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=";
const CONFIG_FILE: &str = "horizon-offline-config.json";
const MAX_RETRIES: u32 = 3;
const BASE_TIMEOUT_SECS: u64 = 15;
const DOWNLOAD_TIMEOUT_SECS: u64 = 600;
const CHUNK_SIZE: usize = 65536;

/// Cấu hình update - có thể customize qua file JSON
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateConfig {
    /// Timeout kết nối (giây)
    pub connect_timeout_secs: u64,
    /// Timeout đọc dữ liệu (giây)
    pub read_timeout_secs: u64,
    /// Timeout download file lớn (giây)
    pub download_timeout_secs: u64,
    /// Số lần retry tối đa
    pub max_retries: u32,
    /// Base delay cho exponential backoff (ms)
    pub base_retry_delay_ms: u64,
    /// Max delay cho retry (ms)
    pub max_retry_delay_ms: u64,
    /// Có enable resume download không
    pub enable_resume: bool,
    /// Số thread download song song (1 = sequential)
    pub parallel_downloads: usize,
    /// Mirror URLs (ưu tiên theo thứ tự)
    pub mirrors: Vec<String>,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 5,
            read_timeout_secs: 15,
            download_timeout_secs: 600,
            max_retries: 3,
            base_retry_delay_ms: 5000,
            max_retry_delay_ms: 30000,
            enable_resume: true,
            parallel_downloads: 2,
            mirrors: vec![],
        }
    }
}

impl UpdateConfig {
    fn load(root: &Path) -> Self {
        let config_path = root.join(CONFIG_FILE);
        if let Ok(content) = fs::read_to_string(&config_path) {
            if let Ok(config) = serde_json::from_str::<UpdateConfig>(&content) {
                return config;
            }
        }
        // Tạo default config file nếu chưa có
        let default = Self::default();
        let _ = default.save(root);
        default
    }

    fn save(&self, root: &Path) -> Result<(), String> {
        let config_path = root.join(CONFIG_FILE);
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(config_path, content).map_err(|e| e.to_string())
    }
}

/// Thông tin tiến độ download chi tiết
#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_bps: f64,        // bytes per second
    pub eta_secs: Option<u64>, // estimated time remaining
    pub started_at: Instant,
    pub last_update: Instant,
}

impl DownloadProgress {
    fn new(total: u64) -> Self {
        let now = Instant::now();
        Self {
            bytes_downloaded: 0,
            total_bytes: total,
            speed_bps: 0.0,
            eta_secs: None,
            started_at: now,
            last_update: now,
        }
    }

    fn update(&mut self, bytes: u64) {
        let now = Instant::now();
        self.bytes_downloaded = bytes;
        let elapsed = now.duration_since(self.started_at).as_secs_f64();
        if elapsed > 0.0 {
            self.speed_bps = bytes as f64 / elapsed;
            if self.speed_bps > 0.0 && self.total_bytes > bytes {
                let remaining = self.total_bytes - bytes;
                self.eta_secs = Some((remaining as f64 / self.speed_bps) as u64);
            }
        }
        self.last_update = now;
    }

    fn format_speed(&self) -> String {
        if self.speed_bps >= 1_048_576.0 {
            format!("{:.2} MB/s", self.speed_bps / 1_048_576.0)
        } else if self.speed_bps >= 1024.0 {
            format!("{:.2} KB/s", self.speed_bps / 1024.0)
        } else {
            format!("{:.0} B/s", self.speed_bps)
        }
    }

    fn format_eta(&self) -> String {
        match self.eta_secs {
            Some(secs) if secs > 0 => {
                let mins = secs / 60;
                let secs = secs % 60;
                if mins > 0 {
                    format!("{:02}:{:02}", mins, secs)
                } else {
                    format!("00:{:02}", secs)
                }
            }
            _ => "--:--".to_string(),
        }
    }

    fn format_downloaded(&self) -> String {
        format!(
            "{:.1} / {:.1} MB",
            self.bytes_downloaded as f64 / 1_048_576.0,
            self.total_bytes as f64 / 1_048_576.0
        )
    }

    fn percentage(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.bytes_downloaded as f32 / self.total_bytes as f32 * 100.0).min(100.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u64, u64, u64);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let text = text
            .strip_prefix("launcher@")
            .or_else(|| text.strip_prefix("launcher-v"))
            .or_else(|| text.strip_prefix('v'))
            .unwrap_or(text);
        let parts = text
            .split('.')
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        (parts.len() == 3).then(|| Self(parts[0], parts[1], parts[2]))
    }
    fn text(self) -> String {
        format!("{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

impl Release {
    fn asset(&self, name: &str) -> Result<&Asset, String> {
        self.assets
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| format!("{}: missing asset {name}", self.tag_name))
    }
}

/// HTTP client với retry, resume, progress tracking
struct HttpClient {
    agent: ureq::Agent,
    api: String,
    fixture: bool,
    config: UpdateConfig,
}

impl HttpClient {
    fn new(config: UpdateConfig) -> Self {
        let mut api = "https://api.github.com".to_string();
        let mut fixture = false;
        if cfg!(debug_assertions) {
            if let Ok(value) = std::env::var("HORIZON_OFFLINE_TEST_API") {
                if value.starts_with("http://127.0.0.1:") {
                    api = value.trim_end_matches('/').into();
                    fixture = true;
                }
            }
        }
        Self {
            api,
            fixture,
            config: config.clone(),
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(config.connect_timeout_secs))
                .timeout_read(Duration::from_secs(config.read_timeout_secs))
                .user_agent(concat!("Horizon-Offline/", env!("CARGO_PKG_VERSION")))
                .build(),
        }
    }

    /// Thực hiện request với retry và exponential backoff
    fn request_with_retry<F, T>(&self, mut f: F) -> Result<T, String>
    where
        F: FnMut() -> Result<T, String>,
    {
        let mut last_err = String::new();
        for attempt in 0..=self.config.max_retries {
            match f() {
                Ok(val) => return Ok(val),
                Err(e) => {
                    last_err = e;
                    if attempt < self.config.max_retries {
                        let delay = (self.config.base_retry_delay_ms * 2_u64.pow(attempt))
                            .min(self.config.max_retry_delay_ms);
                        thread::sleep(Duration::from_millis(delay));
                    }
                }
            }
        }
        Err(format!("Failed after {} retries: {}", self.config.max_retries, last_err))
    }

    fn get_bytes(&self, url: &str, limit: u64, timeout: u64) -> Result<Vec<u8>, String> {
        self.request_with_retry(|| {
            let response = self
                .agent
                .get(url)
                .timeout(Duration::from_secs(timeout))
                .set("Accept", "application/vnd.github+json")
                .call()
                .map_err(|e| format!("GitHub request failed: {e}"))?;
            let mut bytes = Vec::new();
            response
                .into_reader()
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 > limit {
                return Err("Response too large".into());
            }
            Ok(bytes)
        })
    }

    fn release_list(&self, repo: &str, latest: bool) -> Result<Vec<Release>, String> {
        let suffix = if latest {
            "/releases/latest"
        } else {
            "/releases?per_page=100"
        };
        let bytes = self.get_bytes(
            &format!("{}/repos/{repo}{suffix}", self.api),
            4 * 1024 * 1024,
            self.config.read_timeout_secs,
        )?;
        if latest {
            serde_json::from_slice(&bytes).map(|r| vec![r])
        } else {
            serde_json::from_slice(&bytes)
        }
        .map_err(|e| format!("Invalid GitHub response: {e}"))
    }

    fn validate_url(&self, repo: &str, asset: &Asset) -> Result<(), String> {
        let expected_prefix = format!("https://github.com/{repo}/releases/download/");
        if asset.browser_download_url.starts_with(&expected_prefix)
            || (self.fixture
                && asset
                    .browser_download_url
                    .starts_with(&(self.api.clone() + "/")))
        {
            Ok(())
        } else {
            Err("Release contains unauthorized download URL".into())
        }
    }

    fn signed_hash(&self, release: &Release, name: &str) -> Result<String, String> {
        let sums = release.asset("SHA256SUMS")?;
        let sig = release.asset("SHA256SUMS.sig")?;
        self.validate_url(OFFICIAL_REPO, sums)?;
        self.validate_url(OFFICIAL_REPO, sig)?;
        let sums = self.get_bytes(&sums.browser_download_url, 1024 * 1024, 15)?;
        let sig = self.get_bytes(&sig.browser_download_url, 16384, 15)?;
        verify_signed_hash(&release.tag_name, name, &sums, &sig, OFFICIAL_KEY)
    }

    /// Download với resume support, progress tracking chi tiết
    fn download(
        &self,
        repo: &str,
        asset: &Asset,
        signed: Option<&str>,
        target: &Path,
        task: &Task,
    ) -> Result<(), String> {
        self.validate_url(repo, asset)?;
        let expected_hash = asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .filter(|s| valid_hash(s))
            .ok_or("Release missing valid SHA-256 digest")?;
        if signed.is_some_and(|hash| !hash.eq_ignore_ascii_case(expected_hash)) {
            return Err("Signed hash mismatch with GitHub".into());
        }
        if asset.size == 0 || asset.size > 256 * 1024 * 1024 {
            return Err("Invalid asset size".into());
        }

        // Resume: kiểm tra file tạm đã tải bao nhiêu
        let temp_path = target.with_extension("zip.part");
        let mut downloaded = 0u64;
        let mut file = if self.config.enable_resume && temp_path.exists() {
            let meta = fs::metadata(&temp_path).map_err(|e| e.to_string())?;
            downloaded = meta.len();
            if downloaded > asset.size {
                // File corrupt, xóa và tải lại
                let _ = fs::remove_file(&temp_path);
                File::create(&temp_path).map_err(|e| e.to_string())?
            } else {
                OpenOptions::new().write(true).append(true).open(&temp_path).map_err(|e| e.to_string())?
            }
        } else {
            File::create(&temp_path).map_err(|e| e.to_string())?
        };

        // Tạo Range header nếu resume
        let range_header = if downloaded > 0 && self.config.enable_resume {
            format!("bytes={}-", downloaded)
        } else {
            String::new()
        };

        // Progress tracking
        let mut progress = DownloadProgress::new(asset.size);
        progress.bytes_downloaded = downloaded;
        let mut hash = Context::new(&SHA256);
        let mut buffer = [0u8; CHUNK_SIZE];

        // Download loop với retry
        self.request_with_retry(|| {
            let mut request = self.agent.get(&asset.browser_download_url);
            if !range_header.is_empty() {
                request = request.set("Range", &range_header);
            }
            let response = request
                .timeout(Duration::from_secs(self.config.download_timeout_secs))
                .call()
                .map_err(|e| format!("Download failed: {e}"))?;

            // Kiểm tra status code
            let status = response.status();
            if downloaded > 0 && status != 206 {
                // Server không hỗ trợ resume, tải lại từ đầu
                downloaded = 0;
                file = File::create(&temp_path).map_err(|e| e.to_string())?;
                hash = Context::new(&SHA256);
            } else if status != 200 && status != 206 {
                return Err(format!("HTTP {}: {}", status, response.status_text()));
            }

            let mut reader = response.into_reader();
            loop {
                let count = reader.read(&mut buffer).map_err(|e| e.to_string())?;
                if count == 0 {
                    break;
                }
                downloaded += count as u64;
                if downloaded > asset.size {
                    return Err("Downloaded size exceeds expected".into());
                }
                file.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
                hash.update(&buffer[..count]);
                progress.update(downloaded);
                // Update task progress
                task.progress(downloaded, asset.size);
            }
            Ok(())
        })?;

        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);

        // Verify hash
        let actual_hash = hex(hash.finish().as_ref());
        if !actual_hash.eq_ignore_ascii_case(expected_hash) {
            let _ = fs::remove_file(&temp_path);
            return Err("Download corrupted: SHA-256 mismatch".into());
        }

        // Rename temp -> final
        if target.exists() {
            fs::remove_file(target).map_err(|e| e.to_string())?;
        }
        fs::rename(&temp_path, target).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn verify_signed_hash(
    tag: &str,
    name: &str,
    sums: &[u8],
    signatures: &[u8],
    key: &str,
) -> Result<String, String> {
    let key = STANDARD.decode(key).map_err(|e| e.to_string())?;
    let mut message = format!("horizon release {tag}\n").into_bytes();
    message.extend_from_slice(sums);
    let verified = String::from_utf8_lossy(signatures)
        .lines()
        .filter_map(|line| STANDARD.decode(line.trim()).ok())
        .any(|sig| {
            UnparsedPublicKey::new(&ED25519, &key)
                .verify(&message, &sig)
                .is_ok()
        });
    if !verified {
        return Err("Horizon signature verification failed; update not installed".into());
    }
    std::str::from_utf8(sums)
        .map_err(|e| e.to_string())?
        .lines()
        .find_map(|line| {
            let (hash, file) = line.split_once(' ')?;
            let file = file.strip_prefix([' ', '*']).unwrap_or(file);
            (file == name && valid_hash(hash)).then(|| hash.to_ascii_lowercase())
        })
        .ok_or_else(|| format!("Signed list missing {name}"))
}

fn newest(releases: Vec<Release>, official: bool) -> Option<(Version, Release)> {
    releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter(|r| {
            !official || r.tag_name.starts_with("launcher@") || r.tag_name.starts_with("launcher-v")
        })
        .filter_map(|r| Some((Version::parse(&r.tag_name)?, r)))
        .filter(|(v, r)| {
            if official {
                r.asset(OFFICIAL_ASSET).is_ok()
            } else {
                r.asset(&format!("Horizon-Offline-{}.zip", v.text())).is_ok()
            }
        })
        .max_by_key(|(v, _)| *v)
}

fn binary_version(path: &Path, name: &str, work: &Path) -> Result<Version, String> {
    let output = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .env("HORIZON_LAUNCHER_HOME", work.join("launcher"))
        .env("HORIZON_HOME", work.join("game"))
        .env("HORIZON_LAUNCHER_NO_SELF_UPDATE", "1")
        .env("HORIZON_OFFLINE_NO_UPDATE", "1")
        .output()
        .map_err(|e| format!("Failed to get {name} version: {e}"))?;
    if !output.status.success() {
        return Err(format!("{name} did not report version"));
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .strip_prefix(name)
        .and_then(|v| Version::parse(v.trim()))
        .ok_or_else(|| format!("{name}: unknown version format"))
}

fn unpack_exe(archive: &Path, filename: &str, target: &Path) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let matches: Vec<_> = (0..zip.len())
        .filter(|i| {
            zip.by_index(*i).ok().is_some_and(|f| {
                f.enclosed_name()
                    .is_some_and(|p| p.file_name().is_some_and(|n| n == filename))
                    && !f.is_dir()
            })
        })
        .collect();
    if matches.len() != 1 {
        return Err(format!("Archive must contain exactly one {filename}"));
    }
    let mut entry = zip.by_index(matches[0]).map_err(|e| e.to_string())?;
    if entry.size() > 128 * 1024 * 1024 || entry.size() < 2 {
        return Err("Invalid EXE size".into());
    }
    let mut file = File::create(target).map_err(|e| e.to_string())?;
    std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    let mut magic = [0u8; 2];
    File::open(target)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map_err(|e| e.to_string())?;
    if magic != *b"MZ" {
        return Err("Downloaded file is not a Windows EXE".into());
    }
    Ok(())
}

struct Lock {
    file: Option<File>,
    path: PathBuf,
}
impl Lock {
    fn take(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let path = root.join("update.lock");
        let mut options = OpenOptions::new();
        options.write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.create(true).truncate(false).share_mode(0);
        }
        #[cfg(not(windows))]
        options.create_new(true);
        let file = options
            .open(&path)
            .map_err(|_| "Update already running in another window".to_string())?;
        Ok(Self {
            file: Some(file),
            path,
        })
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        self.file.take();
        let _ = fs::remove_file(&self.path);
    }
}

pub(super) struct Outcome {
    pub messages: Vec<String>,
    pub restarted: bool,
    pub connected: bool,
}

fn install(
    http: &HttpClient,
    release: &Release,
    version: Version,
    official: bool,
    exe: &Path,
    work: &Path,
) -> Result<(), String> {
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let (repo, binary, asset_name, title) = if official {
        (
            OFFICIAL_REPO,
            "horizon-launcher.exe",
            OFFICIAL_ASSET.to_string(),
            "Horizon Launcher",
        )
    } else {
        (
            OUR_REPO,
            "horizon-offline.exe",
            format!("Horizon-Offline-{}.zip", version.text()),
            "Horizon Offline",
        )
    };
    let asset = release.asset(&asset_name)?;
    let task = Task::new(&format!("{title} {} · downloading", version.text()));
    let signed = if official {
        Some(http.signed_hash(release, &asset_name)?)
    } else {
        None
    };
    let archive = work.join("download.zip");
    http.download(repo, asset, signed.as_deref(), &archive, &task)?;
    task.finish();
    let task = Task::new(&format!("{title} · verifying & installing"));
    let staged = work.join(binary);
    unpack_exe(&archive, binary, &staged)?;
    let command_name = binary.trim_end_matches(".exe");
    if binary_version(&staged, command_name, work)? != version {
        return Err("Downloaded EXE version mismatch".into());
    }
    let backup = work
        .parent()
        .ok_or("No backup directory")?
        .join(format!("{binary}.previous"));
    fs::copy(exe, &backup).map_err(|e| format!("Failed to backup previous version: {e}"))?;
    if official {
        fs::rename(&staged, exe)
            .map_err(|e| format!("Failed to replace Horizon; previous file kept: {e}"))?;
    } else {
        self_replace::self_replace(&staged)
            .map_err(|e| format!("Failed to self-replace: {e}"))?;
    }
    task.finish();
    Ok(())
}

/// All network failures are nonfatal: an existing prepared game remains available offline.
pub(super) fn run(root: &Path, apply: bool) -> Outcome {
    let mut outcome = Outcome {
        messages: Vec::new(),
        restarted: false,
        connected: false,
    };

    // Load config
    let config = UpdateConfig::load(root);
    let work = root.join(".horizon-updates");
    let restart_exe = std::env::current_exe().ok();
    let lock = match Lock::take(&work) {
        Ok(lock) => lock,
        Err(error) => {
            outcome.messages.push(error);
            return outcome;
        }
    };

    let http = HttpClient::new(config);
    let task = Task::new("Checking updates · Horizon Offline / Horizon Launcher");
    let (ours, official) = std::thread::scope(|scope| {
        let ours = scope.spawn(|| http.release_list(OUR_REPO, true));
        let official = scope.spawn(|| http.release_list(OFFICIAL_REPO, false));
        (
            ours.join().unwrap_or_else(|_| Err("Program check failed".into())),
            official.join().unwrap_or_else(|_| Err("Horizon check failed".into())),
        )
    });
    outcome.connected = ours.is_ok() || official.is_ok();
    if outcome.connected {
        task.finish();
    } else {
        drop(task);
    }

    let mut restart = false;
    // Install official launcher first; wrapper restart then uses new original binary.
    for (releases, official) in [(official, true), (ours, false)] {
        let title = if official { "Horizon Launcher" } else { "Horizon Offline" };
        let result = (|| -> Result<String, String> {
            let releases = releases?;
            let (version, release) = newest(releases, official)
                .ok_or("No suitable stable Windows x64 release")?;
            let exe = if official {
                crate::official_launcher(root).ok_or("horizon-launcher.exe not found")?
            } else {
                std::env::current_exe().map_err(|e| e.to_string())?
            };
            let current = if official {
                binary_version(&exe, "horizon-launcher", &work)?
            } else {
                Version::parse(crate::VERSION).ok_or("Invalid program version")?
            };
            if version <= current {
                return Ok(format!("{title} {} · already up to date", current.text()));
            }
            if !apply {
                return Ok(format!(
                    "{title} {} → {} · update available",
                    current.text(),
                    version.text()
                ));
            }
            install(
                &http,
                &release,
                version,
                official,
                &exe,
                &work.join(if official { "official" } else { "offline" }),
            )?;
            if !official {
                restart = true;
            }
            Ok(format!("{title} · updated to {}", version.text()))
        })();
        outcome.messages.push(result.unwrap_or_else(|e| {
            crate::log_failure(&format!("{title}: {e}"));
            format!("{title} · update unavailable · can play offline · retry: 8")
        }));
    }
    drop(lock);

    if restart {
        let result = restart_exe
            .as_ref()
            .ok_or("New program path not found".to_string())
            .and_then(|exe| {
                Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(()) => {
                println!("\n  ✓ Horizon Offline updated. Restarting…");
                outcome.restarted = true;
            }
            Err(error) => {
                let backup = work.join("horizon-offline.exe.previous");
                let temporary = work.join("restore.exe");
                let restored = restart_exe.as_ref().is_some_and(|exe| {
                    fs::copy(&backup, &temporary)
                        .and_then(|_| fs::rename(&temporary, exe))
                        .is_ok()
                });
                outcome.messages.push(format!(
                    "Restart failed: {error}. {}",
                    if restored {
                        "Previous version restored."
                    } else {
                        "Backup at .horizon-updates/horizon-offline.exe.previous."
                    }
                ));
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn versions_are_numeric_and_never_treat_prereleases_as_stable() {
        assert!(Version::parse("v0.10.0") > Version::parse("v0.9.9"));
        assert_eq!(Version::parse("launcher@0.2.28"), Some(Version(0, 2, 28)));
        for bad in ["v1.2", "v1.2.3-beta", "nightly", "../1.2.3", "1.2.3.4"] {
            assert!(Version::parse(bad).is_none());
        }
    }

    #[test]
    fn official_selection_excludes_game_and_prereleases() {
        let release = |tag: &str, prerelease| Release {
            tag_name: tag.into(),
            draft: false,
            prerelease,
            assets: vec![Asset {
                name: OFFICIAL_ASSET.into(),
                browser_download_url: "".into(),
                size: 1,
                digest: None,
            }],
        };
        let selected = newest(
            vec![
                release("v99.0.0", false),
                release("launcher@0.2.99", true),
                release("launcher@0.2.28", false),
            ],
            true,
        ).unwrap();
        assert_eq!(selected.0, Version(0, 2, 28));
    }

    #[test]
    fn signature_binds_the_tag_and_every_checksum_byte() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = STANDARD.encode(key.public_key().as_ref());
        let sums = format!("{}  archive.zip\n", "a".repeat(64));
        let signature = STANDARD.encode(
            key.sign(
                &[
                    b"horizon release launcher@1.2.3\n".as_slice(),
                    sums.as_bytes(),
                ].concat(),
            ).as_ref(),
        );
        assert_eq!(
            verify_signed_hash(
                "launcher@1.2.3",
                "archive.zip",
                sums.as_bytes(),
                signature.as_bytes(),
                &public
            ).unwrap(),
            "a".repeat(64)
        );
        assert!(verify_signed_hash(
            "launcher@1.2.4", "archive.zip", sums.as_bytes(), signature.as_bytes(), &public
        ).is_err());
        assert!(verify_signed_hash(
            "launcher@1.2.3", "archive.zip", b"tampered", signature.as_bytes(), &public
        ).is_err());
        assert!(verify_signed_hash(
            "launcher@1.2.3", "missing.zip", sums.as_bytes(), signature.as_bytes(), &public
        ).is_err());
    }

    #[test]
    fn download_progress_calculations() {
        let mut p = DownloadProgress::new(1000);
        p.update(500);
        assert_eq!(p.percentage(), 50.0);
        assert!(p.speed_bps > 0.0);
    }

    #[test]
    fn config_default_and_save_load() {
        let dir = std::env::temp_dir().join(format!("horizon-config-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let config = UpdateConfig::default();
        config.save(&dir).unwrap();
        let loaded = UpdateConfig::load(&dir);
        assert_eq!(config.connect_timeout_secs, loaded.connect_timeout_secs);
        assert_eq!(config.max_retries, loaded.max_retries);
        let _ = fs::remove_dir_all(&dir);
    }
}